//! What an agent is doing, from its own session and its subagents together.

use std::collections::{BTreeMap, HashMap};

use bazhen_harness::HarnessActivity;
use bazhen_protocol::agents::ActivityValue;
use bazhen_protocol::ids::AgentId;

/// What an agent is doing while one of its subagents works and its own session doesn't.
const SUBAGENT_RUNNING: &str = "subagent running";

/// What an agent the daemon started under is doing until one of its hooks says, which the
/// daemon records as its guess and the waits read as such.
pub(crate) const RESTARTED: &str = "daemon restarted";

/// One thing a hook from the agent's session says of what it is doing.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Change {
    Doing(HarnessActivity),
    SubagentStarted(String),
    SubagentStopped(String),
}

/// What an agent is doing, and on whose word.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Doing {
    /// Its hooks'.
    Said(HarnessActivity),
    /// The daemon's own, as it marked the agent when it started under it.
    Kept(ActivityValue),
}

/// What each agent's own session last said it was doing, and each of its open subagents.
#[derive(Debug, Default)]
pub(crate) struct Tracker {
    main: HashMap<AgentId, HarnessActivity>,
    subagents: HashMap<AgentId, BTreeMap<String, HarnessActivity>>,
    /// Agents the daemon started under, each with what it was marked doing then, which a waiter
    /// can't vouch for: a waiter outlives the restart by reporting again what it first did, a
    /// session's start or a turn's end from before it, which says nothing of now. Until another
    /// of the agent's own hooks says what it is doing, its mark stands and its waiters' word is
    /// passed over.
    kept: HashMap<AgentId, ActivityValue>,
}

impl Tracker {
    /// Takes `change`, from the subagent `subagent` or, with none, the agent's own session, and
    /// answers what the agent is now doing, or none while nothing has said. A `waiter`'s change
    /// to an agent the daemon started under changes nothing; any other of its own session's
    /// that says what it is doing vouches for it.
    pub(crate) fn observe(
        &mut self,
        agent: &AgentId,
        subagent: Option<&str>,
        waiter: bool,
        change: Change,
    ) -> Option<Doing> {
        if subagent.is_none() && self.kept.contains_key(agent) {
            if waiter {
                return None;
            }
            if matches!(change, Change::Doing(_)) {
                self.kept.remove(agent);
            }
        }
        let open = self.subagents.entry(agent.clone()).or_default();
        match (change, subagent) {
            (Change::SubagentStarted(id), _) => {
                open.insert(id, doing(ActivityValue::Working, None));
            }
            (Change::SubagentStopped(id), _) => {
                open.remove(&id);
            }
            (Change::Doing(doing), Some(subagent)) => {
                open.insert(subagent.to_owned(), doing);
            }
            (Change::Doing(doing), None) => {
                self.main.insert(agent.clone(), doing);
            }
        }
        self.effective(agent)
    }

    /// The agent's session started over: the subagents of the one before are gone with it.
    pub(crate) fn session_started(&mut self, agent: &AgentId) {
        self.subagents.remove(agent);
    }

    /// The daemon started with `agent` already running, and marked it `kept`: what it and its
    /// subagents were doing went with the last daemon, so a subagent's end leaves it as marked
    /// until a hook of its own session other than a waiter's says what it is doing.
    pub(crate) fn restarted(&mut self, agent: &AgentId, kept: ActivityValue) {
        self.replaced(agent);
        self.kept.insert(agent.clone(), kept);
    }

    /// `agent`'s process was replaced, as a respawn or relaunch replaces it: nothing the last
    /// one was doing, in its own turn or its subagents', says anything of the new one.
    pub(crate) fn replaced(&mut self, agent: &AgentId) {
        self.main.remove(agent);
        self.subagents.remove(agent);
        self.kept.remove(agent);
    }

    /// A request for approval anywhere holds the agent; else its own session working, else any
    /// subagent working, else what its own session last said, else what a restart marked it.
    fn effective(&self, agent: &AgentId) -> Option<Doing> {
        let main = self.main.get(agent);
        let open = self.subagents.get(agent);
        let asks = |d: &HarnessActivity| d.value == ActivityValue::NeedsApproval;
        if main.is_some_and(asks) || open.is_some_and(|open| open.values().any(asks)) {
            return Some(Doing::Said(doing(ActivityValue::NeedsApproval, None)));
        }
        if let Some(main) = main.filter(|d| d.value == ActivityValue::Working) {
            return Some(Doing::Said(main.clone()));
        }
        if open.is_some_and(|open| !open.is_empty()) {
            let running = doing(ActivityValue::Working, Some(SUBAGENT_RUNNING));
            return Some(Doing::Said(running));
        }
        let kept = || self.kept.get(agent).copied().map(Doing::Kept);
        main.cloned().map(Doing::Said).or_else(kept)
    }
}

