//! What the kernel says a process's session, group or socket peer is, read so that its answer is
//! never taken for a pid it isn't. A kernel answers 0 for a process, session or group with no pid
//! in the caller's PID namespace, as one outside a container the caller runs in has; rustix's
//! `getsid`, `getpgid`, `getpgrp` and `socket_peercred` build their non-zero `Pid` from that 0
//! unchecked, which is undefined behaviour, so these read the kernel through libc instead.
//!
//! And whether a child's pid stays its own until it is waited for: SIGCHLD's disposition
//! (`children_kept`, `keep_exited_children`); which processes another descends from (`parent`,
//! `ancestors`), from the fields of its `/proc/<pid>/stat` (`stat`); what a child is before it
//! execs (`leads_a_session`, `keeps_only_its_own`, `next_leaves_lax_profile`); a signal's action and
//! mask, set back for a process about to die by it (`default_action`, `unblock`); and on macOS, what
//! libproc answers, never with an `errno` an earlier call left (`answered`, `short_info`).

use std::io;
use std::os::fd::BorrowedFd;

use rustix::process::{Pid, RawPid};

mod ancestry;
pub mod listener;
#[cfg(target_os = "linux")]
mod profile;
mod sigchld;
pub mod stat;
mod sys;

pub use ancestry::{MAX_ANCESTORS, Unwalked, ancestors, parent, walk};
#[cfg(target_os = "linux")]
pub use profile::{lax_profile, next_leaves_lax_profile};
pub use sigchld::{Kept, children_kept, keep_exited_children};

/// Sets `signal`'s action back to its default, as a process about to die by it needs.
///
/// # Errors
///
/// When the kernel refuses, as it does for SIGKILL and SIGSTOP, whose action can't be set.
pub fn default_action(signal: i32) -> io::Result<()> {
    sys::default_action(signal)
}

/// Has `command`'s child lead a session, and with it a group, of its own: setsid between fork and
/// exec, so no terminal's job control reaches it as it would a background group of this session.
pub fn leads_a_session(command: &mut std::process::Command) {
    sys::leads_a_session(command);
}

/// Has `command`'s child keep no descriptor but its own input, output and errors: every other is
/// closed as it execs, one another thread was only just opening included. macOS's std and mio open
/// a pipe or a socket first and mark it as not for children in a second call, and a child started
/// in between would hold a copy for as long as it runs. Nobody waits for another's start for this,
/// however long that takes. And on every system a program that was itself started with files of
/// another's hands them on, as the desktop app's do to the `bazhen` it starts.
pub fn keeps_only_its_own(command: &mut std::process::Command) {
    sys::keeps_only_its_own(command, sys::open_descriptors);
}

/// Unblocks `signal` for the calling thread.
///
/// # Errors
///
/// When the kernel refuses, as for a number that is no signal.
pub fn unblock(signal: i32) -> io::Result<()> {
    sys::unblock(signal)
}

/// `raw`, as the kernel answered it for `what`, when it is a pid this process can name.
///
/// # Errors
///
/// When `raw` isn't above 0.
pub(crate) fn visible(raw: RawPid, what: &str) -> io::Result<Pid> {
    // Tested before `Pid::from_raw`, which asserts `raw >= 0` in a debug build rather than refusing.
    (raw > 0)
        .then_some(raw)
        .and_then(Pid::from_raw)
        .ok_or_else(|| {
            io::Error::other(format!(
                "{what} has no pid in this process's PID namespace: the kernel answered {raw}"
            ))
        })
}

/// A session's or process group's leader, as the kernel answered it for `what`: `None` for the 0
/// it answers when the leader has no pid in this process's PID namespace.
///
/// # Errors
///
/// When `raw` is below 0.
pub(crate) fn leader(raw: RawPid, what: &str) -> io::Result<Option<Pid>> {
    if raw == 0 {
        Ok(None)
    } else {
        visible(raw, what).map(Some)
    }
}

/// The session `pid` is in, this process's for `None`, by its leader: `None` for a session led
/// from outside this process's PID namespace, as one a container this runs in was started in may
/// be.
///
/// # Errors
///
/// When `pid` has gone, or the kernel won't say.
pub fn session(pid: Option<Pid>) -> io::Result<Option<Pid>> {
    leader(sys::getsid(pid)?, "a session's leader")
}

