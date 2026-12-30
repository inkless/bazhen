//! Requests held open until what they wait on stands: how many each listener and each caller
//! may hold at once, and the loop each runs, judged now and again after each commit until the
//! answer can't change or its time is up.

use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use axum::body::Bytes;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use bazhen_protocol::daemon::ErrorCode;
use bazhen_protocol::edge::edge;
use bazhen_protocol::ids::{AgentId, DeviceId, MessageId};
use bazhen_protocol::mail::{
    AwayHeld, AwayMail, Message, MessageCondition, WaitMessagesRequest, WaitMessagesResponse,
};
use bazhen_protocol::mail_events::AwayState;
use bazhen_store::AwaySent;
use tokio::sync::watch;
use tokio::time::Instant;

use crate::accept::Holdable;
use crate::away::{Connected, Lines};
use crate::callers::Caller;
use crate::paired::Viewer;
use crate::routes::{Shared, fail, internal};
use crate::writer::Writer;

/// The most waits one caller holds at once.
const PER_CALLER: usize = 64;

/// The listener a request came in on, which each router marks its requests with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum On {
    Socket,
    Http,
}

/// Who holds a wait, as the caps count it: an agent by its id, a paired device by its id, and the
/// owner otherwise, on either listener.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) enum Waiter {
    Owner,
    Agent(AgentId),
    Device(DeviceId),
}

impl Waiter {
    /// Who holds a request's wait, from what its listener read of its caller.
    pub(crate) fn of(caller: Option<&Caller>, viewer: Option<&Viewer>) -> Self {
        match (caller.and_then(Caller::agent), viewer) {
            (Some(agent), _) => Self::Agent(agent.clone()),
            (_, Some(Viewer { id, .. })) => Self::Device(id.clone()),
            _ => Self::Owner,
        }
    }
}

/// The waits held open, counted against each listener's cap and each caller's, with the messages
/// they wait on.
#[derive(Debug, Clone)]
pub(crate) struct Waits(Arc<Registry>);

#[derive(Debug)]
struct Registry {
    socket: usize,
    http: usize,
    caller: usize,
    held: Mutex<Tally>,
    /// Each message an open wait is on, with how many are on it.
    watched: Mutex<HashMap<MessageId, usize>>,
    latest: tokio::sync::Mutex<Latest>,
    /// Each target an open wait on a condition reads besides the snapshot, with how many read it.
    targets: Mutex<HashMap<condition::Target, usize>>,
    /// How many waits on a condition are open.
    conditions: std::sync::atomic::AtomicUsize,
    seen: tokio::sync::Mutex<condition::Seen>,
    /// How many reads the waits have made.
    #[cfg(test)]
    reads: std::sync::atomic::AtomicUsize,
}

/// The watched messages' states as last read, on a read-only connection: never on the writer,
/// whose queue every hook, send and launch waits in.
#[derive(Debug, Default)]
struct Latest {
    /// The commit at which, or after it, every message then watched was read; `None` until a
    /// read of them has finished.
    filled: Option<u64>,
    states: HashMap<MessageId, Stands>,
}

/// Where a message stands: one to an agent here, or to one of another computer.
#[derive(Debug, Clone)]
enum Stands {
    Here(Message),
    Away(AwaySent),
}

#[derive(Debug, Default)]
struct Tally {
    socket: usize,
    http: usize,
    callers: HashMap<Waiter, usize>,
}

/// Why a wait was refused a place.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub(crate) enum Crowded {
    #[error("the daemon holds as many waits on this listener as it may; let one end first")]
    Listener,
    #[error("{} already {} {held} waits, as many as one caller may; let one end first",
        waiter_named(.holder), if matches!(.holder, Waiter::Agent(_)) { "holds" } else { "hold" })]
    Caller { holder: Waiter, held: usize },
}

fn waiter_named(holder: &Waiter) -> &str {
    match holder {
        Waiter::Agent(agent) => agent.as_str(),
        Waiter::Owner | Waiter::Device(_) => "you",
    }
}

impl Waits {
    /// Waits for listeners serving `socket` and `http` connections at once. Each listener holds
    /// waits on at most half its connections, so the rest still answer whatever else is asked; a
    /// caller holds at most 64, and at most a quarter of the socket's.
    pub(crate) fn new(socket: usize, http: usize) -> Self {
        let socket = socket / 2;
        Self(Arc::new(Registry {
            socket,
            http: http / 2,
            caller: PER_CALLER.min(socket / 4),
            held: Mutex::default(),
            watched: Mutex::default(),
            latest: tokio::sync::Mutex::default(),
            targets: Mutex::default(),
            conditions: std::sync::atomic::AtomicUsize::new(0),
            seen: tokio::sync::Mutex::default(),
            #[cfg(test)]
            reads: std::sync::atomic::AtomicUsize::new(0),
        }))
    }

