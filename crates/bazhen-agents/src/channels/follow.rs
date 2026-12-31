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

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex as StdMutex, MutexGuard, PoisonError};
use std::time::Duration;

use bazhen_harness::{
    Followed, IngestContext, Observed, Report, ServerId, SessionKey, SessionRef, UNTRACKED,
};
use bazhen_protocol::agents::{
    Activity, ActivitySource, ActivityValue, AgentState, ExternalRef, Usage,
};
use bazhen_protocol::ids::{AgentId, TerminalId};
use bazhen_protocol::shells::TerminalState;
use bazhen_store::{AgentTerminal, AppendError};
use tokio::sync::Notify;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use crate::agents::Agents;
use crate::agents_shared::AgentsShared;
use crate::hooks::Hooks;
use crate::terminals::{Recorded, TerminalError};
use crate::writer::Writer;

/// The wait before a follow that can't find its session yet tries again.
const FIRST: Duration = Duration::from_millis(500);

/// The longest wait between tries: it doubles up to this.
const MOST: Duration = Duration::from_secs(5);

/// How long a move is tried before it is given up, the agent left where it was.
const GIVE_UP: Duration = Duration::from_secs(600);

/// How long a move waits before the daemon's log says, once, what it waits on.
const STILL: Duration = Duration::from_secs(10);

/// What an agent whose terminal's title can't be read shows: its mail is held until it is.
pub(crate) const MAIL_HELD: &str = "its title can't be read, so its mail is held";

/// A running agent's terminal, as its follow reads it: its process at `generation`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Watched {
    server: ServerId,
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
    /// What the title named when its move was given up: told again, it gets one try that holds no
    /// mail, and any other title forgets it.
    given_up: Option<String>,
    /// Wakes a follow waiting to try again.
    wake: Arc<Notify>,
}

#[derive(Debug, Default)]
struct State {
    follows: HashMap<AgentId, Follow>,
    /// The agents due a follow.
    due: HashSet<AgentId>,
    /// The agents running as the daemon started, whose mail is held until a follow first reads
    /// their title.
    booting: HashSet<AgentId>,
    /// The sessions each server announced, for its clock to follow waiting moves to.
    announced: Vec<(ServerId, SessionKey)>,
}

