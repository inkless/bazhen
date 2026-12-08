#![expect(
    unsafe_code,
    reason = "libc's fork, so a shell's report is carried on by a copy of the very image the shell \
              ran, which no restart renaming another build over the hook's path can change, as \
              re-running the hook by its path can; std and rustix have no fork. And on macOS \
              proc_pidinfo's PROC_PIDTASKINFO, the one call that counts this process's threads, \
              which a fork needs to be one; rustix doesn't cover it"
)]

//! A copy of this process, to carry on with a command's work once the process the shell ran has
//! exited.

use std::fs::File;
use std::io;

use rustix::process::setpgid;
use rustix::stdio::{dup2_stderr, dup2_stdin, dup2_stdout};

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
/// forked, when another thread runs or the count can't be read, or the fork fails; and in a copy
/// that can't leave the group or the shell's stdio, which then has nothing to do but exit.
pub(crate) fn detach() -> Option<Forked> {
    if threads().ok()? != 1 {
        return None;
    }
    // SAFETY: fork's child may run anything, allocation included, only where no lock it inherits
    // can be held by a thread it lacks. This process has the one thread `threads` just counted,
    // and nothing since has started another, so every lock is free or held by that thread, which
    // carries on in the child as it was.
    let pid = unsafe { libc::fork() };
    match pid {
        0 => on_its_own().ok().map(|()| Forked::Child),
        pid if pid > 0 => Some(Forked::Parent),
        _ => None,
    }
}

/// Puts the copy in a process group of its own and points its stdio at `/dev/null`.
fn on_its_own() -> io::Result<()> {
    setpgid(None, None)?;
    let null = File::options().read(true).write(true).open("/dev/null")?;
    dup2_stdin(&null)?;
    dup2_stdout(&null)?;
    dup2_stderr(&null)?;
    Ok(())
}

/// How many threads this process has, from field 20 of its `/proc/self/stat`.
#[cfg(target_os = "linux")]
fn threads() -> io::Result<usize> {
    let stat = std::fs::read("/proc/self/stat")?;
    bazhen_pid::stat::stat_field(&stat, 20)
        .and_then(|field| std::str::from_utf8(field).ok())
        .and_then(|field| field.parse().ok())
        .ok_or_else(|| io::Error::other("/proc/self/stat names no thread count"))
}

/// How many threads this process has, from its `proc_taskinfo`.
#[cfg(target_os = "macos")]
fn threads() -> io::Result<usize> {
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