    /// A place for one more of `holder`'s waits on the listener `on`, held until the slot is
    /// dropped; refused, taking nothing, when either cap is reached.
    pub(crate) fn enter(&self, on: On, holder: Waiter) -> Result<Slot, Crowded> {
        let mut count = self.0.held.lock().unwrap_or_else(PoisonError::into_inner);
        let Tally {
            socket,
            http,
            callers,
        } = &mut *count;
        let (listener, most) = match on {
            On::Socket => (socket, self.0.socket),
            On::Http => (http, self.0.http),
        };
        if *listener >= most {
            return Err(Crowded::Listener);
        }
        let held = callers.get(&holder).copied().unwrap_or(0);
        if held >= self.0.caller {
            return Err(Crowded::Caller { holder, held });
        }
        *listener += 1;
        callers.insert(holder.clone(), held + 1);
        Ok(Slot {
            waits: Arc::clone(&self.0),
            on,
            holder,
        })
    }

    /// How many waits are held open.
    #[cfg(test)]
    pub(crate) fn held_open(&self) -> usize {
        let count = self.0.held.lock().unwrap_or_else(PoisonError::into_inner);
        count.socket + count.http
    }

    /// Marks `ids` as waited on until the guard is dropped, so each commit's read takes them in.
    fn watch(&self, ids: &Arc<[MessageId]>) -> Watched {
        let mut watched = self
            .0
            .watched
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        for id in ids.iter() {
            *watched.entry(id.clone()).or_insert(0) += 1;
        }
        Watched {
            waits: Arc::clone(&self.0),
            ids: Arc::clone(ids),
        }
    }

    /// Where each of `ids`, which an open wait is on, stands as of `store`'s latest commit or
    /// later, in the order asked. One read of a commit serves every wait it wakes: the first
    /// judged after it reads the state of every watched message, and the rest answer from that.
    /// Only that read is made under the lock; a wait's first judgement reads alone ([`read`]).
    async fn watched_states(
        &self,
        store: &Writer,
        ids: &[MessageId],
    ) -> Result<Vec<Stands>, Unread> {
        let mut latest = self.0.latest.lock().await;
        let at = *store.committed().borrow();
        if latest.filled != Some(at) {
            let watched: Vec<MessageId> = self.watched().into_iter().collect();
            latest.states = self.read(store, watched).await?;
            latest.filled = Some(at);
        }
        // Watched only since the read: a wait that took its place after it.
        let late: Vec<MessageId> = ids
            .iter()
            .filter(|id| !latest.states.contains_key(*id))
            .cloned()
            .collect();
        if !late.is_empty() {
            let found = self.read(store, late).await?;
            latest.states.extend(found);
        }
        in_order(ids, &latest.states)
    }

    /// Where each of `ids` stands now, read for this judgement alone, outside the lock the
    /// watched reads take: a first judgement, which takes no place, can't hold up an open wait's.
    async fn states_now(&self, store: &Writer, ids: &[MessageId]) -> Result<Vec<Stands>, Unread> {
        let found = self.read(store, ids.to_vec()).await?;
        in_order(ids, &found)
    }

    fn watched(&self) -> HashSet<MessageId> {
        self.0
            .watched
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .keys()
            .cloned()
            .collect()
    }

    /// The states of those of `ids` the store knows, their bodies unread, on a read-only
    /// connection opened for the read.
    async fn read(
        &self,
        store: &Writer,
        ids: Vec<MessageId>,
    ) -> Result<HashMap<MessageId, Stands>, Unread> {
        #[cfg(test)]
        self.0
            .reads
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let store = store.clone();
        let (here, away) = tokio::task::spawn_blocking(move || {
            let reader = store.reader()?;
            let asked: Vec<&str> = ids.iter().map(MessageId::as_str).collect();
            let here = reader.reads().message_states(&asked)?;
            let known: HashSet<&str> = here.iter().map(|found| found.id.as_str()).collect();
            let mut away = Vec::new();
            for id in ids.iter().filter(|id| !known.contains(id.as_str())) {
                if let Some(sent) = reader.reads().away_sent(id)? {
                    away.push((id.clone(), Stands::Away(sent)));
                }
            }
            drop(known);
            Ok::<_, rusqlite::Error>((here, away))
        })
        .await
        .map_err(|err| Unread::Store(crate::joined::said(&err)))?
        .map_err(|err| Unread::Store(err.to_string()))?;
        here.into_iter()
            .map(
                |found| match (MessageId::parse(&found.id), AgentId::parse(&found.agent)) {
                    (Some(id), Some(agent_id)) => Ok((
                        id.clone(),
                        Stands::Here(Message {
                            id,
                            agent_id,
                            state: found.state,
                        }),
                    )),
                    _ => Err(Unread::Store(format!(
                        "message {} names no agent id",
                        found.id
                    ))),
                },
            )
            .chain(away.into_iter().map(Ok))
            .collect()
    }
}

