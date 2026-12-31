//! One socket: opened only to a server that has a session of an agent here, opened again after a
//! cut, and each call on it told apart by the session that made it.

use std::collections::{HashMap, HashSet};
use std::net::SocketAddr;
use std::sync::{Arc, Mutex, PoisonError};

use bazhen_opencode::ApiError;
use bazhen_protocol::ids::AgentId;
use futures_util::{SinkExt as _, StreamExt as _};
use tokio::net::TcpStream;
use tokio::sync::Semaphore;
use tokio::task::JoinSet;
use tokio::time::{Instant, sleep, sleep_until, timeout, timeout_at};
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_util::sync::CancellationToken;

use crate::frame::{self, Call, Heard, Told, heard};
use crate::lending::{Key, Lender, Lent, Place};
use crate::limits::{
    ABOVE, AGAIN, ASKED_AT_ONCE, AT_ONCE, LAST, MESSAGE, ON_A_SOCKET, OPEN, SETTLED, Times,
    WAITING, WORDS, WRITE,
};

/// The name the tools go by there, as `tools.bazhen`.
const NAME: &str = "bazhen";

const STRANGER: &str = "This session is not one of Bazhen's agents, so nothing was done.";
const UNTOLD: &str =
    "Bazhen could not find out which session this call is from, so nothing was done. Try again.";
const TOO_MANY: &str = "Too many calls at once, so nothing was done. Try again.";
const STOPPING: &str = "Bazhen is stopping, so nothing was done. Try again in a minute.";
const LATE: &str = "Bazhen did not finish this in time. It may have been done all the same.";

type Socket = WebSocketStream<TcpStream>;

/// Whether a socket ended by itself or as it was to.
#[derive(Debug, PartialEq, Eq)]
enum Ended {
    Cut,
    Over,
}

/// Has a socket for `key`, which `server` is at, until `over`, opened again each time it is cut.
pub(crate) async fn keep(server: Arc<Server>, key: Key, over: CancellationToken) {
    let [first, last] = AGAIN;
    let mut pause = first;
    loop {
        let began = Instant::now();
        let opened = tokio::select! {
            biased;
            () = over.cancelled() => return,
            opened = timeout(OPEN, open(&server, &key, began + OPEN)) => opened,
        };
        match opened {
            Ok(Ok(socket)) => {
                if serve(socket, &server, &key, &over).await == Ended::Over {
                    return;
                }
            }
            Ok(Err(why)) => tracing::debug!("lent no tools at {}: {why}", key.at),
            Err(_) => tracing::debug!("lent no tools at {}: it took too long", key.at),
        }
        if began.elapsed() >= last {
            pause = first;
        }
        tokio::select! {
            () = over.cancelled() => return,
            () = sleep(pause) => {}
        }
        pause = last.min(pause * 2);
    }
}

/// Opens the socket, and only to a server that has the session of an agent: another may be behind the
/// port by now. It is asked before the connection is made and again after, as it may change between.
///
/// Nor is one opened where what leads there names another folder in the place of this one: its tools
/// would be lent to that one, and taken from the socket that is for it.
async fn open(server: &Server, key: &Key, by: Instant) -> Result<Socket, String> {
    let at = key.at;
    ours(server, key, by).await?;
    let folder = key.folder.clone();
    let taken = move |by| bazhen_opencode::takes_folder(at, &folder, by);
    match server.asks(by, taken).await? {
        Ok(false) => return Err("what leads there names another folder".to_owned()),
        Err(ApiError::Io(why)) => return Err(why.to_string()),
        // One that doesn't say which folder it takes is taken at its word.
        Ok(true) | Err(_) => {}
    }
    let stream = TcpStream::connect(at).await.map_err(|e| e.to_string())?;
    ours(server, key, by).await?;
    let path = bazhen_opencode::lending_path(NAME, &key.folder);
    let config = WebSocketConfig::default()
        .max_message_size(Some(MESSAGE))
        .max_frame_size(Some(MESSAGE));
    let asked = format!("ws://{at}{path}");
    let opening = tokio_tungstenite::client_async_with_config(asked, stream, Some(config));
    Ok(opening.await.map_err(|e| e.to_string())?.0)
}

/// That the server now at the address has the session of an agent that is to be there.
async fn ours(server: &Server, key: &Key, by: Instant) -> Result<(), String> {
    let (at, sessions) = (key.at, server.lent.sessions_in(key));
    let found = server.asks(by, move |by| {
        let mut answers = sessions.iter().map(|one| bazhen_opencode::has(at, one, by));
        answers.any(|has| has.unwrap_or(false))
    });
    if found.await? {
        Ok(())
    } else {
        Err("no session of an agent is there".to_owned())
    }
}

