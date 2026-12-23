//! Letting go of the sessions no agent is on any more. A harness's server keeps a session loaded,
//! and the processes it runs for it, while a connection is told of it, and the daemon's is told of
//! each session an agent of its started on or moved to. So once an agent ends, moves off a session
//! or fails to start on one, the daemon stops being told of it ([`Session::release`]). A session
//! let go is kept by its harness, and a respawn picks it up again.
//!
//! [`Session::release`]: bazhen_harness::Session::release

use std::collections::HashMap;
use std::sync::{Arc, Mutex as StdMutex, MutexGuard, PoisonError};
use std::time::Duration;

use bazhen_harness::{Reloaded, SessionKey};
use bazhen_protocol::agents::HarnessId;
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

/// The sessions agents are off, not yet let go, of each harness whose sessions [`drive`] lets go.
#[derive(Debug)]
pub(crate) struct Releases {
    asked: StdMutex<HashMap<&'static str, Vec<Left>>>,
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

impl Releases {
    /// Releases that try a session again after `again`.
    pub(crate) fn timed(again: Duration) -> Self {
        Self {
            asked: StdMutex::default(),
            due: Notify::new(),
            again,
        }
    }

    fn asked(&self) -> MutexGuard<'_, HashMap<&'static str, Vec<Left>>> {
        self.asked.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Keeps what is asked of `harness` from now on, for its [`drive`]. What is asked of any other
    /// is dropped: nothing is told of its sessions.
    pub(super) fn serve(&self, harness: HarnessId) {
        self.asked().entry(harness.as_str()).or_default();
    }

    /// `agent`, of `harness`, moved off `session` to another.
    pub(crate) fn moved(&self, harness: HarnessId, session: String, agent: AgentId) {
        self.ask(harness, session, Some(agent), false);
    }

    /// An agent of `harness` ended on `session`, or never came to be on it.
    pub(crate) fn unused(&self, harness: HarnessId, session: String) {
        self.ask(harness, session, None, false);
    }

    /// An agent of `harness` is on `session` again without having asked its server for it, so the
    /// session may have been let go.
    pub(crate) fn back(&self, harness: HarnessId, session: String) {
        self.ask(harness, session, None, true);
    }

    fn ask(&self, harness: HarnessId, session: String, moved: Option<AgentId>, untold: bool) {
        if let Some(asked) = self.asked().get_mut(harness.as_str()) {
            asked.push(Left {
                session: SessionKey(session),
                moved,
                untold,
            });
            self.due.notify_waiters();
        }
    }

    /// What was asked of `harness`, once anything was.
    async fn next(&self, harness: HarnessId) -> Vec<Left> {
        loop {
            // Enabled before the sessions are read, so one asked after the read wakes it.
            let mut notified = std::pin::pin!(self.due.notified());
            notified.as_mut().enable();
            let left = self.asked().get_mut(harness.as_str()).map(std::mem::take);
            if let Some(left) = left.filter(|left| !left.is_empty()) {
                return left;
            }
            notified.await;
        }
    }
}

/// Lets go of each session of the harness of `clocks` its agents are off, one at a time, until
/// `stop`.
pub(super) async fn drive(shared: Shared, clocks: Arc<Clocks>, stop: CancellationToken) {
    let releases = Arc::clone(&shared.hooks.releases);
    let mut waiting: Vec<(Instant, Left)> = Vec::new();
    loop {
        let first = waiting.iter().map(|(at, _)| *at).min();
        let slept = async {
            match first {
                Some(at) => tokio::time::sleep_until(at).await,
                None => std::future::pending().await,
            }
        };
        let due = tokio::select! {
            () = stop.cancelled() => return,
            left = releases.next(clocks.harness()) => left,
            () = slept => {
                let now = Instant::now();
                let (due, later) = waiting.into_iter().partition(|(at, _)| *at <= now);
                waiting = later;
                let due: Vec<(Instant, Left)> = due;
                due.into_iter().map(|(_, left)| left).collect()
            }
        };
        for mut left in due {
            let tried = let_go(&shared, &clocks, &mut left);
            let later = match stop.run_until_cancelled(tried).await {
                None => return,
                Some(Ok(())) => continue,
                Some(Err(later)) => later,
            };
            if let Some(why) = later.why {
                tracing::warn!(
                    "bazhen: {}'s session {} isn't let go yet: {why}",
                    clocks.harness().as_str(),
                    left.session.0
                );
            }
            if !waiting.iter().any(|(_, waits)| *waits == left) {
                waiting.push((Instant::now() + later.wait, left));
            }
        }
    }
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
    let harness = clocks.harness();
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
        .and_then(|agents| agents.channel(harness).ok().flatten())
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
    if let Some(agent) = on_it(shared, harness, &left.session)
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
    match on_it(shared, harness, &left.session)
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

/// An agent of `harness` starting or running on `session`, the first where several are.
async fn on_it(
    shared: &Shared,
    harness: HarnessId,
    session: &SessionKey,
) -> Result<Option<AgentId>, String> {
    let session = session.0.clone();
    let served = shared
        .store
        .run(move |store| store.reads().served_by(harness, &session))
        .await
        .map_err(|err| err.to_string())?
        .map_err(|err| err.to_string())?;
    Ok(served.iter().find_map(|id| AgentId::parse(id)))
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
    use super::*;

    #[test]
    fn keeps_what_is_asked_only_of_a_harness_whose_sessions_are_let_go() {
        let releases = Releases::default();
        releases.serve(HarnessId::Codex);
        for harness in [HarnessId::ClaudeCode, HarnessId::Codex] {
            releases.unused(harness, "s-1".to_owned());
        }
        let kept: Vec<_> = releases
            .asked()
            .iter()
            .map(|(harness, left)| (*harness, left.len()))
            .collect();
        assert_eq!(kept, [(HarnessId::Codex.as_str(), 1)]);
    }
}
