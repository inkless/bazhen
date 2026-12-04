//! When a stopped docker command is killed: a grace period after the first stop, then once.

use std::time::Duration;

use crate::Stop;

/// How long docker gets to stop after a signal passed on before its group is killed.
pub const STOP_GRACE: Duration = Duration::from_secs(10);

/// A command's stops, as what to send it and when.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stopper {
    /// How long a stopped command gets before it is killed.
    grace: Duration,
    /// When the command is killed if still running, once a stop has started its grace.
    kill_at: Option<Duration>,
    escalated: bool,
}

impl Default for Stopper {
    fn default() -> Self {
        Self::new(STOP_GRACE)
    }
}

impl Stopper {
    /// A command's stops, killing it `grace` after the first.
    pub fn new(grace: Duration) -> Self {
        Self {
            grace,
            kill_at: None,
            escalated: false,
        }
    }

    /// What to send for a stop asked at `now`: the stop itself, unless the command has exited,
    /// which is never signalled again. The first stop short of a kill starts the grace period.
    pub fn stop(&mut self, stop: Stop, now: Duration, exited: bool) -> Option<Stop> {
        if exited {
            return None;
        }
        if stop != Stop::Kill && self.kill_at.is_none() && !self.escalated {
            self.kill_at = Some(now + self.grace);
        }
        Some(stop)
    }

    /// The kill due at `now`, once the grace period has run out on a command still running.
    pub fn due(&mut self, now: Duration, exited: bool) -> Option<Stop> {
        let at = self.kill_at?;
        if now < at {
            return None;
        }
        self.kill_at = None;
        self.escalated = true;
        (!exited).then_some(Stop::Kill)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const START: Duration = Duration::from_secs(100);

    #[test]
    fn kills_a_command_still_running_when_the_grace_period_ends() {
        let mut stopper = Stopper::default();
        let mut sent = vec![];
        sent.extend(stopper.stop(Stop::Term, START, false));
        sent.extend(stopper.stop(Stop::Int, START + Duration::from_secs(5), false));
        sent.extend(stopper.due(
            START + STOP_GRACE.saturating_sub(Duration::from_millis(1)),
            false,
        ));
        assert_eq!(sent, [Stop::Term, Stop::Int]);
        // The grace runs from the first stop, which a later one doesn't put off.
        assert_eq!(stopper.due(START + STOP_GRACE, false), Some(Stop::Kill));
        assert_eq!(stopper.due(START + STOP_GRACE * 3, false), None);
    }

    #[test]
    fn kills_a_command_its_own_grace_after_the_first_stop() {
        let grace = Duration::from_secs(1);
        let mut stopper = Stopper::new(grace);
        stopper.stop(Stop::Int, START, false);
        let before = stopper.due(
            START + grace.saturating_sub(Duration::from_millis(1)),
            false,
        );
        assert_eq!(
            (before, stopper.due(START + grace, false)),
            (None, Some(Stop::Kill))
        );
    }

    #[test]
    fn never_signals_a_command_that_has_exited() {
        let mut stopper = Stopper::default();
        let mut sent = vec![];
        sent.extend(stopper.stop(Stop::Term, START, false));
        sent.extend(stopper.due(START + STOP_GRACE, true));
        sent.extend(stopper.stop(Stop::Int, START + STOP_GRACE, true));
        assert_eq!(sent, [Stop::Term]);
    }

    #[test]
    fn starts_no_grace_for_a_kill_and_no_second_one_after_it_ran_out() {
        let mut stopper = Stopper::default();
        assert_eq!(stopper.stop(Stop::Kill, START, false), Some(Stop::Kill));
        assert_eq!(stopper.due(START + STOP_GRACE, false), None);
        stopper.stop(Stop::Int, START, false);
        stopper.due(START + STOP_GRACE, false);
        stopper.stop(Stop::Int, START + STOP_GRACE, false);
        assert_eq!(stopper.due(START + STOP_GRACE * 3, false), None);
    }
}
