//! Which agents are on which server elsewhere, and a socket to each for as long as one is.

use std::collections::{HashMap, HashSet};
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use bazhen_protocol::ids::AgentId;
use serde_json::{Map, Value};
use tokio::sync::watch;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;

use crate::frame::{Told, Tool};
use crate::limits::{FIRST, LAST, SETTLED, TIMES, Times};
use crate::socket::{self, Server};

/// What does the work of a call, as the agent it is from.
pub trait Lender: Send + Sync {
    /// The tools, the same for every agent.
    fn tools(&self) -> Vec<Tool>;

    /// What is to stand among the instructions of `agent`'s session: that there are tools, and how
    /// they are called, which opencode doesn't show a model by itself. Or why that isn't known.
    fn words<'a>(&'a self, agent: &'a AgentId) -> Later<'a, Result<String, String>>;

    /// Does what `agent` asks of `tool`, one of [`Lender::tools`]. Whether the agent may, and
    /// whether it is still open, is read here, at each call.
    fn call<'a>(
        &'a self,
        agent: &'a AgentId,
        tool: &'a str,
        arguments: Map<String, Value>,
    ) -> Later<'a, Told>;
}

/// What is there once it was awaited.
pub type Later<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Where an agent's session was last seen by its own starter, on the right server.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Place {
    pub session: String,
    pub at: SocketAddr,
    /// The session's folder, as the server names it.
    pub folder: String,
}

/// One socket's server and folder.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct Key {
    pub(crate) at: SocketAddr,
    pub(crate) folder: String,
}

impl Place {
    fn key(&self) -> Key {
        Key {
            at: self.at,
            folder: self.folder.clone(),
        }
    }
}

#[derive(Debug)]
struct Placed {
    place: Place,
    since: Instant,
    /// Whether its session was told of the tools.
    told: bool,
    /// Whether its messages go to it all the same, as the server didn't take what it was to be told.
    passed: bool,
}

#[derive(Debug, Default)]
struct State {
    agents: HashMap<AgentId, Placed>,
    /// Where agents were that have ended, whose sessions are still told of the tools.
    ended: Vec<Place>,
}

#[derive(Debug, Default)]
struct Inner {
    state: Mutex<State>,
    changed: watch::Sender<()>,
}

/// Which agents are where. It is kept in memory alone: a daemon that starts again is told of each
/// by the agent's own starter, which runs on.
#[derive(Debug, Clone, Default)]
pub struct Lent(Arc<Inner>);

impl Lent {
    fn state(&self) -> MutexGuard<'_, State> {
        self.0.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `agent`'s session is at `place`, or can't be reached now.
    pub fn put(&self, agent: &AgentId, place: Option<Place>) {
        let mut state = self.state();
        let known = state.agents.get(agent).map(|placed| &placed.place);
        if known == place.as_ref() {
            return;
        }
        state.agents.remove(agent);
        if let Some(place) = place {
            let placed = Placed {
                place,
                since: Instant::now(),
                told: false,
                passed: false,
            };
            state.agents.insert(agent.clone(), placed);
        }
        drop(state);
        self.0.changed.send_replace(());
    }

    /// `agent` has ended, so its session is lent nothing any more.
    pub fn ended(&self, agent: &AgentId) {
        let mut state = self.state();
        if let Some(placed) = state.agents.remove(agent) {
            state.ended.push(placed.place);
            drop(state);
            self.0.changed.send_replace(());
        }
    }

    /// How long until it is asked again whether `agent` may be handed its first message, which waits
    /// for the tools to answer it with, but not for long. None once it may.
    pub fn waits(&self, agent: &AgentId) -> Option<Duration> {
        let state = self.state();
        let placed = state
            .agents
            .get(agent)
            .filter(|it| !it.told && !it.passed)?;
        let left = FIRST.saturating_sub(placed.since.elapsed());
        (!left.is_zero()).then(|| left.min(SETTLED))
    }

    pub(crate) fn changes(&self) -> watch::Receiver<()> {
        self.0.changed.subscribe()
    }

    /// The agents on the server `at`, each by its session, whatever folder that is in.
    pub(crate) fn sessions(&self, at: SocketAddr) -> HashMap<String, AgentId> {
        let state = self.state();
        let here = state.agents.iter().filter(|(_, it)| it.place.at == at);
        here.map(|(agent, it)| (it.place.session.clone(), agent.clone()))
            .collect()
    }

    /// The sessions of agents that the socket `key` is for.
    pub(crate) fn sessions_in(&self, key: &Key) -> Vec<String> {
        let state = self.state();
        let here = state.agents.values().filter(|it| it.place.key() == *key);
        here.map(|it| it.place.session.clone()).collect()
    }

    /// Those of them not told of the tools yet.
    pub(crate) fn untold(&self, key: &Key) -> Vec<(AgentId, Place)> {
        let state = self.state();
        let here = state.agents.iter();
        here.filter(|(_, it)| !it.told && it.place.key() == *key)
            .map(|(agent, it)| (agent.clone(), it.place.clone()))
            .collect()
    }