/// Each of `ids` from `states`, in order; the first missing is unknown.
fn in_order(ids: &[MessageId], states: &HashMap<MessageId, Stands>) -> Result<Vec<Stands>, Unread> {
    ids.iter()
        .map(|id| {
            states
                .get(id)
                .cloned()
                .ok_or_else(|| Unread::Unknown(id.clone()))
        })
        .collect()
}

/// One wait's place, given back when it is dropped.
#[derive(Debug)]
pub(crate) struct Slot {
    waits: Arc<Registry>,
    on: On,
    holder: Waiter,
}

impl Drop for Slot {
    fn drop(&mut self) {
        let mut count = self
            .waits
            .held
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let listener = match self.on {
            On::Socket => &mut count.socket,
            On::Http => &mut count.http,
        };
        *listener = listener.saturating_sub(1);
        if let Some(held) = count.callers.get_mut(&self.holder) {
            *held = held.saturating_sub(1);
            if *held == 0 {
                count.callers.remove(&self.holder);
            }
        }
    }
}

/// The messages one wait is on, given back when it ends.
#[derive(Debug)]
struct Watched {
    waits: Arc<Registry>,
    ids: Arc<[MessageId]>,
}

impl Drop for Watched {
    fn drop(&mut self) {
        let mut watched = self
            .waits
            .watched
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        for id in self.ids.iter() {
            if let Some(on) = watched.get_mut(id) {
                *on = on.saturating_sub(1);
                if *on == 0 {
                    watched.remove(id);
                }
            }
        }
    }
}

/// Where a wait stands: `done` once no later commit can change the answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Judged<T> {
    pub(crate) done: bool,
    pub(crate) value: T,
}

/// A wait's watch on the store's commits, and when its time is up: every commit after it starts
/// calls for another judgement, however soon after the first it comes.
#[derive(Debug)]
pub(crate) struct Watching {
    committed: watch::Receiver<u64>,
    /// What else calls for one; nothing unless [`Watching::also`] says.
    also: Option<watch::Receiver<u64>>,
    deadline: Instant,
}

impl Watching {
    /// A wait of `timeout` from now judged for the first time, with the commits `committed` says
    /// of watched from before the judgement, so one that lands while it is made isn't missed.
    pub(crate) async fn first<T, E, F, Judging>(
        mut committed: watch::Receiver<u64>,
        timeout: Duration,
        mut judge: F,
    ) -> Result<(Judged<T>, Self), E>
    where
        F: FnMut() -> Judging,
        Judging: Future<Output = Result<Judged<T>, E>>,
    {
        let deadline = Instant::now() + timeout;
        committed.mark_unchanged();
        let first = judge().await?;
        Ok((
            first,
            Self {
                committed,
                also: None,
                deadline,
            },
        ))
    }

    /// This wait, judged again after each change of `also` too. One taken before the first judgement
    /// misses none that comes while it is made.
    pub(crate) fn also(self, also: watch::Receiver<u64>) -> Self {
        Self {
            also: Some(also),
            ..self
        }
    }

    /// Answers with the first judgement that is done: `first`, else one `judge` makes after a
    /// commit. At the deadline, which no commit moves, it answers with one made then; once the
    /// store's writer is gone, with the last made.
    pub(crate) async fn until<T, E, F, Judging>(
        mut self,
        first: Judged<T>,
        mut judge: F,
    ) -> Result<T, E>
    where
        F: FnMut() -> Judging,
        Judging: Future<Output = Result<Judged<T>, E>>,
    {
        let mut timer = std::pin::pin!(tokio::time::sleep_until(self.deadline));
        let mut last = first;
        while !last.done {
            tokio::select! {
                biased;
                () = &mut timer => return judge().await.map(|judged| judged.value),
                changed = self.committed.changed() => {
                    if changed.is_err() {
                        break;
                    }
                    last = judge().await?;
                }
                () = changed(&mut self.also) => last = judge().await?,
            }
        }
        Ok(last.value)
    }
}

/// Waits for the next change of `also`: forever where there is none to come.
async fn changed(also: &mut Option<watch::Receiver<u64>>) {
    if let Some(also) = also
        && also.changed().await.is_ok()
    {
        return;
    }
    std::future::pending::<()>().await;
}

