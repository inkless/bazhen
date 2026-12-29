//! What an agent is doing, from its own session and its subagents together.

use std::collections::{BTreeMap, HashMap};

use bazhen_harness::HarnessActivity;
use bazhen_protocol::agents::{ActivityValue, Background};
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

/// A subagent at work.
#[derive(Debug)]
struct Open {
    doing: HarnessActivity,
    /// Whether a hook told of its start, so that one tells of its end too. Claude Code tells of
    /// neither for the subagent it reads web pages with, only of its tool calls.
    started: bool,
}

/// An agent's subagents.
#[derive(Debug, Default)]
struct Subagents {
    open: BTreeMap<String, Open>,
    /// Those over since the turn before the agent's last ended, each with whether its own end told
    /// of it since that last one. A hook of its tool call may come after that.
    over: BTreeMap<String, bool>,
}

impl Subagents {
    fn start(&mut self, id: String) {
        self.over.remove(&id);
        let doing = doing(ActivityValue::Working, None);
        let started = true;
        self.open.insert(id, Open { doing, started });
    }

    fn stop(&mut self, id: String) {
        self.open.remove(&id);
        self.over.insert(id, true);
    }

    /// Takes what a hook of `id`'s own says it does: one that is over is at work again only when it
    /// asks for something, not for a tool call whose hook came late.
    fn does(&mut self, id: &str, doing: HarnessActivity) {
        if doing.value == ActivityValue::Working && self.over.contains_key(id) {
            return;
        }
        self.over.remove(id);
        let started = self.open.get(id).is_some_and(|open| open.started);
        self.open.insert(id.to_owned(), Open { doing, started });
    }

    /// Takes the end of a turn that leaves `running` at work. One it doesn't name is over, but
    /// where `others` may be at work too, for one whose end a hook will tell. One it names whose end
    /// has overtaken it stays over.
    fn turn_over(&mut self, running: &[String], others: bool) {
        self.over.retain(|_, stopped| *stopped);
        let left =
            |id: &String, open: &mut Open| !(running.contains(id) || (others && open.started));
        let closed: Vec<String> = self.open.extract_if(.., left).map(|(id, _)| id).collect();
        for id in running {
            if !self.open.contains_key(id) && !self.over.contains_key(id) {
                let doing = doing(ActivityValue::Working, None);
                let started = false;
                self.open.insert(id.clone(), Open { doing, started });
            }
        }
        self.over.values_mut().for_each(|stopped| *stopped = false);
        self.over.extend(closed.into_iter().map(|id| (id, false)));
    }
}

