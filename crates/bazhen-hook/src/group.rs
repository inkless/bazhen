//! Getting a forked copy out of the shell's process group.

use std::io;
use std::time::{Duration, Instant};

/// How long a copy tries to lead its own group. The longest seen on macOS 26, where the kernel
/// refused 11 of 162,145 copies their first call, was 10 ms.
const LEADS_WITHIN: Duration = Duration::from_millis(100);

/// Calls `leave`, this copy's own `setpgid`, until it works or the copy `leads` its own group, for
/// `LEADS_WITHIN` by `now`, with a `pause` between calls. An error means the copy may still be in
/// the shell's group, and mustn't go on.
///
/// The process it was forked from calls `setpgid` for it too. macOS 26 sometimes refuses the copy's
/// call with EPERM, and of the copies refused, some led their own group by then and some didn't yet.
pub(crate) fn lead_own(
    mut leave: impl FnMut() -> io::Result<()>,
    leads: impl Fn() -> bool,
    now: impl Fn() -> Instant,
    mut pause: impl FnMut(),
) -> io::Result<()> {
    let by = now() + LEADS_WITHIN;
    while let Err(err) = leave() {
        if leads() {
            return Ok(());
        }
        if now() >= by {
            return Err(err);
        }
        pause();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    const TICK: Duration = Duration::from_millis(10);

    /// How `lead_own` ended, how often it called and how long it took, for a copy whose call works
    /// from the `works_at`th on and which leads its group from the `leads_at`th on. The clock
    /// moves by `pause` at each pause and never otherwise.
    fn left(works_at: usize, leads_at: usize, pause: Duration) -> (Option<i32>, usize, Duration) {
        let started = Instant::now();
        let clock = Cell::new(started);
        let calls = Cell::new(0);
        let ended = lead_own(
            || {
                calls.set(calls.get() + 1);
                if calls.get() >= works_at {
                    Ok(())
                } else {
                    Err(io::Error::from_raw_os_error(libc::EPERM))
                }
            },
            || calls.get() >= leads_at,
            || clock.get(),
            || clock.set(clock.get() + pause),
        );
        let refused = ended.err().and_then(|err| err.raw_os_error());
        (refused, calls.get(), clock.get() - started)
    }

    #[test]
    fn goes_on_at_once_when_refused_but_already_leading_its_group() {
        assert_eq!(left(usize::MAX, 1, TICK), (None, 1, Duration::ZERO));
    }

    #[test]
    fn calls_again_when_refused_while_still_in_the_shells_group() {
        assert_eq!(left(3, usize::MAX, TICK), (None, 3, TICK * 2));
    }

    #[test]
    fn gives_up_at_the_deadline_when_it_never_leads_its_group() {
        for (pause, calls) in [(TICK, 11), (TICK * 5, 3)] {
            assert_eq!(
                left(usize::MAX, usize::MAX, pause),
                (Some(libc::EPERM), calls, LEADS_WITHIN)
            );
        }
    }
}
