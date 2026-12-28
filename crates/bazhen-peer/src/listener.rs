//! Whether a process listens at a holder's socket, shown without connecting to it.
//!
//! A holder that hangs accepts nothing, so a connection made to ask who listens waits in its
//! accept queue for good, and once the queue is full macOS refuses the next connect
//! (`ECONNREFUSED`), as it does where nothing listens. So on macOS the listener is read from the
//! process's descriptors as libproc describes them instead, which reaches nothing.
//!
//! libproc names a Unix socket by the address it was bound with, which for a holder is the bare
//! file name it binds from inside its directory, so the name alone says nothing of which
//! directory, and so which runtime, the socket is in. The holder's lock file does: a holder keeps
//! `<terminalId>.lock` beside its socket locked for its whole life, and binds the socket's name
//! only while it holds it. A process is shown to listen at the socket when it holds a Unix stream
//! socket listening under the socket's name and a descriptor of the very lock file there, by its
//! device and inode.

use std::io;
#[cfg(target_os = "macos")]
use std::path::Path;

#[cfg(target_os = "macos")]
use rustix::process::Pid;

/// A Unix stream socket listening under one of the names asked for, as `unix_listener` reads
/// one: how many connections wait in its accept queue, and how many it takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Listening {
    pub queued: i16,
    pub limit: i16,
}

/// A regular file by its device and inode, as macOS's `vinfo_stat` gives them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileId {
    pub dev: u32,
    pub ino: u64,
}

/// Why a process isn't shown to listen at a holder's socket.
#[derive(Debug, thiserror::Error)]
pub enum NotShown {
    /// No process has its pid: it has exited, and holds nothing.
    #[error("it has exited")]
    Exited,
    /// Its descriptors can't be listed: it is a zombie, or another user's.
    #[error("its descriptors can't be read: {0}")]
    Unreadable(#[source] io::Error),
    /// `skipped` descriptors couldn't be described, for a reason other than closing as they were
    /// read: one of them may be it.
    #[error("it holds no Unix socket listening under the socket's name{}", unread(*skipped))]
    NoListener { skipped: usize },
    #[error(
        "it listens under the socket's name, {} of {} queued, and holds no descriptor of the \
         socket's lock file{}",
        listening.queued,
        listening.limit,
        unread(*skipped)
    )]
    NoLock {
        listening: Listening,
        skipped: usize,
    },
}

impl NotShown {
    /// How many of its descriptors couldn't be described, for a reason other than closing or the
    /// process exiting as they were read, so that what they hold is unknown.
    pub const fn skipped(&self) -> usize {
        match self {
            Self::NoListener { skipped } | Self::NoLock { skipped, .. } => *skipped,
            Self::Exited | Self::Unreadable(_) => 0,
        }
    }
}

/// `NotShown`'s word on descriptors that couldn't be described, if any.
fn unread(skipped: usize) -> String {
    if skipped == 0 {
        String::new()
    } else {
        format!(", with {skipped} of its descriptors unread")
    }
}

/// Whether a descriptor that couldn't be described was only closed, or its process gone, as it
/// was read, which says nothing was missed.
fn gone_as_read(error: &io::Error) -> bool {
    matches!(
        rustix::io::Errno::from_io_error(error),
        Some(rustix::io::Errno::BADF | rustix::io::Errno::SRCH)
    )
}

/// `sizeof(struct vnode_fdinfowithpath)` (XNU `bsd/sys/proc_info.h`): a `proc_fileinfo`, a
/// `vnode_info` and a path of `MAXPATHLEN`, the same on arm64 and `x86_64`. A size other than this
/// one is refused rather than read as the wrong layout.
pub const VNODE_FDINFO_SIZE: usize = 1200;
/// `vip_vi.vi_stat`'s `vst_dev`, `vst_mode` and `vst_ino`, after the 24 bytes of `proc_fileinfo`.
const VST_DEV_AT: usize = 24;
const VST_MODE_AT: usize = 28;
const VST_INO_AT: usize = 32;
const S_IFMT: u16 = 0o170_000;
const S_IFREG: u16 = 0o100_000;

