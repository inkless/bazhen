//! Whether an agent has gone quiet: in the middle of its work, with nothing of its own running
//! and nobody to wait for, and no new step for a while. In doubt it hasn't: a false alarm costs
//! more trust than a late one.
//!
//! Each step is kept in memory as it comes. One task sleeps until an agent's last step is old
//! enough, and only then reads what the agent is doing and its usage limits, in the job on the
//! store's writer that opens the item. A step is kept before the item is closed, so one that comes
//! as the item opens is either seen by that job or closes the item after it.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex as StdMutex, MutexGuard, PoisonError};
use std::time::Duration;

use bazhen_core::cost::Spend;
use bazhen_harness::{Keyed, Observed, ServerId};
use bazhen_protocol::agents::{ActivityValue, Usage};
use bazhen_protocol::ids::AgentId;
use bazhen_store::AppendError;
use jiff::Timestamp;
use tokio::sync::Notify;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::limits::reset_of;
use super::{Passes, Source, write};
use crate::readiness::sleep_until;
use crate::routes::Shared;

/// What is known of an agent, as far as its going quiet turns on it.
#[derive(Debug, Clone, Copy)]
struct Standing {
    /// What it is doing, its subagents included.
    doing: Option<ActivityValue>,
    /// Whether a tool call or a subagent of its is still open.
    running: bool,
    /// When its last step came, none since its harness could last report one.
    stepped: Option<Instant>,
    /// When the latest usage limit it has used up resets, none while none is.
    resets: Option<Instant>,
}

/// When the agent will have gone quiet if nothing more is heard of it, `after` its last step or
/// the reset it waits for; none while its silence says nothing.
fn quiet_at(standing: &Standing, after: Duration) -> Option<Instant> {
    if standing.doing != Some(ActivityValue::Working) || standing.running {
        return None;
    }
    let stepped = standing.stepped?;
    standing
        .resets
        .map_or(stepped, |resets| resets.max(stepped))
        .checked_add(after)
}

/// The most open calls kept of one caller. One with more is taken to have a call open until its
/// turn ends.
const CALLS_KEPT: usize = 256;

/// The calls a session or one of its subagents has open.
#[derive(Debug, Default)]
struct Calls {
    open: HashSet<String>,
    /// Whether one may be open that isn't kept, so its end can't be told.
    lost: bool,
}

