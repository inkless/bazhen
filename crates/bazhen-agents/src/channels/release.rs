//! Letting go of the sessions no agent is on any more. A harness's server keeps a session loaded,
//! and the processes it runs for it, while a connection is told of it, and the daemon's is told of
//! each session an agent of its started on or moved to. So once an agent ends, moves off a session
//! or fails to start on one, the daemon stops being told of it ([`Session::release`]). A session
//! let go is kept by its harness, and a respawn picks it up again.
//!
//! The server runs an agent's turns, not the program in its terminal, so once that program has
//! ended the daemon has the server end what the agent left running there, its subagents' too
//! ([`Session::stop`]). A start on the same session waits for that ([`Releases::settled`]).
//!
//! [`Session::release`]: bazhen_harness::Session::release
//! [`Session::stop`]: bazhen_harness::Session::stop

use std::convert::Infallible;
use std::sync::{Arc, Mutex as StdMutex, MutexGuard, PoisonError};
use std::time::Duration;

use bazhen_harness::{Reloaded, ServerId, Session, SessionKey};
use bazhen_protocol::ids::AgentId;
use bazhen_protocol::mail::MailboxState;
use tokio::sync::{Mutex, Notify, mpsc};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::reload::Clocks;
use crate::agents_shared::AgentsShared;
use crate::channel::reconnect::{Locked, Pickup};
use crate::channel::rpc::Rpc;

/// The wait before a session that couldn't be let go yet is tried again.
const AGAIN: Duration = Duration::from_secs(60);

/// The same where an agent may be on a session the daemon isn't told of.
const SOON: Duration = Duration::from_secs(1);

/// How long a server may take to let go of an ended agent's session and end what runs there, and
/// how long a close or a restart waits for that.
const STOPPED_WITHIN: Duration = Duration::from_secs(3);

/// A session an agent is off, or is back on.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Left {
    session: SessionKey,
    /// The agent that moved off it to another, which its server may hold mail for there still.
    moved: Option<AgentId>,
    /// Whether the daemon may not be told of it now, so an agent found on it has it picked up.
    untold: bool,
    /// Whether what its agent left running there is still to be ended. The server is asked once, and
    /// only after a read that finds no agent on the session.
    stop: bool,
    /// Whether it was logged that it is kept for mail, which each try finds again.
    said: bool,
}

/// Logs that `session` of `server` isn't let go of, and `why`: nothing else tells whether the
/// daemon or the server's other clients have it kept loaded.
fn kept(server: &ServerId, session: &SessionKey, why: &str) {
    tracing::info!("bazhen: {server}'s session {} is kept: {why}", session.0);
}

/// What is asked of a server's sessions.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Asked {
    /// The session the agent is bound to, on whichever server, once that is read.
    Of {
        agent: AgentId,
        untold: bool,
        stop: bool,
    },
    /// This one.
    Session(Left),
}

/// What is asked, with what is dropped once it was tried.
#[derive(Debug)]
struct Ask {
    asked: Asked,
    tried: Option<mpsc::Sender<Infallible>>,
}

/// A server whose sessions [`drive`] lets go.
#[derive(Debug)]
struct Queue {
    server: ServerId,
    asked: Vec<Ask>,
    /// Held while what runs in one of its sessions is ended.
    stopping: Arc<Mutex<()>>,
}

/// What is asked and isn't settled yet, when it is tried again, and the tries that failed.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Waiting {
    at: Instant,
    failed: u32,
    asked: Asked,
}

/// Adds `new` to `waiting`; where the same is waiting already, whichever comes first is kept.
fn keep(waiting: &mut Vec<Waiting>, new: Waiting) {
    match waiting.iter_mut().find(|old| old.asked == new.asked) {
        Some(old) if new.at < old.at => *old = new,
        Some(_) => {}
        None => waiting.push(new),
    }
}

/// The sessions agents are off, not yet let go, of each server whose sessions [`drive`] lets go.
#[derive(Debug)]
pub(crate) struct Releases {
    queues: StdMutex<Vec<Queue>>,
    due: Notify,
    again: Duration,
}

impl Default for Releases {
    fn default() -> Self {
        Self::timed(AGAIN)
    }
}

/// Why a session isn't settled yet, if anything failed, and when it is tried again.
struct Later {
    wait: Duration,
    why: Option<String>,
}

impl Later {
    /// The wait after this and the `failed` tries before it: twice as long after each, so what
    /// keeps failing isn't logged every second.
    fn wait(&self, failed: u32) -> Duration {
        self.wait
            .saturating_mul(2_u32.saturating_pow(failed))
            .min(AGAIN)
    }
}

