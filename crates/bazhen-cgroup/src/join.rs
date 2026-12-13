#![expect(
    unsafe_code,
    reason = "Command::pre_exec moves a child into its cgroup between fork and exec; only unsafe \
              can register the closure"
)]

//! Moving a child into its cgroup before it execs.

use std::io;
use std::os::fd::OwnedFd;
use std::os::unix::process::CommandExt as _;
use std::process::Command;
use std::sync::Arc;

/// Has what `command` spawns write itself into the cgroup whose `cgroup.procs` is `procs`.
pub(crate) fn on_spawn(command: &mut Command, procs: Arc<OwnedFd>) {
    // SAFETY: the closure runs in the forked child before exec, where only async-signal-safe calls
    // are sound. It makes only write(2), which is, of a static byte, through a descriptor the
    // closure holds open, and allocates nothing.
    unsafe {
        command.pre_exec(move || join(&procs));
    }
}

/// One write(2) of `0`, which the kernel reads as the writer's own pid.
fn join(procs: &OwnedFd) -> io::Result<()> {
    match rustix::io::write(procs, b"0")? {
        1 => Ok(()),
        _ => Err(io::ErrorKind::WriteZero.into()),
    }
}
