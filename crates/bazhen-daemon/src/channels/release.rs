//! Letting go of the sessions no agent is on any more. A harness's server keeps a session loaded,
//! and the processes it runs for it, while a connection is told of it, and the daemon's is told of
//! each session an agent of its started on or moved to. So once an agent ends, moves off a session
//! or fails to start on one, the daemon stops being told of it ([`Session::release`]). A session
//! let go is kept by its harness, and a respawn picks it up again.
//!
//! [`Session::release`]: bazhen_harness::Session::release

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
use crate::routes::Shared;

/// The wait before a session that couldn't be let go yet is tried again.
const AGAIN: Duration = Duration::from_secs(60);

/// A session an agent is off.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Left {
    session: SessionKey,
    /// The agent that moved off it to another, which its server may hold mail for there still.
    moved: Option<AgentId>,
}

/// The sessions agents are off, not yet let go.
#[derive(Debug)]
pub(crate) struct Releases {
    asked: StdMutex<Vec<(HarnessId, Left)>>,
    due: Notify,
    again: Duration,
}

impl Default for Releases {
    fn default() -> Self {
        Self::timed(AGAIN)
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

    fn asked(&self) -> MutexGuard<'_, Vec<(HarnessId, Left)>> {
        self.asked.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `agent`, of `harness`, moved off `session` to another.
    pub(crate) fn moved(&self, harness: HarnessId, session: String, agent: AgentId) {
        self.ask(harness, session, Some(agent));
    }

    /// An agent of `harness` ended on `session`, or never came to be on it.
    pub(crate) fn unused(&self, harness: HarnessId, session: String) {
        self.ask(harness, session, None);
    }

    fn ask(&self, harness: HarnessId, session: String, moved: Option<AgentId>) {
        let session = SessionKey(session);
        self.asked().push((harness, Left { session, moved }));
        self.due.notify_waiters();
    }

    /// The sessions of `harness` agents are off, once there are any.
    async fn next(&self, harness: HarnessId) -> Vec<Left> {
        loop {
            // Enabled before the sessions are read, so one asked after the read wakes it.
            let mut notified = std::pin::pin!(self.due.notified());
            notified.as_mut().enable();
            let left: Vec<Left> = {
                let mut asked = self.asked();
                let (its, others) = std::mem::take(&mut *asked)
                    .into_iter()
                    .partition(|(of, _)| *of == harness);
                *asked = others;
                its
            }
            .into_iter()
            .map(|(_, left)| left)
            .collect();
            if !left.is_empty() {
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
        for left in due {
            let tried = let_go(&shared, &clocks, &left);
            let again = match stop.run_until_cancelled(tried).await {
                None => return,
                Some(Ok(again)) => again,
                Some(Err(why)) => {
                    tracing::warn!(
                        "bazhen: {}'s session {} isn't let go yet: {why}",
                        clocks.harness().as_str(),
                        left.session.0
                    );
                    true
                }
            };
            if again && !waiting.iter().any(|(_, waits)| *waits == left) {
                waiting.push((Instant::now() + releases.again, left));
            }
        }
    }
}

/// One try at letting go of `left`; whether to try again. It isn't let go while an agent is on it,
/// nor while its server may hold mail there for an agent that moved off it and is still up: only who
/// is told of the session hears the mail was taken. An ended agent's isn't confirmed taken anyway.
/// With no connection up there is nothing to let go: the next picks up only the sessions agents are
/// on.
///
/// An agent started again meanwhile records that before it asks for its session, but its asking
/// doesn't wait for the lock: so who is on it is read again after, and one that is has the session
/// picked up again.
async fn let_go(shared: &Shared, clocks: &Arc<Clocks>, left: &Left) -> Result<bool, String> {
    let harness = clocks.harness();
    let Some(channel) = shared
        .agents
        .as_ref()
        .and_then(|agents| agents.channel(harness).ok().flatten())
    else {
        return Ok(false);
    };
    let Some(on) = channel.connection() else {
        return Ok(false);
    };
    let mut locked = channel.locked().await;
    if !locked.is_on(&on) {
        return Ok(false);
    }
    // Read under the lock, so a move onto it can't come between.
    if on_it(shared, harness, &left.session).await?.is_some() {
        return Ok(false);
    }
    if let Some(agent) = &left.moved
        && holds_mail(shared, agent).await?
    {
        return Ok(true);
    }
    let Some((session, pickup)) = locked.pickup() else {
        return Ok(false);
    };
    let released = session.release(&left.session, &pickup).await;
    let Some(agent) = on_it(shared, harness, &left.session).await? else {
        pickup.ended(None);
        return released.map(|()| false).map_err(|err| err.to_string());
    };
    let Some(bound) = super::read_bound_of(&shared.store, &agent).await? else {
        pickup.ended(None);
        return Ok(false);
    };
    match session.reload(&bound, &pickup).await {
        Reloaded::Loaded(facts) => pickup.ended(Some(facts)),
        Reloaded::NotYet => {
            pickup.ended(None);
            clocks.unloaded(shared, agent, left.session.clone(), on);
        }
    }
    Ok(false)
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

/// Whether `agent` is up, with mail its server took for it and no turn has.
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
                up && !reads.mail(&id, &[MailboxState::QueuedInCodex])?.is_empty(),
            )
        })
        .await
        .map_err(|err| err.to_string())?
        .map_err(|err| err.to_string())
}
