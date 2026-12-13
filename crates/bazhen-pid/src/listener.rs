//! Which process holds the listening Unix socket bound at a path, named without connecting to it.
//! A listener that never accepts fills its queue, and a connect to a full queue fails, so asking
//! the socket can't prove a hung listener. Linux's `sock_diag` lists each listening Unix socket with
//! the file it is bound at, and `/proc/<pid>/fd` names the sockets a process holds.
//!
//! The kernel answers over netlink in its own byte order, which is this host's.

/// `TCP_LISTEN`: the state `sock_diag` gives a listening Unix socket.
pub const LISTEN: u8 = 10;

/// The size of the request `request` encodes: a netlink header and a `unix_diag_req`.
pub const REQUEST_LEN: usize = 40;

const HEADER_LEN: usize = 16;
const NLMSG_ERROR: u16 = 2;
const NLMSG_DONE: u16 = 3;
const SOCK_DIAG_BY_FAMILY: u16 = 20;
const NLM_F_REQUEST: u16 = 0x1;
const NLM_F_DUMP: u16 = 0x300;
const AF_UNIX: u8 = 1;
const UDIAG_SHOW_VFS: u32 = 0x2;
const UNIX_DIAG_MSG_LEN: usize = 16;
const ATTRIBUTE_HEADER_LEN: usize = 4;
/// An attribute's type, without the nested and byte-order flags the kernel may set above it.
const ATTRIBUTE_TYPE: u16 = 0x3fff;
const UNIX_DIAG_VFS: u16 = 1;
const UNIX_DIAG_VFS_LEN: usize = 8;

/// The file a Unix socket is bound at, as `sock_diag` names it: its device's major and minor, and
/// the low 32 bits of its inode number, which is all of it `sock_diag` gives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BoundFile {
    pub major: u32,
    pub minor: u32,
    pub ino: u32,
}

impl BoundFile {
    /// From `sock_diag`'s `unix_diag_vfs`, whose `dev` is the kernel's own encoding, the major above
    /// a 20-bit minor, not the `makedev` one `stat` gives: the two agree only for a major of 0 and
    /// a minor under 256, as tmpfs and overlay have, so a raw compare passes there and fails on a
    /// disk.
    #[must_use]
    pub const fn from_kernel(ino: u32, dev: u32) -> Self {
        Self {
            major: dev >> 20,
            minor: dev & 0xf_ffff,
            ino,
        }
    }

    /// From a file's `stat`.
    #[cfg(target_os = "linux")]
    #[must_use]
    pub fn from_stat(dev: u64, ino: u64) -> Self {
        let [a, b, c, d, ..] = ino.to_le_bytes();
        Self {
            major: rustix::fs::major(dev),
            minor: rustix::fs::minor(dev),
            ino: u32::from_le_bytes([a, b, c, d]),
        }
    }
}

/// A Unix socket as `sock_diag` lists it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnixSocket {
    /// The socket's own inode, as a `/proc/<pid>/fd` link names it.
    pub inode: u32,
    pub state: u8,
    /// The file it is bound at; `None` for an unbound socket or one bound in the abstract
    /// namespace.
    pub file: Option<BoundFile>,
}

/// What one datagram of a `sock_diag` dump holds.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Reply {
    pub sockets: Vec<UnixSocket>,
    /// The dump has ended: nothing follows.
    pub done: bool,
}

/// Why a datagram is no part of the dump asked for.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ReplyError {
    /// The kernel refused the request with this errno.
    #[error("the kernel refused the dump: errno {0}")]
    Refused(i32),
    #[error("a malformed sock_diag reply: {0}")]
    Malformed(&'static str),
}

/// The request for every listening Unix socket, each with the file it is bound at.
#[must_use]
pub fn request(seq: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity(REQUEST_LEN);
    out.extend_from_slice(&40_u32.to_ne_bytes());
    out.extend_from_slice(&SOCK_DIAG_BY_FAMILY.to_ne_bytes());
    out.extend_from_slice(&(NLM_F_REQUEST | NLM_F_DUMP).to_ne_bytes());
    out.extend_from_slice(&seq.to_ne_bytes());
    out.extend_from_slice(&0_u32.to_ne_bytes());
    out.extend_from_slice(&[AF_UNIX, 0, 0, 0]);
    out.extend_from_slice(&(1_u32 << LISTEN).to_ne_bytes());
    out.extend_from_slice(&0_u32.to_ne_bytes());
    out.extend_from_slice(&UDIAG_SHOW_VFS.to_ne_bytes());
    out.extend_from_slice(&[0; 8]);
    out
}