impl Releases {
    /// Releases that try a session again after `again`.
    pub(crate) fn timed(again: Duration) -> Self {
        Self {
            queues: StdMutex::default(),
            due: Notify::new(),
            again,
        }
    }

    fn queues(&self) -> MutexGuard<'_, Vec<Queue>> {
        self.queues.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Keeps what is asked of `server` from now on, for its [`drive`]. What is asked of any other
    /// is dropped: nothing is told of its sessions.
    pub(super) fn serve(&self, server: ServerId) {
        let mut queues = self.queues();
        if !queues.iter().any(|queue| queue.server == server) {
            queues.push(Queue {
                server,
                asked: Vec::new(),
                stopping: Arc::default(),
            });
        }
    }

    /// `agent`, on `server`, moved off `session` to another.
    pub(crate) fn moved(&self, server: &ServerId, session: String, agent: AgentId) {
        self.ask(server, session, Some(agent));
    }

    /// An agent on `server` never came to be on `session`, or is off it for another.
    pub(crate) fn unused(&self, server: &ServerId, session: String) {
        self.ask(server, session, None);
    }

    /// `agent` is being closed on the session it is bound to, its program perhaps still up.
    pub(crate) fn closing(&self, agent: &AgentId) {
        self.ask_of(agent, false, false);
    }

    /// `agent`'s program ended on the session it is bound to.
    pub(crate) fn ended(&self, agent: &AgentId) {
        self.ask_of(agent, false, true);
    }

    /// The same of an agent bound to a session of `server`'s, waiting until what it left running
    /// was ended, or [`STOPPED_WITHIN`].
    pub(crate) async fn stopped(&self, server: &ServerId, agent: &AgentId) {
        let (tried, mut trying) = mpsc::channel(1);
        let asked = Asked::Of {
            agent: agent.clone(),
            untold: false,
            stop: true,
        };
        self.push(server, asked, Some(tried));
        if tokio::time::timeout(STOPPED_WITHIN, trying.recv())
            .await
            .is_err()
        {
            tracing::warn!("bazhen: what agent {agent} left running may still go on");
        }
    }

    /// Waits while what runs in a session of `server`'s is ended. An agent recorded as starting on
    /// one before this is asked has nothing it runs there ended after.
    pub(crate) async fn settled(&self, server: &ServerId) {
        if let Some(stopping) = self.stopping(server) {
            drop(stopping.lock().await);
        }
    }

    fn stopping(&self, server: &ServerId) -> Option<Arc<Mutex<()>>> {
        let queues = self.queues();
        let queue = queues.iter().find(|queue| queue.server == *server)?;
        Some(Arc::clone(&queue.stopping))
    }

    /// `agent` is on its session again without having asked its server for it, so the session may
    /// have been let go.
    pub(crate) fn back(&self, agent: &AgentId) {
        self.ask_of(agent, true, false);
    }

    fn ask(&self, server: &ServerId, session: String, moved: Option<AgentId>) {
        let asked = Asked::Session(Left {
            session: SessionKey(session),
            moved,
            untold: false,
            stop: false,
            said: false,
        });
        self.push(server, asked, None);
    }

    /// Nothing is kept for a server that isn't served, and `tried` is dropped at once.
    fn push(&self, server: &ServerId, asked: Asked, tried: Option<mpsc::Sender<Infallible>>) {
        let mut queues = self.queues();
        if let Some(queue) = queues.iter_mut().find(|queue| queue.server == *server) {
            queue.asked.push(Ask { asked, tried });
            self.due.notify_waiters();
        }
    }

    fn ask_of(&self, agent: &AgentId, untold: bool, stop: bool) {
        for queue in self.queues().iter_mut() {
            let asked = Asked::Of {
                agent: agent.clone(),
                untold,
                stop,
            };
            queue.asked.push(Ask { asked, tried: None });
        }
        self.due.notify_waiters();
    }

    /// What was asked of `server`, once anything was.
    async fn next(&self, server: &ServerId) -> Vec<Ask> {
        loop {
            // Enabled before the sessions are read, so one asked after the read wakes it.
            let mut notified = std::pin::pin!(self.due.notified());
            notified.as_mut().enable();
            let left = self
                .queues()
                .iter_mut()
                .find(|queue| queue.server == *server)
                .map(|queue| std::mem::take(&mut queue.asked));
            if let Some(left) = left.filter(|left| !left.is_empty()) {
                return left;
            }
            notified.await;
        }
    }
}

