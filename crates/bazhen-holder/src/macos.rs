#![expect(
    unsafe_code,
    reason = "libc's sysctl is the one call that says when a macOS process started, a zombie \
              included, that lists every process, and that names a process's arguments \
              (KERN_PROCARGS2), and its environment, sized by KERN_ARGMAX; rustix doesn't cover \
              it, and only unsafe can call it; and rustix's kevent, which watches a process for \
              its exit, is unsafe; and proc_pidinfo, which lists a process's descriptors, with \
              proc_listpids, which lists a user's processes, and proc_pidfdinfo, which describes \
              a socket a process holds, and the file a vnode descriptor names; rustix covers none \
              of them; and a list libproc wrote is given its length by Vec::set_len"
)]

//! What only macOS's own calls can tell the holder.

use std::ffi::OsString;
use std::io;
use std::mem::MaybeUninit;
use std::os::fd::OwnedFd;
use std::os::unix::ffi::OsStringExt as _;
use std::ptr;
use std::time::Duration;

use rustix::event::kqueue::{Event, EventFilter, EventFlags, ProcessEvents, kevent, kqueue};
use rustix::io::Errno;
use rustix::process::{Pid, Signal};

use crate::process::{procargs2_args, procargs2_env};
use crate::session::Member;
use crate::start_time::StartTimeError;

/// `sizeof(struct kinfo_proc)` on LP64 macOS, `arm64` and `x86_64` alike: `struct extern_proc`
/// and `struct eproc` (XNU `bsd/sys/proc.h`, `bsd/sys/sysctl.h`). libc doesn't define the struct,
/// so the kernel's answer is read as bytes, and a size other than this one is refused rather than
/// read as the wrong layout.
const KINFO_PROC_SIZE: usize = 648;
/// `kp_proc.p_stat`, after `p_un` (16 bytes), `p_vmspace` and `p_sigacts` (8 each) and `p_flag`
/// (4), and `kp_proc.p_pid`, the next 4-byte-aligned field after it.
const P_STAT_AT: usize = 36;
const P_PID_AT: usize = 40;
/// `kp_proc.p_comm`, `MAXCOMLEN + 1` bytes, NUL-ended: after `p_sigcatch`, which ends at 240,
/// `p_priority`, `p_usrpri` and `p_nice` take a byte each.
const P_COMM: std::ops::Range<usize> = 243..260;
/// How many times `pids` asks again when processes were started between its two `sysctl` calls.
const LIST_TRIES: usize = 4;

/// `kp_proc.p_un.__p_starttime.tv_sec`, what `ps` prints for `lstart`. `extern_proc` begins with
/// the `p_un` union, whose `timeval` begins with `tv_sec`, a 64-bit `time_t`: the struct's first
/// 8 bytes. A zombie still answers `KERN_PROC_PID`, where `proc_pidinfo` answers `ESRCH`.
pub(crate) fn start_seconds(pid: Pid) -> Result<u64, StartTimeError> {
    start(pid).map(|(seconds, _)| seconds)
}

/// `kp_proc.p_un.__p_starttime`, whole, in microseconds since the epoch: `tv_sec`, then `tv_usec`,
/// a 32-bit `suseconds_t`, in the 4 bytes after it, which the kernel keeps below 1,000,000.
pub(crate) fn start_micros(pid: Pid) -> Result<u64, StartTimeError> {
    whole_micros(pid, start(pid)?)
}

/// `pid`'s start, its `tv_sec` and its `tv_usec`, whole, in microseconds.
fn whole_micros(pid: Pid, (seconds, micros): (u64, u64)) -> Result<u64, StartTimeError> {
    seconds
        .checked_mul(1_000_000)
        .and_then(|whole| whole.checked_add(micros))
        .ok_or_else(|| StartTimeError::Unreadable {
            pid: pid.as_raw_nonzero().get(),
            source: io::Error::other(format!("a start of {seconds} s and {micros} us")),
        })
}

/// `pid`'s start, its `tv_sec` and its `tv_usec`.
fn start(pid: Pid) -> Result<(u64, u64), StartTimeError> {
    start_and_stat(pid).map(|(start, _)| start)
}

