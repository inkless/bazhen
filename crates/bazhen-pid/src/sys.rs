#![expect(
    unsafe_code,
    reason = "libc's getsid and getpgid, since rustix's getsid, getpgid and getpgrp build a \
              non-zero Pid from what the kernel answers, which is 0 for a leader outside this \
              process's PID namespace; libc's getsockopt(SO_PEERCRED) on Linux, since rustix's \
              socket_peercred builds one from the 0 the kernel answers for a peer outside it, and \
              std's peer_cred is unstable; and on macOS getpeereid and getsockopt's \
              LOCAL_PEERPID, the calls that name a socket peer's user and process, which rustix \
              doesn't cover; and libc's sigaction, the one call that sets a signal's disposition \
              and reads SIGCHLD's SA_NOCLDWAIT flag, and sigemptyset, sigaddset and \
              pthread_sigmask, which unblock a signal, none of which rustix covers; and on macOS \
              proc_pidinfo, the one call that names another process's parent, user and name, \
              which answers 0 for an error, so this thread's errno, which only __error reaches, is \
              written 0 before each libproc call; and \
              Command::pre_exec, to make a child the leader of a session of its own between fork \
              and exec, which std's process_group can't, and to mark there, by libc's fcntl, every \
              descriptor that isn't the child's own as closed on exec: rustix's takes one only as \
              borrowed, which what another thread was opening isn't; and on macOS proc_pidinfo \
              again, the one call that lists the descriptors a process has open"
)]

//! The kernel's answers, as the plain integers it gives them.

use std::io;
use std::mem::MaybeUninit;
use std::os::fd::{AsRawFd as _, BorrowedFd};
use std::ptr;

use rustix::process::{Pid, RawPid, Resource, getrlimit};

/// The kernel's `getsid`: the pid of the leader of `pid`'s session, this process's for `None`, in
/// this process's PID namespace, which is 0 when the leader is outside it.
pub(crate) fn getsid(pid: Option<Pid>) -> io::Result<RawPid> {
    let raw = pid.map_or(0, Pid::as_raw_pid);
    // SAFETY: getsid takes a pid by value and reads or writes no memory of this process.
    let session = unsafe { libc::getsid(raw) };
    if session < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(session)
    }
}

/// The kernel's `getpgid`: the pid of the leader of `pid`'s process group in this process's PID
/// namespace, which is 0 when the leader is outside it.
pub(crate) fn getpgid(pid: Pid) -> io::Result<RawPid> {
    // SAFETY: getpgid takes a pid by value and reads or writes no memory of this process.
    let group = unsafe { libc::getpgid(pid.as_raw_pid()) };
    if group < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(group)
    }
}

/// The kernel's `getpgrp`, which can't fail: the pid of the leader of this process's group in this
/// process's PID namespace, which is 0 when the leader is outside it.
pub(crate) fn getpgrp() -> RawPid {
    // SAFETY: getpgrp takes nothing and reads or writes no memory of this process.
    unsafe { libc::getpgrp() }
}

/// The effective uid of the process at the other end of a Unix socket, as it was when it
/// connected.
#[cfg(target_os = "linux")]
pub(crate) fn peer_uid(socket: BorrowedFd<'_>) -> io::Result<u32> {
    Ok(peer_credentials(socket)?.uid)
}

/// The pid `SO_PEERCRED` names at the other end of a Unix socket, the process that connected, which
/// is 0 for a process outside this one's PID namespace.
#[cfg(target_os = "linux")]
pub(crate) fn peer_pid(socket: BorrowedFd<'_>) -> io::Result<RawPid> {
    Ok(peer_credentials(socket)?.pid)
}