/// What each agent's own session last said it was doing, and its subagents.
#[derive(Debug, Default)]
pub(crate) struct Tracker {
    main: HashMap<AgentId, HarnessActivity>,
    subagents: HashMap<AgentId, Subagents>,
    /// Agents the daemon started under, each with what it was marked doing then, which a waiter
    /// can't vouch for: a waiter outlives the restart by reporting again what it first did, a
    /// session's start or a turn's end from before it, which says nothing of now. Until another
    /// of the agent's own hooks says what it is doing, its mark stands and its waiters' word is
    /// passed over.
    kept: HashMap<AgentId, ActivityValue>,
    /// What each agent's session last said it has in the background. Held here alone, as a command
    /// in it may hold a secret.
    background: HashMap<AgentId, Background>,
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
        let subagents = self.subagents.entry(agent.clone()).or_default();
        match (change, subagent) {
            (Change::SubagentStarted(id), _) => subagents.start(id),
            (Change::SubagentStopped(id), _) => subagents.stop(id),
            (Change::Doing(doing), Some(subagent)) => subagents.does(subagent, doing),
            (Change::Doing(doing), None) => {
                self.main.insert(agent.clone(), doing);
            }
        }
        self.effective(agent)
    }

    /// A turn of the agent's own ended while its subagents `running` still work, and maybe `others`:
    /// what its harness says of them then stands over what their own hooks told, which may leave
    /// out an end.
    pub(crate) fn turn_over(&mut self, agent: &AgentId, running: &[String], others: bool) {
        let subagents = self.subagents.entry(agent.clone()).or_default();
        subagents.turn_over(running, others);
    }

    /// `agent`'s harness `said` what it has in the background. A `waiter` says it at
    /// the end of the turn it runs for, beside that end's own report, and again to a daemon that
    /// has started since: its word counts only while there is no other, and doesn't say when that
    /// turn ended.
    pub(crate) fn has_in_background(
        &mut self,
        agent: &AgentId,
        mut said: Background,
        waiter: bool,
    ) {
        if waiter && self.background.contains_key(agent) {
            return;
        }
        if waiter {
            said.as_of = None;
        }
        self.background.insert(agent.clone(), said);
    }

    /// Those of what `agent` has in the background that `ids` name have ended.
    pub(crate) fn background_over(&mut self, agent: &AgentId, ids: &[String]) {
        if let Some(background) = self.background.get_mut(agent) {
            background.items.retain(|item| !ids.contains(&item.id));
        }
    }

    /// What `agent` has in the background; none for nothing, or while nothing has said.
    pub(crate) fn background(&self, agent: &AgentId) -> Option<Background> {
        let background = self.background.get(agent)?;
        (!background.items.is_empty()).then(|| background.clone())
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
        self.background.remove(agent);
    }

    /// A request for approval anywhere holds the agent; else its own session working, else any
    /// subagent working, else what its own session last said, else what a restart marked it.
    fn effective(&self, agent: &AgentId) -> Option<Doing> {
        let main = self.main.get(agent);
        let open = self.subagents.get(agent).map(|subagents| &subagents.open);
        let asks = |d: &HarnessActivity| d.value == ActivityValue::NeedsApproval;
        if main.is_some_and(asks) || open.is_some_and(|open| open.values().any(|o| asks(&o.doing)))
        {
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
    use bazhen_protocol::agents::{BackgroundItem, BackgroundKind};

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

    /// What a turn that ended `now` leaves in the background.
    fn left(ids: &[&str], now: &str) -> Background {
        let item = |id: &&str| BackgroundItem {
            id: (*id).to_owned(),
            kind: BackgroundKind::Shell,
            title: None,
            command: None,
            next_at: None,
            repeats: false,
        };
        Background {
            items: ids.iter().map(item).collect(),
            as_of: Some(now.to_owned()),
            live: false,
        }
    }

    /// What the agent has in the background by its ids, and when its harness said so.
    fn held(tracker: &Tracker) -> Option<(Vec<String>, Option<String>)> {
        let held = tracker.background(&agent())?;
        Some((
            held.items.into_iter().map(|item| item.id).collect(),
            held.as_of,
        ))
    }

    fn said(ids: &[&str], as_of: Option<&str>) -> (Vec<String>, Option<String>) {
        let ids = ids.iter().map(|id| (*id).to_owned()).collect();
        (ids, as_of.map(str::to_owned))
    }

    #[test]
    fn takes_a_waiters_list_of_what_is_in_the_background_only_while_no_turns_end_has_given_one() {
        let mut tracker = Tracker::default();
        let agent = agent();
        tracker.restarted(&agent, ActivityValue::Idle);
        let mut after = |ids: &[&str], waiter, now: &str| {
            tracker.has_in_background(&agent, left(ids, now), waiter);
            held(&tracker)
        };
        assert_eq!(
            [
                after(&["b1"], true, "t1"),
                after(&["b1", "b2"], false, "t2"),
                after(&["b1"], true, "t3"),
                // An end that leaves nothing is a word too, which a waiter's older one doesn't undo.
                after(&[], false, "t4"),
                after(&["b1"], true, "t5"),
            ],
            [
                Some(said(&["b1"], None)),
                Some(said(&["b1", "b2"], Some("t2"))),
                Some(said(&["b1", "b2"], Some("t2"))),
                None,
                None,
            ]
        );
    }

    #[test]
    fn drops_what_has_ended_from_the_background_keeps_the_rest_past_a_clear_and_none_past_a_respawn()
     {
        let mut tracker = Tracker::default();
        let agent = agent();
        tracker.background_over(&agent, &["b1".to_owned()]);
        let unsaid = held(&tracker);
        tracker.has_in_background(&agent, left(&["b1", "b2"], "t1"), false);
        tracker.background_over(&agent, &["b1".to_owned(), "b9".to_owned()]);
        let ended = held(&tracker);
        tracker.session_started(&agent);
        let cleared = held(&tracker);
        tracker.replaced(&agent);
        assert_eq!(
            [unsaid, ended, cleared, held(&tracker)],
            [
                None,
                Some(said(&["b2"], Some("t1"))),
                Some(said(&["b2"], Some("t1"))),
                None
            ]
        );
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