/// `sizeof(struct socket_fdinfo)`: the same on arm64 and `x86_64` macOS. A record of another size is
/// refused rather than read as the wrong layout.
pub const SOCKET_FDINFO_SIZE: usize = 792;

/// Where `unix_listener` reads each field of a `struct socket_fdinfo`: `soi_type`, `soi_family`,
/// `soi_options`, `soi_qlen`, `soi_qlimit`, `soi_kind`, and `pri_un.unsi_addr`, a `sockaddr_un`
/// of `sun_len`, `sun_family` and 104 bytes of `sun_path`.
const TYPE_AT: usize = 176;
const FAMILY_AT: usize = 184;
const OPTIONS_AT: usize = 188;
const QLEN_AT: usize = 194;
const QLIMIT_AT: usize = 198;
const KIND_AT: usize = 256;
const SUN_AT: usize = 280;
const SUN_PATH_AT: usize = SUN_AT + 2;
const SUN_PATH_LEN: usize = 104;

const SOCKINFO_UN: i32 = 3;
const AF_UNIX: u8 = 1;
const SOCK_STREAM: i32 = 1;
const SO_ACCEPTCONN: i16 = 0x2;

/// libproc's `PROX_FDTYPE_VNODE` and `PROX_FDTYPE_SOCKET`.
const PROX_FDTYPE_VNODE: u32 = 1;
const PROX_FDTYPE_SOCKET: u32 = 2;

/// The listening socket a `socket_fdinfo` describes, if it is a Unix stream socket listening
/// under one of `names`: its address's path, up to its first NUL within `sun_len`, is one of them
/// exactly. Anything else, a record of another size, kind, family or type, one not listening, or
/// one zeroed as libproc writes for a socket torn down as it is read, is `None`.
#[must_use]
pub fn unix_listener(info: &[u8], names: &[&[u8]]) -> Option<Listening> {
    if info.len() != SOCKET_FDINFO_SIZE {
        return None;
    }
    let unix = int_at(info, KIND_AT)? == SOCKINFO_UN
        && int_at(info, FAMILY_AT)? == i32::from(AF_UNIX)
        && int_at(info, TYPE_AT)? == SOCK_STREAM
        && short_at(info, OPTIONS_AT)? & SO_ACCEPTCONN != 0
        && *info.get(SUN_AT + 1)? == AF_UNIX;
    if !unix {
        return None;
    }
    let sun_len = usize::from(*info.get(SUN_AT)?);
    if !(SUN_PATH_AT - SUN_AT..=SUN_PATH_AT - SUN_AT + SUN_PATH_LEN).contains(&sun_len) {
        return None;
    }
    let path = info.get(SUN_PATH_AT..SUN_AT + sun_len)?;
    let path = path.split(|&byte| byte == 0).next()?;
    if path.is_empty() || !names.contains(&path) {
        return None;
    }
    Some(Listening {
        queued: short_at(info, QLEN_AT)?,
        limit: short_at(info, QLIMIT_AT)?,
    })
}

/// The regular file a `vnode_fdinfowithpath` describes, by its device and inode; `None` for a
/// record of another size, another kind of file, or one zeroed.
#[must_use]
pub fn vnode_file(info: &[u8]) -> Option<FileId> {
    if info.len() != VNODE_FDINFO_SIZE {
        return None;
    }
    let mode = u16::from_ne_bytes(bytes_at(info, VST_MODE_AT)?);
    let inode = u64::from_ne_bytes(bytes_at(info, VST_INO_AT)?);
    if mode & S_IFMT != S_IFREG || inode == 0 {
        return None;
    }
    Some(FileId {
        dev: u32::from_ne_bytes(bytes_at(info, VST_DEV_AT)?),
        ino: inode,
    })
}

