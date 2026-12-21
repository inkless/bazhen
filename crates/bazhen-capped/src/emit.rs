//! `capped --emit-self`: how a caller gets the very binary `scripts/xtask.sh` built, checked and
//! ran, to pin and run again without the rail. The run lets go of its stdout once it runs, so the
//! caller, which sees its pipe hang up, can copy `/proc/<pid>/exe`; it ends once its stdin hangs
//! up, so its pid stays this binary's until the caller is done. It reads neither: a handshake by
//! hang-ups alone carries nothing a stray write could forge.

use std::fs::File;
use std::io;

use rustix::event::{PollFd, PollFlags, poll};

/// Lets go of stdout, then waits for stdin to hang up.
///
/// # Errors
///
/// When stdout can't be let go of, or stdin is no pipe whose writers all let go: anything that
/// would make the wait end on something else, or never end.
pub fn emit_self() -> io::Result<()> {
    rustix::stdio::dup2_stdout(File::open("/dev/null")?)?;
    let mut fds = [PollFd::from_borrowed_fd(
        rustix::stdio::stdin(),
        PollFlags::IN,
    )];
    loop {
        match poll(&mut fds, None) {
            Ok(_) => break,
            Err(rustix::io::Errno::INTR) => {}
            Err(error) => return Err(error.into()),
        }
    }
    if fds[0].revents().contains(PollFlags::HUP) {
        Ok(())
    } else {
        Err(io::Error::other(format!(
            "{} waits for its stdin to hang up, and this stdin is no pipe that does",
            bazhen_rails::EMIT_SELF_FLAG
        )))
    }
}
