//! Picking up a session a harness's server unloaded ([`Observed::Unloaded`]): one clock for each
//! agent on it, which asks the server to load it again, from 1 s doubling to a minute apart,
//! until it is loaded, the agent is no longer served on it, or the connection it was unloaded on
//! is no longer the one up. A connection made again picks every bound session up itself.

use std::collections::HashMap;
use std::sync::{Arc, Mutex as StdMutex, MutexGuard, PoisonError};
use std::time::Duration;

use bazhen_harness::{Reloaded, SessionKey};
use bazhen_protocol::agents::HarnessId;
use bazhen_protocol::ids::AgentId;
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;

use crate::channel::rpc::Rpc;
use crate::hooks::channel::served_on;
use crate::routes::Shared;

/// The wait before a clock's first try.
const FIRST: Duration = Duration::from_secs(1);

/// The longest wait between tries: it doubles up to this.
const MOST: Duration = Duration::from_secs(60);

/// The clock running for each agent, by the connection its session was unloaded on.
#[derive(Debug, Default)]
struct Running {
    clocks: HashMap<AgentId, (Rpc, u64)>,
    next: u64,
}

/// One harness's reload clocks, each on `tracker` until `stop`.
#[derive(Debug)]
pub(super) struct Clocks {
    harness: HarnessId,
    running: StdMutex<Running>,
    tracker: TaskTracker,
    stop: CancellationToken,
}

impl Clocks {
    pub(super) fn new(harness: HarnessId, tracker: TaskTracker, stop: CancellationToken) -> Self {
        Self {
            harness,
            running: StdMutex::default(),
            tracker,
            stop,
        }
    }

    pub(super) fn harness(&self) -> HarnessId {
        self.harness
    }

    fn running(&self) -> MutexGuard<'_, Running> {
        self.running.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `agent`'s session, `session`, was unloaded on `on`: starts its clock, unless one already
    /// runs for it on `on`. One running for an older connection is replaced.
    pub(super) fn unloaded(
        self: &Arc<Self>,
        shared: &Shared,
        agent: AgentId,
        session: SessionKey,
        on: Rpc,
    ) {
        let mut running = self.running();
        if running
            .clocks
            .get(&agent)
            .is_some_and(|(running_on, _)| running_on.same(&on))
        {
            return;
        }
        running.next += 1;
        let id = running.next;
        running.clocks.insert(agent.clone(), (on.clone(), id));
        drop(running);
        let clock = Clock {
            clocks: Arc::clone(self),
            shared: shared.clone(),
            agent,
            session,
            on,
            id,
        };
        self.tracker.spawn(clock.run());
    }
}

/// One agent's clock.
struct Clock {
    clocks: Arc<Clocks>,
    shared: Shared,
    agent: AgentId,
    session: SessionKey,
    on: Rpc,
    id: u64,
}

impl Clock {
    async fn run(self) {
        let mut wait = FIRST;
        loop {
            let slept = tokio::time::sleep(wait);
            if self.clocks.stop.run_until_cancelled(slept).await.is_none() || !self.mine() {
                break;
            }
            match self.reload().await {
                Ok(true) => wait = (wait * 2).min(MOST),
                Ok(false) => break,
                Err(why) => {
                    tracing::warn!(
                        "bazhen: agent {}'s unloaded session can't be picked up yet: {why}",
                        self.agent.as_str()
                    );
                    wait = (wait * 2).min(MOST);
                }
            }
        }
        let mut running = self.clocks.running();
        if self.mine_in(&running) {
            running.clocks.remove(&self.agent);
        }
    }

    /// Whether this is still the agent's clock.
    fn mine(&self) -> bool {
        self.mine_in(&self.clocks.running())
    }

    fn mine_in(&self, running: &Running) -> bool {
        running
            .clocks
            .get(&self.agent)
            .is_some_and(|(_, id)| *id == self.id)
    }

    /// One try; whether to try again. It isn't once the session is loaded, the agent has left
    /// it, or the connection it was unloaded on is no longer up. What a load holds is told after
    /// what the server sent before it.
    async fn reload(&self) -> Result<bool, String> {
        let harness = self.clocks.harness;
        if served_on(&self.shared, harness, &self.session)
            .await?
            .as_ref()
            != Some(&self.agent)
        {
            return Ok(false);
        }
        let store = self.shared.store.clone();
        let bound = super::read_bound(&store, harness).map_err(|err| err.to_string())?;
        let Some(bound) = bound.into_iter().find(|b| b.agent == self.agent) else {
            return Ok(false);
        };
        let Some(channel) = self
            .shared
            .agents
            .as_ref()
            .and_then(|agents| agents.channel(harness).ok().flatten())
        else {
            return Ok(false);
        };
        // Under the lock from asking to its end, so no other request of the session's comes
        // between, and the reply read last is its own.
        let reloaded = {
            let mut locked = channel.locked().await;
            if !locked.is_on(&self.on) {
                return Ok(false);
            }
            let (session, Some(port)) = locked.parts() else {
                return Ok(false);
            };
            let reloading = channel.reloading(&self.on);
            match session.reload(&bound, port).await {
                Reloaded::NotYet => {
                    reloading.ended(None);
                    true
                }
                Reloaded::Loaded(facts) => {
                    reloading.ended(Some(facts));
                    false
                }
            }
        };
        Ok(reloaded)
    }
}