/// Lets go of each session of the server of `clocks` its agents are off, one at a time, until
/// `stop`.
pub(super) async fn drive(shared: AgentsShared, clocks: Arc<Clocks>, stop: CancellationToken) {
    let releases = Arc::clone(&shared.hooks.releases);
    let mut waiting: Vec<Waiting> = Vec::new();
    loop {
        let first = waiting.iter().map(|waits| waits.at).min();
        let slept = async {
            match first {
                Some(at) => tokio::time::sleep_until(at).await,
                None => std::future::pending().await,
            }
        };
        let due: Vec<(u32, Ask)> = tokio::select! {
            () = stop.cancelled() => return,
            asked = releases.next(clocks.server()) => {
                asked.into_iter().map(|asked| (0, asked)).collect()
            }
            () = slept => {
                let now = Instant::now();
                let (due, later) = waiting.into_iter().partition(|waits| waits.at <= now);
                waiting = later;
                let due: Vec<Waiting> = due;
                due.into_iter()
                    .map(|waits| (waits.failed, Ask { asked: waits.asked, tried: None }))
                    .collect()
            }
        };
        for (failed, Ask { mut asked, tried }) in due {
            let trying = settle(&shared, &clocks, &mut asked);
            let done = stop.run_until_cancelled(trying).await;
            drop(tried);
            let later = match done {
                None => return,
                Some(Ok(())) => continue,
                Some(Err(later)) => later,
            };
            let (at, failed) = match &later.why {
                Some(why) => {
                    let server = clocks.server();
                    let of = match &asked {
                        Asked::Of { agent, .. } => format!("agent {agent}'s {server} session"),
                        Asked::Session(left) => format!("{server}'s session {}", left.session.0),
                    };
                    tracing::warn!("bazhen: whether {of} is let go isn't settled yet: {why}");
                    (
                        Instant::now() + later.wait(failed),
                        failed.saturating_add(1),
                    )
                }
                None => (Instant::now() + later.wait, 0),
            };
            keep(&mut waiting, Waiting { at, failed, asked });
        }
    }
}

/// One try at what is `asked`, which names its session from the first read of it on.
async fn settle(
    shared: &AgentsShared,
    clocks: &Arc<Clocks>,
    asked: &mut Asked,
) -> Result<(), Later> {
    if let Asked::Of {
        agent,
        untold,
        stop,
    } = asked
    {
        let bound = bound_to(shared, clocks.server(), agent).await;
        let bound = bound.map_err(|why| Later {
            wait: SOON,
            why: Some(why),
        })?;
        let Some(session) = bound else {
            return Ok(());
        };
        *asked = Asked::Session(Left {
            session,
            moved: None,
            untold: *untold,
            stop: *stop,
            said: false,
        });
    }
    match asked {
        Asked::Session(left) => let_go(shared, clocks, left).await,
        Asked::Of { .. } => Ok(()),
    }
}

/// The session of `server`'s that `agent` is bound to, if it is to one.
async fn bound_to(
    shared: &AgentsShared,
    server: &ServerId,
    agent: &AgentId,
) -> Result<Option<SessionKey>, String> {
    let id = agent.as_str().to_owned();
    let binding = shared
        .store
        .run(move |store| store.reads().agent_binding(&id))
        .await
        .map_err(|err| err.to_string())?
        .map_err(|err| err.to_string())?;
    Ok(binding
        .filter(|binding| binding.server().as_ref() == Some(server))
        .and_then(|binding| Some(SessionKey(binding.session?.id))))
}