/// One thing heard of an agent that its going quiet turns on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Heard<'a> {
    /// A step that opens and ends nothing.
    Step,
    CallStarted(&'a str),
    CallEnded(&'a str),
    /// Its turn is over, or another began: no call of the one before is still open.
    Turn,
    SubagentStarted(&'a str),
    /// Its subagent is over, with every call it had open.
    SubagentOver(&'a str),
    /// Its session started over.
    Session,
}

/// What `fact` says that an agent's going quiet turns on; none for one that is no step of its.
fn heard_in(fact: &Observed) -> Option<Heard<'_>> {
    Some(match fact {
        Observed::ToolStarted { use_id: id, .. } | Observed::RunStarted { id } => {
            Heard::CallStarted(id)
        }
        Observed::ToolSettled { use_id: id } | Observed::RunEnded { id } => Heard::CallEnded(id),
        Observed::PromptStarted { .. }
        | Observed::TurnStarted
        | Observed::TurnEnded { .. }
        | Observed::TurnFailed { .. }
        | Observed::TurnOver => Heard::Turn,
        Observed::SubagentStarted { id } => Heard::SubagentStarted(id),
        Observed::SubagentStopped { id } | Observed::SubagentOver { id } => Heard::SubagentOver(id),
        Observed::SessionStarted { compacted: false } => Heard::Session,
        Observed::SessionStarted { compacted: true }
        | Observed::Activity(_)
        | Observed::Compacted { .. }
        | Observed::ApprovalAsked { .. }
        | Observed::QuestionAsked { .. }
        | Observed::ApprovalSettled { .. } => Heard::Step,
        _ => return None,
    })
}

/// What an agent has done since its harness could last report it, as far as its going quiet turns
/// on it.
#[derive(Debug)]
struct Watch {
    stepped: Option<Instant>,
    /// By subagent, none for the agent's own session. A subagent is kept while it is open.
    calls: HashMap<Option<String>, Calls>,
}

/// An agent may have been in the middle of a call when it was first heard of, so it is taken to
/// have one open until its turn ends.
impl Default for Watch {
    fn default() -> Self {
        let unheard = Calls {
            open: HashSet::new(),
            lost: true,
        };
        Self {
            stepped: None,
            calls: HashMap::from([(None, unheard)]),
        }
    }
}

impl Watch {
    /// Takes what was heard at `now` from `subagent`, or with none from the agent's own session.
    fn heard(&mut self, subagent: Option<&str>, heard: Heard<'_>, now: Instant) {
        self.stepped = Some(now);
        let caller = subagent.map(str::to_owned);
        // One heard of only now, as after a restart, is open all the same.
        if caller.is_some() && !matches!(heard, Heard::SubagentOver(_)) {
            self.calls.entry(caller.clone()).or_default();
        }
        match heard {
            Heard::Step => {}
            Heard::CallStarted(id) => {
                let calls = self.calls.entry(caller).or_default();
                if calls.open.len() < CALLS_KEPT {
                    calls.open.insert(id.to_owned());
                } else {
                    calls.lost = true;
                }
            }
            Heard::CallEnded(id) => {
                if let Some(calls) = self.calls.get_mut(&caller) {
                    calls.open.remove(id);
                }
            }
            Heard::Turn => {
                if let Some(calls) = self.calls.get_mut(&caller) {
                    *calls = Calls::default();
                }
            }
            Heard::SubagentStarted(id) => {
                self.calls.entry(Some(id.to_owned())).or_default();
            }
            Heard::SubagentOver(id) => {
                self.calls.remove(&Some(id.to_owned()));
            }
            Heard::Session => self.calls.clear(),
        }
    }

    /// Whether a call or a subagent is open, or may be.
    fn running(&self) -> bool {
        self.calls
            .iter()
            .any(|(caller, calls)| caller.is_some() || calls.lost || !calls.open.is_empty())
    }
}

/// An agent watched.
#[derive(Debug, Default)]
struct Watched {
    watch: Watch,
    /// The server that tells of it, none for one whose hooks do.
    served: Option<ServerId>,
    spent: Option<Spend>,
    /// What the time until it is looked at counts from; none once it was, until its next step.
    since: Option<Instant>,
    /// Whether an item that says it has gone quiet may be open.
    told: bool,
}

impl Watched {
    /// What it runs isn't known any more: it isn't looked at until its next step.
    fn unheard(&mut self) {
        self.watch = Watch::default();
        self.since = None;
    }
}

/// Every agent watched since the daemon started.
#[derive(Debug, Default)]
pub(crate) struct Watches {
    agents: StdMutex<HashMap<AgentId, Watched>>,
    /// Wakes the task that looks at them when one that was not to be looked at is.
    armed: Notify,
}

impl Watches {
    fn agents(&self) -> MutexGuard<'_, HashMap<AgentId, Watched>> {
        self.agents.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Keeps a step of `agent`'s, and answers whether an item that says it has gone quiet may be
    /// open, for the caller to close.
    fn heard(
        &self,
        agent: &AgentId,
        served: Option<&ServerId>,
        (subagent, heard): (Option<&str>, Heard<'_>),
        now: Instant,
    ) -> bool {
        let mut agents = self.agents();
        let watched = agents.entry(agent.clone()).or_default();
        watched.watch.heard(subagent, heard, now);
        if watched.served.as_ref() != served {
            watched.served = served.cloned();
        }
        if watched.since.replace(now).is_none() {
            self.armed.notify_one();
        }
        std::mem::take(&mut watched.told)
    }

    /// Whether `agent` has spent more, or less, than it last said: its model answered since.
    fn spent(&self, agent: &AgentId, total: &Spend) -> bool {
        let mut agents = self.agents();
        let watched = agents.entry(agent.clone()).or_default();
        watched
            .spent
            .replace(*total)
            .is_some_and(|before| before != *total)
    }

    /// `server` went, with every turn it ran: none of its agents can take a step until it is back.
    pub(crate) fn unserved(&self, server: &ServerId) {
        for watched in self.agents().values_mut() {
            if watched.served.as_ref() == Some(server) {
                watched.unheard();
            }
        }
    }

    /// `agent` is on another session now, which may be in the middle of a turn: what it did on the
    /// last one says nothing of it.
    pub(crate) fn moved(&self, agent: &AgentId) {
        if let Some(watched) = self.agents().get_mut(agent) {
            watched.unheard();
        }
    }

    pub(super) fn forget(&self, agent: &AgentId) {
        self.agents().remove(agent);
    }

    /// An item that says `agent` has gone quiet may be open: its next step closes it.
    fn told(&self, agent: &AgentId) {
        self.agents().entry(agent.clone()).or_default().told = true;
    }

    /// `agent` couldn't be looked at: its time counts again from `now`, unless it has stepped.
    fn look_again(&self, agent: &AgentId, now: Instant) {
        if let Some(watched) = self.agents().get_mut(agent) {
            watched.since.get_or_insert(now);
        }
    }

    fn next(&self, after: Duration) -> Option<Instant> {
        let agents = self.agents();
        let since = agents.values().filter_map(|watched| watched.since).min();
        since.and_then(|since| since.checked_add(after))
    }

    /// Takes the agents whose time has come at `now`.
    fn due(&self, after: Duration, now: Instant) -> Vec<AgentId> {
        self.agents()
            .iter_mut()
            .filter_map(|(agent, watched)| {
                let due = watched.since?.checked_add(after)?;
                (due <= now).then(|| {
                    watched.since = None;
                    agent.clone()
                })
            })
            .collect()
    }

    /// Whether `agent`, whose time had come, has gone quiet at `now`, `doing` what the store says
    /// with its used-up limits reset at `resets`. One that waits for a reset is looked at again.
    fn judge(
        &self,
        agent: &AgentId,
        (doing, resets): (Option<ActivityValue>, Option<Instant>),
        after: Duration,
        now: Instant,
    ) -> bool {
        let mut agents = self.agents();
        // One with a time to come has stepped since.
        let Some(watched) = agents.get_mut(agent).filter(|w| w.since.is_none()) else {
            return false;
        };
        let standing = Standing {
            doing,
            running: watched.watch.running(),
            stepped: watched.watch.stepped,
            resets,
        };
        let Some(at) = quiet_at(&standing, after) else {
            return false;
        };
        if at > now {
            watched.since = at.checked_sub(after);
            return false;
        }
        watched.told = true;
        true
    }
}

/// When the latest used-up limit of `usage` resets, one that did within `after` before `now` among
/// them, as the time until its agent has gone quiet counts from it; `now` is `at` on the clock.
fn reset_at(
    usage: Option<&Usage>,
    after: Duration,
    (now, at): (Instant, Timestamp),
) -> Option<Instant> {
    let (from, since) = (now.checked_sub(after)?, at.checked_sub(after).ok()?);
    let resets: Timestamp = reset_of(usage, since)?.parse().ok()?;
    from.checked_add(Duration::try_from(since.duration_until(resets)).ok()?)
}

/// What the item says of an agent quiet for `after`.
fn summary(after: Duration) -> String {
    let minutes = after.as_secs().div_ceil(60);
    format!("May have stopped: no new step for {minutes} min.")
}

impl super::Hooks {
    /// Takes each step of `agent`'s that `observed` tells of, from `source`: what its hooks say of
    /// its own session, a subagent's among it, and all that its server says.
    pub(super) async fn steps_in(
        &self,
        shared: &Shared,
        agent: &AgentId,
        source: Source<'_>,
        (passes, subagent): (Passes, Option<&str>),
        observed: &[Keyed],
    ) {
        // A waiter that outlived the last daemon repeats what it said before it: no step of now.
        let repeats = source.waiter() && self.tracker().unvouched(agent);
        if repeats || !(passes.in_session || source.server().is_some()) {
            return;
        }
        for keyed in observed.iter().filter(|keyed| passes.passes(keyed.gate)) {
            let heard = match &keyed.fact {
                Observed::Usage {
                    spent: Some(spent), ..
                } if self.quiet.spent(agent, &spent.total) => Some(Heard::Step),
                fact => heard_in(fact),
            };
            if let Some(heard) = heard {
                self.stepped(shared, agent, source.server(), (subagent, heard))
                    .await;
            }
        }
    }

    /// `agent` took a step, as `heard` from its own session or a subagent of it, by its hooks or
    /// by the server `served`: an item that says it has gone quiet is closed.
    pub(crate) async fn stepped(
        &self,
        shared: &Shared,
        agent: &AgentId,
        served: Option<&ServerId>,
        heard: (Option<&str>, Heard<'_>),
    ) {
        if !self.quiet.heard(agent, served, heard, Instant::now()) {
            return;
        }
        let id = agent.clone();
        if let Err(why) = write(&shared.store, move |w| w.went_on(&id)).await {
            self.quiet.told(agent);
            tracing::warn!("bazhen: the item saying agent {agent} has gone quiet stays: {why}");
        }
    }
}

/// Tells the human of each agent that has gone quiet, once `after` has passed since its last
/// step, until `stop`.
pub(crate) async fn follow(shared: Shared, after: Duration, stop: CancellationToken) {
    let watches = Arc::clone(&shared.hooks.quiet);
    loop {
        tokio::select! {
            biased;
            () = stop.cancelled() => return,
            () = sleep_until(watches.next(after)) => look_at_due(&shared, &watches, after).await,
            () = watches.armed.notified() => {}
        }
    }
}

/// Has every item now open that says an agent has gone quiet closed by that agent's next step, one
/// opened by the daemon before this one or again by the human among them.
pub(crate) async fn take_over(shared: &Shared) {
    let open = shared.store.run(|store| store.reads().quiet_agents()).await;
    match open.map_err(|err| err.to_string()) {
        Ok(Ok(agents)) => {
            for agent in agents {
                shared.hooks.quiet.told(&agent);
            }
        }
        Ok(Err(err)) => tracing::warn!("bazhen: the agents gone quiet can't be read: {err}"),
        Err(err) => tracing::warn!("bazhen: the agents gone quiet can't be read: {err}"),
    }
}

/// Looks at each agent whose last step is `after` old by now.
async fn look_at_due(shared: &Shared, watches: &Arc<Watches>, after: Duration) {
    for agent in watches.due(after, Instant::now()) {
        look(shared, watches, &agent, after).await;
    }
}

/// Opens the item for `agent`, whose time has come, if it has gone quiet.
async fn look(shared: &Shared, watches: &Arc<Watches>, agent: &AgentId, after: Duration) {
    let (now, at) = (Instant::now(), Timestamp::now());
    let (id, judged) = (agent.clone(), Arc::clone(watches));
    let told = write(&shared.store, move |w| -> Result<(), AppendError> {
        let doing = w.reads().latest_activity(id.as_str())?.map(|a| a.value);
        let usage = w.reads().agent_usage(id.as_str())?;
        let resets = reset_at(usage.as_ref(), after, (now, at));
        if judged.judge(&id, (doing, resets), after, now) {
            w.went_quiet(&id, &summary(after))?;
        }
        Ok(())
    })
    .await;
    if let Err(why) = told {
        tracing::warn!(
            "bazhen: the human can't be told whether agent {agent} has gone quiet; trying again \
             in {} s: {why}",
            after.as_secs()
        );
        watches.look_again(agent, now);
    }
}

/// Looks at once at every agent that has stepped since it was last looked at, as if its time had
/// come.
#[cfg(test)]
pub(crate) async fn look_now(shared: &Shared) {
    look_at_due(shared, &shared.hooks.quiet, Duration::ZERO).await;
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const AFTER: Duration = Duration::from_secs(60);

    fn stopped(stepped: Instant) -> Standing {
        Standing {
            doing: Some(ActivityValue::Working),
            running: false,
            stepped: Some(stepped),
            resets: None,
        }
    }

    #[test]
    fn has_a_working_agent_with_nothing_running_go_quiet_a_while_after_its_last_step() {
        let stepped = Instant::now();
        assert_eq!(quiet_at(&stopped(stepped), AFTER), Some(stepped + AFTER));
    }

    #[test]
    fn never_has_an_agent_go_quiet_whose_silence_has_another_reason() {
        let agent = stopped(Instant::now());
        let other = [
            ActivityValue::Idle,
            ActivityValue::Done,
            ActivityValue::NeedsApproval,
            ActivityValue::WaitingInput,
            ActivityValue::Limited,
            ActivityValue::Failed,
            ActivityValue::Unknown,
        ]
        .map(|doing| Standing {
            doing: Some(doing),
            ..agent
        });
        let silent = [
            Standing {
                doing: None,
                ..agent
            },
            Standing {
                running: true,
                ..agent
            },
            Standing {
                stepped: None,
                ..agent
            },
        ];
        let due: Vec<Standing> = other
            .into_iter()
            .chain(silent)
            .filter(|standing| quiet_at(standing, AFTER).is_some())
            .collect();
        assert!(due.is_empty(), "gone quiet: {due:?}");
    }

    #[test]
    fn counts_from_the_reset_of_a_used_up_limit_only_when_it_comes_after_the_last_step() {
        let stepped = Instant::now() + AFTER;
        let resetting = |resets| Standing {
            resets: Some(resets),
            ..stopped(stepped)
        };
        let (before, later) = (stepped - AFTER, stepped + AFTER * 5);
        assert_eq!(
            [before, later].map(|resets| quiet_at(&resetting(resets), AFTER)),
            [Some(stepped + AFTER), Some(later + AFTER)]
        );
    }

    /// Whether a call is open after each of `heard`, in order.
    fn running_after(heard: &[(Option<&str>, Heard<'_>)]) -> Vec<bool> {
        let mut watch = Watch::default();
        watch.heard(None, Heard::Session, Instant::now());
        heard
            .iter()
            .map(|(subagent, heard)| {
                watch.heard(*subagent, *heard, Instant::now());
                watch.running()
            })
            .collect()
    }

    #[test]
    fn takes_everything_heard_of_an_agent_as_its_latest_step() {
        let start = Instant::now();
        let heard = [
            Heard::Step,
            Heard::CallStarted("a"),
            Heard::CallEnded("a"),
            Heard::Turn,
            Heard::SubagentOver("s"),
            Heard::Session,
        ];
        let mut watch = Watch::default();
        let mut stepped = vec![watch.stepped];
        let mut expected = vec![None];
        for (n, heard) in (1_u32..).zip(heard) {
            let now = start + AFTER * n;
            watch.heard(None, heard, now);
            stepped.push(watch.stepped);
            expected.push(Some(now));
        }
        assert_eq!(stepped, expected);
    }

    #[test]
    fn has_a_call_open_until_the_last_of_those_beside_each_other_ends() {
        assert_eq!(
            running_after(&[
                (None, Heard::CallStarted("a")),
                (None, Heard::CallStarted("b")),
                (None, Heard::CallEnded("a")),
                (None, Heard::Step),
                (None, Heard::CallEnded("b")),
            ]),
            [true, true, true, true, false]
        );
    }

    #[test]
    fn ends_with_a_turn_only_the_calls_of_the_session_or_subagent_it_was() {
        assert_eq!(
            running_after(&[
                (None, Heard::CallStarted("own")),
                (Some("s"), Heard::CallStarted("its")),
                (None, Heard::Turn),
                (None, Heard::SubagentOver("other")),
                (None, Heard::SubagentOver("s")),
            ]),
            [true, true, true, true, false]
        );
    }

    #[test]
    fn has_a_subagent_open_until_it_is_over_whatever_calls_it_has() {
        assert_eq!(
            running_after(&[
                (None, Heard::SubagentStarted("s")),
                (Some("s"), Heard::CallStarted("its")),
                (Some("s"), Heard::CallEnded("its")),
                (None, Heard::Turn),
                (None, Heard::SubagentOver("s")),
            ]),
            [true, true, true, true, false]
        );
    }

    #[test]
    fn takes_an_agent_first_heard_of_in_a_turn_to_have_a_call_open_until_it_ends() {
        let mut watch = Watch::default();
        let running = [Heard::Step, Heard::CallEnded("a"), Heard::Turn].map(|heard| {
            watch.heard(None, heard, Instant::now());
            watch.running()
        });
        assert_eq!(running, [true, true, false]);
    }

    #[test]
    fn has_a_subagent_open_that_is_first_heard_of_at_the_end_of_one_of_its_calls() {
        assert_eq!(
            running_after(&[
                (Some("s"), Heard::CallEnded("its")),
                (None, Heard::Turn),
                (Some("s"), Heard::SubagentOver("s")),
            ]),
            [true, true, false]
        );
    }

    #[test]
    fn finds_the_reset_of_a_used_up_limit_that_came_since_the_last_step_could_have() {
        let (now, at) = (Instant::now(), Timestamp::now());
        let second = Duration::from_secs(1);
        let found = [at - second, at + second, at - AFTER - second].map(|resets| {
            let limit = json!({
                "window": "five_hour", "usedPercent": 100, "resetsAt": resets.to_string(),
            });
            let usage: Usage = serde_json::from_value(json!({ "limits": [limit] })).unwrap();
            reset_at(Some(&usage), AFTER, (now, at))
        });
        assert_eq!(found, [Some(now - second), Some(now + second), None]);
    }

    #[test]
    fn has_no_call_open_in_a_session_that_started_over() {
        assert_eq!(
            running_after(&[
                (None, Heard::CallStarted("own")),
                (Some("s"), Heard::CallStarted("its")),
                (None, Heard::Session),
            ]),
            [true, true, false]
        );
    }

    #[test]
    fn takes_a_call_too_many_to_keep_as_open_until_its_turn_ends() {
        let mut watch = Watch::default();
        let names: Vec<String> = (0..=CALLS_KEPT).map(|n| n.to_string()).collect();
        for name in &names {
            watch.heard(None, Heard::CallStarted(name), Instant::now());
        }
        for name in &names {
            watch.heard(None, Heard::CallEnded(name), Instant::now());
        }
        let after_all_ended = watch.running();
        watch.heard(None, Heard::Turn, Instant::now());
        assert_eq!((after_all_ended, watch.running()), (true, false));
    }
}
