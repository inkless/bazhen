//! What the runtime asks of the OS: starting a holder, probing containment, telling a holder to
//! bind again, and reading processes. Its tests replace it, so no real process is reached.

use std::ffi::OsString;
use std::fmt;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;

use bazhen_holder::{process, start_time};
use bazhen_host_guard::holder::{
    HolderProcess, HolderUse, Recorded, StartError, StartHolderOptions, StartedHolder, holder_mark,
    holder_running, kill_holder, rebind_holder_socket, start_holder, vouch,
};
use bazhen_host_guard::scope::{
    CapsRefused, Containment, TerminalCaps, in_terminal_scope, probe_containment,
};
use bazhen_pid::listener::Listener;
use rustix::process::Pid;

pub(crate) type Boxed<T> = Pin<Box<dyn Future<Output = T> + Send>>;

/// A holder that said `ready`, and the handle that reaps it, which only a real start has.
pub(crate) struct Started {
    pub(crate) holder: HolderProcess,
    pub(crate) handle: Option<StartedHolder>,
}

/// The leader of a terminal's foreground group, as the kernel showed it in one read: its name,
/// when it started, and its directory, where the OS shows one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Leader {
    pub(crate) comm: OsString,
    pub(crate) start: u64,
    pub(crate) cwd: Option<PathBuf>,
}

/// Why no process was named as the listener at a socket.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Unnamed {
    /// `sock_diag` can't be asked on this host, so it says nothing about the socket. macOS's
    /// libproc is always there to ask.
    #[cfg(target_os = "linux")]
    Unavailable(String),
    /// It was asked, and its answer couldn't be had or read.
    Failed(String),
}

pub(crate) trait Host: Send + Sync + fmt::Debug {
    fn start(&self, options: StartHolderOptions) -> Boxed<Result<Started, StartError>>;
    fn probe(&self, caps: TerminalCaps) -> Boxed<Result<Containment, CapsRefused>>;
    /// SIGUSR1 to a holder whose socket is gone, through host-guard's check of it.
    fn rebind(&self, holder: HolderProcess) -> Boxed<Result<bool, bazhen_host_guard::Error>>;
    /// SIGKILL to a holder, through host-guard's check that the kernel still shows its pid as
    /// that holder: whether it was sent.
    fn kill(&self, holder: HolderProcess) -> Result<bool, bazhen_host_guard::Error>;
    /// host-guard's `holder_running`: whether the pid still belongs to the holder, or `None` when
    /// the read can't tell. This and the reads below are a few `/proc` or `libproc` reads, made
    /// inline.
    fn running(&self, holder: HolderProcess) -> Option<bool>;
    fn leader(&self, pid: Pid) -> Option<Leader>;
    fn in_scope(&self, pid: Pid) -> Option<bool>;
    /// When `pid` started, and its arguments.
    fn process(&self, pid: Pid) -> Option<(u64, Vec<OsString>)>;
    /// host-guard's `holder_mark`: the mark of the process at the holder's pid, if the kernel
    /// shows it as that holder.
    fn mark(&self, holder: HolderProcess) -> Option<u64>;
    /// The one of `candidates` that holds the listening socket bound at `socket`'s file, named
    /// with no connection to it (by `sock_diag` and `/proc` on Linux, by libproc on macOS), or
    /// `Unheld` when none of them does. It blocks, on a few syscalls.
    fn listener(&self, socket: &Path, candidates: &[Pid]) -> Result<Listener, Unnamed>;
}

impl dyn Host + '_ {
    /// Whether the holder may still own its pid: an unreadable one is kept until the host can
    /// show that it is gone. Not a method of the trait, so no host can answer it otherwise.
    pub(crate) fn may_run(&self, holder: HolderProcess) -> bool {
        self.running(holder).unwrap_or(true)
    }
}

/// This machine.
#[derive(Debug)]
pub(crate) struct System;

/// Nothing to record: the runtime finds its holders by their sockets.
fn unrecorded(_: HolderProcess) -> impl Future<Output = Recorded> + Send {
    std::future::ready(Ok(()))
}

impl Host for System {
    fn start(&self, options: StartHolderOptions) -> Boxed<Result<Started, StartError>> {
        Box::pin(async move {
            let started = start_holder(options, unrecorded).await?;
            Ok(Started {
                holder: started.holder,
                handle: Some(started),
            })
        })
    }

    fn probe(&self, caps: TerminalCaps) -> Boxed<Result<Containment, CapsRefused>> {
        Box::pin(async move { probe_containment(&caps).await })
    }