/// The process group `pid` is in, by its leader: `None` for a group led from outside this
/// process's PID namespace.
///
/// # Errors
///
/// When `pid` has gone, or the kernel won't say.
pub fn group(pid: Pid) -> io::Result<Option<Pid>> {
    leader(sys::getpgid(pid)?, "a process group's leader")
}

/// This process's own group, by its leader: `None` for a group led from outside this process's PID
/// namespace. It can't fail, unlike `group` asked of this process, which a seccomp profile can
/// refuse, so a check that refuses this process's group always has it to refuse.
pub fn own_group() -> Option<Pid> {
    // getpgrp answers no error and nothing below 0, so only its 0 for a leader outside is none.
    Pid::from_raw(sys::getpgrp().max(0))
}

/// The effective uid of the process at the other end of a Unix socket, as it was when it
/// connected. A uid outside this process's user namespace reads as the overflow uid.
///
/// # Errors
///
/// When the socket isn't a connected Unix socket.
pub fn peer_uid(socket: BorrowedFd<'_>) -> io::Result<u32> {
    sys::peer_uid(socket)
}

/// The process at the other end of a Unix socket: on Linux the one that connected
/// (`SO_PEERCRED`), on macOS its last user (`LOCAL_PEERPID`). Either may since have exited, or its
/// pid gone to another process, so a caller checks its start time.
///
/// # Errors
///
/// When the socket isn't a connected Unix socket, or names no process this process can see: one
/// outside its PID namespace, as a host process connecting to a socket in a container is.
pub fn peer_pid(socket: BorrowedFd<'_>) -> io::Result<Pid> {
    visible(sys::peer_pid(socket)?, "the socket's peer")
}

/// The bytes a libproc `call` wrote. libproc answers 0 for an error, with `errno` set, so `errno`
/// is cleared before the call, and 0 with none is an empty answer.
///
/// # Errors
///
/// The call's, when it answers below 0, or 0 with `errno` set.
#[cfg(target_os = "macos")]
pub fn answered(call: impl FnOnce() -> libc::c_int) -> io::Result<usize> {
    sys::answered(call)
}

/// `pid`'s `proc_bsdshortinfo`, which libproc gives for another user's process too.
///
/// # Errors
///
/// libproc's own: `ESRCH` for a pid with no process, or a zombie's. An answer short of the whole
/// record, an empty one with no `errno` included, names none: what it meant is unknown.
#[cfg(target_os = "macos")]
pub fn short_info(pid: Pid) -> io::Result<libc::proc_bsdshortinfo> {
    sys::short_info(pid)
}

#[cfg(test)]
mod tests {
    use std::io::{PipeReader, Read as _, Write as _};
    use std::os::fd::AsFd as _;
    use std::os::unix::net::UnixStream;
    use std::process::{Command, Stdio};
    use std::sync::mpsc::channel;
    use std::time::Duration;

    use rustix::process::{
        Resource, Rlimit, getpgid, getpgrp, getpid, getrlimit, getsid, getuid, setrlimit,
    };

    use super::*;

    /// Whether the calling thread blocks `signal`, from its `SigBlk` in `/proc`.
    fn blocks(signal: i32) -> bool {
        let status = std::fs::read_to_string("/proc/thread-self/status").unwrap();
        let mask = status
            .lines()
            .find_map(|line| line.strip_prefix("SigBlk:"))
            .unwrap();
        let bits = u64::from_str_radix(mask.trim(), 16).unwrap();
        bits & (1 << (signal - 1)) != 0
    }

    /// On a thread of its own, so the test's mask is the only one it changes.
    #[test]
    fn unblocks_a_signal_the_calling_thread_blocked() {
        if !cfg!(target_os = "linux") {
            return;
        }
        let seen = std::thread::spawn(|| {
            sys::block_for_test(libc::SIGUSR2).unwrap();
            let blocked = blocks(libc::SIGUSR2);
            unblock(libc::SIGUSR2).unwrap();
            (blocked, blocks(libc::SIGUSR2))
        })
        .join()
        .unwrap();
        assert_eq!(seen, (true, false));
    }

