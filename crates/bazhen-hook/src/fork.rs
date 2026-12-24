#![expect(
    unsafe_code,
    reason = "libc's fork, so a shell's report is carried on by a copy of the very image the shell \
              ran, which no restart renaming another build over the hook's path can change, as \
              re-running the hook by its path can; std and rustix have no fork. And on macOS \
              proc_pidinfo's PROC_PIDTASKINFO, the one call that counts this process's threads, \
              which a fork needs to be one; rustix doesn't cover it. And libc's _exit, so a copy \
              that can't leave the shell's group or stdio ends without running what the process \
              it was forked from registered to run at exit"
)]

//! A copy of this process, to carry on with a command's work once the process the shell ran has
//! exited.
//!
//! Where this process's threads can't be counted, as with no `/proc` mounted or a `/proc/self` that
//! names no process, nothing is forked and nothing reported: the count fails closed.

use std::fs::File;
use std::io;
use std::thread;
use std::time::Instant;

use rustix::process::{Pid, getpid, setpgid};
use rustix::stdio::{dup2_stderr, dup2_stdin, dup2_stdout};

use crate::group::lead_own;
use crate::trace::{cant_leave, step};

/// Which side of the fork a caller is on.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Forked {
    /// The process the shell ran, which can exit at once.
    Parent,
    /// The copy, in a process group of its own, its stdin, stdout and stderr `/dev/null`.
    Child,
}

/// Forks this process. The copy leaves the shell's process group, so the shell's job control and
/// its terminal's signals never reach it, and lets go of the shell's stdin, stdout and stderr, so
/// nothing the shell reads from the hook waits on it.
///
/// Only a process with one thread is forked: a copy of one with more could find a lock, malloc's
/// among them, held by a thread the copy doesn't have, and wait on it forever. None, with nothing
/// forked, when another thread runs or the count can't be read, or the fork fails: None is only
/// ever the process the shell ran. A copy that can't leave the group or the shell's stdio exits.
pub(crate) fn detach() -> Option<Forked> {
    let threads = threads();
    step(format_args!("threads: {threads:?}"));
    if threads.ok()? != 1 {
        return None;
    }
    // SAFETY: fork's child may run anything, allocation included, only where no lock it inherits
    // can be held by a thread it lacks. This process has the one thread `threads` just counted,
    // and nothing since has started another, so every lock is free or held by that thread, which
    // carries on in the child as it was.
    let pid = unsafe { libc::fork() };
    match pid {
        0 => match on_its_own() {
            Ok(()) => {
                step("the copy left the shell");
                Some(Forked::Child)
            }
            Err((call, err)) => {
                step(cant_leave(call, &err));
                exit_now(0)
            }
        },
        pid if pid > 0 => {
            // Set from both sides, so the copy is out of the shell's group before the parent
            // exits, whichever runs first: until then a Ctrl-C, or the hangup as the shell exits,
            // reaches it. Only the copy can end itself for not having left, so the parent's failure
            // is ignored: EACCES or ESRCH only say the copy got there first or has already gone,
            // and after macOS's EPERM the copy goes on trying.
            let _ = Pid::from_raw(pid).map(|copy| setpgid(Some(copy), Some(copy)));
            step(format_args!("forked {pid}"));
            Some(Forked::Parent)
        }
        _ => {
            step(format_args!("no fork: {}", io::Error::last_os_error()));
            None
        }
    }
}

/// Ends this process at once with `code`, running nothing registered to run at exit: in a copy,
/// those are the original's.
pub(crate) fn exit_now(code: i32) -> ! {
    // SAFETY: _exit takes a status by value, touches no memory of this process and never returns.
    unsafe { libc::_exit(code) }
}

/// Points the copy's stdio at `/dev/null` and puts it in a process group of its own. The stdio goes
/// first: a shell still writing a long line would wait on a copy that holds its pipe as it tries.
fn on_its_own() -> Result<(), (&'static str, io::Error)> {
    let null = File::options()
        .read(true)
        .write(true)
        .open("/dev/null")
        .map_err(|err| ("open /dev/null", err))?;
    dup2_stdin(&null).map_err(|err| ("dup2 stdin", err.into()))?;
    dup2_stdout(&null).map_err(|err| ("dup2 stdout", err.into()))?;
    dup2_stderr(&null).map_err(|err| ("dup2 stderr", err.into()))?;
    lead_own(
        || setpgid(None, None).map_err(io::Error::from),
        || bazhen_pid::own_group() == Some(getpid()),
        Instant::now,
        thread::yield_now,
    )
    .map_err(|err| ("setpgid", err))
}

/// How many threads this process has, from field 20 of its `/proc/self/stat`.
#[cfg(target_os = "linux")]
pub(crate) fn threads() -> io::Result<usize> {
    let stat = std::fs::read("/proc/self/stat")?;
    bazhen_pid::stat::stat_field(&stat, 20)
        .and_then(|field| std::str::from_utf8(field).ok())
        .and_then(|field| field.parse().ok())
        .ok_or_else(|| io::Error::other("/proc/self/stat names no thread count"))
}

/// How many threads this process has, from its `proc_taskinfo`.
#[cfg(target_os = "macos")]
pub(crate) fn threads() -> io::Result<usize> {
    let mut info = std::mem::MaybeUninit::<libc::proc_taskinfo>::zeroed();
    let size = libc::c_int::try_from(std::mem::size_of::<libc::proc_taskinfo>())
        .map_err(io::Error::other)?;
    let pid = rustix::process::getpid().as_raw_pid();
    let written = bazhen_pid::answered(|| {
        // SAFETY: `info` is writable for `size` bytes, which the call writes no more than, and it
        // returns how many it wrote.
        unsafe {
            libc::proc_pidinfo(
                pid,
                libc::PROC_PIDTASKINFO,
                0,
                info.as_mut_ptr().cast(),
                size,
            )
        }
    })?;
    if usize::try_from(size).ok() != Some(written) {
        return Err(io::Error::other(format!(
            "this process's task record came short: {written} of {size} bytes"
        )));
    }
    // SAFETY: `proc_taskinfo` is integers alone, so the zeroed bytes it started as, and any the
    // call wrote over them, are a valid value.
    let info = unsafe { info.assume_init() };
    usize::try_from(info.pti_threadnum).map_err(io::Error::other)
}