    fn rebind(&self, holder: HolderProcess) -> Boxed<Result<bool, bazhen_host_guard::Error>> {
        Box::pin(rebind_holder_socket(holder))
    }

    fn kill(&self, holder: HolderProcess) -> Result<bool, bazhen_host_guard::Error> {
        vouch(holder, HolderUse::Kill).map_or(Ok(false), kill_holder)
    }

    fn running(&self, holder: HolderProcess) -> Option<bool> {
        holder_running(holder)
    }

    fn leader(&self, pid: Pid) -> Option<Leader> {
        let start = start_time::of(pid).ok()?.get();
        let comm = process::comm(pid).ok()?;
        // Where no `/proc` shows it, as on macOS, the directory is left unknown.
        let cwd = std::fs::read_link(format!("/proc/{}/cwd", pid.as_raw_pid())).ok();
        // Read again, so a pid reused between the reads reads as no leader at all.
        (start_time::of(pid).ok()?.get() == start).then_some(Leader { comm, start, cwd })
    }

    fn in_scope(&self, pid: Pid) -> Option<bool> {
        in_terminal_scope(pid)
    }

    fn process(&self, pid: Pid) -> Option<(u64, Vec<OsString>)> {
        let start = start_time::of(pid).ok()?.get();
        Some((start, process::args(pid).ok()?))
    }

    fn mark(&self, holder: HolderProcess) -> Option<u64> {
        holder_mark(holder)
    }

    fn listener(&self, socket: &Path, candidates: &[Pid]) -> Result<Listener, Unnamed> {
        kernel_listener(socket, candidates)
    }
}

/// `Host::listener` on this machine, by `sock_diag` and `/proc`.
#[cfg(target_os = "linux")]
pub(crate) fn kernel_listener(socket: &Path, candidates: &[Pid]) -> Result<Listener, Unnamed> {
    use bazhen_pid::listener::{ListenerError, listener_among};
    listener_among(socket, candidates).map_err(|error| match error {
        ListenerError::Unavailable(_) => Unnamed::Unavailable(error.to_string()),
        error => Unnamed::Failed(error.to_string()),
    })
}

/// `Host::listener` on this machine: the one of `candidates` that holds a Unix socket listening
/// under `socket`'s name, and a descriptor of the lock file beside it, by its device and inode, as
/// libproc describes their descriptors (`bazhen_peer::listener`). A holder binds its socket by its
/// bare name, from inside its directory, so libproc's name for it says nothing of the root: the
/// lock, which a holder holds for its whole life and binds the name only under, does. With no lock
/// there, or every candidate shown holding no such pair or gone, none holds it.
#[cfg(target_os = "macos")]
pub(crate) fn kernel_listener(socket: &Path, candidates: &[Pid]) -> Result<Listener, Unnamed> {
    use std::io;
    use std::os::unix::ffi::OsStrExt as _;

    use bazhen_peer::listener::{NotShown, file_at, listens};

    let lock = match file_at(&socket.with_extension("lock")) {
        Ok(Some(lock)) => lock,
        Ok(None) => return Ok(Listener::Unheld),
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Listener::Unheld),
        Err(e) => return Err(Unnamed::Failed(format!("its lock file can't be read: {e}"))),
    };
    let path = socket.as_os_str().as_bytes();
    let name = socket.file_name().map_or(path, std::ffi::OsStr::as_bytes);
    let mut unread = Vec::new();
    for &pid in candidates {
        if pid.as_raw_pid() <= 1 {
            unread.push(format!("pid {} is never read", pid.as_raw_pid()));
            continue;
        }
        match listens(pid, &[name, path], lock) {
            Ok(_) => return Ok(Listener::Held(pid)),
            Err(e @ NotShown::Unreadable(_)) => {
                unread.push(format!("pid {}: {e}", pid.as_raw_pid()));
            }
            // One that has exited holds nothing, as one shown holding no listener or lock.
            Err(NotShown::Exited | NotShown::NoListener | NotShown::NoLock { .. }) => {}
        }
    }
    if unread.is_empty() {
        Ok(Listener::Unheld)
    } else {
        Err(Unnamed::Failed(unread.join("; ")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_this_process_as_a_leader_with_its_name_and_start() {
        let me = rustix::process::getpid();
        let leader = System.leader(me).unwrap();
        assert_eq!(
            (leader.comm, leader.start),
            (
                process::comm(me).unwrap(),
                start_time::of(me).unwrap().get()
            )
        );
    }
}
