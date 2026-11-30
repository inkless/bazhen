//! Signals turned into readable fds, so the run's one loop can `poll` for them beside its timers.

use std::io::{self, ErrorKind, Read as _};
use std::os::fd::{AsFd as _, BorrowedFd};
use std::os::unix::net::UnixStream;

use libc::c_int;
use signal_hook::SigId;

/// One signal as a readable fd; its handler is removed when it drops.
#[derive(Debug)]
pub(crate) struct Wakeup {
    pub(crate) signal: c_int,
    wakeups: UnixStream,
    handler: SigId,
}

impl Wakeup {
    /// # Errors
    ///
    /// When the socket pair can't be made or the handler can't be set.
    pub(crate) fn new(signal: c_int) -> io::Result<Self> {
        let (wakeups, sender) = UnixStream::pair()?;
        wakeups.set_nonblocking(true)?;
        let handler = signal_hook::low_level::pipe::register(signal, sender)?;
        Ok(Self {
            signal,
            wakeups,
            handler,
        })
    }

    /// Readable once the signal has arrived since the last `clear`.
    #[must_use]
    pub(crate) fn fd(&self) -> BorrowedFd<'_> {
        self.wakeups.as_fd()
    }

    /// Empties the wake-ups, and says whether there were any.
    pub(crate) fn clear(&self) -> bool {
        let mut drained = [0u8; 64];
        let mut any = false;
        loop {
            match (&self.wakeups).read(&mut drained) {
                Ok(n) if n > 0 => any = true,
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                _ => return any,
            }
        }
    }
}

impl Drop for Wakeup {
    fn drop(&mut self) {
        signal_hook::low_level::unregister(self.handler);
        // signal-hook leaves its own handler set, which would swallow the signal from here on;
        // once the run stops listening, the signal acts as it would have had no one listened.
        let _ = bazhen_pid::default_action(self.signal);
    }
}

#[cfg(test)]
mod tests {
    #[cfg(target_os = "linux")]
    use super::Wakeup;

    /// Whether this process catches `signal`, by its `/proc/self/status` `SigCgt` mask.
    #[cfg(target_os = "linux")]
    fn caught(signal: libc::c_int) -> bool {
        let status = std::fs::read_to_string("/proc/self/status").unwrap();
        let mask = status
            .lines()
            .find_map(|line| line.strip_prefix("SigCgt:"))
            .map(|hex| u64::from_str_radix(hex.trim(), 16).unwrap())
            .unwrap();
        mask & (1 << (signal - 1)) != 0
    }

    /// Dropped, it leaves no handler of its own or signal-hook's behind: the signal acts as it
    /// would have had no one listened.
    #[cfg(target_os = "linux")]
    #[test]
    fn leaves_the_signal_at_its_default_action_once_dropped() {
        let wakeup = Wakeup::new(libc::SIGUSR2).unwrap();
        let listening = caught(libc::SIGUSR2);
        drop(wakeup);
        assert_eq!((listening, caught(libc::SIGUSR2)), (true, false));
    }
}
