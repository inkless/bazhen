//! Which of the stops a run hears are copies of one: under a systemd scope one stop reaches a
//! process more than once, directly, from the terminal or systemd, and again through whatever
//! forwards it, a wrapper's `systemctl kill` or a docker client's proxy.

use std::time::Duration;

/// How long after a stop another counts as a copy of it. 2 s: far above a forward's delay, a
/// process spawn and a D-Bus call even on a loaded machine, and under the time a person takes to
/// read that the run is cleaning up and stop it again.
pub const REPEATED_STOP: Duration = Duration::from_secs(2);

/// How long a run gets, after the first stop passed on to it, before it is killed: room for
/// test-real to stop its suite and remove its containers, image and context.
pub const STOPPED_RUN_GRACE: Duration = Duration::from_secs(50);

/// What a stop heard is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stop {
    First,
    /// A copy of the last stop counted, within [`REPEATED_STOP`] of it.
    Repeat,
    /// A stop of its own after the first: someone means it.
    Again,
}

/// The stops a run has heard, on a clock that only goes forward.
#[derive(Debug, Default, Clone, Copy)]
pub struct Stops {
    counted: Option<Duration>,
}

impl Stops {
    /// What a stop heard at `now` is.
    pub fn heard(&mut self, now: Duration) -> Stop {
        let stop = match self.counted {
            None => Stop::First,
            Some(at) if now.saturating_sub(at) < REPEATED_STOP => return Stop::Repeat,
            Some(_) => Stop::Again,
        };
        self.counted = Some(now);
        stop
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_a_stop_within_the_window_of_the_last_one_counted_as_a_copy() {
        let mut stops = Stops::default();
        let at = |ms: u64| Duration::from_millis(ms);
        let window = u64::try_from(REPEATED_STOP.as_millis()).unwrap();
        let heard = [
            0,
            window - 1,
            window,
            window + 1,
            2 * window - 1,
            2 * window,
        ]
        .map(|ms| stops.heard(at(1000 + ms)));
        assert_eq!(
            heard,
            [
                Stop::First,
                Stop::Repeat,
                Stop::Again,
                Stop::Repeat,
                Stop::Repeat,
                Stop::Again
            ]
        );
    }
}