    /// Whether `pipe` ends soon, as it does once no process holds its other end.
    fn ends_soon(mut pipe: PipeReader) -> bool {
        let (done, is_done) = channel();
        std::thread::spawn(move || done.send(pipe.read_to_end(&mut Vec::new()).is_ok()));
        is_done.recv_timeout(Duration::from_secs(3)) == Ok(true)
    }

    /// Whether a pipe ends while a child given to `keep` runs, and what that child, which says what
    /// it is told, said: its other end, from descriptor `from` up, is open to children, as macOS has
    /// it between its opening and its marking.
    fn child_beside_a_pipe(from: i32, keep: impl FnOnce(&mut Command)) -> (bool, Vec<u8>) {
        let (ours, theirs) = io::pipe().unwrap();
        let theirs = rustix::io::fcntl_dupfd_cloexec(theirs, from).unwrap();
        rustix::io::fcntl_setfd(&theirs, rustix::io::FdFlags::empty()).unwrap();
        let mut cat = Command::new("cat");
        cat.stdin(Stdio::piped()).stdout(Stdio::piped());
        keep(&mut cat);
        let mut cat = cat.spawn().unwrap();
        drop(theirs);
        let ended = ends_soon(ours);
        cat.stdin.take().unwrap().write_all(b"its own").unwrap();
        (ended, cat.wait_with_output().unwrap().stdout)
    }

    #[test]
    fn starts_a_child_with_its_own_input_and_output_and_no_pipe_open_to_children() {
        let (ended, said) = child_beside_a_pipe(3, keeps_only_its_own);
        assert_eq!((ended, &*said), (true, &b"its own"[..]));
    }

    /// macOS's usual limit is 256, which the daemon raises.
    #[test]
    fn starts_a_child_with_no_pipe_open_to_children_above_descriptor_256() {
        let limit = getrlimit(Resource::Nofile);
        let raised = Rlimit {
            current: Some(1024),
            ..limit
        };
        setrlimit(Resource::Nofile, raised).unwrap();
        let (ended, said) = child_beside_a_pipe(300, keeps_only_its_own);
        assert_eq!((ended, &*said), (true, &b"its own"[..]));
    }

    #[test]
    fn starts_a_child_with_no_pipe_open_to_children_when_the_kernel_lists_none() {
        let (ended, said) = child_beside_a_pipe(3, |cat| sys::keeps_only_its_own(cat, |_| 0));
        assert_eq!((ended, &*said), (true, &b"its own"[..]));
    }

    /// Those it lists are the first only: here descriptor 0, again and again.
    #[test]
    fn starts_a_child_with_no_pipe_open_to_children_when_the_list_is_full() {
        let full = |open: &mut [sys::Listed]| open.len();
        let (ended, said) = child_beside_a_pipe(3, |cat| sys::keeps_only_its_own(cat, full));
        assert_eq!((ended, &*said), (true, &b"its own"[..]));
    }

    /// Else each start goes through every number, and nothing but its time says so.
    #[cfg(target_os = "macos")]
    #[test]
    fn lists_the_descriptors_this_process_has_open() {
        use std::os::fd::AsRawFd as _;
        let (one, other) = io::pipe().unwrap();
        let mut open = vec![[0; 2]; 1024];
        let count = sys::open_descriptors(&mut open);
        let listed = |fd: i32| open[..count].iter().any(|&[open, _]| open == fd);
        assert!(count < 1024 && listed(one.as_raw_fd()) && listed(other.as_raw_fd()));
    }

    #[test]
    fn looks_through_no_more_descriptors_than_macos_opens_however_high_the_limit() {
        let to = [Some(256), Some(1 << 20), Some(u64::MAX), None].map(sys::looked_up_to);
        assert_eq!(to, [256, 10_240, 10_240, 10_240]);
    }

    /// std hears of it on a pipe of its own, which the child still has when its exec fails.
    #[test]
    fn says_that_a_program_isn_t_there_as_it_is_started() {
        let mut missing = Command::new("/nonexistent/bazhen-no-such-command");
        keeps_only_its_own(&mut missing);
        let started = missing.spawn().map(|_| ()).map_err(|error| error.kind());
        assert_eq!(started, Err(io::ErrorKind::NotFound));
    }