/// `pid`'s start, as `start` gives it, and its `p_stat`, from one `kinfo_proc`.
fn start_and_stat(pid: Pid) -> Result<((u64, u64), u8), StartTimeError> {
    let raw = pid.as_raw_nonzero().get();
    let unreadable = |source: io::Error| StartTimeError::Unreadable { pid: raw, source };
    let info = kinfo(pid)?;
    let seconds = info
        .first_chunk::<8>()
        .map(|bytes| i64::from_ne_bytes(*bytes))
        .ok_or_else(|| unreadable(io::Error::other("no start time")))?;
    let micros = info
        .get(8..12)
        .and_then(|bytes| bytes.try_into().ok())
        .map(i32::from_ne_bytes)
        .ok_or_else(|| unreadable(io::Error::other("no start time")))?;
    let micros = u64::try_from(micros)
        .ok()
        .filter(|&micros| micros < 1_000_000)
        .ok_or_else(|| unreadable(io::Error::other(format!("a start of {micros} us"))))?;
    let seconds = u64::try_from(seconds).map_err(|e| unreadable(io::Error::other(e)))?;
    let stat = info
        .get(P_STAT_AT)
        .copied()
        .ok_or_else(|| unreadable(io::Error::other("no state")))?;
    Ok(((seconds, micros), stat))
}

/// Whether a `p_stat` is `SZOMB`, a process that has exited and isn't reaped yet.
fn is_zombie(stat: u8) -> bool {
    u8::try_from(libc::SZOMB) == Ok(stat)
}

/// `pid`'s `kinfo_proc`, as bytes.
fn kinfo(pid: Pid) -> Result<[u8; KINFO_PROC_SIZE], StartTimeError> {
    let raw = pid.as_raw_nonzero().get();
    let unreadable = |source: io::Error| StartTimeError::Unreadable { pid: raw, source };
    let mut name = [libc::CTL_KERN, libc::KERN_PROC, libc::KERN_PROC_PID, raw];
    let mut info = [0u8; KINFO_PROC_SIZE];
    let mut len: libc::size_t = KINFO_PROC_SIZE;
    let name_len = libc::c_uint::try_from(name.len()).map_err(io::Error::other);
    let name_len = name_len.map_err(unreadable)?;
    // SAFETY: `name` holds `name_len` ints; `info` is writable for `len` bytes, which the kernel
    // writes no more than and updates to what it wrote; no new value is set (null, 0).
    let status = unsafe {
        libc::sysctl(
            name.as_mut_ptr(),
            name_len,
            info.as_mut_ptr().cast(),
            &raw mut len,
            ptr::null_mut(),
            0,
        )
    };
    if status != 0 {
        return Err(unreadable(io::Error::last_os_error()));
    }
    // A pid with no process is a success that writes nothing.
    if len == 0 {
        return Err(StartTimeError::Absent(raw));
    }
    if len != KINFO_PROC_SIZE {
        return Err(unreadable(io::Error::other(format!(
            "a kinfo_proc of {len} bytes, not {KINFO_PROC_SIZE}"
        ))));
    }
    Ok(info)
}

/// Every process's pid, from `KERN_PROC_ALL`'s `kinfo_proc`s.
pub(crate) fn pids() -> io::Result<Vec<Pid>> {
    let mut name = [libc::CTL_KERN, libc::KERN_PROC, libc::KERN_PROC_ALL];
    let name_len = libc::c_uint::try_from(name.len()).map_err(io::Error::other)?;
    for _ in 0..LIST_TRIES {
        let mut len: libc::size_t = 0;
        // SAFETY: `name` holds `name_len` ints; with no buffer (null) the kernel only writes the
        // size it needs to `len`; no new value is set (null, 0).
        let sized = unsafe {
            libc::sysctl(
                name.as_mut_ptr(),
                name_len,
                ptr::null_mut(),
                &raw mut len,
                ptr::null_mut(),
                0,
            )
        };
        if sized != 0 {
            return Err(io::Error::last_os_error());
        }
        // Room for processes started before the second call.
        len += len / 8 + KINFO_PROC_SIZE;
        let mut buffer = vec![0u8; len];
        // SAFETY: `name` holds `name_len` ints; `buffer` is writable for `len` bytes, which the
        // kernel writes no more than and updates to what it wrote; no new value is set (null, 0).
        let listed = unsafe {
            libc::sysctl(
                name.as_mut_ptr(),
                name_len,
                buffer.as_mut_ptr().cast(),
                &raw mut len,
                ptr::null_mut(),
                0,
            )
        };
        if listed != 0 {
            let error = io::Error::last_os_error();
            if error.raw_os_error() == Some(libc::ENOMEM) {
                continue;
            }
            return Err(error);
        }
        buffer.truncate(len);
        if !buffer.len().is_multiple_of(KINFO_PROC_SIZE) {
            return Err(io::Error::other(format!(
                "a kinfo_proc list of {len} bytes, not a whole number of {KINFO_PROC_SIZE}"
            )));
        }
        let (infos, _) = buffer.as_chunks::<KINFO_PROC_SIZE>();
        return Ok(infos
            .iter()
            .filter_map(|info| info.get(P_PID_AT..)?.first_chunk::<4>().copied())
            .filter_map(|bytes| Pid::from_raw(i32::from_ne_bytes(bytes)))
            .collect());
    }
    Err(io::Error::other(
        "processes kept starting while they were listed",
    ))
}