/// One try at letting go of `left`. It isn't let go while an agent is on it, nor while its server
/// may hold mail there for an agent that moved off it and is still up: only who is told of the
/// session hears the mail was taken. An ended agent's isn't confirmed taken anyway. With no
/// connection up there is nothing to let go: the next picks up only the sessions agents are on.
///
/// An agent started again meanwhile records that before it asks for its session, but its asking
/// doesn't wait for the lock: so who is on it is read again after, and one that is has the session
/// picked up again. It does wait while what runs there is ended ([`Releases::settled`]), so its own
/// turn never is.
async fn let_go(shared: &AgentsShared, clocks: &Arc<Clocks>, left: &mut Left) -> Result<(), Later> {
    let server = clocks.server();
    let again = shared.hooks.releases.again;
    let failed = |wait| {
        move |why: String| Later {
            wait,
            why: Some(why),
        }
    };
    let Some(channel) = shared
        .agents
        .as_ref()
        .and_then(|agents| agents.channel(server).ok().flatten())
    else {
        return Ok(());
    };
    // Taken before the connection is read: one being made holds it until its sessions are picked
    // up, this one perhaps among them.
    let mut locked = channel.locked().await;
    let Some(on) = locked.on() else {
        kept(server, &left.session, "no connection to its server is up");
        return Ok(());
    };
    let stopping = match shared.hooks.releases.stopping(server) {
        Some(stopping) if left.stop => Some(stopping.lock_owned().await),
        _ => None,
    };
    let stopped_by = Instant::now() + STOPPED_WITHIN;
    // Read under the lock, so a move onto it can't come between.
    let wait = if left.untold { SOON } else { again };
    if let Some(agent) = on_it(shared, server, &left.session)
        .await
        .map_err(failed(wait))?
    {
        drop(stopping);
        if left.untold {
            let picked_up = pick_up(shared, clocks, &mut locked, on, agent, left).await;
            return picked_up.map_err(failed(SOON));
        }
        let why = format!("agent {agent} is on it");
        kept(server, &left.session, &why);
        return Ok(());
    }
    if let Some(agent) = &left.moved
        && holds_mail(shared, agent).await.map_err(failed(again))?
    {
        if !std::mem::replace(&mut left.said, true) {
            let why = format!("mail of agent {agent} may wait there");
            kept(server, &left.session, &why);
        }
        return Err(Later {
            wait: again,
            why: None,
        });
    }
    let Some((session, pickup)) = locked.pickup() else {
        return Ok(());
    };
    left.untold = true;
    let released = session.release(&left.session, &pickup).await;
    if let Ok(answer) = &released {
        let of = &left.session.0;
        tracing::info!("bazhen: let go of {server}'s session {of}: {answer}");
    }
    let mut back = on_it(shared, server, &left.session).await;
    if left.stop && matches!(back, Ok(None)) {
        left.stop = false;
        let stopped = stop(shared, server, session, &pickup, &left.session);
        let stopped = tokio::time::timeout_at(stopped_by, stopped).await;
        if let Err(why) = stopped.unwrap_or_else(|_| Err("no answer in time".to_owned())) {
            let of = &left.session.0;
            tracing::warn!("bazhen: what ran in {server}'s session {of} may still go on: {why}");
        }
        back = on_it(shared, server, &left.session).await;
    }
    drop(stopping);
    pickup.ended(None);
    match back.map_err(failed(SOON))? {
        Some(agent) => pick_up(shared, clocks, &mut locked, on, agent, left)
            .await
            .map_err(failed(SOON)),
        None => released
            .map(drop)
            .map_err(|err| failed(again)(err.to_string())),
    }
}

/// Ends what runs in `left`, then in the sessions of its subagents, which go on without it. One
/// that an agent is on is that agent's. The first of what failed is told, once the rest was asked.
async fn stop(
    shared: &AgentsShared,
    server: &ServerId,
    session: &mut dyn Session,
    pickup: &Pickup<'_>,
    left: &SessionKey,
) -> Result<(), String> {
    let mut stopped = session
        .stop(left, pickup)
        .await
        .map_err(|err| err.to_string());
    let subagents = session
        .subagents(left, pickup)
        .await
        .map_err(|err| err.to_string());
    for subagent in subagents.as_ref().map_or(&[][..], Vec::as_slice) {
        let ended = match on_it(shared, server, subagent).await {
            Ok(None) => session
                .stop(subagent, pickup)
                .await
                .map_err(|err| err.to_string()),
            Ok(Some(_)) => Ok(()),
            Err(why) => Err(why),
        };
        stopped = stopped.and(ended);
    }
    stopped.and(subagents.map(drop))
}

/// Has the server tell the daemon of `left` again, for `agent` on it: now, or on its clock where
/// the server can't yet.
async fn pick_up(
    shared: &AgentsShared,
    clocks: &Arc<Clocks>,
    locked: &mut Locked<'_>,
    on: Rpc,
    agent: AgentId,
    left: &Left,
) -> Result<(), String> {
    let Some(bound) = super::read_bound_of(&shared.store, &agent).await? else {
        return Ok(());
    };
    let Some((session, pickup)) = locked.pickup() else {
        return Ok(());
    };
    match session.reload(&bound, &pickup).await {
        Reloaded::Loaded(facts) => {
            pickup.ended(Some(facts));
            crate::mail::told_again(shared, &agent);
        }
        Reloaded::NotYet => {
            pickup.ended(None);
            clocks.unloaded(shared, agent, left.session.clone(), on);
        }
    }
    Ok(())
}

