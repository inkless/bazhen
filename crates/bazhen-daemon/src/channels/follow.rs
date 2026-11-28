//! Following a running agent's TUI as it moves between its harness's sessions, for a harness whose
//! TUI says in its terminal's title which session it shows ([`ReadySource::Title`]). The runtime
//! tells a watched terminal's title may have changed ([`crate::titles`]); the clock reads it, and
//! on a title naming another session asks the harness's server to follow it there
//! ([`Session::follow`]), under the channel's lock, then binds the agent to that session. While a
//! move waits the agent's mail is held; once it settles, moved or not, its queued mail goes.
//!
//! One follow at a time for each agent: a change told while one runs has one more follow, which
//! reads the title as it is then.
//!
//! [`ReadySource::Title`]: bazhen_harness::ReadySource::Title
//! [`Session::follow`]: bazhen_harness::Session::follow

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex as StdMutex, MutexGuard, PoisonError};
use std::time::Duration;

use bazhen_harness::{Followed, IngestContext, Observed, Report, SessionRef, UNTRACKED};
use bazhen_protocol::agents::{
    Activity, ActivitySource, ActivityValue, AgentState, ExternalRef, HarnessId,
};
use bazhen_protocol::ids::{AgentId, TerminalId};
use bazhen_protocol::shells::TerminalState;
use bazhen_store::{AgentTerminal, AppendError};
use tokio::sync::Notify;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use crate::routes::Shared;
use crate::terminals::{Recorded, TerminalError};

/// The wait before a follow that can't find its session yet tries again.
const FIRST: Duration = Duration::from_millis(500);

/// The longest wait between tries: it doubles up to this.
const MOST: Duration = Duration::from_secs(5);

/// How long a move is tried before it is given up, the agent left where it was.
const GIVE_UP: Duration = Duration::from_secs(600);

/// A running agent's terminal, as its follow reads it: its process at `generation`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Watched {
    harness: HarnessId,
    terminal: TerminalId,
    generation: u64,
}

/// One agent's follows.
#[derive(Debug)]
struct Follow {
    watched: Watched,
    /// A follow of it runs.
    running: bool,
    /// The title changed while it ran: it follows once more.
    again: bool,
    /// Its title names another session than the one it is bound to, and the move hasn't settled:
    /// its mail is held.
    moving: bool,
    /// What its title named, while the move waits on it.
    candidate: Option<String>,
    /// Its title named another than the move waited on: the move is a new one, with a give-up time
    /// of its own.
    restarted: bool,
    /// Wakes a follow waiting to try again.
    wake: Arc<Notify>,
}

#[derive(Debug, Default)]
struct State {
    follows: HashMap<AgentId, Follow>,
    /// The agents due a follow.
    due: HashSet<AgentId>,
}

/// Every running agent's follows, kept from the daemon's start, so the hold on an agent's mail is
/// read where its mail is pushed.
#[derive(Debug)]
pub(crate) struct Follows {
    state: StdMutex<State>,
    due: Notify,
    /// The wait before a pending follow's first retry: [`FIRST`].
    first: Duration,
    /// How long a move is tried before it is given up: [`GIVE_UP`].
    give_up: Duration,
}

impl Default for Follows {
    fn default() -> Self {
        Self::timed(FIRST, GIVE_UP)
    }
}