/// The kernel's `SO_PEERCRED` for a Unix socket: the process at the other end and its user and
/// group as they were when it connected, in this process's namespaces.
#[cfg(target_os = "linux")]
fn peer_credentials(socket: BorrowedFd<'_>) -> io::Result<libc::ucred> {
    let mut credentials = libc::ucred {
        pid: 0,
        uid: 0,
        gid: 0,
    };
    let size = std::mem::size_of::<libc::ucred>();
    let mut len = libc::socklen_t::try_from(size).map_err(io::Error::other)?;
    // SAFETY: `socket` is borrowed, so it stays open for the whole call. `credentials` is a live
    // `ucred` that the call may write through for `len` bytes, its own size, and the kernel writes
    // no more than `len`. A `ucred` is three plain integers, so any bytes written leave a valid one.
    let status = unsafe {
        libc::getsockopt(
            socket.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            (&raw mut credentials).cast(),
            &raw mut len,
        )
    };
    if status != 0 {
        return Err(io::Error::last_os_error());
    }
    if usize::try_from(len).ok() != Some(size) {
        return Err(io::Error::other(format!(
            "SO_PEERCRED answered {len} bytes, not a {size}-byte ucred"
        )));
    }
    Ok(credentials)
}

/// The effective uid of the process at the other end of a Unix socket, as it was when it
/// connected.
#[cfg(target_os = "macos")]
pub(crate) fn peer_uid(socket: BorrowedFd<'_>) -> io::Result<u32> {
    let mut uid: libc::uid_t = 0;
    let mut gid: libc::gid_t = 0;
    // SAFETY: `socket` is an open fd for the whole call, and `uid` and `gid` are writable.
    let status = unsafe { libc::getpeereid(socket.as_raw_fd(), &raw mut uid, &raw mut gid) };
    if status == 0 {
        Ok(uid)
    } else {
        Err(io::Error::last_os_error())
    }
}

/// The process `LOCAL_PEERPID` names at the other end of a Unix socket. As XNU's source reads, that
/// is the peer socket's last user, the last process to send or receive on it, which need not be
/// the one that connected.
#[cfg(target_os = "macos")]
pub(crate) fn peer_pid(socket: BorrowedFd<'_>) -> io::Result<RawPid> {
    let mut pid: libc::pid_t = 0;
    let size = std::mem::size_of::<libc::pid_t>();
    let mut len = libc::socklen_t::try_from(size).map_err(io::Error::other)?;
    // SAFETY: `socket` is an open fd for the whole call, and `pid` is writable for `len` bytes,
    // which the call writes no more than.
    let status = unsafe {
        libc::getsockopt(
            socket.as_raw_fd(),
            libc::SOL_LOCAL,
            libc::LOCAL_PEERPID,
            (&raw mut pid).cast(),
            &raw mut len,
        )
    };
    if status != 0 {
        return Err(io::Error::last_os_error());
    }
    if usize::try_from(len).ok() != Some(size) {
        return Err(io::Error::other(format!(
            "LOCAL_PEERPID answered {len} bytes, not a {size}-byte pid_t"
        )));
    }
    Ok(pid)
}

/// `pid`'s parent, from its `proc_bsdshortinfo`.
#[cfg(target_os = "macos")]
pub(crate) fn parent(pid: Pid) -> io::Result<RawPid> {
    RawPid::try_from(short_info(pid)?.pbsi_ppid).map_err(io::Error::other)
}

/// `pid`'s `proc_bsdshortinfo`, which `proc_pidinfo`, unlike `proc_bsdinfo`, gives for another
/// user's process too.
#[cfg(target_os = "macos")]
pub(crate) fn short_info(pid: Pid) -> io::Result<libc::proc_bsdshortinfo> {
    short_info_with(pid, |buffer, size| {
        // SAFETY: `buffer` is writable for `size` bytes, which the call writes no more than, and
        // it returns how many it wrote.
        unsafe {
            libc::proc_pidinfo(
                pid.as_raw_pid(),
                libc::PROC_PIDT_SHORTBSDINFO,
                0,
                buffer,
                size,
            )
        }
    })
}