/// One datagram of the kernel's answer to `request(seq)`: the sockets it lists, and whether it
/// ends the dump.
///
/// # Errors
///
/// `Refused` for the kernel's error, `Malformed` for anything that isn't a part of the dump asked
/// for: a length that overruns the datagram, a message of another request or kind, a socket of
/// another family, or one with a cut or repeated file.
pub fn reply(datagram: &[u8], seq: u32) -> Result<Reply, ReplyError> {
    let mut reply = Reply::default();
    let mut rest = datagram;
    while !rest.is_empty() {
        if reply.done {
            return Err(ReplyError::Malformed("a message after the dump's end"));
        }
        let malformed = ReplyError::Malformed;
        let len = u32_at(rest, 0).ok_or(malformed("a header cut short"))?;
        let kind = u16_at(rest, 4).ok_or(malformed("a header cut short"))?;
        let its_seq = u32_at(rest, 8).ok_or(malformed("a header cut short"))?;
        let len = usize::try_from(len).map_err(|_| malformed("a message longer than memory"))?;
        let body = rest
            .get(HEADER_LEN..len)
            .ok_or(malformed("a message whose length doesn't fit the datagram"))?;
        if its_seq != seq {
            return Err(malformed("a message of another request"));
        }
        match kind {
            NLMSG_DONE => {
                // A dump that failed part-way says why in its end's first int.
                if let Some(error) = i32_at(body, 0).filter(|&error| error != 0) {
                    return Err(refused(error)?);
                }
                reply.done = true;
            }
            NLMSG_ERROR => {
                let error = i32_at(body, 0).ok_or(malformed("an error cut short"))?;
                return Err(refused(error)?);
            }
            SOCK_DIAG_BY_FAMILY => reply.sockets.push(unix_socket(body)?),
            _ => return Err(malformed("a message of a kind not asked for")),
        }
        rest = rest.get(aligned(len).min(rest.len())..).unwrap_or_default();
    }
    Ok(reply)
}

/// The refusal a netlink error's negative errno is; an error that is no errno, a 0 acknowledging
/// a request that asked for none included, is malformed.
fn refused(error: i32) -> Result<ReplyError, ReplyError> {
    error
        .checked_neg()
        .filter(|&errno| errno > 0)
        .map(ReplyError::Refused)
        .ok_or(ReplyError::Malformed("an error that names no errno"))
}

fn unix_socket(body: &[u8]) -> Result<UnixSocket, ReplyError> {
    let malformed = ReplyError::Malformed;
    let (message, mut attributes) = body
        .split_at_checked(UNIX_DIAG_MSG_LEN)
        .ok_or(malformed("a socket cut short"))?;
    let (&[family, _kind, state, _pad], _) = message
        .split_first_chunk::<4>()
        .ok_or(malformed("a socket cut short"))?;
    if family != AF_UNIX {
        return Err(malformed("a socket of another family"));
    }
    let inode = u32_at(message, 4).ok_or(malformed("a socket cut short"))?;
    let mut file = None;
    while !attributes.is_empty() {
        let len = u16_at(attributes, 0).ok_or(malformed("an attribute cut short"))?;
        let kind = u16_at(attributes, 2).ok_or(malformed("an attribute cut short"))?;
        let len = usize::from(len);
        let payload = attributes.get(ATTRIBUTE_HEADER_LEN..len).ok_or(malformed(
            "an attribute whose length doesn't fit its socket",
        ))?;
        if kind & ATTRIBUTE_TYPE == UNIX_DIAG_VFS {
            if payload.len() != UNIX_DIAG_VFS_LEN {
                return Err(malformed("a bound file of the wrong size"));
            }
            if file.is_some() {
                return Err(malformed("a socket bound at two files"));
            }
            let ino = u32_at(payload, 0).ok_or(malformed("a bound file cut short"))?;
            let dev = u32_at(payload, 4).ok_or(malformed("a bound file cut short"))?;
            file = Some(BoundFile::from_kernel(ino, dev));
        }
        attributes = attributes
            .get(aligned(len).min(attributes.len())..)
            .unwrap_or_default();
    }
    Ok(UnixSocket { inode, state, file })
}