/// What a server's clock is due: follows, and the sessions it announced.
#[derive(Debug, Default)]
struct Due {
    agents: Vec<AgentId>,
    announced: Vec<SessionKey>,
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
    /// How long a move waits before what it waits on is logged: [`STILL`].
    still: Duration,
    nudge: crate::nudge::Nudge,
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
            still: STILL,
            nudge: crate::nudge::Nudge::default(),
        }
    }

    /// The same follows, nudging `nudge` as an agent's mail is held or let go, which changes
    /// whether it is listening.
    pub(crate) fn nudging(self, nudge: crate::nudge::Nudge) -> Self {
        Self { nudge, ..self }
    }

    /// The same follows, a move's wait logged once it has waited `still`.
    #[cfg(test)]
    pub(crate) fn still(self, still: Duration) -> Self {
        Self { still, ..self }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The title of `agent`'s terminal, `terminal`, may have changed, its process at `generation`
    /// and on `server`: it is followed, once more if a follow runs.
    pub(crate) fn changed(
        &self,
        server: &ServerId,
        agent: &AgentId,
        terminal: TerminalId,
        generation: u64,
    ) {
        let watched = Watched {
            server: server.clone(),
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
                given_up: None,
                wake: Arc::default(),
            });
        follow.watched = watched;
        drop(state);
        self.follow(agent);
    }

    /// `agent` is followed, once more if a follow of it runs.
    fn follow(&self, agent: &AgentId) {
        let mut state = self.state();
        let Some(follow) = state.follows.get_mut(agent) else {
            return;
        };
        if follow.running {
            follow.again = true;
            follow.wake.notify_one();
            return;
        }
        state.due.insert(agent.clone());
        drop(state);
        self.due.notify_waiters();
    }

    /// `agent` was running as the daemon started: its mail is held until a follow first reads its
    /// title.
    pub(crate) fn boot(&self, agent: &AgentId) {
        self.state().booting.insert(agent.clone());
        self.nudge.nudge();
    }

    /// No TUI of `agent`'s runs in its terminal any longer, as its respawn was refused or it exited,
    /// was lost or is closing: a follow that finds it so drops what it waited on and holds its
    /// mail no more, and the agent is followed no more. Its mail stays queued while it is ended.
    pub(crate) fn left(&self, agent: &AgentId) {
        let mut state = self.state();
        if state.booting.remove(agent) {
            self.nudge.nudge();
        }
        let Some(follow) = state.follows.get_mut(agent) else {
            return;
        };
        follow.given_up = None;
        drop(state);
        self.follow(agent);
    }

    /// `server` announced `session`: a move waiting, or given up, that may find it there is
    /// followed again, by the server's clock.
    pub(crate) fn announced(&self, server: &ServerId, session: SessionKey) {
        self.state().announced.push((server.clone(), session));
        self.due.notify_waiters();
    }

    /// Whether `agent`'s mail is held, as its TUI moves between sessions, its title can't be read,
    /// or it was running as the daemon started and its title isn't read yet: what a harness is told
    /// as its agent's mail being held.
    pub(crate) fn held(&self, agent: &AgentId) -> bool {
        let state = self.state();
        state.booting.contains(agent)
            || state.follows.get(agent).is_some_and(|follow| follow.moving)
    }

    /// `server` is connected again: each follow waiting to try again tries now.
    pub(crate) fn connected(&self, server: &ServerId) {
        for follow in self.state().follows.values() {
            if follow.running && follow.watched.server == *server {
                follow.wake.notify_one();
            }
        }
    }

    /// What `server`'s clock is due, each agent marked as followed, once it is due anything.
    async fn next(&self, server: &ServerId) -> Due {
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
                            .is_some_and(|follow| follow.watched.server == *server)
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
                let (announced, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut state.announced)
                    .into_iter()
                    .partition(|(of, _)| of == server);
                state.announced = kept;
                let announced: Vec<SessionKey> = announced.into_iter().map(|(_, s)| s).collect();
                if !due.is_empty() || !announced.is_empty() {
                    return Due {
                        agents: due,
                        announced,
                    };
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
            self.nudge.nudge();
            if follow.candidate.as_deref() != Some(candidate) {
                follow.restarted = follow.candidate.is_some();
                follow.candidate = Some(candidate.to_owned());
            }
        }
    }

    /// Holds `agent`'s mail, as its title can't be read.
    fn hold_unread(&self, agent: &AgentId) {
        if let Some(follow) = self.state().follows.get_mut(agent) {
            follow.moving = true;
            self.nudge.nudge();
        }
    }

    /// What the title named when its last move was given up, forgotten now.
    fn take_given_up(&self, agent: &AgentId) -> Option<String> {
        self.state()
            .follows
            .get_mut(agent)
            .and_then(|follow| follow.given_up.take())
    }

    /// The move waiting on `candidate`, or on what it waited on, is given up, to be tried once more
    /// should it be told again.
    fn give_up_on(&self, agent: &AgentId, candidate: Option<String>) {
        if let Some(follow) = self.state().follows.get_mut(agent) {
            follow.given_up = candidate.or_else(|| follow.candidate.clone());
        }
    }

    /// The candidates of the moves of `server`'s agents that wait, or were given up, each with its
    /// agent.
    fn candidates(&self, server: &ServerId) -> Vec<(AgentId, String)> {
        let state = self.state();
        state
            .follows
            .iter()
            .filter(|(_, follow)| follow.watched.server == *server)
            .filter_map(|(agent, follow)| {
                let waits = follow.candidate.clone().filter(|_| follow.moving);
                waits
                    .or_else(|| follow.given_up.clone())
                    .map(|candidate| (agent.clone(), candidate))
            })
            .collect()
    }

    /// The agent is followed no more, its TUI gone from its terminal, unless a change was told
    /// since its last try began, in the same hold of the lock a change is told under: whether it
    /// is followed no more.
    fn forget(&self, agent: &AgentId) -> bool {
        let mut state = self.state();
        if let Some(follow) = state.follows.get_mut(agent)
            && follow.again
        {
            follow.again = false;
            return false;
        }
        state.follows.remove(agent);
        state.due.remove(agent);
        state.booting.remove(agent);
        self.nudge.nudge();
        true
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
        let mut state = self.state();
        let booted = state.booting.remove(agent);
        let moved = state.follows.get_mut(agent).is_some_and(|follow| {
            (follow.candidate, follow.restarted) = (None, false);
            std::mem::take(&mut follow.moving)
        });
        if booted || moved {
            self.nudge.nudge();
        }
        booted || moved
    }

    /// Whether no follow runs or is due one, so none is on its way.
    #[cfg(test)]
    pub(crate) fn idle(&self) -> bool {
        let state = self.state();
        state.due.is_empty() && !state.follows.values().any(|follow| follow.running)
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

/// The agents running as the daemon starts, of a harness whose TUI titles its terminal: each one's
/// mail is held, and its terminal watched, until a follow first reads its title, as one may have
/// moved while the daemon was down.
///
/// # Errors
///
/// The store's failure, in words.
pub async fn booted(store: &Writer, agents: &Agents, hooks: &Hooks) -> Result<(), String> {
    let running = store
        .run(|store| {
            let reads = store.reads();
            let mut running = Vec::new();
            for found in reads.recoverable_agents()? {
                if found.state != AgentState::Running {
                    continue;
                }
                if let Some(binding) = reads.agent_binding(found.agent_id.as_str())? {
                    running.push((found, binding));
                }
            }
            Ok::<_, rusqlite::Error>(running)
        })
        .await
        .map_err(|err| err.to_string())?
        .map_err(|err| err.to_string())?;
    for (found, binding) in running {
        // Only one on a server the clock follows its agents on: none would let it go.
        let followed = crate::mail::harness_of(agents.harnesses(), &binding)
            .is_some_and(|served| served.session().is_some());
        if !crate::titles::reads_titles(agents, &binding.harness) || !followed {
            continue;
        }
        let (Some(terminal), Some(generation), Some(server)) =
            (found.terminal_id, found.generation, binding.server())
        else {
            continue;
        };
        hooks.follows.boot(&found.agent_id);
        let watch = crate::titles::Watch {
            agent: found.agent_id,
            server,
            generation,
            running: true,
        };
        hooks.titles.watch(terminal, watch);
    }
    Ok(())
}

/// Follows each agent on `server` as its title comes due, until `stop`, each on the agents'
/// tracker.
pub(super) async fn drive(shared: AgentsShared, server: ServerId, stop: CancellationToken) {
    let Some(agents) = shared.agents.clone() else {
        return;
    };
    let follows = Arc::clone(&shared.hooks.follows);
    while let Some(due) = stop.run_until_cancelled(follows.next(&server)).await {
        for agent in due.agents {
            let (shared, stop) = (shared.clone(), stop.clone());
            agents.spawn(async move {
                follow(&shared, &agent, &stop).await;
            });
        }
        if !due.announced.is_empty() {
            // Off the clock's own task, which a lock a follow holds would otherwise stall.
            let (shared, server) = (shared.clone(), server.clone());
            agents.spawn(async move {
                announced(&shared, &server, &due.announced).await;
            });
        }
    }
}

/// `server` announced `sessions`: each move waiting, or given up, that may find one of
/// them is followed again. The harness is asked under the channel's lock, on the clock's own task,
/// so the task telling what the server sends never waits on that lock.
async fn announced(shared: &AgentsShared, server: &ServerId, sessions: &[SessionKey]) {
    let follows = &shared.hooks.follows;
    let candidates = follows.candidates(server);
    if candidates.is_empty() {
        return;
    }
    let Some(channel) = shared
        .agents
        .as_ref()
        .and_then(|agents| agents.channel(server).ok().flatten())
    else {
        return;
    };
    let mut locked = channel.locked().await;
    let (session, _) = locked.parts();
    let found: Vec<AgentId> = candidates
        .into_iter()
        .filter(|(_, candidate)| {
            sessions
                .iter()
                .any(|announced| session.may_follow_to(candidate, announced))
        })
        .map(|(agent, _)| agent)
        .collect();
    drop(locked);
    for agent in found {
        follows.follow(&agent);
    }
}

/// Whether `detail` is one a follow shows of an agent whose moves it doesn't follow: the bare
/// [`UNTRACKED`], or the one naming who holds the session a move was refused onto.
pub(crate) fn shows_untracked(detail: Option<&str>) -> bool {
    detail
        .and_then(|detail| detail.strip_prefix(UNTRACKED))
        .is_some_and(|rest| rest.is_empty() || rest.starts_with(": "))
}

/// What an agent shows when its move onto `session` was refused because `holders`, each as
/// [`holder`] names it, hold that session.
fn held_by(session: &str, holders: &[String]) -> String {
    let them = if holders.len() == 1 { "it" } else { "them" };
    format!(
        "{UNTRACKED}: thread {session} is held by {}; closing {them} frees the thread",
        holders.join(", and ")
    )
}

/// An agent as a person knows it: by its name and its id, or by its id alone when it has none.
fn named(id: &str, name: &str) -> String {
    if name.is_empty() {
        format!("agent {id}")
    } else {
        format!("{name} ({id})")
    }
}

/// An agent holding a session, by name and id, and the state it is in: a lost or exited agent
/// still holds its session, as respawning it resumes that session.
fn holder(id: &str, name: &str, state: &str) -> String {
    format!("{}, which is {state}", named(id, name))
}

/// What one try at following came to.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Tried {
    /// Nothing waits: the agent is where its title says, or will stay where it was, with the
    /// detail to show of it, none to clear one.
    Settled(Option<Cow<'static, str>>),
    /// Nothing waits, and what shows of the agent stays as it is: a title given up on, tried once
    /// more and not found.
    Kept,
    /// No TUI of the agent's runs in the terminal it was told of: what its follows waited on is
    /// dropped, and it is followed no more.
    Gone,
    /// The move can't settle yet, waiting on what it names: try again.
    Pending(Waits),
    /// The title can't be read, though the terminal runs: the mail is held, and it is read again
    /// for as long as it can't be.
    Unread,
}

/// What a move that can't settle yet waits on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Waits {
    /// The harness's channel, which the daemon starts once it has read its agents and terminals.
    Channel,
    /// A connection to the harness's server.
    Connection,
    /// The harness's server to find the session the title names.
    Session,
    /// The daemon, which couldn't try: its warning says why.
    Daemon,
}

