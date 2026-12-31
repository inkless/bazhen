//! Picking up a session a harness's server unloaded ([`Observed::Unloaded`]): one clock for each
//! agent on it, which asks the server to load it again, from 1 s doubling to a minute apart,
//! until it is loaded, the agent is no longer served on it, or the connection it was unloaded on
//! is no longer the one up. A connection made again picks every bound session up itself.

use std::collections::HashMap;
use std::sync::{Arc, Mutex as StdMutex, MutexGuard, PoisonError};
use std::time::Duration;

use bazhen_harness::{Reloaded, ServerId, SessionKey};
use bazhen_protocol::ids::AgentId;
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;

use crate::agents_shared::AgentsShared;
use crate::channel::rpc::Rpc;
use crate::hooks::channel::served_on;
use crate::promised::MemoryMoment;
use crate::reminders::{self, Due, Over};

/// The wait before a clock's first try.
const FIRST: Duration = Duration::from_secs(1);

/// The longest wait between tries: it doubles up to this.
const MOST: Duration = Duration::from_secs(60);

/// The clock running for each agent.
#[derive(Debug, Default)]
struct Running {
    clocks: HashMap<AgentId, Entry>,
    next: u64,
}

/// An agent's clock: the session it picks up, the connection that session was unloaded on, and
/// whether it was unloaded again since the clock's try began, which the try may have missed.
#[derive(Debug)]
struct Entry {
    on: Rpc,
    session: SessionKey,
    id: u64,
    again: bool,
}

/// One server's reload clocks, each on `tracker` until `stop`.
#[derive(Debug)]
pub(super) struct Clocks {
    server: ServerId,
    running: StdMutex<Running>,
    tracker: TaskTracker,
    stop: CancellationToken,
}

impl Clocks {
    pub(super) fn new(server: ServerId, tracker: TaskTracker, stop: CancellationToken) -> Self {
        Self {
            server,
            running: StdMutex::default(),
            tracker,
            stop,
        }
    }

    pub(super) fn server(&self) -> &ServerId {
        &self.server
    }

    fn running(&self) -> MutexGuard<'_, Running> {
        self.running.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `agent`'s session, `session`, was unloaded on `on`: starts its clock, unless one already
    /// runs for that session on `on`, which then tries again even should its try under way load
    /// it. One running for another session, or for an older connection, is replaced.
    pub(super) fn unloaded(
        self: &Arc<Self>,
        shared: &AgentsShared,
        agent: AgentId,
        session: SessionKey,
        on: Rpc,
    ) {
        let mut running = self.running();
        if let Some(entry) = running.clocks.get_mut(&agent)
            && entry.on.same(&on)
            && entry.session == session
        {
            entry.again = true;
            return;
        }
        running.next += 1;
        let id = running.next;
        let entry = Entry {
            on: on.clone(),
            session: session.clone(),
            id,
            again: false,
        };
        running.clocks.insert(agent.clone(), entry);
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

    /// `agent`'s session, `session`, was compacted, as `on` told: it is given its instructions
    /// again there, and then what it is to be reminded of.
    pub(super) fn instruct(
        &self,
        shared: &AgentsShared,
        agent: AgentId,
        session: SessionKey,
        on: Rpc,
    ) {
        let (shared, server) = (shared.clone(), self.server.clone());
        self.tracker.spawn(async move {
            super::instruct::give(&shared, &server, &agent, &session.0, &on).await;
            let over = Over::Server {
                server: &server,
                session: &session.0,
                on: &on,
            };
            reminders::remind(&shared, &agent, MemoryMoment::Shortened, over).await;
        });
    }

    /// Does what is `due`, by a reading of `agent`'s memory on `session` as `on` told it.
    pub(super) fn filled(
        &self,
        shared: &AgentsShared,
        agent: AgentId,
        session: SessionKey,
        on: Rpc,
        due: Due,
    ) {
        if due == Due::Nothing {
            return;
        }
        let (shared, server) = (shared.clone(), self.server.clone());
        self.tracker.spawn(async move {
            let over = Over::Server {
                server: &server,
                session: &session.0,
                on: &on,
            };
            reminders::answer(&shared, &agent, due, over).await;
        });
    }
}

/// One agent's clock.
struct Clock {
    clocks: Arc<Clocks>,
    shared: AgentsShared,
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
            if self.clocks.stop.run_until_cancelled(slept).await.is_none() || !self.began() {
                break;
            }
            match self.reload().await {
                Ok(true) => wait = (wait * 2).min(MOST),
                // Unloaded again while it tried: the next try is as a new clock's first.
                Ok(false) if self.again() => wait = FIRST,
                Ok(false) => return,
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

    /// Whether this is still the agent's clock, a try of it beginning: what was unloaded before
    /// now, the try picks up.
    fn began(&self) -> bool {
        let mut running = self.clocks.running();
        match running.clocks.get_mut(&self.agent) {
            Some(entry) if entry.id == self.id => {
                entry.again = false;
                true
            }
            _ => false,
        }
    }

    /// Whether the session was unloaded again while the try that ends now ran. If it wasn't, the
    /// clock ends here, in the same hold of the lock an unload joins it under, so none is lost.
    fn again(&self) -> bool {
        let mut running = self.clocks.running();
        let again = running
            .clocks
            .get(&self.agent)
            .is_some_and(|entry| entry.id == self.id && entry.again);
        if !again && self.mine_in(&running) {
            running.clocks.remove(&self.agent);
        }
        again
    }

    fn mine_in(&self, running: &Running) -> bool {
        running
            .clocks
            .get(&self.agent)
            .is_some_and(|entry| entry.id == self.id)
    }

    /// One try; whether to try again. It isn't once the session is loaded, the agent has left
    /// it, or the connection it was unloaded on is no longer up. What a load holds is told after
    /// what the server sent before it.
    async fn reload(&self) -> Result<bool, String> {
        let server = &self.clocks.server;
        let Some(channel) = self
            .shared
            .agents
            .as_ref()
            .and_then(|agents| agents.channel(server).ok().flatten())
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
            // Read under the lock, so a move off the session can't come between.
            if served_on(&self.shared, server, &self.session)
                .await?
                .as_ref()
                != Some(&self.agent)
            {
                return Ok(false);
            }
            let Some(bound) = super::read_bound_of(&self.shared.store, &self.agent).await? else {
                return Ok(false);
            };
            let Some((session, pickup)) = locked.pickup() else {
                return Ok(false);
            };
            match session.reload(&bound, &pickup).await {
                Reloaded::NotYet => {
                    pickup.ended(None);
                    true
                }
                Reloaded::Loaded(facts) => {
                    pickup.ended(Some(facts));
                    crate::mail::told_again(&self.shared, &self.agent);
                    false
                }
            }
        };
        Ok(reloaded)
    }
}