/// Answers what comes on `socket` until it ends, or, once `over`, the calls under way have.
async fn serve(socket: Socket, server: &Arc<Server>, key: &Key, over: &CancellationToken) -> Ended {
    let (mut sink, mut stream) = socket.split();
    let mut changes = server.lent.changes();
    let mut running: JoinSet<String> = JoinSet::new();
    let mut telling: JoinSet<(AgentId, Place)> = JoinSet::new();
    let mut being_told: HashSet<(AgentId, Place)> = HashSet::new();
    let mut ping = tokio::time::interval(server.times.ping);
    let mut last_heard = Instant::now();
    // When the tools can be called, once they were listed.
    let mut usable: Option<Instant> = None;
    let mut last: Option<Instant> = None;
    loop {
        if last.is_some() && running.is_empty() {
            let _ = timeout(WRITE, sink.close()).await;
            return Ended::Over;
        }
        let settling = usable.filter(|at| *at > Instant::now());
        if usable.is_some() && settling.is_none() {
            for (agent, place) in server.lent.untold(key) {
                if being_told.insert((agent.clone(), place.clone())) {
                    telling.spawn(tell(Arc::clone(server), agent, place));
                }
            }
        }
        let say = tokio::select! {
            next = stream.next() => {
                last_heard = Instant::now();
                match next {
                    Some(Ok(Message::Text(text))) => match heard(&text) {
                        Heard::Begins { id, version } => frame::begins(&id, &version),
                        Heard::Lists { id } => {
                            usable = Some(Instant::now() + SETTLED);
                            frame::lists(&id, &server.lender.tools())
                        }
                        Heard::Pings { id } => frame::pings(&id),
                        Heard::Other { id } => frame::unserved(&id),
                        Heard::Nothing => continue,
                        Heard::Calls(call) if last.is_some() => {
                            frame::told(&call.id, &Told::refused(STOPPING))
                        }
                        Heard::Calls(call) if running.len() >= ON_A_SOCKET => {
                            frame::told(&call.id, &Told::refused(TOO_MANY))
                        }
                        Heard::Calls(call) => {
                            let (server, by) = (Arc::clone(server), last_heard + server.times.call);
                            running.spawn(async move {
                                let id = call.id.clone();
                                frame::told(&id, &server.answer(call, by).await)
                            });
                            continue;
                        }
                    },
                    Some(Ok(Message::Close(_)) | Err(_)) | None => return Ended::Cut,
                    Some(Ok(_)) => continue,
                }
            }
            Some(done) = running.join_next(), if !running.is_empty() => match done {
                Ok(said) => said,
                Err(_) => continue,
            },
            Some(done) = telling.join_next(), if !telling.is_empty() => {
                // It may come back later, and is told again then.
                if let Ok(told) = done {
                    being_told.remove(&told);
                }
                continue;
            }
            _ = ping.tick() => {
                if last_heard.elapsed() >= server.times.silence {
                    return Ended::Cut;
                }
                let sent = timeout(WRITE, sink.send(Message::Ping(Vec::new().into()))).await;
                if !matches!(sent, Ok(Ok(()))) {
                    return Ended::Cut;
                }
                continue;
            }
            _ = changes.changed() => continue,
            () = until(settling) => continue,
            () = over.cancelled(), if last.is_none() => {
                last = Some(Instant::now() + LAST);
                continue;
            }
            () = until(last) => return Ended::Over,
        };
        if !matches!(
            timeout(WRITE, sink.send(Message::text(say))).await,
            Ok(Ok(()))
        ) {
            return Ended::Cut;
        }
    }
}

/// Waits until `at`, or for ever.
async fn until(at: Option<Instant>) {
    match at {
        Some(at) => sleep_until(at).await,
        None => std::future::pending().await,
    }
}

/// Has the session of `agent` told of the tools. Where the server doesn't take that, its messages go
/// to it all the same, and this ends only once it is time to try again.
async fn tell(server: Arc<Server>, agent: AgentId, place: Place) -> (AgentId, Place) {
    let done = match server.lender.words(&agent).await {
        Ok(words) => {
            let (at, session) = (place.at, place.session.clone());
            let by = Instant::now() + WORDS;
            let told = move |by| bazhen_opencode::instruct(at, &session, &words, by);
            let done = server.asks(by, told).await;
            done.and_then(|done| done.map_err(|why| why.to_string()))
        }
        Err(why) => Err(why),
    };
    match done {
        Ok(()) => server.lent.told(&agent, &place),
        Err(why) => {
            if server.lent.passes(&agent, &place) {
                tracing::warn!("agent {agent} wasn't told of Bazhen's tools yet: {why}");
            }
            sleep(server.times.words_again).await;
        }
    }
    (agent, place)
}

/// Has the words on the tools taken out again at `place`, whose agent has ended.
pub(crate) async fn untell(server: Arc<Server>, place: Place) {
    let gone = move |by| bazhen_opencode::uninstruct(place.at, &place.session, by);
    if let Ok(Err(why)) = server.asks(Instant::now() + WORDS, gone).await {
        tracing::debug!("the words on Bazhen's tools stay in a session: {why}");
    }
}