impl Waits {
    fn said(self) -> &'static str {
        match self {
            Self::Channel => "its harness's channel isn't started",
            Self::Connection => "no connection to its harness's server is up",
            Self::Session => "its harness's server hasn't found the session its title names",
            Self::Daemon => "the daemon can't try it",
        }
    }
}

/// What a settled move shows of its agent.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Shows {
    /// This detail, or none to clear one a follow showed.
    Detail(Option<Cow<'static, str>>),
    /// What it shows already.
    Kept,
}

/// Follows `agent` until its move settles, trying again from [`FIRST`] doubling to [`MOST`]
/// apart, and giving it up after [`GIVE_UP`], each title it waits on with a give-up time of its
/// own: then once more for each change told meanwhile.
async fn follow(shared: &AgentsShared, agent: &AgentId, stop: &CancellationToken) {
    let follows = Arc::clone(&shared.hooks.follows);
    let (mut wait, mut since) = (follows.first, None::<Instant>);
    // The move's wait was logged, as it outlasted `still`.
    let mut said = false;
    // What showed of the agent before it showed its mail held for a title it can't read.
    let mut unread: Option<Option<String>> = None;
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
                Tried::Pending(Waits::Daemon)
            }
        };
        if tried == Tried::Unread {
            follows.hold_unread(agent);
            if unread.is_none() {
                tracing::warn!(
                    "bazhen: agent {} keeps its mail held: {MAIL_HELD}",
                    agent.as_str()
                );
                unread = Some(shown(shared, agent).await);
                note(shared, agent, Some(MAIL_HELD.to_owned()), None).await;
            }
        } else if let Some(before) = unread.take() {
            // Read again: what showed before is back.
            note(shared, agent, before, Some(MAIL_HELD)).await;
        }
        if tried == Tried::Gone {
            if follows.held(agent) {
                unfollowed(agent, "its TUI left its terminal");
            }
            forget(shared, agent, &watched).await;
            settle(shared, agent, Shows::Kept).await;
            // Kept, and followed once more, should a change have been told meanwhile.
            if follows.forget(agent) {
                return;
            }
            continue;
        }
        // A title naming another than the move waited on is a move of its own.
        if follows.restarted(agent) {
            (wait, since, said) = (follows.first, None, false);
        }
        let settled = match &tried {
            Tried::Settled(detail) => Some(Shows::Detail(detail.clone())),
            Tried::Kept => Some(Shows::Kept),
            Tried::Pending(_) if since.is_some_and(|since| since.elapsed() >= follows.give_up) => {
                tracing::info!(
                    "bazhen: agent {}'s move wasn't found in {} s: it stays where it was",
                    agent.as_str(),
                    follows.give_up.as_secs()
                );
                forget(shared, agent, &watched).await;
                follows.give_up_on(agent, None);
                Some(Shows::Detail(Some(UNTRACKED.into())))
            }
            Tried::Pending(_) | Tried::Unread | Tried::Gone => None,
        };
        if let Some(shows) = settled {
            settle(shared, agent, shows).await;
            (wait, since, said) = (follows.first, None, false);
            if follows.end(agent) {
                return;
            }
            continue;
        }
        // A title that can't be read is never given up on: the TUI may show any session.
        if let Tried::Pending(waits) = &tried {
            let waited = since.get_or_insert_with(Instant::now).elapsed();
            if !said && waited >= follows.still {
                said = true;
                still_waits(agent, *waits, waited);
            }
        }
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