/// `pid`'s `proc_bsdshortinfo` as `call` writes it into a buffer of a size it is given. Short of
/// the whole record, an empty answer with no `errno` included, what the call meant is unknown, and
/// the error names no `errno`.
#[cfg(target_os = "macos")]
pub(crate) fn short_info_with(
    pid: Pid,
    call: impl FnOnce(*mut libc::c_void, libc::c_int) -> libc::c_int,
) -> io::Result<libc::proc_bsdshortinfo> {
    let mut info = MaybeUninit::<libc::proc_bsdshortinfo>::zeroed();
    let size = libc::c_int::try_from(std::mem::size_of::<libc::proc_bsdshortinfo>())
        .map_err(io::Error::other)?;
    let written = answered(|| call(info.as_mut_ptr().cast(), size))?;
    if usize::try_from(size).ok() != Some(written) {
        return Err(io::Error::other(format!(
            "process {pid:?}'s record came short: {written} of {size} bytes"
        )));
    }
    // SAFETY: `proc_bsdshortinfo` is integers and arrays of them alone, so the zeroed bytes it
    // started as, and any the call wrote over them, are a valid value.
    Ok(unsafe { info.assume_init() })
}

/// The bytes a libproc `call` wrote, or its error. libproc answers 0 for an error, with `errno`
/// set, so `errno` is cleared first and 0 with none is an empty answer.
#[cfg(target_os = "macos")]
pub(crate) fn answered(call: impl FnOnce() -> libc::c_int) -> io::Result<usize> {
    set_errno(0);
    let written = call();
    let error = io::Error::last_os_error();
    match usize::try_from(written) {
        Ok(0) if error.raw_os_error().is_some_and(|errno| errno != 0) => Err(error),
        Ok(written) => Ok(written),
        Err(_) => Err(error),
    }
}

/// Sets this thread's `errno`, which only `__error` reaches.
#[cfg(target_os = "macos")]
pub(crate) fn set_errno(errno: libc::c_int) {
    // SAFETY: `__error` takes nothing and gives this thread's `errno`.
    let at = unsafe { libc::__error() };
    // SAFETY: it points at this thread's `errno`, an int it may write for as long as it runs.
    unsafe { *at = errno };
}

/// Has `command`'s child call setsid between fork and exec, so it leads a session, and with it a
/// group, of its own.
pub(crate) fn leads_a_session(command: &mut std::process::Command) {
    use std::os::unix::process::CommandExt as _;
    // SAFETY: the closure runs in the child between fork and exec, where only async-signal-safe
    // calls may run: it calls setsid alone, and holds an OS error without allocating.
    unsafe {
        command.pre_exec(setsid);
    }
}

/// The most descriptors looked through, whatever the limit: macOS's `OPEN_MAX`. Some terminals there
/// set a limit of a million, which every start would go through one by one.
const OPEN_MAX: libc::c_int = 10_240;

/// The descriptor to look up to, under the soft limit `soft`, `None` for infinite.
pub(crate) fn looked_up_to(soft: Option<u64>) -> libc::c_int {
    soft.and_then(|soft| libc::c_int::try_from(soft).ok())
        .unwrap_or(OPEN_MAX)
        .min(OPEN_MAX)
}

/// The most descriptors listed: more than the daemon has open but with thousands of connections.
const LISTED_MAX: usize = 4096;

/// A descriptor and what kind it is, as the kernel lists it: a `proc_fdinfo`.
pub(crate) type Listed = [libc::c_int; 2];

/// Writes this process's open descriptors into `open`, and says how many: at most as many as it has
/// room for, none if the kernel doesn't answer.
///
/// `proc_pidinfo` isn't on the list of async-signal-safe calls, and is one all the same: a system
/// call and, for an error, `errno`, with no lock taken and nothing allocated (`proc_pidinfo` in
/// <https://github.com/apple-oss-distributions/xnu/blob/xnu-12377.121.6/libsyscall/wrappers/libproc/libproc.c>).
#[cfg(target_os = "macos")]
pub(crate) fn open_descriptors(open: &mut [Listed]) -> usize {
    const { assert!(size_of::<Listed>() == size_of::<libc::proc_fdinfo>()) };
    let Ok(size) = libc::c_int::try_from(size_of_val(open)) else {
        return 0;
    };
    // SAFETY: getpid takes nothing and always answers.
    let own = unsafe { libc::getpid() };
    // SAFETY: `open` is writable for `size` bytes, which the call writes no more than, and it
    // returns how many it wrote, 0 for an error.
    let wrote = unsafe {
        libc::proc_pidinfo(
            own,
            libc::PROC_PIDLISTFDS,
            0,
            open.as_mut_ptr().cast(),
            size,
        )
    };
    usize::try_from(wrote).unwrap_or(0) / size_of::<Listed>()
}