    /// `agent` was told of the tools at `place`.
    pub fn told(&self, agent: &AgentId, place: &Place) {
        if let Some(placed) = self.state().agents.get_mut(agent)
            && placed.place == *place
        {
            placed.told = true;
        }
    }

    /// `agent` can't be told of the tools at `place` now, and gets its messages all the same. Says
    /// whether that is new.
    pub(crate) fn passes(&self, agent: &AgentId, place: &Place) -> bool {
        let mut state = self.state();
        let placed = state.agents.get_mut(agent).filter(|it| it.place == *place);
        placed.is_some_and(|placed| !std::mem::replace(&mut placed.passed, true))
    }

    fn keys(&self) -> HashSet<Key> {
        let state = self.state();
        state.agents.values().map(|it| it.place.key()).collect()
    }

    fn take_ended(&self) -> Vec<Place> {
        std::mem::take(&mut self.state().ended)
    }
}

/// Keeps a socket to each server and folder an agent is on, which lends what `lender` has, until
/// `stop`.
pub async fn follow(lent: Lent, lender: Arc<dyn Lender>, stop: CancellationToken) {
    follow_within(lent, lender, stop, TIMES).await;
}

/// As [`follow`], with these `times`.
pub(crate) async fn follow_within(
    lent: Lent,
    lender: Arc<dyn Lender>,
    stop: CancellationToken,
    times: Times,
) {
    let mut changes = lent.changes();
    let mut open: HashMap<Key, CancellationToken> = HashMap::new();
    let mut servers: HashMap<SocketAddr, Arc<Server>> = HashMap::new();
    let sockets = TaskTracker::new();
    loop {
        changes.borrow_and_update();
        let keys = lent.keys();
        open.retain(|key, over| {
            let stays = keys.contains(key);
            if !stays {
                over.cancel();
            }
            stays
        });
        // One that is still being asked stays, so that those questions go on counting.
        servers.retain(|_, server| Arc::strong_count(server) > 1 || server.is_asked());
        let mut server_at = |at| {
            let new = || Server::new(at, lent.clone(), Arc::clone(&lender), times);
            Arc::clone(servers.entry(at).or_insert_with(|| Arc::new(new())))
        };
        for key in keys {
            open.entry(key.clone()).or_insert_with(|| {
                let over = CancellationToken::new();
                sockets.spawn(socket::keep(server_at(key.at), key, over.clone()));
                over
            });
        }
        for place in lent.take_ended() {
            // One that can't be reached keeps the words, which say what it means that the tools are
            // missing.
            sockets.spawn(socket::untell(server_at(place.at), place));
        }
        tokio::select! {
            () = stop.cancelled() => break,
            _ = changes.changed() => {}
        }
    }
    for over in open.values() {
        over.cancel();
    }
    sockets.close();
    // Each ends its own calls within this.
    let _ = tokio::time::timeout(LAST * 2, sockets.wait()).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn agent(n: u8) -> AgentId {
        AgentId::parse(&format!("agent_019000000000700080000000000000{n:02x}")).unwrap()
    }

    fn place(session: &str, port: u16) -> Place {
        Place {
            session: session.to_owned(),
            at: SocketAddr::from(([127, 0, 0, 1], port)),
            folder: "/work".to_owned(),
        }
    }

    #[test]
    fn needs_one_socket_for_all_agents_of_a_server_and_folder_and_none_for_no_agent() {
        let lent = Lent::default();
        lent.put(&agent(1), Some(place("ses_a", 1)));
        lent.put(&agent(2), Some(place("ses_b", 1)));
        assert_eq!(lent.keys().len(), 1);
        let other = Place {
            folder: "/other".to_owned(),
            ..place("ses_c", 1)
        };
        lent.put(&agent(3), Some(other));
        lent.put(&agent(4), Some(place("ses_d", 2)));
        assert_eq!(lent.keys().len(), 3);
        for n in 1..=3 {
            lent.ended(&agent(n));
        }
        lent.put(&agent(4), None);
        assert_eq!(lent.keys().len(), 0);
        assert_eq!(lent.take_ended().len(), 3, "one away has not ended");
    }

    #[test]
    fn holds_the_first_message_until_the_tools_are_told_of_and_not_for_ever() {
        let lent = Lent::default();
        assert_eq!(lent.waits(&agent(1)), None);
        lent.put(&agent(1), Some(place("ses_a", 1)));
        assert!(lent.waits(&agent(1)).is_some_and(|wait| wait <= SETTLED));
        // Of a place it has left.
        lent.told(&agent(1), &place("ses_a", 2));
        assert!(lent.waits(&agent(1)).is_some());
        lent.told(&agent(1), &place("ses_a", 1));
        assert_eq!(lent.waits(&agent(1)), None);
        // Its state is told again and again.
        lent.put(&agent(1), Some(place("ses_a", 1)));
        assert_eq!(lent.waits(&agent(1)), None);

        lent.put(&agent(2), Some(place("ses_b", 1)));
        if let Some(placed) = lent.state().agents.get_mut(&agent(2)) {
            placed.since = Instant::now().checked_sub(FIRST).unwrap();
        }
        assert_eq!(lent.waits(&agent(2)), None);
    }
}