/// `len` rounded up to netlink's 4-byte alignment.
const fn aligned(len: usize) -> usize {
    len.saturating_add(3) & !3
}

fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    let (chunk, _) = bytes.get(at..)?.split_first_chunk::<2>()?;
    Some(u16::from_ne_bytes(*chunk))
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    let (chunk, _) = bytes.get(at..)?.split_first_chunk::<4>()?;
    Some(u32::from_ne_bytes(*chunk))
}

fn i32_at(bytes: &[u8], at: usize) -> Option<i32> {
    let (chunk, _) = bytes.get(at..)?.split_first_chunk::<4>()?;
    Some(i32::from_ne_bytes(*chunk))
}

/// The inodes of the sockets among `sockets` that listen bound at `file`. The dump asks the kernel
/// for listening sockets only; this holds whatever a kernel answered.
#[must_use]
pub fn listening_bound_at(
    sockets: impl IntoIterator<Item = UnixSocket>,
    file: BoundFile,
) -> Vec<u64> {
    sockets
        .into_iter()
        .filter(|found| found.state == LISTEN && found.file == Some(file))
        .map(|found| u64::from(found.inode))
        .collect()
}

/// The socket inode a descriptor's `/proc/<pid>/fd/<n>` link names, `socket:[<inode>]`, or `None`
/// for a descriptor of anything else.
#[must_use]
pub fn socket_inode(link: &[u8]) -> Option<u64> {
    let inode = link.strip_prefix(b"socket:[")?.strip_suffix(b"]")?;
    if inode.is_empty() || !inode.iter().all(u8::is_ascii_digit) {
        return None;
    }
    std::str::from_utf8(inode).ok()?.parse().ok()
}

/// What the kernel's listening sockets show at a socket's file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Listener {
    /// The candidate holding the socket that listens bound at the file.
    Held(rustix::process::Pid),
    /// No candidate holds a socket that listens bound at the file: on Linux one such socket is
    /// listed, held by another process; on macOS, which lists no sockets, no candidate is shown
    /// holding one, or there is no lock beside the file for one to hold.
    Unheld,
    /// No listening socket is bound at the file's device and inode: nothing listens there, or
    /// what does is unseen, its filesystem naming the file otherwise than the kernel's socket
    /// table does, or it in another network namespace.
    Unlisted,
}

#[cfg(target_os = "linux")]
pub use linux::{ListenerError, MAX_SOCKETS, holding, listener_among, listening_at};

#[cfg(target_os = "linux")]
mod linux {
    use std::io;
    use std::os::fd::OwnedFd;
    use std::os::unix::ffi::OsStrExt as _;
    use std::os::unix::fs::{FileTypeExt as _, MetadataExt as _};
    use std::path::{Path, PathBuf};
    use std::time::Duration;

    use rustix::event::{PollFd, PollFlags, Timespec, poll};
    use rustix::io::Errno;
    use rustix::net::netlink::{self, SocketAddrNetlink};
    use rustix::net::sockopt::{Timeout, set_socket_timeout};
    use rustix::net::{
        AddressFamily, RecvFlags, SendFlags, SocketFlags, SocketType, connect, recv, send,
        socket_with,
    };
    use rustix::process::{Pid, PidfdFlags, pidfd_open};

    use super::{
        BoundFile, Listener, ReplyError, UnixSocket, listening_bound_at, reply, request,
        socket_inode,
    };

    /// The most listening sockets a dump may list before it is refused as more than a host holds.
    pub const MAX_SOCKETS: usize = 1 << 16;

    /// The kernel's datagrams of a dump are at most 32 KiB.
    const RECEIVE_LEN: usize = 32 * 1024;
    /// How long the kernel has to send each datagram, so no read of it waits for good.
    const RECEIVE_WAIT: Duration = Duration::from_secs(2);
    const SEQ: u32 = 1;