/// What `pid` is to `session`: a live member, or outside it, a zombie or gone. The guard checks
/// a member again, under a watch for its exit, before it signals it (`guard::signal_member`).
pub(crate) fn visit(pid: Pid, session: Pid, signal: Option<Signal>) -> Member {
    // A session that can't be read, the process gone or another user's to ask about, is outside:
    // a member that exited is no longer one, and the guard refuses what it can't prove.
    if bazhen_pid::session(Some(pid)).ok().flatten() != Some(session) {
        return Member::Outside;
    }
    match start_and_stat(pid) {
        Ok((_, stat)) if is_zombie(stat) => return Member::Outside,
        Ok(_) => {}
        Err(StartTimeError::Absent(_)) => return Member::Outside,
        Err(StartTimeError::Unreadable { .. }) => return Member::Failed,
    }
    match signal {
        None => Member::Reached,
        Some(signal) => Member::of_send(pid, crate::guard::signal_member(pid, session, signal)),
    }
}

/// A kqueue watching one process for its exit, from when it is made.
#[derive(Debug)]
pub(crate) struct ExitWatch(OwnedFd);

impl ExitWatch {
    /// # Errors
    ///
    /// `ESRCH` when `pid` has no process, or a zombie's; any other refusal.
    pub(crate) fn new(pid: Pid) -> Result<Self, Errno> {
        let queue = kqueue()?;
        let watch = Event::new(
            EventFilter::Proc {
                pid,
                flags: ProcessEvents::EXIT,
            },
            EventFlags::ADD,
            ptr::null_mut(),
        );
        let mut none: [MaybeUninit<Event>; 0] = [];
        // SAFETY: kevent requires every fd an event names to outlive the kqueue; a process event
        // names none.
        unsafe { kevent(&queue, &[watch], &mut none, Some(Duration::ZERO)) }?;
        Ok(Self(queue))
    }

    /// Whether the process has exited since the watch was made.
    ///
    /// # Errors
    ///
    /// When the kqueue can't be read.
    pub(crate) fn exited(&self) -> Result<bool, Errno> {
        let mut seen: [MaybeUninit<Event>; 1] = [MaybeUninit::uninit()];
        // SAFETY: as in `new`; this call only reads what the watch has seen.
        let (events, _) = unsafe { kevent(&self.0, &[], &mut seen, Some(Duration::ZERO)) }?;
        Ok(!events.is_empty())
    }
}

/// The name `pid` runs as, its `kinfo_proc`'s `p_comm`: the file name of the program it last
/// executed, cut to 16 bytes. The kernel gives it for a zombie too, where `proc_pidinfo` answers
/// `ESRCH`. A pid no process has is `ESRCH`.
pub(crate) fn comm(pid: Pid) -> io::Result<OsString> {
    let info = kinfo(pid).map_err(|e| match e {
        StartTimeError::Absent(_) => io::Error::from_raw_os_error(libc::ESRCH),
        StartTimeError::Unreadable { source, .. } => source,
    })?;
    let name = info
        .get(P_COMM)
        .ok_or_else(|| io::Error::other(format!("process {pid:?}'s record holds no name")))?
        .iter()
        .copied()
        .take_while(|&byte| byte != 0)
        .collect();
    Ok(OsString::from_vec(name))
}

/// Whether the process that started at `started`, in epoch seconds, at `pid` has exited: it is a
/// zombie its parent hasn't reaped, or no process has the pid, or one that started at another
/// time does. Its start and its state are read from one `kinfo_proc`, so a pid reaped and
/// taken between them can't read as the process still running.
pub(crate) fn has_exited(pid: Pid, started: u64) -> io::Result<bool> {
    match start_and_stat(pid) {
        Ok(((seconds, _), stat)) => Ok(seconds != started || is_zombie(stat)),
        Err(StartTimeError::Absent(_)) => Ok(true),
        Err(StartTimeError::Unreadable { source, .. }) => Err(source),
    }
}