/// Logs that `agent`'s move isn't followed, and `why`.
fn unfollowed(agent: &AgentId, why: &str) {
    tracing::info!(
        "bazhen: agent {}'s move isn't followed: {why}",
        agent.as_str()
    );
}

/// Logs that `agent`'s move has waited `waited` on what `waits` names.
fn still_waits(agent: &AgentId, waits: Waits, waited: Duration) {
    tracing::info!(
        "bazhen: agent {}'s move still waits after {} s: {}",
        agent.as_str(),
        waited.as_secs(),
        waits.said()
    );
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
async fn tried(shared: &AgentsShared, agent: &AgentId, watched: &Watched) -> Result<Tried, String> {
    let Some(agents) = &shared.agents else {
        return Ok(Tried::Gone);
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
        return Ok(Tried::Gone);
    };
    // Up in the terminal the change was told of, at that process: anything else ends the move.
    let its = found.terminal_id.as_ref() == Some(&watched.terminal)
        && found.generation == Some(watched.generation);
    let is_up = up(&found);
    let Some(locator) = found.locator.filter(|_| is_up && its) else {
        return Ok(Tried::Gone);
    };
    let recorded = Recorded {
        terminal_id: watched.terminal.clone(),
        locator,
    };
    let title = match agents.terminals().title(&recorded).await {
        Ok((generation, title)) if generation == watched.generation => title,
        // Set by another process in the terminal: its agent's TUI is gone.
        Ok(_) | Err(TerminalError::Gone(_) | TerminalError::Stale(_)) => {
            return Ok(Tried::Gone);
        }
        // Its holder can't be asked for the title until the terminal is restarted: the TUI's moves
        // can't be followed, and its mail goes where it is bound, as a push needs no holder.
        Err(err @ (TerminalError::Unservable { .. } | TerminalError::Predates { .. })) => {
            tracing::warn!(
                "bazhen: agent {}'s title can't be read on its holder: {err}",
                agent.as_str()
            );
            return Ok(Tried::Settled(Some(UNTRACKED.into())));
        }
        Err(err) => {
            tracing::debug!(
                "bazhen: agent {}'s title can't be read: {err}",
                agent.as_str()
            );
            return Ok(Tried::Unread);
        }
    };
    let Some(harness) = agents.harnesses().at(&watched.server) else {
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
            elsewhere: false,
            launcher: None,
        },
    );
    let fact = ingested.observed.into_iter().map(|keyed| keyed.fact).next();
    // Read now: any title but the one given up on forgets the give-up.
    let given_up = shared.hooks.follows.take_given_up(agent);
    match fact {
        // Given up on, and told again: one try that holds no mail.
        Some(Observed::TitleNames { candidate }) if given_up.as_ref() == Some(&candidate) => {
            match moved(shared, agent, watched, &candidate).await? {
                Tried::Pending(_) => {
                    shared.hooks.follows.give_up_on(agent, Some(candidate));
                    Ok(Tried::Kept)
                }
                tried => Ok(tried),
            }
        }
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
/// the session held by no other agent. What the follow found is told once that write commits, and
/// a starting agent's title is read again, as the sign of life it now is.
async fn moved(
    shared: &AgentsShared,
    agent: &AgentId,
    watched: &Watched,
    candidate: &str,
) -> Result<Tried, String> {
    let channel = match shared
        .agents
        .as_ref()
        .map(|agents| agents.channel(&watched.server))
    {
        Some(Ok(Some(channel))) => channel,
        // Not started yet, as a follow due at the daemon's start can run before it is.
        Some(Err(_)) => return Ok(Tried::Pending(Waits::Channel)),
        Some(Ok(None)) | None => {
            unfollowed(agent, "its harness has no channel");
            return Ok(Tried::Settled(Some(UNTRACKED.into())));
        }
    };
    let mut locked = channel.locked().await;
    let Some(bound) = super::read_bound_of(&shared.store, agent).await? else {
        unfollowed(agent, "it is bound to no session");
        return Ok(Tried::Settled(None));
    };
    // No connection up: the try waits for one, and makes none.
    let Some((session, pickup)) = locked.pickup() else {
        return Ok(Tried::Pending(Waits::Connection));
    };
    match session.follow(&bound, candidate, &pickup).await {
        Followed::Bound {
            session: to,
            forked_from,
            facts,
        } => {
            let from = bound.session.clone();
            let refused = match rebound(shared, agent, watched, &from, &to, forked_from).await? {
                Rebound::Bound { instructed } => {
                    pickup.ended(Some(facts));
                    shared.hooks.titles.rebound(&watched.terminal);
                    let on = locked.on();
                    drop(locked);
                    // Before its held mail goes, whose turn would run without them.
                    if let Some(on) = on.filter(|_| !instructed) {
                        super::instruct::give(shared, &watched.server, agent, &to.id, &on).await;
                    }
                    let releases = &shared.hooks.releases;
                    releases.moved(&watched.server, from.id, agent.clone());
                    crate::mail::told_again(shared, agent);
                    return Ok(Tried::Settled(None));
                }
                Rebound::Refused => {
                    unfollowed(agent, "it left its terminal or session as it moved");
                    UNTRACKED.into()
                }
                Rebound::Held(holders) => {
                    let held = format!("its new session is held by {} other agents", holders.len());
                    unfollowed(agent, &held);
                    held_by(&to.id, &holders).into()
                }
            };
            pickup.ended(None);
            session.settled(agent);
            // Picked up for a move that isn't made.
            shared.hooks.releases.unused(&watched.server, to.id);
            Ok(Tried::Settled(Some(refused)))
        }
        Followed::Pending => Ok(Tried::Pending(Waits::Session)),
        Followed::Untracked { detail } => {
            unfollowed(agent, &detail);
            session.settled(agent);
            Ok(Tried::Settled(Some(UNTRACKED.into())))
        }
    }
}

/// Whether a follow's agent was bound to the session it moved to.
#[derive(Debug)]
enum Rebound {
    /// It is bound to it now, and whether the session holds its instructions already: one it was
    /// on before, or a copy of one.
    Bound { instructed: bool },
    /// It isn't up where it was told of, or isn't on the session it left.
    Refused,
    /// Other agents hold that session, each as [`holder`] names it.
    Held(Vec<String>),
}

/// Binds `agent` to `to`, if it is still up in the terminal and process it was told of, still on
/// `from`, and `to`, a copy of the session `forked_from` if of any, is held by no other agent.
async fn rebound(
    shared: &AgentsShared,
    agent: &AgentId,
    watched: &Watched,
    from: &ExternalRef,
    to: &ExternalRef,
    forked_from: Option<String>,
) -> Result<Rebound, String> {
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
                if !up || !on_from {
                    return Ok::<_, AppendError>(Rebound::Refused);
                }
                let mut others = Vec::new();
                for id in reads.session_holders(&to)? {
                    if id == agent.as_str() {
                        continue;
                    }
                    others.push(match reads.agent_name_and_state(&id)? {
                        Some((name, state)) => holder(&id, name.as_deref().unwrap_or(""), &state),
                        None => named(&id, ""),
                    });
                }
                if !others.is_empty() {
                    return Ok(Rebound::Held(others));
                }
                // Bound now, or already on it, as a title back on its own session finds it.
                let same = to.kind == from.kind && to.id == from.id;
                let mut instructed = same;
                for id in [Some(&to.id), forked_from.as_ref()].into_iter().flatten() {
                    instructed = instructed || *id == from.id || reads.had_session(&agent, id)?;
                }
                let moved = w.bind_session(&agent, to.kind, &to.id)?.is_some();
                if moved && let Some(held) = reads.agent_usage(agent.as_str())? {
                    // The session it left was this full; the one it is on hasn't said.
                    let unsaid = Usage {
                        context_used_percent: None,
                        context_used_tokens: None,
                        context_window_tokens: None,
                        ..held
                    };
                    w.record_usage(&agent, &unsaid)?;
                }
                Ok(if moved || same {
                    Rebound::Bound { instructed }
                } else {
                    Rebound::Refused
                })
            })
        })
        .await
        .map_err(|err| err.to_string())?
        .map_err(|err| err.to_string())
}