    /// Why the listener at a path wasn't named.
    #[derive(Debug, thiserror::Error)]
    pub enum ListenerError {
        /// `sock_diag` can't be asked on this host: no netlink, or no Unix sockets' diag in its
        /// kernel. Only this says nothing about the socket.
        #[error("sock_diag is unavailable: {0}")]
        Unavailable(#[source] io::Error),
        #[error("{} can't be read: {source}", path.display())]
        Stat {
            path: PathBuf,
            #[source]
            source: io::Error,
        },
        #[error("{} isn't a socket", .0.display())]
        NotASocket(PathBuf),
        #[error("sock_diag failed: {0}")]
        Diag(#[source] io::Error),
        #[error(transparent)]
        Reply(ReplyError),
        #[error("sock_diag listed more than {MAX_SOCKETS} listening sockets")]
        TooMany,
    }

    /// Whether an errno says `sock_diag` can't be asked here at all.
    fn unavailable(errno: Errno) -> bool {
        matches!(
            errno,
            Errno::AFNOSUPPORT | Errno::PROTONOSUPPORT | Errno::NOENT | Errno::PERM | Errno::ACCESS
        )
    }

    fn opening(errno: Errno) -> ListenerError {
        if unavailable(errno) {
            ListenerError::Unavailable(errno.into())
        } else {
            ListenerError::Diag(errno.into())
        }
    }

    fn answered(error: ReplyError) -> ListenerError {
        match error {
            ReplyError::Refused(errno) if unavailable(Errno::from_raw_os_error(errno)) => {
                ListenerError::Unavailable(io::Error::from_raw_os_error(errno))
            }
            error => ListenerError::Reply(error),
        }
    }

    /// A `sock_diag` socket, closed on exec. std has no netlink socket, so this is the one place
    /// one is opened.
    fn sock_diag_socket() -> Result<OwnedFd, Errno> {
        socket_with(
            AddressFamily::NETLINK,
            SocketType::DGRAM,
            SocketFlags::CLOEXEC,
            Some(netlink::SOCK_DIAG),
        )
    }

    /// Every listening Unix socket in this network namespace, as `sock_diag` lists them.
    fn listening_sockets() -> Result<Vec<UnixSocket>, ListenerError> {
        let socket = sock_diag_socket().map_err(opening)?;
        set_socket_timeout(&socket, Timeout::Recv, Some(RECEIVE_WAIT))
            .map_err(|e| ListenerError::Diag(e.into()))?;
        // Connected to the kernel, the socket takes no datagram another process sends it.
        connect(&socket, &SocketAddrNetlink::new(0, 0)).map_err(opening)?;
        send(&socket, &request(SEQ), SendFlags::empty()).map_err(opening)?;
        let mut buffer = vec![0_u8; RECEIVE_LEN];
        let mut sockets = Vec::new();
        loop {
            let (got, whole) = recv(&socket, buffer.as_mut_slice(), RecvFlags::TRUNC)
                .map_err(|e| ListenerError::Diag(e.into()))?;
            if whole > got {
                return Err(ListenerError::Reply(ReplyError::Malformed(
                    "a datagram longer than the kernel sends",
                )));
            }
            let datagram = buffer.get(..got).unwrap_or_default();
            let part = reply(datagram, SEQ).map_err(answered)?;
            if part.sockets.is_empty() && !part.done {
                return Err(ListenerError::Reply(ReplyError::Malformed(
                    "a datagram that lists nothing and doesn't end the dump",
                )));
            }
            sockets.extend(part.sockets);
            if sockets.len() > MAX_SOCKETS {
                return Err(ListenerError::TooMany);
            }
            if part.done {
                return Ok(sockets);
            }
        }
    }

    /// The inodes of the listening sockets bound at `socket`'s file, in this network namespace.
    /// At most one listens at a file at a time, but one bound there before the file was replaced
    /// is bound at the old file, not this one.
    ///
    /// # Errors
    ///
    /// `Unavailable` where `sock_diag` can't be asked; any other when `socket` isn't a socket file,
    /// or the kernel's answer can't be read.
    pub fn listening_at(socket: &Path) -> Result<Vec<u64>, ListenerError> {
        let meta = std::fs::symlink_metadata(socket).map_err(|source| ListenerError::Stat {
            path: socket.to_owned(),
            source,
        })?;
        if !meta.file_type().is_socket() {
            return Err(ListenerError::NotASocket(socket.to_owned()));
        }
        let file = BoundFile::from_stat(meta.dev(), meta.ino());
        Ok(listening_bound_at(listening_sockets()?, file))
    }

    /// The first of `candidates` holding a descriptor of one of the sockets `inodes` names. A
    /// candidate whose descriptors can't be read, one that has gone included, holds none.
    #[must_use]
    pub fn holding(candidates: &[Pid], inodes: &[u64]) -> Option<Pid> {
        candidates.iter().copied().find(|&pid| holds(pid, inodes))
    }

    /// Whether the process `pid` names holds one of the sockets. The pid is pinned first, which
    /// the kernel refuses for a thread other than its process's leader: a holder's pid reused for
    /// another process's thread shares that process's descriptors, and would seem to hold them.
    /// The pinned process still running after the read shows the pid named it throughout.
    fn holds(pid: Pid, inodes: &[u64]) -> bool {
        let Ok(pinned) = pidfd_open(pid, PidfdFlags::empty()) else {
            return false;
        };
        let Ok(descriptors) = std::fs::read_dir(format!("/proc/{}/fd", pid.as_raw_pid())) else {
            return false;
        };
        let held = descriptors
            .filter_map(Result::ok)
            .filter_map(|descriptor| std::fs::read_link(descriptor.path()).ok())
            .filter_map(|link| socket_inode(link.as_os_str().as_bytes()))
            .any(|inode| inodes.contains(&inode));
        held && still_running(&pinned)
    }

    /// Whether the process `pinned` holds hasn't ended: its pidfd reads once it has.
    fn still_running(pinned: &OwnedFd) -> bool {
        let mut polled = [PollFd::new(pinned, PollFlags::IN)];
        let now = Timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        matches!(poll(&mut polled, Some(&now)), Ok(0))
    }

    /// The one of `candidates` that holds the listening socket bound at `socket`'s file, named
    /// with no connection to it; or that none does, or that no listening socket is bound there.
    ///
    /// # Errors
    ///
    /// As `listening_at`'s.
    pub fn listener_among(socket: &Path, candidates: &[Pid]) -> Result<Listener, ListenerError> {
        let inodes = listening_at(socket)?;
        if inodes.is_empty() {
            return Ok(Listener::Unlisted);
        }
        Ok(holding(candidates, &inodes).map_or(Listener::Unheld, Listener::Held))
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn message(kind: u16, seq: u32, body: &[u8]) -> Vec<u8> {
        let len = u32::try_from(HEADER_LEN + body.len()).unwrap();
        let mut out = Vec::new();
        out.extend_from_slice(&len.to_ne_bytes());
        out.extend_from_slice(&kind.to_ne_bytes());
        out.extend_from_slice(&2_u16.to_ne_bytes());
        out.extend_from_slice(&seq.to_ne_bytes());
        out.extend_from_slice(&4321_u32.to_ne_bytes());
        out.extend_from_slice(body);
        out.resize(aligned(out.len()), 0);
        out
    }

    fn attribute(kind: u16, payload: &[u8]) -> Vec<u8> {
        let len = u16::try_from(ATTRIBUTE_HEADER_LEN + payload.len()).unwrap();
        let mut out = Vec::new();
        out.extend_from_slice(&len.to_ne_bytes());
        out.extend_from_slice(&kind.to_ne_bytes());
        out.extend_from_slice(payload);
        out.resize(aligned(out.len()), 0);
        out
    }

    /// A socket as the kernel lists it, with its file as `(ino, dev)` in the kernel's encoding, and
    /// a name attribute before it as the kernel would put one.
    fn socket_body(inode: u32, state: u8, vfs: Option<(u32, u32)>) -> Vec<u8> {
        let mut out = vec![AF_UNIX, 1, state, 0];
        out.extend_from_slice(&inode.to_ne_bytes());
        out.extend_from_slice(&[0xff; 8]);
        out.extend(attribute(0, b"7f3a.sock\0"));
        if let Some((ino, dev)) = vfs {
            let mut payload = ino.to_ne_bytes().to_vec();
            payload.extend_from_slice(&dev.to_ne_bytes());
            out.extend(attribute(UNIX_DIAG_VFS, &payload));
        }
        out
    }

    fn done(seq: u32) -> Vec<u8> {
        message(NLMSG_DONE, seq, &0_i32.to_ne_bytes())
    }

    /// A listed socket as a test writes it: its inode, its state, and its file's inode and dev.
    type Listed = (u32, u8, Option<(u32, u32)>);

    fn sockets() -> impl Strategy<Value = Vec<Listed>> {
        proptest::collection::vec(
            (
                any::<u32>(),
                any::<u8>(),
                proptest::option::of(any::<(u32, u32)>()),
            ),
            0..6,
        )
    }

    fn datagram(listed: &[Listed], seq: u32, ends: bool) -> Vec<u8> {
        let mut out: Vec<u8> = listed
            .iter()
            .flat_map(|&(inode, state, vfs)| {
                message(SOCK_DIAG_BY_FAMILY, seq, &socket_body(inode, state, vfs))
            })
            .collect();
        if ends {
            out.extend(done(seq));
        }
        out
    }

    fn expected(listed: &[Listed]) -> Vec<UnixSocket> {
        listed
            .iter()
            .map(|&(inode, state, vfs)| UnixSocket {
                inode,
                state,
                file: vfs.map(|(ino, dev)| BoundFile::from_kernel(ino, dev)),
            })
            .collect()
    }

    #[test]
    fn asks_for_every_listening_unix_socket_with_its_file() {
        let asked = request(7);
        assert_eq!(asked.len(), REQUEST_LEN);
        assert_eq!(u32_at(&asked, 0), Some(40));
        assert_eq!(u16_at(&asked, 4), Some(SOCK_DIAG_BY_FAMILY));
        assert_eq!(u16_at(&asked, 6), Some(NLM_F_REQUEST | NLM_F_DUMP));
        assert_eq!(u32_at(&asked, 8), Some(7));
        assert_eq!(asked.get(16), Some(&AF_UNIX));
        assert_eq!(u32_at(&asked, 20), Some(1 << 10));
        assert_eq!(u32_at(&asked, 28), Some(UDIAG_SHOW_VFS));
    }

    /// An nvme disk is major 259: its kernel `dev` and its `stat` `st_dev` differ, so only a decode
    /// of each names the same device.
    #[test]
    fn reads_the_kernels_device_number_apart_from_stats() {
        let file = BoundFile::from_kernel(42, (259 << 20) | 0x3);
        assert_eq!((file.major, file.minor, file.ino), (259, 3, 42));
        #[cfg(target_os = "linux")]
        {
            let disk = rustix::fs::makedev(259, 3);
            assert_ne!(u64::from((259_u32 << 20) | 0x3), disk);
            assert_eq!(BoundFile::from_stat(disk, 42), file);
            assert_eq!(
                BoundFile::from_stat(disk, (7 << 32) | 0x2a),
                file,
                "only an inode's low 32 bits are listed"
            );
        }
    }

    #[test]
    fn reads_a_kernel_refusal_as_its_errno() {
        let refusal = message(NLMSG_ERROR, 1, &(-2_i32).to_ne_bytes());
        assert_eq!(reply(&refusal, 1), Err(ReplyError::Refused(2)));
        let failed_dump = message(NLMSG_DONE, 1, &(-105_i32).to_ne_bytes());
        assert_eq!(reply(&failed_dump, 1), Err(ReplyError::Refused(105)));
        for not_an_errno in [0, 5, i32::MIN] {
            let error = message(NLMSG_ERROR, 1, &not_an_errno.to_ne_bytes());
            assert!(matches!(reply(&error, 1), Err(ReplyError::Malformed(_))));
        }
    }

    #[test]
    fn refuses_a_message_after_the_end_of_another_request_or_kind() {
        let after_end = [done(1), datagram(&[(1, LISTEN, None)], 1, false)].concat();
        assert!(matches!(
            reply(&after_end, 1),
            Err(ReplyError::Malformed(_))
        ));
        assert!(matches!(
            reply(&datagram(&[(1, LISTEN, None)], 2, true), 1),
            Err(ReplyError::Malformed(_))
        ));
        assert!(matches!(
            reply(&message(16, 1, &[0; 16]), 1),
            Err(ReplyError::Malformed(_))
        ));
        let mut inet = socket_body(1, LISTEN, None);
        inet.splice(..1, [2]);
        assert!(matches!(
            reply(&message(SOCK_DIAG_BY_FAMILY, 1, &inet), 1),
            Err(ReplyError::Malformed(_))
        ));
    }

    #[test]
    fn refuses_a_socket_bound_at_two_files_or_a_file_of_the_wrong_size() {
        let mut twice = socket_body(1, LISTEN, Some((2, 3)));
        twice.extend(attribute(UNIX_DIAG_VFS, &[0; 8]));
        let mut short = socket_body(1, LISTEN, None);
        short.extend(attribute(UNIX_DIAG_VFS, &[0; 4]));
        for body in [twice, short] {
            assert!(matches!(
                reply(&message(SOCK_DIAG_BY_FAMILY, 1, &body), 1),
                Err(ReplyError::Malformed(_))
            ));
        }
    }

    #[test]
    fn takes_only_a_listening_socket_bound_at_the_file() {
        let file = BoundFile::from_kernel(42, (259 << 20) | 0x3);
        let at = |inode, state, file| UnixSocket { inode, state, file };
        let sockets = [
            at(1, LISTEN, Some(file)),
            at(2, 7, Some(file)),
            at(3, LISTEN, Some(BoundFile { ino: 43, ..file })),
            at(4, LISTEN, Some(BoundFile { minor: 4, ..file })),
            at(5, LISTEN, None),
        ];
        assert_eq!(listening_bound_at(sockets, file), vec![1]);
    }

    #[test]
    fn reads_a_socket_inode_from_a_socket_link_only() {
        let links: [&[u8]; 8] = [
            b"socket:[418491568]",
            b"socket:[]",
            b"socket:[12a]",
            b"socket:[-1]",
            b"socket:[+1]",
            b"pipe:[418491568]",
            b"socket:[1",
            b"socket:[1]x",
        ];
        assert_eq!(
            links.map(socket_inode),
            [Some(418_491_568), None, None, None, None, None, None, None]
        );
    }

    #[cfg(target_os = "linux")]
    mod kernel {
        use std::os::fd::AsFd;
        use std::os::unix::net::{UnixDatagram, UnixListener, UnixStream};
        use std::path::{Path, PathBuf};

        use rustix::process::{Pid, getpid, getppid};

        use super::super::{Listener, ListenerError, holding, listener_among, listening_at};

        struct Dir(PathBuf);

        impl Dir {
            fn new(name: &str) -> Self {
                let dir =
                    std::env::temp_dir().join(format!("bz-pid-{name}-{}", getpid().as_raw_pid()));
                let _ = std::fs::remove_dir_all(&dir);
                std::fs::create_dir(&dir).unwrap();
                Self(dir)
            }
        }

        impl Drop for Dir {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }

        /// A listener at `path` that never accepts, its queue cut to the one connection that
        /// fills it: a listen again sets the backlog, and a queue is full past it.
        fn listener(path: &Path) -> UnixListener {
            let listener = UnixListener::bind(path).unwrap();
            rustix::net::listen(&listener, 0).unwrap();
            listener
        }

        fn inode(socket: impl AsFd) -> u64 {
            rustix::fs::fstat(socket).unwrap().st_ino
        }

        #[test]
        fn names_the_holder_of_a_listener_whose_queue_is_full() {
            let dir = Dir::new("full");
            let path = dir.0.join("a.sock");
            let first = listener(&path);
            let _queued = UnixStream::connect(&path).unwrap();
            assert_eq!(listening_at(&path).unwrap(), vec![inode(&first)]);
            let me = getpid();
            let parent = getppid().unwrap();
            assert_eq!(
                listener_among(&path, &[parent, me]).unwrap(),
                Listener::Held(me)
            );
            assert!(
                std::fs::read_dir(format!("/proc/{}/fd", parent.as_raw_pid())).is_ok(),
                "the parent's descriptors are read, so it is seen not to hold the socket"
            );
            assert_eq!(listener_among(&path, &[parent]).unwrap(), Listener::Unheld);
            assert_eq!(holding(&[me], &[u64::MAX]), None);
        }

        #[test]
        fn names_only_the_listener_bound_at_the_file_there_now() {
            let dir = Dir::new("files");
            let path = dir.0.join("a.sock");
            let first = listener(&path);
            let other = listener(&dir.0.join("b.sock"));
            assert_eq!(listening_at(&path).unwrap(), vec![inode(&first)]);
            std::fs::remove_file(&path).unwrap();
            let second = listener(&path);
            assert_eq!(listening_at(&path).unwrap(), vec![inode(&second)]);
            assert_ne!(inode(&first), inode(&other));
            drop(second);
            assert_eq!(listening_at(&path).unwrap(), Vec::<u64>::new());
            assert_eq!(
                listener_among(&path, &[getpid()]).unwrap(),
                Listener::Unlisted,
                "this process holds a listener, but bound at the file unlinked before"
            );
            let unlistened = dir.0.join("c.sock");
            let _bound = UnixDatagram::bind(&unlistened).unwrap();
            assert_eq!(listening_at(&unlistened).unwrap(), Vec::<u64>::new());
        }

        /// A thread shares its process's descriptors, but its id names no process: a holder's
        /// pid reused for another process's thread holds nothing.
        #[test]
        fn takes_no_thread_for_the_process_holding_the_socket() {
            let dir = Dir::new("thread");
            let path = dir.0.join("a.sock");
            let first = listener(&path);
            let (started, waiting) = std::sync::mpsc::channel();
            let (end, ended) = std::sync::mpsc::channel::<()>();
            let thread = std::thread::spawn(move || {
                started.send(()).unwrap();
                let _ = ended.recv();
            });
            waiting.recv().unwrap();
            let me = getpid();
            let threads: Vec<Pid> = std::fs::read_dir("/proc/self/task")
                .unwrap()
                .map(|task| task.unwrap().file_name().into_string().unwrap())
                .map(|tid| Pid::from_raw(tid.parse().unwrap()).unwrap())
                .filter(|&tid| tid != me)
                .collect();
            assert_ne!(threads, []);
            let inodes = [inode(&first)];
            for &tid in &threads {
                assert!(
                    std::fs::read_dir(format!("/proc/{}/fd", tid.as_raw_pid())).is_ok(),
                    "a thread's descriptors read as its process's"
                );
                assert_eq!(holding(&[tid], &inodes), None);
            }
            assert_eq!(holding(&threads, &inodes), None);
            assert_eq!(holding(&[threads[0], me], &inodes), Some(me));
            end.send(()).unwrap();
            thread.join().unwrap();
        }

        #[test]
        fn refuses_a_path_that_is_no_socket() {
            let dir = Dir::new("plain");
            let plain = dir.0.join("plain");
            std::fs::write(&plain, b"").unwrap();
            assert!(matches!(
                listening_at(&plain),
                Err(ListenerError::NotASocket(_))
            ));
            assert!(matches!(
                listening_at(&dir.0.join("missing")),
                Err(ListenerError::Stat { .. })
            ));
        }
    }

    proptest! {
        #[test]
        fn reads_back_every_socket_it_was_sent(listed in sockets(), ends in any::<bool>()) {
            let read = reply(&datagram(&listed, 9, ends), 9).unwrap();
            prop_assert_eq!(read, Reply { sockets: expected(&listed), done: ends });
        }

        /// A datagram cut anywhere is refused, or, cut between messages, reads as the messages
        /// before the cut and not the dump's end.
        #[test]
        fn reads_a_cut_datagram_as_only_what_precedes_the_cut(listed in sockets(), cut in any::<prop::sample::Index>()) {
            let whole = datagram(&listed, 9, true);
            let at = cut.index(whole.len());
            match reply(whole.get(..at).unwrap(), 9) {
                Err(ReplyError::Malformed(_)) => {}
                Ok(read) => {
                    prop_assert!(!read.done);
                    prop_assert!(expected(&listed).starts_with(&read.sockets));
                }
                Err(other) => prop_assert!(false, "{other}"),
            }
        }

        /// No length the datagram's bytes can say makes the read panic or overrun: whatever it
        /// reads as lists no more sockets than its bytes hold, a header and a message each.
        #[test]
        fn never_panics_on_a_corrupted_length(listed in sockets(), at in any::<prop::sample::Index>(), byte in any::<u8>()) {
            let mut bytes = datagram(&listed, 9, true);
            if !bytes.is_empty() {
                let at = at.index(bytes.len());
                bytes.splice(at..=at, [byte]);
            }
            if let Ok(read) = reply(&bytes, 9) {
                prop_assert!(read.sockets.len() * (HEADER_LEN + UNIX_DIAG_MSG_LEN) <= bytes.len());
            }
        }

        #[test]
        fn reads_an_inode_from_its_link_and_only_from_it(inode in any::<u64>(), tail in proptest::collection::vec(any::<u8>(), 0..4)) {
            let link = format!("socket:[{inode}]");
            prop_assert_eq!(socket_inode(link.as_bytes()), Some(inode));
            let longer = [link.as_bytes(), &tail].concat();
            prop_assert_eq!(socket_inode(&longer).is_some(), tail.is_empty());
        }
    }
}