/// Whether the process that started at `mark`, in epoch microseconds, at `pid` has ended, read as
/// `has_exited` reads it, but by its whole start.
pub(crate) fn has_ended(pid: Pid, mark: u64) -> io::Result<bool> {
    let read = start_and_stat(pid)
        .and_then(|(start, stat)| whole_micros(pid, start).map(|started| (started, stat)));
    match read {
        Ok((started, stat)) => Ok(started != mark || is_zombie(stat)),
        Err(StartTimeError::Absent(_)) => Ok(true),
        Err(StartTimeError::Unreadable { source, .. }) => Err(source),
    }
}

/// The effective uid `pid` runs as, from its `proc_bsdshortinfo`.
pub(crate) fn uid(pid: Pid) -> io::Result<u32> {
    bazhen_pid::short_info(pid).map(|info| info.pbsi_uid)
}

/// The arguments `pid` runs with, from `sysctl(KERN_PROCARGS2)`, which `ps` reads too. The kernel
/// answers it only for a process of this user.
pub(crate) fn args(pid: Pid) -> io::Result<Vec<OsString>> {
    procargs2_args(&procargs2(pid)?)
        .ok_or_else(|| io::Error::other(format!("process {pid:?}'s arguments can't be read")))
}

/// The environment `pid` started with, from the same answer.
pub(crate) fn environ(pid: Pid) -> io::Result<Vec<OsString>> {
    procargs2_env(&procargs2(pid)?)
        .ok_or_else(|| io::Error::other(format!("process {pid:?}'s environment can't be read")))
}

/// `pid`'s `KERN_PROCARGS2` answer, in a buffer of `KERN_ARGMAX` bytes, as `ps` reads it.
fn procargs2(pid: Pid) -> io::Result<Vec<u8>> {
    let mut max_name = [libc::CTL_KERN, libc::KERN_ARGMAX];
    let max_name_len = libc::c_uint::try_from(max_name.len()).map_err(io::Error::other)?;
    let mut max: libc::c_int = 0;
    let mut max_len: libc::size_t = std::mem::size_of::<libc::c_int>();
    // SAFETY: `max_name` holds `max_name_len` ints; `max` is writable for `max_len` bytes, which
    // the kernel writes no more than; no new value is set (null, 0).
    let sized = unsafe {
        libc::sysctl(
            max_name.as_mut_ptr(),
            max_name_len,
            (&raw mut max).cast(),
            &raw mut max_len,
            ptr::null_mut(),
            0,
        )
    };
    if sized != 0 {
        return Err(io::Error::last_os_error());
    }
    let mut len = usize::try_from(max).map_err(io::Error::other)?;
    let mut buffer = vec![0u8; len];
    let mut name = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid.as_raw_pid()];
    let name_len = libc::c_uint::try_from(name.len()).map_err(io::Error::other)?;
    // SAFETY: `name` holds `name_len` ints; `buffer` is writable for `len` bytes, which the kernel
    // writes no more than and updates to what it wrote; no new value is set (null, 0).
    let read = unsafe {
        libc::sysctl(
            name.as_mut_ptr(),
            name_len,
            buffer.as_mut_ptr().cast(),
            &raw mut len,
            ptr::null_mut(),
            0,
        )
    };
    if read != 0 {
        return Err(io::Error::last_os_error());
    }
    buffer.truncate(len);
    Ok(buffer)
}

/// `proc_listpids`'s `PROC_UID_ONLY`, and `proc_pidfdinfo`'s `PROC_PIDFDSOCKETINFO` (XNU
/// `bsd/sys/proc_info.h`), which libc doesn't define.
const PROC_UID_ONLY: u32 = 4;
const PROC_PIDFDVNODEPATHINFO: libc::c_int = 2;
const PROC_PIDFDSOCKETINFO: libc::c_int = 3;
/// Room for a `socket_fdinfo` larger than today's 792 bytes, so one that grows on a later macOS
/// reads as a size its decoder refuses, not as an error of the call's.
const SOCKET_INFO_ROOM: usize = 1024;
/// Room for a `vnode_fdinfowithpath` larger than today's 1200 bytes, for the same reason: given
/// less than the struct, the call fails (`ENOMEM`) rather than writing part of it.
const VNODE_INFO_ROOM: usize = 2048;

/// The processes running as effective user `uid`, from `proc_listpids(PROC_UID_ONLY)`.
pub(crate) fn uid_pids(uid: u32) -> io::Result<Vec<Pid>> {
    let listed = list::<libc::pid_t>(|buffer, size| {
        // SAFETY: `buffer` is null, for the size the answer needs, or writable for `size` bytes,
        // which the call writes no more than, and it returns how many it wrote.
        unsafe { libc::proc_listpids(PROC_UID_ONLY, uid, buffer, size) }
    })?;
    Ok(listed.into_iter().filter_map(Pid::from_raw).collect())
}