/// Whether the descriptors `listed`, each with its `PROX_FDTYPE_*`, show a process listening
/// under one of `names` and holding the lock file `lock`, each socket described by `socket` and
/// each vnode by `vnode`. A descriptor that can't be described, or whose record reads as nothing,
/// is passed over: it shows nothing, and the others are still read. One that couldn't be
/// described for a reason other than closing as it was read (`EBADF`) or its process exiting
/// (`ESRCH`) is counted as skipped, since it may have been the listener or the lock.
///
/// # Errors
///
/// `NoListener` when no socket listens under a name, `NoLock` when one does and no vnode is the
/// lock file, each with how many descriptors were skipped.
pub fn shown_by(
    listed: &[(i32, u32)],
    socket: impl Fn(i32) -> io::Result<Vec<u8>>,
    vnode: impl Fn(i32) -> io::Result<Vec<u8>>,
    names: &[&[u8]],
    lock: FileId,
) -> Result<Listening, NotShown> {
    let mut listening = None;
    let mut locked = false;
    let mut skipped = 0;
    let mut described = |read: io::Result<Vec<u8>>| match read {
        Ok(info) => Some(info),
        Err(error) => {
            if !gone_as_read(&error) {
                skipped += 1;
            }
            None
        }
    };
    for &(fd, kind) in listed {
        match kind {
            PROX_FDTYPE_SOCKET if listening.is_none() => {
                listening = described(socket(fd)).and_then(|info| unix_listener(&info, names));
            }
            PROX_FDTYPE_VNODE if !locked => {
                locked = described(vnode(fd)).and_then(|info| vnode_file(&info)) == Some(lock);
            }
            _ => {}
        }
    }
    match (listening, locked) {
        (Some(listening), true) => Ok(listening),
        (Some(listening), false) => Err(NotShown::NoLock { listening, skipped }),
        (None, _) => Err(NotShown::NoListener { skipped }),
    }
}

/// Whether `pid` listens under one of `names` and holds the lock file `lock`, read from its
/// descriptors through libproc.
///
/// # Errors
///
/// `Exited` when no process has `pid` (`ESRCH`), `Unreadable` when its descriptors can't be
/// listed otherwise, as `shown_by` otherwise.
#[cfg(target_os = "macos")]
pub fn listens(pid: Pid, names: &[&[u8]], lock: FileId) -> Result<Listening, NotShown> {
    let listed = bazhen_holder::process::fds(pid).map_err(|error| {
        if rustix::io::Errno::from_io_error(&error) == Some(rustix::io::Errno::SRCH) {
            NotShown::Exited
        } else {
            NotShown::Unreadable(error)
        }
    })?;
    shown_by(
        &listed,
        |fd| bazhen_holder::process::socket_info(pid, fd),
        |fd| bazhen_holder::process::vnode_info(pid, fd),
        names,
        lock,
    )
}

/// The regular file at `path`, a link not followed, by its device and inode as `vnode_file` gives
/// a descriptor's; `None` for anything else there.
///
/// # Errors
///
/// When nothing is at `path`, or it can't be read.
#[cfg(target_os = "macos")]
pub fn file_at(path: &Path) -> io::Result<Option<FileId>> {
    let stat = rustix::fs::lstat(path)?;
    let regular =
        rustix::fs::FileType::from_raw_mode(stat.st_mode) == rustix::fs::FileType::RegularFile;
    Ok(regular.then(|| FileId {
        dev: stat.st_dev.cast_unsigned(),
        ino: stat.st_ino,
    }))
}

fn bytes_at<const N: usize>(info: &[u8], at: usize) -> Option<[u8; N]> {
    info.get(at..at.checked_add(N)?)?.try_into().ok()
}

fn int_at(info: &[u8], at: usize) -> Option<i32> {
    bytes_at(info, at).map(i32::from_ne_bytes)
}