/// None: Linux has no such call, and nothing the daemon starts there needs it.
#[cfg(target_os = "linux")]
pub(crate) fn open_descriptors(_open: &mut [Listed]) -> usize {
    0
}

/// Marks `fd` as closed on exec, unless it is the input, the output or the errors.
fn closes_on_exec(fd: libc::c_int) {
    if fd > 2 {
        // SAFETY: F_SETFD takes a descriptor by number and changes only whether it stays open past
        // an exec; one that isn't open answers EBADF, which is nothing to do.
        let _ = unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) };
    }
}

/// Has `command`'s child mark every descriptor above 2 as closed on exec, once its input, output
/// and errors are in place. Marked and not closed, as one is the pipe std hears of a failed exec on.
///
/// The child marks those `list` writes of its own, which no other thread is there to change. Where
/// it writes none, or as many as there is room for and so maybe not all, the child goes through
/// every number, which takes a start on macOS about four times as long.
pub(crate) fn keeps_only_its_own(
    command: &mut std::process::Command,
    list: fn(&mut [Listed]) -> usize,
) {
    use std::os::unix::process::CommandExt as _;
    let limit = looked_up_to(getrlimit(Resource::Nofile).current);
    // Before the fork, as the child may not allocate.
    let mut open = vec![[0; 2]; LISTED_MAX];
    let mark = move || {
        let count = list(&mut open);
        if count > 0 && count < open.len() {
            let open = open.iter().take(count);
            open.for_each(|&[fd, _]| closes_on_exec(fd));
        } else {
            (0..limit).for_each(closes_on_exec);
        }
        Ok(())
    };
    // SAFETY: the closure runs in the child between fork and exec, where only async-signal-safe
    // calls may run: it calls fcntl and what `list` does, and allocates nothing and takes no lock.
    unsafe {
        command.pre_exec(mark);
    }
}