/// Each descriptor `pid` holds and its type, a `PROX_FDTYPE_*`, from
/// `proc_pidinfo(PROC_PIDLISTFDS)`. The error is the call's own: `ESRCH` for a pid with no process
/// or a zombie's, `EPERM` for another user's.
pub(crate) fn fds(pid: Pid) -> io::Result<Vec<(i32, u32)>> {
    let listed = list::<libc::proc_fdinfo>(|buffer, size| {
        // SAFETY: `buffer` is null, for the size the answer needs, or writable for `size` bytes,
        // which the call writes no more than, and it returns how many it wrote.
        unsafe { libc::proc_pidinfo(pid.as_raw_pid(), libc::PROC_PIDLISTFDS, 0, buffer, size) }
    })?;
    Ok(listed
        .into_iter()
        .map(|fd| (fd.proc_fd, fd.proc_fdtype))
        .collect())
}

/// `pid`'s descriptor `fd` as `proc_pidfdinfo(PROC_PIDFDSOCKETINFO)` describes a socket: the
/// bytes of a `struct socket_fdinfo`, which libc doesn't define, unread. The error is the call's
/// own: `ESRCH` for a process gone, `EBADF` for a descriptor closed, `ENOTSOCK` for one that
/// isn't a socket.
pub(crate) fn socket_info(pid: Pid, fd: i32) -> io::Result<Vec<u8>> {
    let mut info = vec![0u8; SOCKET_INFO_ROOM];
    let size = libc::c_int::try_from(info.len()).map_err(io::Error::other)?;
    let written = bazhen_pid::answered(|| {
        // SAFETY: `info` is writable for `size` bytes, which the call writes no more than, and it
        // returns how many it wrote.
        unsafe {
            libc::proc_pidfdinfo(
                pid.as_raw_pid(),
                fd,
                PROC_PIDFDSOCKETINFO,
                info.as_mut_ptr().cast(),
                size,
            )
        }
    })?;
    info.truncate(written);
    Ok(info)
}

/// `pid`'s descriptor `fd` as `proc_pidfdinfo(PROC_PIDFDVNODEPATHINFO)` describes a vnode: the
/// bytes of a `struct vnode_fdinfowithpath`, which libc doesn't define, unread. The error is the
/// call's own: `ESRCH` for a process gone, `EBADF` for a descriptor closed or one that isn't a
/// vnode.
pub(crate) fn vnode_info(pid: Pid, fd: i32) -> io::Result<Vec<u8>> {
    let mut info = vec![0u8; VNODE_INFO_ROOM];
    let size = libc::c_int::try_from(info.len()).map_err(io::Error::other)?;
    let written = bazhen_pid::answered(|| {
        // SAFETY: `info` is writable for `size` bytes, which the call writes no more than, and it
        // returns how many it wrote.
        unsafe {
            libc::proc_pidfdinfo(
                pid.as_raw_pid(),
                fd,
                PROC_PIDFDVNODEPATHINFO,
                info.as_mut_ptr().cast(),
                size,
            )
        }
    })?;
    info.truncate(written);
    Ok(info)
}

/// The `T`s a libproc list `call` gives, asked first for the size it needs, then again with more
/// room while the answer fills what it was given, which may have cut it short.
fn list<T: Copy>(
    mut call: impl FnMut(*mut libc::c_void, libc::c_int) -> libc::c_int,
) -> io::Result<Vec<T>> {
    let item = std::mem::size_of::<T>();
    let mut room = bazhen_pid::answered(|| call(ptr::null_mut(), 0))? / item + 16;
    for _ in 0..LIST_TRIES {
        let mut listed = Vec::<T>::with_capacity(room);
        let size = room
            .checked_mul(item)
            .and_then(|size| libc::c_int::try_from(size).ok())
            .ok_or_else(|| io::Error::other(format!("a list of {room} entries")))?;
        let written = bazhen_pid::answered(|| call(listed.as_mut_ptr().cast(), size))?;
        if !written.is_multiple_of(item) {
            return Err(io::Error::other(format!(
                "a list of {written} bytes, not a whole number of {item}"
            )));
        }
        let count = written / item;
        if count < room {
            // SAFETY: the call wrote `written` bytes from the start of `listed`'s room, `count`
            // whole `T`s, each plain integers.
            unsafe { listed.set_len(count) };
            return Ok(listed);
        }
        room = room.saturating_mul(2);
    }
    Err(io::Error::other(
        "the list filled the room it was given each time it was asked",
    ))
}