/// Why a wait for mail can't be judged.
#[derive(Debug)]
enum Unread {
    Unknown(MessageId),
    Store(String),
}

impl Unread {
    fn response(&self) -> Response {
        match self {
            Self::Unknown(id) => fail(
                StatusCode::NOT_FOUND,
                ErrorCode::NotFound,
                &format!("no message {}", id.as_str()),
            ),
            Self::Store(err) => internal(err),
        }
    }
}

/// Where the messages `ids` stand, in the order asked: done once each is as `until` says. A wait's
/// first judgement reads them alone, and once it holds its place, from each commit's shared read.
async fn mail(
    (waits, lines): (Waits, Lines),
    store: Writer,
    ids: Arc<[MessageId]>,
    until: MessageCondition,
    watched: bool,
) -> Result<Judged<WaitMessagesResponse>, Unread> {
    let connected = lines.connected();
    let read = if watched {
        waits.watched_states(&store, &ids).await?
    } else {
        waits.states_now(&store, &ids).await?
    };
    let mut value = WaitMessagesResponse {
        messages: Vec::new(),
        away: Vec::new(),
    };
    for (id, stands) in ids.iter().zip(read) {
        match stands {
            Stands::Here(message) => value.messages.push(message),
            Stands::Away(sent) => value.away.push(away(id, &sent, &connected)),
        }
    }
    let done = match until {
        MessageCondition::Settled => {
            value.messages.iter().all(|m| m.state.settled())
                && value.away.iter().all(|m| m.state.settled())
        }
        // One to an agent here arrived as it was sent.
        MessageCondition::Arrived => value.away.iter().all(|m| {
            let may_go = m.connected || m.held == Some(AwayHeld::Connecting);
            m.state != AwayState::Waiting || !may_go
        }),
    };
    Ok(Judged { done, value })
}

fn away(id: &MessageId, sent: &AwaySent, connected: &Connected) -> AwayMail {
    AwayMail {
        id: id.clone(),
        on: sent.on.clone(),
        to: sent.called(),
        state: sent.state,
        refused: sent.refused,
        connected: connected.has(&sent.computer),
        held: connected.held(&sent.computer),
    }
}

/// `POST /v1/messages/wait`: answered once every message is settled, or as `until` says, or at
/// `timeoutMs`, with the states then. A message this daemon never queued, for an agent here or for
/// another computer, is refused at once.
pub(crate) async fn messages(
    State(shared): State<Shared>,
    Extension(on): Extension<On>,
    caller: Option<Extension<Caller>>,
    viewer: Option<Extension<Viewer>>,
    holdable: Option<Extension<Holdable>>,
    body: Bytes,
) -> Response {
    let req = match edge::<WaitMessagesRequest>(&body) {
        Ok(req) => req,
        Err(refused) => {
            return fail(
                StatusCode::BAD_REQUEST,
                ErrorCode::InvalidRequest,
                &refused.0,
            );
        }
    };
    let ids: Arc<[MessageId]> = req.message_ids.into();
    let until = req.until.unwrap_or_default();
    let judge = |watched| {
        mail(
            (shared.waits.clone(), shared.lines.clone()),
            shared.store.clone(),
            Arc::clone(&ids),
            until,
            watched,
        )
    };
    let lines = shared.lines.changes();
    let timeout = Duration::from_millis(req.timeout_ms);
    let (first, watching) =
        match Watching::first(shared.store.committed(), timeout, || judge(false)).await {
            Ok(first) => first,
            Err(unread) => return unread.response(),
        };
    if first.done || req.timeout_ms == 0 {
        return Json(first.value).into_response();
    }
    let holder = Waiter::of(
        caller.as_ref().map(|Extension(caller)| caller),
        viewer.as_ref().map(|Extension(viewer)| viewer),
    );
    let _slot = match shared.waits.enter(on, holder) {
        Ok(slot) => slot,
        Err(crowded) => {
            return fail(
                StatusCode::TOO_MANY_REQUESTS,
                ErrorCode::RateLimited,
                &crowded.to_string(),
            );
        }
    };
    let _watched = shared.waits.watch(&ids);
    // A stop drops the wait unanswered, so its client asks the next daemon.
    let _holding = holdable.as_ref().map(|Extension(holdable)| holdable.hold());
    match watching.also(lines).until(first, || judge(true)).await {
        Ok(answer) => Json(answer).into_response(),
        Err(unread) => unread.response(),
    }
}

pub(crate) mod condition;
pub(crate) mod judges;

#[cfg(test)]
mod tests;
