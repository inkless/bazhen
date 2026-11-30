#![expect(
    unsafe_code,
    reason = "libc's close, since closing a descriptor by number, the one the runner passes, is \
              unsafe in std and rustix alike; prctl's PR_SET_NAME on Linux, which rustix covers \
              only behind a feature no other crate needs; and Command::pre_exec, to start a \
              group's command with every signal's action at its default, as the detached spawn \
              of the TS version did, which std's Command can't"
)]

//! What capped does first when the runner starts it through a descriptor.

use std::io;
use std::os::unix::process::CommandExt as _;
use std::process::Command;

/// Starts `command` with every signal's action back at its default, so no signal ignored where
/// capped was started stays ignored in it.
pub(crate) fn with_default_signals(command: &mut Command) {
    // SAFETY: the closure runs in the child between fork and exec, where only async-signal-safe
    // calls may run: it calls signal alone, and allocates nothing.
    unsafe {
        command.pre_exec(|| {
            default_signals();
            Ok(())
        });
    }
}

/// In the child before its exec: every signal's action at its default.
fn default_signals() {
    for signal in 1..32 {
        if signal != libc::SIGKILL && signal != libc::SIGSTOP {
            // SAFETY: SIG_DFL is a valid action for every signal but the two skipped, and no
            // handler of this process runs in the child past here.
            unsafe { libc::signal(signal, libc::SIG_DFL) };
        }
    }
}

/// Closes `fd`, the descriptor the runner opened the binary through, so the command doesn't
/// inherit it.
pub(crate) fn close_inherited(fd: i32) -> io::Result<()> {
    // SAFETY: nothing in this process holds `fd`: the runner opened it before the exec and passed
    // only its number, which main reads before it opens anything.
    let closed = unsafe { libc::close(fd) };
    if closed < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// Names this process "bazhen-capped", which an exec through a descriptor names for the
/// descriptor's number, so the scans that look for a capped by name find it.
#[cfg(target_os = "linux")]
pub(crate) fn name_self() -> io::Result<()> {
    // SAFETY: PR_SET_NAME reads a nul-terminated string of at most 16 bytes, which this one is.
    let named = unsafe { libc::prctl(libc::PR_SET_NAME, c"bazhen-capped".as_ptr()) };
    if named < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// macOS runs capped through its path, so it has its own name.
#[cfg(target_os = "macos")]
pub(crate) fn name_self() -> io::Result<()> {
    Ok(())
}