/// An agent `server` serves, starting or running on `session`, the first where several are.
async fn on_it(
    shared: &AgentsShared,
    server: &ServerId,
    session: &SessionKey,
) -> Result<Option<AgentId>, String> {
    let (server, session) = (server.clone(), session.0.clone());
    let ids = shared
        .store
        .run(move |store| store.reads().served_there(&server, &session))
        .await
        .map_err(|err| err.to_string())?
        .map_err(|err| err.to_string())?;
    Ok(ids.iter().find_map(|id| AgentId::parse(id)))
}

/// Whether `agent` is up, with mail no turn has taken: some its server holds, or is
/// being handed now, perhaps for the session it moved off.
async fn holds_mail(shared: &AgentsShared, agent: &AgentId) -> Result<bool, String> {
    let id = agent.as_str().to_owned();
    shared
        .store
        .run(move |store| {
            let reads = store.reads();
            let up = reads
                .agent_state(&id)?
                .is_some_and(|state| matches!(state.as_str(), "starting" | "running"));
            Ok::<_, rusqlite::Error>(
                up && !reads
                    .mail(&id, &[MailboxState::Queued, MailboxState::QueuedInCodex])?
                    .is_empty(),
            )
        })
        .await
        .map_err(|err| err.to_string())?
        .map_err(|err| err.to_string())
}

#[cfg(test)]
mod tests {
    use bazhen_harness::HarnessId;
    use bazhen_protocol::names::LauncherName;

    use super::*;

    #[test]
    fn keeps_what_is_asked_only_of_a_server_whose_sessions_are_let_go() {
        let codex = ServerId::own(HarnessId::Codex);
        let through = |name| ServerId::of(HarnessId::Codex, LauncherName::parse(name));
        let releases = Releases::default();
        releases.serve(codex.clone());
        releases.serve(through("mine"));
        for server in [
            ServerId::own(HarnessId::ClaudeCode),
            codex.clone(),
            through("mine"),
            through("mine"),
            through("other"),
        ] {
            releases.unused(&server, "s-1".to_owned());
        }
        let kept: Vec<_> = releases
            .queues()
            .iter()
            .map(|queue| (queue.server.clone(), queue.asked.len()))
            .collect();
        assert_eq!(kept, [(codex, 1), (through("mine"), 2)]);
    }

    #[test]
    fn a_close_waits_on_no_server_but_its_agents_own() {
        let codex = ServerId::own(HarnessId::Codex);
        let releases = Releases::default();
        releases.serve(codex.clone());
        let agent = AgentId::mint(0, [0; 16]);
        let waited = crate::agents_testing::paused().block_on(async {
            let mut waited = Vec::new();
            for server in [ServerId::own(HarnessId::ClaudeCode), codex] {
                let from = Instant::now();
                releases.stopped(&server, &agent).await;
                waited.push(from.elapsed() >= STOPPED_WITHIN);
            }
            waited
        });
        assert_eq!(waited, [false, true]);
    }

    fn waiting(at: Instant, session: &str) -> Waiting {
        let asked = Asked::Session(Left {
            session: SessionKey(session.to_owned()),
            moved: None,
            untold: true,
            stop: false,
            said: false,
        });
        Waiting {
            at,
            failed: 0,
            asked,
        }
    }

    #[test]
    fn tries_a_session_waiting_twice_once_at_the_earlier_time() {
        let now = Instant::now();
        let (soon, late) = (waiting(now + SOON, "s-1"), waiting(now + AGAIN, "s-1"));
        let other = waiting(now + AGAIN, "s-2");
        let kept = [[&late, &other, &soon], [&soon, &other, &late]].map(|added| {
            let mut kept = Vec::new();
            for new in added {
                keep(&mut kept, new.clone());
            }
            kept
        });
        assert_eq!(kept, [[soon.clone(), other.clone()], [soon, other]]);
    }

    #[test]
    fn waits_twice_as_long_after_each_failed_try_up_to_a_minute() {
        let later = Later {
            wait: SOON,
            why: None,
        };
        let waits = [0, 1, 2, 5, 6, u32::MAX].map(|failed| later.wait(failed).as_secs());
        assert_eq!(waits, [1, 2, 4, 32, 60, 60]);
    }
}