fn doing(value: ActivityValue, detail: Option<&str>) -> HarnessActivity {
    HarnessActivity {
        value,
        detail: detail.map(str::to_owned),
        limit: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AGENT: &str = "agent_01900000000070008000000000000001";

    fn agent() -> AgentId {
        AgentId::parse(AGENT).unwrap()
    }

    /// What the agent is doing, one a restart marked with that as its detail.
    fn value_of(doing: Option<Doing>) -> Option<(ActivityValue, Option<String>)> {
        doing.map(|doing| match doing {
            Doing::Said(said) => (said.value, said.detail),
            Doing::Kept(value) => (value, Some(RESTARTED.to_owned())),
        })
    }

    #[test]
    fn reports_the_agent_working_while_a_subagent_works_and_its_own_session_idles() {
        let mut tracker = Tracker::default();
        let mut observe = |subagent: Option<&str>, change| {
            value_of(tracker.observe(&agent(), subagent, false, change))
        };
        let idle = Change::Doing(doing(ActivityValue::Idle, None));
        let running = Some((ActivityValue::Working, Some(SUBAGENT_RUNNING.to_owned())));
        assert_eq!(
            [
                observe(None, idle.clone()),
                observe(None, Change::SubagentStarted("s1".to_owned())),
                observe(Some("s1"), idle.clone()),
                observe(
                    None,
                    Change::Doing(doing(ActivityValue::Working, Some("own")))
                ),
                observe(None, idle),
                observe(None, Change::SubagentStopped("s1".to_owned())),
            ],
            [
                Some((ActivityValue::Idle, None)),
                running.clone(),
                running,
                Some((ActivityValue::Working, Some("own".to_owned()))),
                Some((ActivityValue::Working, Some(SUBAGENT_RUNNING.to_owned()))),
                Some((ActivityValue::Idle, None)),
            ]
        );
    }

    #[test]
    fn holds_the_agent_on_an_approval_any_subagent_asks_until_it_stops() {
        let mut tracker = Tracker::default();
        let asks = Change::Doing(doing(ActivityValue::NeedsApproval, None));
        let working = Change::Doing(doing(ActivityValue::Working, None));
        let mut observe = |subagent: Option<&str>, change| {
            value_of(tracker.observe(&agent(), subagent, false, change))
        };
        assert_eq!(
            [
                observe(Some("s1"), asks),
                observe(None, working),
                observe(None, Change::SubagentStopped("s1".to_owned())),
            ],
            [
                Some((ActivityValue::NeedsApproval, None)),
                Some((ActivityValue::NeedsApproval, None)),
                Some((ActivityValue::Working, None)),
            ]
        );
    }

    #[test]
    fn forgets_the_subagents_of_a_session_that_started_over() {
        let mut tracker = Tracker::default();
        tracker.observe(
            &agent(),
            None,
            false,
            Change::SubagentStarted("s1".to_owned()),
        );
        tracker.session_started(&agent());
        let idle = Change::Doing(doing(ActivityValue::Idle, None));
        assert_eq!(
            value_of(tracker.observe(&agent(), None, false, idle)),
            Some((ActivityValue::Idle, None))
        );
    }

    #[test]
    fn says_nothing_of_an_agent_only_a_stopped_subagent_spoke_for() {
        let mut tracker = Tracker::default();
        let stopped = Change::SubagentStopped("s1".to_owned());
        assert_eq!(tracker.observe(&agent(), Some("s1"), false, stopped), None);
    }

    fn restarted() -> (ActivityValue, Option<String>) {
        (ActivityValue::Unknown, Some(RESTARTED.to_owned()))
    }

    #[test]
    fn passes_over_a_waiters_word_on_an_agent_the_daemon_restarted_under_until_its_session_vouches()
    {
        let mut tracker = Tracker::default();
        tracker.restarted(&agent(), ActivityValue::Unknown);
        let idle = || Change::Doing(doing(ActivityValue::Idle, None));
        let working = || Change::Doing(doing(ActivityValue::Working, None));
        let mut observe = |subagent: Option<&str>, waiter, change| {
            value_of(tracker.observe(&agent(), subagent, waiter, change))
        };
        let running = Some((ActivityValue::Working, Some(SUBAGENT_RUNNING.to_owned())));
        assert_eq!(
            [
                observe(None, true, idle()),
                // A subagent's word counts, but doesn't vouch for the agent's own session.
                observe(Some("s1"), false, working()),
                observe(None, false, Change::SubagentStopped("s1".to_owned())),
                observe(None, true, idle()),
                observe(None, false, working()),
                observe(None, true, idle()),
            ],
            [
                None,
                running,
                Some(restarted()),
                None,
                Some((ActivityValue::Working, None)),
                Some((ActivityValue::Idle, None)),
            ]
        );
    }

    #[test]
    fn passes_over_a_waiters_word_on_a_restarted_agent_whose_session_started_over() {
        let mut tracker = Tracker::default();
        tracker.restarted(&agent(), ActivityValue::Unknown);
        tracker.session_started(&agent());
        let idle = Change::Doing(doing(ActivityValue::Idle, None));
        assert_eq!(tracker.observe(&agent(), None, true, idle), None);
    }

    #[test]
    fn reads_a_restarted_agent_working_while_a_subagent_runs_and_unknown_once_it_stops() {
        let mut tracker = Tracker::default();
        tracker.restarted(&agent(), ActivityValue::Unknown);
        let mut observe = |change| value_of(tracker.observe(&agent(), None, false, change));
        assert_eq!(
            [
                observe(Change::SubagentStarted("s1".to_owned())),
                observe(Change::SubagentStopped("s1".to_owned())),
            ],
            [
                Some((ActivityValue::Working, Some(SUBAGENT_RUNNING.to_owned()))),
                Some(restarted()),
            ]
        );
    }

    #[test]
    fn takes_a_waiters_word_on_a_replaced_agent_and_forgets_all_the_last_process_did() {
        let mut tracker = Tracker::default();
        tracker.restarted(&agent(), ActivityValue::Unknown);
        tracker.observe(
            &agent(),
            None,
            false,
            Change::SubagentStarted("s1".to_owned()),
        );
        tracker.replaced(&agent());
        let other = Change::SubagentStopped("s2".to_owned());
        let after = value_of(tracker.observe(&agent(), None, false, other));
        let idle = Change::Doing(doing(ActivityValue::Idle, None));
        let waited = value_of(tracker.observe(&agent(), None, true, idle));
        assert_eq!((after, waited), (None, Some((ActivityValue::Idle, None))));
    }
}