    /// Only macOS has the time between the two in which a child gets what isn't its own.
    #[cfg(target_os = "macos")]
    #[test]
    fn gives_no_child_started_beside_a_pipe_s_making_an_end_of_it() {
        for round in 0..500 {
            let both = std::sync::Barrier::new(2);
            let (ours, mut cat) = std::thread::scope(|threads| {
                let cat = threads.spawn(|| {
                    let mut cat = Command::new("cat");
                    cat.stdin(Stdio::piped()).stdout(Stdio::null());
                    keeps_only_its_own(&mut cat);
                    both.wait();
                    cat.spawn().unwrap()
                });
                both.wait();
                // Many, as one is made in far less time than a child is started in.
                let ours: Vec<_> = (0..50).map(|_| io::pipe().unwrap().0).collect();
                (ours, cat.join().unwrap())
            });
            let ended = ours.into_iter().all(ends_soon);
            // It ends as its input does.
            drop(cat.stdin.take());
            cat.wait().unwrap();
            assert!(ended, "round {round}");
        }
    }

    #[test]
    fn names_a_pid_above_0_and_refuses_the_0_a_kernel_gives_for_one_outside_this_namespace() {
        assert_eq!(visible(1, "init").unwrap(), Pid::from_raw(1).unwrap());
        assert_eq!(
            visible(i32::MAX, "a pid").unwrap(),
            Pid::from_raw(i32::MAX).unwrap()
        );
        for raw in [0, -1, i32::MIN] {
            let refused = visible(raw, "the socket's peer").unwrap_err();
            assert!(
                refused.to_string().starts_with("the socket's peer "),
                "{raw}: {refused}"
            );
        }
    }

    #[test]
    fn reads_the_0_a_kernel_gives_for_a_leader_outside_this_namespace_as_none() {
        assert_eq!(leader(0, "a leader").unwrap(), None);
        assert_eq!(leader(7, "a leader").unwrap(), Pid::from_raw(7));
        let refused = leader(-1, "a session's leader").unwrap_err();
        assert!(
            refused.to_string().starts_with("a session's leader "),
            "{refused}"
        );
    }

    #[test]
    fn names_this_process_as_the_peer_of_its_own_socket_pair() {
        let (ours, _theirs) = UnixStream::pair().unwrap();
        assert_eq!(peer_pid(ours.as_fd()).unwrap(), getpid());
        assert_eq!(peer_uid(ours.as_fd()).unwrap(), getuid().as_raw());
    }

    #[test]
    fn reads_this_process_s_session_as_the_kernel_gives_it() {
        let ours = getsid(None).unwrap();
        assert_eq!(session(None).unwrap(), Some(ours));
        assert_eq!(session(Some(getpid())).unwrap(), Some(ours));
    }

    #[test]
    fn reads_this_process_s_group_as_the_kernel_gives_it() {
        let ours = getpgrp();
        assert_eq!(getpgid(None).unwrap(), ours);
        assert_eq!(own_group(), Some(ours));
        assert_eq!(group(getpid()).unwrap(), Some(ours));
    }

    #[test]
    fn reads_no_session_or_group_of_a_process_that_isn_t_there() {
        let absent = Pid::from_raw(i32::MAX).unwrap();
        assert!(session(Some(absent)).is_err());
        assert!(group(absent).is_err());
    }

    /// An `errno` an earlier call left is no answer of libproc's.
    #[cfg(target_os = "macos")]
    #[test]
    fn takes_an_empty_libproc_answer_that_sets_no_errno_for_unknown() {
        let answer = |set: Option<i32>| {
            sys::set_errno(libc::EPERM);
            sys::short_info_with(getpid(), |_, _| {
                if let Some(errno) = set {
                    sys::set_errno(errno);
                }
                0
            })
            .unwrap_err()
        };
        let (stale, own) = (answer(None), answer(Some(libc::ESRCH)));
        assert_eq!(
            (stale.raw_os_error(), stale.kind(), own.raw_os_error()),
            (None, io::ErrorKind::Other, Some(libc::ESRCH))
        );
    }
}