/// The calls of one agent's that run, and those that wait for their turn.
#[derive(Debug)]
struct Turns {
    turns: Semaphore,
    places: Semaphore,
}

/// What the sockets of one server have in common, whatever folder each is for and over every cut.
pub(crate) struct Server {
    at: SocketAddr,
    lent: Lent,
    lender: Arc<dyn Lender>,
    times: Times,
    /// The agent's session above each that was seen to be started by it, which never changes.
    above: Mutex<HashMap<String, String>>,
    turns: Mutex<HashMap<AgentId, Arc<Turns>>>,
    asks: Arc<Semaphore>,
}

impl Server {
    pub(crate) fn new(at: SocketAddr, lent: Lent, lender: Arc<dyn Lender>, times: Times) -> Self {
        Self {
            at,
            lent,
            lender,
            times,
            above: Mutex::default(),
            turns: Mutex::default(),
            asks: Arc::new(Semaphore::new(ASKED_AT_ONCE)),
        }
    }

    /// Whether a question to it isn't over yet.
    pub(crate) fn is_asked(&self) -> bool {
        self.asks.available_permits() < ASKED_AT_ONCE
    }

    /// What `job` answers, which asks the server and has ended `by` then. It has a thread of its own,
    /// and counts until that ends, also where nobody waits for it any more.
    async fn asks<T: Send + 'static>(
        &self,
        by: Instant,
        job: impl FnOnce(std::time::Instant) -> T + Send + 'static,
    ) -> Result<T, String> {
        let stopping = || "the daemon is stopping".to_owned();
        let place = timeout_at(by, Arc::clone(&self.asks).acquire_owned()).await;
        let place = place.map_err(|_| "it was asked too much at once".to_owned())?;
        let place = place.map_err(|_| stopping())?;
        let done = tokio::task::spawn_blocking(move || {
            let _place = place;
            job(by.into_std())
        });
        done.await.map_err(|_| stopping())
    }

    /// Does `call`, or says why it isn't done. What isn't begun `by` then never is.
    async fn answer(&self, call: Call, by: Instant) -> Told {
        let Some(session) = &call.session else {
            return Told::refused(STRANGER);
        };
        let root = match self.root(session, by).await {
            Ok(Some(root)) => root,
            Ok(None) => return Told::refused(STRANGER),
            Err(why) => {
                tracing::debug!("a call at {} wasn't placed: {why}", self.at);
                return Told::refused(UNTOLD);
            }
        };
        let Some(agent) = self.agent(&root) else {
            return Told::refused(STRANGER);
        };
        if !self.lender.tools().iter().any(|one| one.name == call.tool) {
            return Told::refused("Bazhen has no such tool, so nothing was done.");
        }
        let turns = self.turns_of(&agent);
        let Ok(_place) = turns.places.try_acquire() else {
            return Told::refused(TOO_MANY);
        };
        let turn = by.min(Instant::now() + self.times.turn);
        let Ok(Ok(_turn)) = timeout_at(turn, turns.turns.acquire()).await else {
            return Told::refused(TOO_MANY);
        };
        // It may have ended, or be on another server, since it began to wait.
        if self.agent(&root).as_ref() != Some(&agent) {
            return Told::refused(STRANGER);
        }
        let done = self.lender.call(&agent, &call.tool, call.arguments);
        let done = timeout_at(by, done).await;
        done.unwrap_or_else(|_| Told::refused(LATE))
    }

    /// The agent whose session `root` is on this very server, now.
    fn agent(&self, root: &str) -> Option<AgentId> {
        self.lent.sessions(self.at).remove(root)
    }

    /// The session of an agent here that `session` is, or was started by.
    async fn root(&self, session: &str, by: Instant) -> Result<Option<String>, String> {
        let sessions = self.lent.sessions(self.at);
        if sessions.contains_key(session) {
            return Ok(Some(session.to_owned()));
        }
        let above = || self.above.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(root) = above().get(session) {
            return Ok(Some(root.clone()));
        }
        let (at, id) = (self.at, session.to_owned());
        let sessions: Vec<String> = sessions.into_keys().collect();
        let found = move |by| bazhen_opencode::started_by(at, &id, &sessions, by);
        let found = self.asks(by, found).await?.map_err(|why| why.to_string())?;
        if let Some(root) = &found {
            let mut above = above();
            if above.len() >= ABOVE {
                // Each is found again by asking.
                above.clear();
            }
            above.insert(session.to_owned(), root.clone());
        }
        Ok(found)
    }

    fn turns_of(&self, agent: &AgentId) -> Arc<Turns> {
        let mut turns = self.turns.lock().unwrap_or_else(PoisonError::into_inner);
        let new = || {
            Arc::new(Turns {
                turns: Semaphore::new(AT_ONCE),
                places: Semaphore::new(AT_ONCE + WAITING),
            })
        };
        Arc::clone(turns.entry(agent.clone()).or_insert_with(new))
    }
}

#[cfg(test)]
mod tests;
