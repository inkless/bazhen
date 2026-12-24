//! Letting go of the sessions no agent is on any more. A harness's server keeps a session loaded,
//! and the processes it runs for it, while a connection is told of it, and the daemon's is told of
//! each session an agent of its started on or moved to. So once an agent ends, moves off a session
//! or fails to start on one, the daemon stops being told of it ([`Session::release`]). A session
//! let go is kept by its harness, and a respawn picks it up again.
//!
//! [`Session::release`]: bazhen_harness::Session::release

use std::sync::{Arc, Mutex as StdMutex, MutexGuard, PoisonError};
use std::time::Duration;

use bazhen_harness::{Reloaded, ServerId, SessionKey};
use bazhen_protocol::ids::AgentId;
use bazhen_protocol::mail::MailboxState;
use tokio::sync::Notify;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::reload::Clocks;
use crate::channel::reconnect::Locked;
use crate::channel::rpc::Rpc;
use crate::routes::Shared;

/// The wait before a session that couldn't be let go yet is tried again.
const AGAIN: Duration = Duration::from_secs(60);

/// The same where an agent may be on a session the daemon isn't told of.
const SOON: Duration = Duration::from_secs(1);

/// A session an agent is off, or is back on.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Left {
    session: SessionKey,
    /// The agent that moved off it to another, which its server may hold mail for there still.
    moved: Option<AgentId>,
    /// Whether the daemon may not be told of it now, so an agent found on it has it picked up.
    untold: bool,
}

/// What is asked of a server's sessions.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Asked {
    /// The session the agent is bound to, on whichever server, once that is read.
    Of { agent: AgentId, untold: bool },
    /// This one.
    Session(Left),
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
    asked: StdMutex<Vec<(ServerId, Vec<Asked>)>>,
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
            asked: StdMutex::default(),
            due: Notify::new(),
            again,
        }
    }

    fn asked(&self) -> MutexGuard<'_, Vec<(ServerId, Vec<Asked>)>> {
        self.asked.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Keeps what is asked of `server` from now on, for its [`drive`]. What is asked of any other
    /// is dropped: nothing is told of its sessions.
    pub(super) fn serve(&self, server: ServerId) {
        let mut asked = self.asked();
        if !asked.iter().any(|(served, _)| *served == server) {
            asked.push((server, Vec::new()));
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

    /// `agent` ended on the session it is bound to.
    pub(crate) fn ended(&self, agent: &AgentId) {
        self.ask_of(agent, false);
    }

    /// `agent` is on its session again without having asked its server for it, so the session may
    /// have been let go.
    pub(crate) fn back(&self, agent: &AgentId) {
        self.ask_of(agent, true);
    }

    fn ask(&self, server: &ServerId, session: String, moved: Option<AgentId>) {
        let mut asked = self.asked();
        if let Some((_, asked)) = asked.iter_mut().find(|(served, _)| served == server) {
            asked.push(Asked::Session(Left {
                session: SessionKey(session),
                moved,
                untold: false,
            }));
            self.due.notify_waiters();
        }
    }

    fn ask_of(&self, agent: &AgentId, untold: bool) {
        for (_, asked) in self.asked().iter_mut() {
            asked.push(Asked::Of {
                agent: agent.clone(),
                untold,
            });
        }
        self.due.notify_waiters();
    }

    /// What was asked of `server`, once anything was.
    async fn next(&self, server: &ServerId) -> Vec<Asked> {
        loop {
            // Enabled before the sessions are read, so one asked after the read wakes it.
            let mut notified = std::pin::pin!(self.due.notified());
            notified.as_mut().enable();
            let left = self
                .asked()
                .iter_mut()
                .find(|(served, _)| served == server)
                .map(|(_, asked)| std::mem::take(asked));
            if let Some(left) = left.filter(|left| !left.is_empty()) {
                return left;
            }
            notified.await;
        }
    }
}

/// Lets go of each session of the server of `clocks` its agents are off, one at a time, until
/// `stop`.
pub(super) async fn drive(shared: Shared, clocks: Arc<Clocks>, stop: CancellationToken) {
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
        let due: Vec<(u32, Asked)> = tokio::select! {
            () = stop.cancelled() => return,
            asked = releases.next(clocks.server()) => {
                asked.into_iter().map(|asked| (0, asked)).collect()
            }
            () = slept => {
                let now = Instant::now();
                let (due, later) = waiting.into_iter().partition(|waits| waits.at <= now);
                waiting = later;
                let due: Vec<Waiting> = due;
                due.into_iter().map(|waits| (waits.failed, waits.asked)).collect()
            }
        };
        for (failed, mut asked) in due {
            let tried = settle(&shared, &clocks, &mut asked);
            let later = match stop.run_until_cancelled(tried).await {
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
async fn settle(shared: &Shared, clocks: &Arc<Clocks>, asked: &mut Asked) -> Result<(), Later> {
    if let Asked::Of { agent, untold } = asked {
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
        });
    }
    match asked {
        Asked::Session(left) => let_go(shared, clocks, left).await,
        Asked::Of { .. } => Ok(()),
    }
}

/// The session of `server`'s that `agent` is bound to, if it is to one.
async fn bound_to(
    shared: &Shared,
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
/// picked up again.
async fn let_go(shared: &Shared, clocks: &Arc<Clocks>, left: &mut Left) -> Result<(), Later> {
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
        return Ok(());
    };
    // Read under the lock, so a move onto it can't come between.
    let wait = if left.untold { SOON } else { again };
    if let Some(agent) = on_it(shared, server, &left.session)
        .await
        .map_err(failed(wait))?
    {
        if left.untold {
            let picked_up = pick_up(shared, clocks, &mut locked, on, agent, left).await;
            return picked_up.map_err(failed(SOON));
        }
        return Ok(());
    }
    if let Some(agent) = &left.moved
        && holds_mail(shared, agent).await.map_err(failed(again))?
    {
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
    pickup.ended(None);
    match on_it(shared, server, &left.session)
        .await
        .map_err(failed(SOON))?
    {
        Some(agent) => pick_up(shared, clocks, &mut locked, on, agent, left)
            .await
            .map_err(failed(SOON)),
        None => released.map_err(|err| failed(again)(err.to_string())),
    }
}

/// Has the server tell the daemon of `left` again, for `agent` on it: now, or on its clock where
/// the server can't yet.
async fn pick_up(
    shared: &Shared,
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
        Reloaded::Loaded(facts) => pickup.ended(Some(facts)),
        Reloaded::NotYet => {
            pickup.ended(None);
            clocks.unloaded(shared, agent, left.session.clone(), on);
        }
    }
    Ok(())
}

/// An agent `server` serves, starting or running on `session`, the first where several are.
async fn on_it(
    shared: &Shared,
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
async fn holds_mail(shared: &Shared, agent: &AgentId) -> Result<bool, String> {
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
            .asked()
            .iter()
            .map(|(server, left)| (server.clone(), left.len()))
            .collect();
        assert_eq!(kept, [(codex, 1), (through("mine"), 2)]);
    }

    fn waiting(at: Instant, session: &str) -> Waiting {
        let asked = Asked::Session(Left {
            session: SessionKey(session.to_owned()),
            moved: None,
            untold: true,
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