fn short_at(info: &[u8], at: usize) -> Option<i16> {
    bytes_at(info, at).map(i16::from_ne_bytes)
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    const NAME: &[u8] = b"term_0123.sock";
    const LOCK: FileId = FileId {
        dev: 0x0100_000e,
        ino: 733_310_320,
    };

    /// A listener under `name` as `proc_pidfdinfo` writes it over `background`, `queued` of
    /// `limit` waiting, its `sun_len` counting the NUL after the name as a bind's does.
    fn listener(name: &[u8], queued: i16, limit: i16, background: &[u8]) -> Vec<u8> {
        let mut info = background.to_vec();
        let mut put = |at: usize, bytes: &[u8]| info[at..at + bytes.len()].copy_from_slice(bytes);
        put(KIND_AT, &SOCKINFO_UN.to_ne_bytes());
        put(FAMILY_AT, &i32::from(AF_UNIX).to_ne_bytes());
        put(TYPE_AT, &SOCK_STREAM.to_ne_bytes());
        put(OPTIONS_AT, &SO_ACCEPTCONN.to_ne_bytes());
        put(QLEN_AT, &queued.to_ne_bytes());
        put(QLIMIT_AT, &limit.to_ne_bytes());
        let sun_len = u8::try_from(2 + name.len() + 1).unwrap();
        put(SUN_AT, &[sun_len, AF_UNIX]);
        put(SUN_PATH_AT, name);
        put(SUN_PATH_AT + name.len(), &[0]);
        info
    }

    /// The regular file `file` as `proc_pidfdinfo` writes a vnode over `background`.
    fn vnode(file: FileId, background: &[u8]) -> Vec<u8> {
        let mut info = background.to_vec();
        let mut put = |at: usize, bytes: &[u8]| info[at..at + bytes.len()].copy_from_slice(bytes);
        put(VST_DEV_AT, &file.dev.to_ne_bytes());
        put(VST_MODE_AT, &(S_IFREG | 0o600).to_ne_bytes());
        put(VST_INO_AT, &file.ino.to_ne_bytes());
        info
    }

    fn zeroed_socket() -> Vec<u8> {
        vec![0; SOCKET_FDINFO_SIZE]
    }

    #[test]
    fn reads_a_unix_listener_under_a_name_asked_for_with_its_queue() {
        let info = listener(NAME, 2, 2, &zeroed_socket());
        assert_eq!(
            unix_listener(&info, &[b"/elsewhere/term_0123.sock", NAME]),
            Some(Listening {
                queued: 2,
                limit: 2
            })
        );
    }

    /// Each field a listener must have, set otherwise, and a record of another size, zeroed, or
    /// under another name or none, reads as no listener.
    #[test]
    fn reads_no_listener_from_a_record_that_differs_in_any_field_it_checks() {
        let good = listener(NAME, 0, 4, &zeroed_socket());
        let off = |at: usize, bytes: &[u8]| {
            let mut info = good.clone();
            info[at..at + bytes.len()].copy_from_slice(bytes);
            info
        };
        let refused = [
            ("zeroed", zeroed_socket()),
            ("short", good[..SOCKET_FDINFO_SIZE - 1].to_vec()),
            ("long", [good.clone(), vec![0]].concat()),
            ("TCP", off(KIND_AT, &2i32.to_ne_bytes())),
            ("inet", off(FAMILY_AT, &2i32.to_ne_bytes())),
            ("datagram", off(TYPE_AT, &2i32.to_ne_bytes())),
            ("not listening", off(OPTIONS_AT, &0i16.to_ne_bytes())),
            ("sun_family", off(SUN_AT + 1, &[2])),
            ("no path", off(SUN_AT, &[2])),
            ("sun_len short of the header", off(SUN_AT, &[1])),
            ("sun_len past sun_path", off(SUN_AT, &[107])),
            ("sun_len cutting the name", off(SUN_AT, &[2 + 4])),
            ("another name", off(SUN_PATH_AT, b"x")),
            ("an empty name", off(SUN_PATH_AT, &[0])),
        ];
        for (why, info) in refused {
            assert_eq!(unix_listener(&info, &[NAME]), None, "{why}");
        }
    }

    #[test]
    fn reads_a_regular_file_by_its_device_and_inode() {
        let info = vnode(LOCK, &[0; VNODE_FDINFO_SIZE]);
        assert_eq!(vnode_file(&info), Some(LOCK));
        let mut directory = info.clone();
        directory[VST_MODE_AT..VST_MODE_AT + 2].copy_from_slice(&0o040_700u16.to_ne_bytes());
        let mut no_inode = info.clone();
        no_inode[VST_INO_AT..VST_INO_AT + 8].copy_from_slice(&0u64.to_ne_bytes());
        for (why, info) in [
            ("zeroed", vec![0; VNODE_FDINFO_SIZE]),
            ("short", info[..VNODE_FDINFO_SIZE - 1].to_vec()),
            ("a socket's room", info[..SOCKET_FDINFO_SIZE].to_vec()),
            ("a directory", directory),
            ("no inode", no_inode),
        ] {
            assert_eq!(vnode_file(&info), None, "{why}");
        }
    }

    /// Descriptors as `fds` lists them, `1` a vnode and `2` a socket: the lock at 3, a zeroed
    /// socket at 4, one closed as it is read at 5, the listener at 6.
    fn listed() -> Vec<(i32, u32)> {
        vec![(0, 1), (3, 1), (4, 2), (5, 2), (6, 2)]
    }

    fn sockets(fd: i32) -> io::Result<Vec<u8>> {
        match fd {
            4 => Ok(zeroed_socket()),
            6 => Ok(listener(NAME, 0, 128, &zeroed_socket())),
            _ => Err(rustix::io::Errno::BADF.into()),
        }
    }

    fn vnodes(fd: i32) -> io::Result<Vec<u8>> {
        match fd {
            0 => Ok(vec![0; VNODE_FDINFO_SIZE]),
            3 => Ok(vnode(LOCK, &[0; VNODE_FDINFO_SIZE])),
            _ => Err(rustix::io::Errno::BADF.into()),
        }
    }

    /// Records zeroed or gone as they are read are passed over, and the descriptors after them
    /// still show the listener and the lock.
    #[test]
    fn shows_a_listener_and_its_lock_past_records_that_read_as_nothing() {
        let shown = shown_by(&listed(), sockets, vnodes, &[NAME], LOCK);
        assert_eq!(
            shown.map_err(|e| e.to_string()),
            Ok(Listening {
                queued: 0,
                limit: 128
            })
        );
    }

    #[test]
    fn shows_nothing_without_the_listener_or_without_the_lock() {
        let other_lock = FileId { ino: 1, ..LOCK };
        let no_lock = shown_by(&listed(), sockets, vnodes, &[NAME], other_lock);
        assert!(
            matches!(no_lock, Err(NotShown::NoLock { listening, skipped: 0 }) if listening.limit == 128),
            "{no_lock:?}"
        );
        let other_name = shown_by(&listed(), sockets, vnodes, &[b"term_9.sock"], LOCK);
        assert!(
            matches!(other_name, Err(NotShown::NoListener { skipped: 0 })),
            "{other_name:?}"
        );
        let no_sockets = shown_by(&[(3, 1)], sockets, vnodes, &[NAME], LOCK);
        assert!(
            matches!(no_sockets, Err(NotShown::NoListener { skipped: 0 })),
            "{no_sockets:?}"
        );
    }

    /// A descriptor that couldn't be described for any reason but closing or its process going
    /// as it was read is counted, whether a socket or a vnode, and named in why nothing is shown;
    /// one read past the listener or the lock isn't asked for.
    #[test]
    fn counts_the_descriptors_it_couldnt_describe_but_for_closing_as_skipped() {
        let denied = |fd: i32| -> io::Result<Vec<u8>> {
            match fd {
                5 | 7 => Err(rustix::io::Errno::PERM.into()),
                8 => Err(rustix::io::Errno::SRCH.into()),
                _ => sockets(fd),
            }
        };
        let denied_vnode = |fd: i32| -> io::Result<Vec<u8>> {
            match fd {
                0 => Err(rustix::io::Errno::PERM.into()),
                _ => vnodes(fd),
            }
        };
        let listed = [(0, 1), (3, 1), (4, 2), (5, 2), (8, 2), (7, 2)];
        let no_listener = shown_by(&listed, denied, denied_vnode, &[NAME], LOCK);
        assert_eq!(no_listener.as_ref().map_err(NotShown::skipped), Err(3));
        assert!(
            no_listener
                .unwrap_err()
                .to_string()
                .ends_with("with 3 of its descriptors unread"),
        );
        let other_lock = FileId { ino: 1, ..LOCK };
        let past_listener = [(4, 2), (6, 2), (5, 2), (3, 1), (0, 1)];
        let no_lock = shown_by(&past_listener, denied, denied_vnode, &[NAME], other_lock);
        assert!(
            matches!(no_lock, Err(NotShown::NoLock { skipped: 1, .. })),
            "{no_lock:?}"
        );
    }

    /// This process's own listeners and lock files, read through libproc: no other process is
    /// read, and nothing is sent to any.
    #[cfg(target_os = "macos")]
    mod live {
        use std::fs::File;
        use std::os::unix::ffi::OsStrExt as _;
        use std::os::unix::net::{UnixListener, UnixStream};
        use std::path::{Path, PathBuf};

        use super::super::*;

        /// A directory of its own under the system's temporary one, removed when dropped.
        struct TempDir(PathBuf);

        impl TempDir {
            fn new() -> Self {
                static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
                let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let dir = std::env::temp_dir().join(format!("bzp-{}-{n}", std::process::id()));
                std::fs::create_dir(&dir).unwrap();
                Self(dir)
            }
        }

        impl Drop for TempDir {
            fn drop(&mut self) {
                drop(std::fs::remove_dir_all(&self.0));
            }
        }

        /// A listener bound at `dir`'s `t.sock`, as the runtime's fake holders bind one, and its
        /// lock file `t.lock`, held open.
        fn holder_in(dir: &Path) -> (UnixListener, File, PathBuf) {
            let socket = dir.join("t.sock");
            let listener = UnixListener::bind(&socket).unwrap();
            let lock = File::create(dir.join("t.lock")).unwrap();
            (listener, lock, socket)
        }

        fn lock_of(dir: &Path) -> FileId {
            file_at(&dir.join("t.lock")).unwrap().unwrap()
        }

        #[test]
        fn shows_this_process_listening_at_its_socket_by_path_and_lock() {
            let dir = TempDir::new();
            let (_listener, _lock, socket) = holder_in(&dir.0);
            let path = socket.as_os_str().as_bytes();
            let shown = listens(
                rustix::process::getpid(),
                &[b"t.sock", path],
                lock_of(&dir.0),
            );
            assert!(
                matches!(shown, Ok(Listening { queued: 0, .. })),
                "{shown:?}"
            );
        }

        /// A listener under another name, or a lock file of the same name in another directory,
        /// one this process doesn't hold, isn't this socket's.
        #[test]
        fn shows_nothing_for_another_name_or_another_directorys_lock() {
            let dir = TempDir::new();
            let elsewhere = TempDir::new();
            let (_listener, _lock, socket) = holder_in(&dir.0);
            drop(File::create(elsewhere.0.join("t.lock")).unwrap());
            let own = rustix::process::getpid();
            let other_name = listens(own, &[b"u.sock"], lock_of(&dir.0));
            assert!(
                matches!(other_name, Err(NotShown::NoListener { .. })),
                "{other_name:?}"
            );
            let path = socket.as_os_str().as_bytes();
            let other_lock = listens(own, &[path], lock_of(&elsewhere.0));
            assert!(
                matches!(other_lock, Err(NotShown::NoLock { .. })),
                "{other_lock:?}"
            );
        }

        /// A listener whose accept queue is full, which refuses every connect, is still shown,
        /// with its queue full.
        #[test]
        fn shows_a_listener_whose_queue_is_full() {
            let dir = TempDir::new();
            let (listener, _lock, socket) = holder_in(&dir.0);
            rustix::net::listen(&listener, 2).unwrap();
            let mut queued = Vec::new();
            let refused = loop {
                match UnixStream::connect(&socket) {
                    Ok(stream) if queued.len() < 16 => queued.push(stream),
                    Ok(_) => panic!("the queue took more than 16 connections"),
                    Err(e) => break e,
                }
            };
            assert_eq!(refused.kind(), io::ErrorKind::ConnectionRefused);
            let path = socket.as_os_str().as_bytes();
            let shown = listens(rustix::process::getpid(), &[path], lock_of(&dir.0));
            assert_eq!(
                shown.map_err(|e| e.to_string()),
                Ok(Listening {
                    queued: 2,
                    limit: 2
                })
            );
        }

        /// A pid no process has, as a holder that has exited leaves, holds nothing: it isn't one
        /// that can't be read.
        #[test]
        fn shows_a_process_that_has_exited_as_exited() {
            let mut child = std::process::Command::new("/usr/bin/true").spawn().unwrap();
            let pid = Pid::from_raw(i32::try_from(child.id()).unwrap()).unwrap();
            child.wait().unwrap();
            let shown = listens(pid, &[b"t.sock"], FileId { dev: 1, ino: 1 });
            assert!(matches!(shown, Err(NotShown::Exited)), "{shown:?}");
        }

        #[test]
        fn cant_read_a_process_of_another_user() {
            let launchd = Pid::from_raw(1).unwrap();
            let shown = listens(launchd, &[b"t.sock"], FileId { dev: 1, ino: 1 });
            assert!(matches!(shown, Err(NotShown::Unreadable(_))), "{shown:?}");
        }
    }

    fn names() -> impl Strategy<Value = Vec<u8>> {
        proptest::collection::vec(1u8.., 1..=SUN_PATH_LEN - 1)
    }

    proptest! {
        #[test]
        fn reads_back_every_listener_whatever_the_bytes_around_it(
            name in names(),
            queued in any::<i16>(),
            limit in any::<i16>(),
            background in proptest::collection::vec(any::<u8>(), SOCKET_FDINFO_SIZE),
        ) {
            let info = listener(&name, queued, limit, &background);
            let options = short_at(&info, OPTIONS_AT).unwrap();
            prop_assert_eq!(options & SO_ACCEPTCONN, SO_ACCEPTCONN);
            prop_assert_eq!(
                unix_listener(&info, &[name.as_slice()]),
                Some(Listening { queued, limit })
            );
        }

        #[test]
        fn reads_back_every_regular_file_whatever_the_bytes_around_it(
            dev in any::<u32>(),
            ino in 1u64..,
            background in proptest::collection::vec(any::<u8>(), VNODE_FDINFO_SIZE),
        ) {
            let file = FileId { dev, ino };
            prop_assert_eq!(vnode_file(&vnode(file, &background)), Some(file));
        }

        /// No bytes at all read as a listener under a name its address doesn't hold.
        #[test]
        fn reads_no_listener_under_a_name_its_address_lacks(
            name in names(),
            other in names(),
            background in proptest::collection::vec(any::<u8>(), SOCKET_FDINFO_SIZE),
        ) {
            prop_assume!(name != other);
            let info = listener(&name, 0, 1, &background);
            prop_assert_eq!(unix_listener(&info, &[other.as_slice()]), None);
        }
    }
}