/// The kernel's `setsid`, in a child before its exec.
fn setsid() -> io::Result<()> {
    // SAFETY: setsid takes nothing and changes only this process's session.
    if unsafe { libc::setsid() } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// Sets `signal`'s action back to its default, with no flags and an empty mask.
pub(crate) fn default_action(signal: libc::c_int) -> io::Result<()> {
    let action = blank();
    // SAFETY: `action` is `SIG_DFL` with no flags and an empty mask, which any signal that can be
    // caught may be set to; a null old action asks for nothing back.
    let set = unsafe { libc::sigaction(signal, &raw const action, ptr::null_mut()) };
    if set != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// Unblocks `signal` for the calling thread.
pub(crate) fn unblock(signal: libc::c_int) -> io::Result<()> {
    mask(libc::SIG_UNBLOCK, signal)
}

/// Blocks `signal` for the calling thread, for a test.
#[cfg(test)]
pub(crate) fn block_for_test(signal: libc::c_int) -> io::Result<()> {
    mask(libc::SIG_BLOCK, signal)
}

/// Changes the calling thread's mask by `signal` alone, as `how` says.
fn mask(how: libc::c_int, signal: libc::c_int) -> io::Result<()> {
    let mut set = MaybeUninit::<libc::sigset_t>::uninit();
    // SAFETY: `set` is writable, and sigemptyset initialises the whole of it.
    let emptied = unsafe { libc::sigemptyset(set.as_mut_ptr()) };
    if emptied != 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: sigemptyset, which succeeded, initialised the whole set.
    let mut set = unsafe { set.assume_init() };
    // SAFETY: `set` is an initialised signal set, writable for the call.
    let added = unsafe { libc::sigaddset(&raw mut set, signal) };
    if added != 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `set` is an initialised signal set; a null old set asks for nothing back.
    let masked = unsafe { libc::pthread_sigmask(how, &raw const set, ptr::null_mut()) };
    if masked != 0 {
        return Err(io::Error::from_raw_os_error(masked));
    }
    Ok(())
}

/// SIGCHLD's action, as the kernel gave it back. Only an action read from the kernel can be set
/// again, and the only changes it takes are a default handler and no `SA_NOCLDWAIT`, so a handler it
/// names is one that was already valid to set, with the flags it was set with.
#[derive(Clone, Copy)]
pub(crate) struct SigchldAction(libc::sigaction);

impl SigchldAction {
    pub(crate) fn ignored(&self) -> bool {
        self.0.sa_sigaction == libc::SIG_IGN
    }

    pub(crate) fn no_child_wait(&self) -> bool {
        self.0.sa_flags & libc::SA_NOCLDWAIT != 0
    }

    /// This action, with `SIG_DFL` for its handler.
    pub(crate) fn defaulted(mut self) -> Self {
        self.0.sa_sigaction = libc::SIG_DFL;
        self
    }

    /// This action, without `SA_NOCLDWAIT`.
    pub(crate) fn without_no_child_wait(mut self) -> Self {
        self.0.sa_flags &= !libc::SA_NOCLDWAIT;
        self
    }

    /// Whether its handler is `handle`, the one `set_sigchld_for_test` sets for `Nothing`.
    #[cfg(test)]
    pub(crate) fn handled(&self) -> bool {
        self.0.sa_sigaction == nothing()
    }
}

/// What SIGCHLD does now.
pub(crate) fn sigchld() -> io::Result<SigchldAction> {
    let mut current = blank();
    // SAFETY: a null new action changes nothing; `current` is valid for the write of the old one.
    let read = unsafe { libc::sigaction(libc::SIGCHLD, ptr::null(), &raw mut current) };
    if read != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(SigchldAction(current))
}

/// Sets SIGCHLD's action to `action`.
pub(crate) fn set_sigchld(action: SigchldAction) -> io::Result<()> {
    // SAFETY: `action` is one the kernel gave back, perhaps with `SIG_DFL` for its handler and
    // without `SA_NOCLDWAIT`, so a handler it names is the one already set, and was valid to set.
    let set = unsafe { libc::sigaction(libc::SIGCHLD, &raw const action.0, ptr::null_mut()) };
    if set != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// The handlers a test may give SIGCHLD.
#[cfg(test)]
#[derive(Debug, Clone, Copy)]
pub(crate) enum TestHandler {
    Default,
    Ignore,
    /// `handle`, which does nothing.
    Nothing,
}

/// Sets SIGCHLD to `handler`, with `SA_NOCLDWAIT` when `no_child_wait`, for a test, which nextest
/// runs in a process of its own.
#[cfg(test)]
pub(crate) fn set_sigchld_for_test(handler: TestHandler, no_child_wait: bool) -> io::Result<()> {
    let mut action = blank();
    action.sa_sigaction = match handler {
        TestHandler::Default => libc::SIG_DFL,
        TestHandler::Ignore => libc::SIG_IGN,
        TestHandler::Nothing => nothing(),
    };
    if no_child_wait {
        action.sa_flags = libc::SA_NOCLDWAIT;
    }
    // SAFETY: `action` names `SIG_DFL`, `SIG_IGN` or `handle`, which does nothing and so is safe
    // to run at any point, with no flag but `SA_NOCLDWAIT`; a null old action asks for nothing back.
    let set = unsafe { libc::sigaction(libc::SIGCHLD, &raw const action, ptr::null_mut()) };
    if set != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(test)]
fn nothing() -> libc::sighandler_t {
    handle as extern "C" fn(libc::c_int) as libc::sighandler_t
}

/// A handler that does nothing, which is safe to run whenever a signal comes.
#[cfg(test)]
extern "C" fn handle(_: libc::c_int) {}

/// A `sigaction` of `SIG_DFL`, no flags and an empty mask.
fn blank() -> libc::sigaction {
    // SAFETY: a `sigaction` is integers, a signal set and, on Linux, an optional function pointer,
    // for each of which all zeros is valid: `SIG_DFL`, no flags, an empty set and no restorer.
    unsafe { std::mem::zeroed() }
}