impl Follows {
    /// Follows whose pending moves first try again after `first`, and are given up after
    /// `give_up`.
    pub(crate) fn timed(first: Duration, give_up: Duration) -> Self {
        Self {
            state: StdMutex::default(),
            due: Notify::new(),
            first,
            give_up,
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The title of `agent`'s terminal, `terminal`, may have changed, its process at `generation`
    /// and of `harness`: it is followed, once more if a follow runs.
    pub(crate) fn changed(
        &self,
        harness: HarnessId,
        agent: &AgentId,
        terminal: TerminalId,
        generation: u64,
    ) {
        let watched = Watched {
            harness,
            terminal,
            generation,
        };
        let mut state = self.state();
        let follow = state
            .follows
            .entry(agent.clone())
            .or_insert_with(|| Follow {
                watched: watched.clone(),
                running: false,
                again: false,
                moving: false,
                candidate: None,
                restarted: false,
                wake: Arc::default(),
            });
        follow.watched = watched;
        if follow.running {
            follow.again = true;
            follow.wake.notify_one();
            return;
        }
        state.due.insert(agent.clone());
        drop(state);
        self.due.notify_waiters();
    }

    /// Whether `agent`'s mail is held, as its TUI moves between sessions: what a harness is told
    /// as its agent's mail being held.
    pub(crate) fn held(&self, agent: &AgentId) -> bool {
        self.state()
            .follows
            .get(agent)
            .is_some_and(|follow| follow.moving)
    }

    /// `harness`'s server is connected again: each follow waiting to try again tries now.
    pub(crate) fn connected(&self, harness: HarnessId) {
        for follow in self.state().follows.values() {
            if follow.running && follow.watched.harness == harness {
                follow.wake.notify_one();
            }
        }
    }

    /// The agents of `harness` due a follow, each marked as run, once there are any.
    async fn next(&self, harness: HarnessId) -> Vec<AgentId> {
        loop {
            // Enabled before the state is read, so a change told after the read wakes it.
            let mut notified = std::pin::pin!(self.due.notified());
            notified.as_mut().enable();
            {
                let state = &mut *self.state();
                let due: Vec<AgentId> = state
                    .due
                    .iter()
                    .filter(|agent| {
                        state
                            .follows
                            .get(*agent)
                            .is_some_and(|follow| follow.watched.harness == harness)
                    })
                    .cloned()
                    .collect();
                for agent in &due {
                    state.due.remove(agent);
                    if let Some(follow) = state.follows.get_mut(agent) {
                        follow.running = true;
                        follow.again = false;
                    }
                }
                if !due.is_empty() {
                    return due;
                }
            }
            notified.await;
        }
    }

    /// The terminal `agent`'s follow reads, and what wakes it, while it is followed.
    fn watched(&self, agent: &AgentId) -> Option<(Watched, Arc<Notify>)> {
        let state = self.state();
        let follow = state.follows.get(agent)?;
        Some((follow.watched.clone(), Arc::clone(&follow.wake)))
    }

    /// A try begins: whatever changed before now, it reads.
    fn begin(&self, agent: &AgentId) {
        if let Some(follow) = self.state().follows.get_mut(agent) {
            follow.again = false;
        }
    }

    /// Whether the title changed since the try that ends now began.
    fn changed_since(&self, agent: &AgentId) -> bool {
        self.state()
            .follows
            .get(agent)
            .is_some_and(|follow| follow.again)
    }

    /// Holds `agent`'s mail, its move waiting on what its title names, `candidate`: a move of its
    /// own, restarted, if it named another before.
    fn hold(&self, agent: &AgentId, candidate: &str) {
        if let Some(follow) = self.state().follows.get_mut(agent) {
            follow.moving = true;
            if follow.candidate.as_deref() != Some(candidate) {
                follow.restarted = follow.candidate.is_some();
                follow.candidate = Some(candidate.to_owned());
            }
        }
    }

    /// Whether the move restarted, waiting on another title, since this was last asked.
    fn restarted(&self, agent: &AgentId) -> bool {
        self.state()
            .follows
            .get_mut(agent)
            .is_some_and(|follow| std::mem::take(&mut follow.restarted))
    }

    /// The move settled: the mail is let go; whether it was held.
    fn let_go(&self, agent: &AgentId) -> bool {
        self.state().follows.get_mut(agent).is_some_and(|follow| {
            (follow.candidate, follow.restarted) = (None, false);
            std::mem::take(&mut follow.moving)
        })
    }

    /// The follow ends, unless the title changed since its last try began, in the same hold of
    /// the lock a change is told under, so none is lost: whether it ended.
    fn end(&self, agent: &AgentId) -> bool {
        let mut state = self.state();
        let Some(follow) = state.follows.get_mut(agent) else {
            return true;
        };
        if follow.again {
            follow.again = false;
            return false;
        }
        follow.running = false;
        true
    }
}

/// Follows each agent of `harness` as its title comes due, until `stop`, each on the agents'
/// tracker.
pub(super) async fn drive(shared: Shared, harness: HarnessId, stop: CancellationToken) {
    let Some(agents) = shared.agents.clone() else {
        return;
    };
    let follows = Arc::clone(&shared.hooks.follows);
    while let Some(due) = stop.run_until_cancelled(follows.next(harness)).await {
        for agent in due {
            let (shared, stop) = (shared.clone(), stop.clone());
            agents.spawn(async move {
                follow(&shared, &agent, &stop).await;
            });
        }
    }
}

/// What one try at following came to.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Tried {
    /// Nothing waits: the agent is where its title says, or will stay where it was, with the
    /// detail to show of it, none to clear one.
    Settled(Option<&'static str>),
    /// The session its title names can't be found yet, or no connection is up: try again.
    Pending,
}

/// Follows `agent` until its move settles, trying again from [`FIRST`] doubling to [`MOST`]
/// apart, and giving it up after [`GIVE_UP`], each title it waits on with a give-up time of its
/// own: then once more for each change told meanwhile.
async fn follow(shared: &Shared, agent: &AgentId, stop: &CancellationToken) {
    let follows = Arc::clone(&shared.hooks.follows);
    let (mut wait, mut since) = (follows.first, None::<Instant>);
    loop {
        let Some((watched, wake)) = follows.watched(agent) else {
            return;
        };
        follows.begin(agent);
        let tried = match tried(shared, agent, &watched).await {
            Ok(tried) => tried,
            Err(why) => {
                tracing::warn!(
                    "bazhen: agent {}'s move can't be followed yet: {why}",
                    agent.as_str()
                );
                Tried::Pending
            }
        };
        // A title naming another than the move waited on is a move of its own.
        if follows.restarted(agent) {
            (wait, since) = (follows.first, None);
        }
        let settled = match tried {
            Tried::Settled(detail) => Some(detail),
            Tried::Pending if since.is_some_and(|since| since.elapsed() >= follows.give_up) => {
                given_up(shared, agent, &watched, follows.give_up).await;
                Some(Some(UNTRACKED))
            }
            Tried::Pending => None,
        };
        if let Some(detail) = settled {
            settle(shared, agent, detail).await;
            (wait, since) = (follows.first, None);
            if follows.end(agent) {
                return;
            }
            continue;
        }
        since.get_or_insert_with(Instant::now);
        // A change told, or a connection made, while it waits cuts the wait short. A permit left by
        // one told while no follow waited wakes the next wait at once, which then reads the title
        // again, as it would anyway.
        let woken = wake.notified();
        let slept = async {
            tokio::select! {
                () = tokio::time::sleep(wait) => {}
                () = woken => {}
            }
        };
        if stop.run_until_cancelled(slept).await.is_none() {
            return;
        }
        wait = if follows.changed_since(agent) {
            follows.first
        } else {
            (wait * 2).min(MOST)
        };
    }
}

/// Whether the agent is up: running, or starting with its terminal running.
fn up(found: &AgentTerminal) -> bool {
    match found.state {
        AgentState::Running => true,
        AgentState::Starting => found.terminal_state == Some(TerminalState::Running),
        _ => false,
    }
}

/// One try: the agent's title read, and followed where it names another session.
async fn tried(shared: &Shared, agent: &AgentId, watched: &Watched) -> Result<Tried, String> {
    let Some(agents) = &shared.agents else {
        return Ok(Tried::Settled(None));
    };
    let id = agent.clone();
    let (found, binding) = shared
        .store
        .run(move |store| {
            let reads = store.reads();
            Ok::<_, rusqlite::Error>((
                reads.agent_terminal(id.as_str())?,
                reads.agent_binding(id.as_str())?,
            ))
        })
        .await
        .map_err(|err| err.to_string())?
        .map_err(|err| err.to_string())?;
    let (Some(found), Some(binding)) = (found, binding) else {
        return Ok(Tried::Settled(None));
    };
    // Up in the terminal the change was told of, at that process: anything else ends the move.
    let its = found.terminal_id.as_ref() == Some(&watched.terminal)
        && found.generation == Some(watched.generation);
    let is_up = up(&found);
    let Some(locator) = found.locator.filter(|_| is_up && its) else {
        return Ok(Tried::Settled(None));
    };
    let recorded = Recorded {
        terminal_id: watched.terminal.clone(),
        locator,
    };
    let title = match agents.terminals().title(&recorded).await {
        Ok((generation, title)) if generation == watched.generation => title,
        // Set by another process in the terminal: its agent's TUI is gone.
        Ok(_) | Err(TerminalError::Gone(_) | TerminalError::Stale(_)) => {
            return Ok(Tried::Settled(None));
        }
        Err(err) => return Err(err.to_string()),
    };
    let Some(harness) = agents.harnesses().get(watched.harness) else {
        return Ok(Tried::Settled(None));
    };
    let session = binding.session.as_ref().map(|s| SessionRef {
        kind: s.kind,
        id: s.id.clone(),
    });
    let ingested = harness.ingest(
        Report::TerminalTitle { title: &title },
        &IngestContext {
            agent: Some(agent),
            offered: &[],
            session: session.as_ref(),
        },
    );
    let fact = ingested.observed.into_iter().map(|keyed| keyed.fact).next();
    match fact {
        Some(Observed::TitleNames { candidate }) => {
            shared.hooks.follows.hold(agent, &candidate);
            moved(shared, agent, watched, &candidate).await
        }
        // Back on its own session, or the TUI gone.
        Some(_) | None => Ok(Tried::Settled(None)),
    }
}

/// Follows `agent` to the session `candidate` names, under the channel's lock: bound to it, in
/// one write that finds the agent still up where it was told of and on the session it left, and
/// the session held by no other agent. What the follow found is told once that write commits.
async fn moved(
    shared: &Shared,
    agent: &AgentId,
    watched: &Watched,
    candidate: &str,
) -> Result<Tried, String> {
    let Some(channel) = shared
        .agents
        .as_ref()
        .and_then(|agents| agents.channel(watched.harness).ok().flatten())
    else {
        return Ok(Tried::Settled(Some(UNTRACKED)));
    };
    let mut locked = channel.locked().await;
    let Some(bound) = super::read_bound_of(&shared.store, agent).await? else {
        return Ok(Tried::Settled(None));
    };
    // No connection up: the try waits for one, and makes none.
    let Some((session, pickup)) = locked.pickup() else {
        return Ok(Tried::Pending);
    };
    match session.follow(&bound, candidate, &pickup).await {
        Followed::Bound(to, facts) => {
            let from = bound.session.clone();
            if rebound(shared, agent, watched, &from, &to).await? {
                pickup.ended(Some(facts));
                Ok(Tried::Settled(None))
            } else {
                pickup.ended(None);
                session.settled(agent);
                Ok(Tried::Settled(Some(UNTRACKED)))
            }
        }
        Followed::Pending => Ok(Tried::Pending),
        Followed::Untracked { detail } => {
            tracing::info!(
                "bazhen: agent {}'s move isn't followed: {detail}",
                agent.as_str()
            );
            session.settled(agent);
            Ok(Tried::Settled(Some(UNTRACKED)))
        }
    }
}

/// Binds `agent` to `to`, if it is still up in the terminal and process it was told of, still on
/// `from`, and `to` is held by no other agent; whether it is bound to `to` now.
async fn rebound(
    shared: &Shared,
    agent: &AgentId,
    watched: &Watched,
    from: &ExternalRef,
    to: &ExternalRef,
) -> Result<bool, String> {
    let (agent, watched, from, to) = (agent.clone(), watched.clone(), from.clone(), to.clone());
    shared
        .store
        .run(move |store| {
            store.write(|w| {
                let reads = w.reads();
                let up = reads.agent_terminal(agent.as_str())?.is_some_and(|now| {
                    up(&now)
                        && now.terminal_id.as_ref() == Some(&watched.terminal)
                        && now.generation == Some(watched.generation)
                });
                let on_from = reads
                    .agent_binding(agent.as_str())?
                    .and_then(|binding| binding.session)
                    .is_some_and(|now| now.kind == from.kind && now.id == from.id);
                let others = reads
                    .session_holders(&to)?
                    .into_iter()
                    .any(|holder| holder != agent.as_str());
                if !up || !on_from || others {
                    return Ok::<_, AppendError>(false);
                }
                // Bound now, or already on it, as a title back on its own session finds it.
                let same = to.kind == from.kind && to.id == from.id;
                Ok(w.bind_session(&agent, to.kind, &to.id)?.is_some() || same)
            })
        })
        .await
        .map_err(|err| err.to_string())?
        .map_err(|err| err.to_string())
}

/// The move was given up after `waited`: the harness forgets what its follows waited on.
async fn given_up(shared: &Shared, agent: &AgentId, watched: &Watched, waited: Duration) {
    tracing::info!(
        "bazhen: agent {}'s move wasn't found in {} s: it stays where it was",
        agent.as_str(),
        waited.as_secs()
    );
    let channel = shared
        .agents
        .as_ref()
        .and_then(|agents| agents.channel(watched.harness).ok().flatten());
    if let Some(channel) = channel {
        let mut locked = channel.locked().await;
        locked.parts().0.settled(agent);
    }
}

/// The move settled: what shows of it is `detail`, none to clear one, and its held mail goes.
async fn settle(shared: &Shared, agent: &AgentId, detail: Option<&'static str>) {
    if let Err(why) = described(shared, agent, detail).await {
        tracing::warn!(
            "bazhen: what agent {}'s follow came to wasn't recorded: {why}",
            agent.as_str()
        );
    }
    // Let go before the push, so a pusher that found the agent held reads its queue again.
    if shared.hooks.follows.let_go(agent) {
        crate::mail::push_queued(shared, agent);
    }
}

/// Shows `detail` on the agent's activity, as it is otherwise, or clears the one a follow showed:
/// a fresh activity, its latest's value kept.
async fn described(shared: &Shared, agent: &AgentId, detail: Option<&str>) -> Result<(), String> {
    let (agent, detail) = (agent.clone(), detail.map(str::to_owned));
    shared
        .store
        .run(move |store| {
            store.write(|w| {
                let latest = w.reads().latest_activity(agent.as_str())?;
                let shown = latest.as_ref().and_then(|a| a.detail.as_deref());
                // Clear only what a follow showed.
                let clears = detail.is_none() && shown == Some(UNTRACKED);
                if detail.as_deref() == shown || (detail.is_none() && !clears) {
                    return Ok::<_, AppendError>(());
                }
                let now = jiff::Timestamp::now();
                let activity = Activity {
                    value: latest.as_ref().map_or(ActivityValue::Unknown, |a| a.value),
                    source: latest.as_ref().map_or(ActivitySource::Native, |a| a.source),
                    confidence: latest.as_ref().map_or(1.0, |a| a.confidence),
                    observed_at: format!("{now:.3}"),
                    detail,
                    resets_at: None,
                };
                w.record_activity(&agent, &activity)?;
                Ok(())
            })
        })
        .await
        .map_err(|err| err.to_string())?
        .map_err(|err| err.to_string())
}
