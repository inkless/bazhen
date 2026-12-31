//! A permission request nobody answers: with `permissions.deny_after_minutes` set, the answer is no
//! once the human has been asked for that long. Unset, they are asked until they answer.

use std::sync::{Arc, Mutex as StdMutex, PoisonError};
use std::time::Duration;

use bazhen_protocol::ids::AttentionId;
use jiff::{SignedDuration, Timestamp};
use tokio::time::Instant;
use tokio_util::sync::{CancellationToken, DropGuard};

use crate::agents::Agents;
use crate::agents_shared::AgentsShared;

/// How long after a no that couldn't be given it is tried again.
const RETRY: Duration = Duration::from_secs(5);

/// An open request's time until its answer is no, kept with its item, whose end ends it. It is
/// counted on tokio's clock, which stops while the machine sleeps.
#[derive(Debug)]
pub(crate) struct Clock {
    due: Instant,
    /// When it was last said to run out.
    said: StdMutex<Option<Timestamp>>,
    _ends: DropGuard,
}

/// What a [`Clock`] runs, which gives the no.
#[derive(Debug)]
pub(crate) struct Running {
    time: Duration,
    due: Instant,
    ended: CancellationToken,
}

impl Clock {
    pub(crate) fn start(time: Duration) -> (Self, Running) {
        let ended = CancellationToken::new();
        let due = Instant::now() + time;
        let running = Running {
            time,
            due,
            ended: ended.clone(),
        };
        let clock = Self {
            due,
            said: StdMutex::default(),
            _ends: ended.drop_guard(),
        };
        (clock, running)
    }

    /// When it runs out, where it is `now`: later by as long as the machine slept. The time said
    /// before is said again while it is right to a second, so a view built again is the same.
    pub(crate) fn runs_out(&self, now: Timestamp) -> Option<Timestamp> {
        let left = self.due.checked_duration_since(Instant::now())?;
        if left.is_zero() {
            return None;
        }
        let at = now.checked_add(left).ok()?;
        let mut said = self.said.lock().unwrap_or_else(PoisonError::into_inner);
        match *said {
            Some(before) if at.duration_since(before).abs() < SignedDuration::from_secs(1) => {
                Some(before)
            }
            _ => Some(*said.insert(at)),
        }
    }
}

impl Running {
    /// Answers no for the item `id` once its time is up, unless it ends first. While the no can't
    /// reach what asked, or another answer is under way, it is tried again.
    pub(crate) async fn run(self, shared: AgentsShared, agents: Arc<Agents>, id: AttentionId) {
        let stop = shared.stop.token().clone();
        let mut next = self.due;
        loop {
            tokio::select! {
                biased;
                () = self.ended.cancelled() => return,
                () = stop.cancelled() => return,
                () = tokio::time::sleep_until(next) => {}
            }
            if crate::attention::nobody_answered(&shared, &agents, &id, self.time).await {
                return;
            }
            next = Instant::now() + RETRY;
        }
    }
}

/// What an agent is told as nobody answers its request within `time`.
pub(crate) fn nobody_answered_in(time: Duration) -> String {
    format!(
        "Nobody answered this in {}, so it is refused for now. Don't look for another way to do \
         it. Go on with work that doesn't need it, and ask again only when that is done.",
        in_words(time)
    )
}

/// `time` as whole hours where it is some, and minutes otherwise.
fn in_words(time: Duration) -> String {
    let minutes = time.as_secs() / 60;
    let (count, unit) = if minutes > 0 && minutes.is_multiple_of(60) {
        (minutes / 60, "hour")
    } else {
        (minutes, "minute")
    };
    let s = if count == 1 { "" } else { "s" };
    format!("{count} {unit}{s}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_clock_runs_out_later_by_as_long_as_the_machine_slept_and_says_one_time_till_then() {
        crate::agents_testing::paused().block_on(async {
            let (clock, _running) = Clock::start(Duration::from_mins(30));
            let opened = Timestamp::UNIX_EPOCH;
            let after = |ms| opened + SignedDuration::from_millis(ms);
            let hour = 3_600_000;
            let said = [0, 400, 8 * hour].map(|ms| clock.runs_out(after(ms)));
            assert_eq!(
                said,
                [
                    Some(after(hour / 2)),
                    Some(after(hour / 2)),
                    Some(after(8 * hour + hour / 2))
                ]
            );
            tokio::time::advance(Duration::from_mins(30)).await;
            assert_eq!(clock.runs_out(after(9 * hour)), None);
        });
    }

    #[test]
    fn says_a_time_in_hours_only_where_it_is_whole_ones() {
        let said = [1, 30, 60, 90, 120].map(|minutes| in_words(Duration::from_mins(minutes)));
        assert_eq!(
            said,
            ["1 minute", "30 minutes", "1 hour", "90 minutes", "2 hours"]
        );
    }
}