/// The move was given up, or its agent's TUI is gone: the harness forgets what its follows waited
/// on.
async fn forget(shared: &AgentsShared, agent: &AgentId, watched: &Watched) {
    let channel = shared
        .agents
        .as_ref()
        .and_then(|agents| agents.channel(&watched.server).ok().flatten());
    if let Some(channel) = channel {
        let mut locked = channel.locked().await;
        locked.parts().0.settled(agent);
    }
}

/// The move settled, showing what `shows` says, and its held mail goes.
async fn settle(shared: &AgentsShared, agent: &AgentId, shows: Shows) {
    if let Shows::Detail(detail) = shows
        && let Err(why) = described(shared, agent, detail.as_deref()).await
    {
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

/// What the agent's activity shows besides its value.
async fn shown(shared: &AgentsShared, agent: &AgentId) -> Option<String> {
    let id = agent.clone();
    let latest = shared
        .store
        .run(move |store| store.reads().latest_activity(id.as_str()))
        .await;
    match latest {
        Ok(Ok(latest)) => latest.and_then(|activity| activity.detail),
        Ok(Err(why)) => {
            tracing::warn!(
                "bazhen: agent {}'s activity wasn't read: {why}",
                agent.as_str()
            );
            None
        }
        Err(why) => {
            tracing::warn!(
                "bazhen: agent {}'s activity wasn't read: {why}",
                agent.as_str()
            );
            None
        }
    }
}

/// Shows `detail` on the agent's activity, none for no detail, where `over` is none or is what it
/// shows now.
async fn note(
    shared: &AgentsShared,
    agent: &AgentId,
    detail: Option<String>,
    over: Option<&'static str>,
) {
    let id = agent.clone();
    let noted = shared
        .store
        .run(move |store| {
            store.write(|w| {
                let latest = w.reads().latest_activity(id.as_str())?;
                let shown = latest.as_ref().and_then(|a| a.detail.as_deref());
                if over.is_some_and(|over| shown != Some(over)) || shown == detail.as_deref() {
                    return Ok::<_, AppendError>(());
                }
                w.record_activity(&id, &fresh(latest.as_ref(), detail))?;
                Ok(())
            })
        })
        .await;
    if !matches!(noted, Ok(Ok(()))) {
        tracing::warn!(
            "bazhen: what agent {}'s follow shows wasn't recorded",
            agent.as_str()
        );
    }
}

/// A fresh activity, `latest`'s value kept, showing `detail`.
fn fresh(latest: Option<&Activity>, detail: Option<String>) -> Activity {
    let now = jiff::Timestamp::now();
    Activity {
        value: latest.map_or(ActivityValue::Unknown, |a| a.value),
        source: latest.map_or(ActivitySource::Native, |a| a.source),
        confidence: latest.map_or(1.0, |a| a.confidence),
        observed_at: format!("{now:.3}"),
        detail,
        resets_at: None,
    }
}

/// Shows `detail` on the agent's activity, as it is otherwise, or clears the one a follow showed:
/// a fresh activity, its latest's value kept.
async fn described(
    shared: &AgentsShared,
    agent: &AgentId,
    detail: Option<&str>,
) -> Result<(), String> {
    let (agent, detail) = (agent.clone(), detail.map(str::to_owned));
    shared
        .store
        .run(move |store| {
            store.write(|w| {
                let latest = w.reads().latest_activity(agent.as_str())?;
                let shown = latest.as_ref().and_then(|a| a.detail.as_deref());
                // Clear only what a follow showed.
                let clears = detail.is_none() && shows_untracked(shown);
                if detail.as_deref() == shown || (detail.is_none() && !clears) {
                    return Ok::<_, AppendError>(());
                }
                w.record_activity(&agent, &fresh(latest.as_ref(), detail))?;
                Ok(())
            })
        })
        .await
        .map_err(|err| err.to_string())?
        .map_err(|err| err.to_string())
}

#[cfg(test)]
mod tests;
