//! The steps a daemon's stop goes through, each logged as it begins, so a stop that is slow or stuck
//! says what it waits for, and the time they have.

use std::time::{Duration, Instant};

use bazhen_client::paths::{DRAIN, LOCK_WAIT};
use tokio_util::sync::CancellationToken;

/// What a step has though those before it took all of the time, to end what ends at once.
pub(crate) const LEAST: Duration = Duration::from_millis(250);

// The terminals' streams, their watches and the work may each take that, and whoever waits for the
// stop still sees it end.
const _: () = assert!(DRAIN.as_millis() + 3 * LEAST.as_millis() < LOCK_WAIT.as_millis());

/// When a stop's steps are to have ended, all of them together: whoever stops the daemon waits for the
/// whole of it. The store's isn't among them, as it does all it was sent.
#[derive(Debug)]
pub(crate) struct Deadline {
    at: Instant,
    hurry: CancellationToken,
}

impl Deadline {
    /// The deadline `limit` from now. A step that begins once `hurry` is cancelled has only [`LEAST`];
    /// one that has begun keeps what it had.
    pub(crate) fn within(limit: Duration, hurry: CancellationToken) -> Self {
        Self {
            at: Instant::now() + limit,
            hurry,
        }
    }

    /// How long a step that begins now has.
    pub(crate) fn left(&self) -> Duration {
        if self.hurry.is_cancelled() {
            return LEAST;
        }
        self.at.saturating_duration_since(Instant::now()).max(LEAST)
    }
}

/// A step of the stop, in the order they come.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Step {
    Connections,
    Terminals,
    Work,
    Store,
}

impl Step {
    /// Logs that the step begins.
    pub(crate) fn begins(self) {
        let name = match self {
            Self::Connections => "waiting for its connections",
            Self::Terminals => "letting go of its terminals",
            Self::Work => "ending its work",
            Self::Store => "closing its store",
        };
        tracing::info!("bazhen: stopping: {name}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_step_has_what_is_left_and_at_least_a_little_also_once_hurried() {
        let hurry = CancellationToken::new();
        let limit = Duration::from_mins(1);
        let [ahead, past] = [limit, Duration::ZERO].map(|at| Deadline::within(at, hurry.clone()));
        let left = ahead.left();
        assert!(left > limit / 2 && left <= limit, "{left:?}");
        assert_eq!(past.left(), LEAST);
        hurry.cancel();
        assert_eq!(ahead.left(), LEAST);
    }
}
