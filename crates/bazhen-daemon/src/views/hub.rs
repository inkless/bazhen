//! The open views: each instance, by its name, args and viewer's class, with its last body and
//! the subscriptions sent it; and each socket's queue, which the frames go to.
//!
//! The hub's lock is taken before a socket's queue's, and never held across an `.await`.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex as StdMutex, MutexGuard, PoisonError};

use axum::extract::ws::Message;
use bazhen_protocol::views::{
    GoneReason, JsonObject, VIEW_SUBS_PER_SOCKET, ViewBody, ViewOp, ViewServerFrame, diff,
};
use bazhen_store::{Owner, ViewerClass};
use tokio::sync::Notify;

use super::{BODY_MAX_BYTES, BuildError, CORE, SOCKET_CAP_BYTES, SOCKET_MAX_BYTES, Spec};
use crate::layer::Layer;
use crate::socket::{Outbox, Queued, Unsent};
use crate::writer::Writer;

/// An instance: a view by its name, its args as it reads them, and the class of its viewer.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct Key {
    pub(crate) name: &'static str,
    /// The args, as JSON: ids and counts, which say nothing of what the view shows.
    pub(crate) args: String,
    pub(crate) viewer: ViewerClass,
}

/// What a pass, or an open, builds for one instance: handed out as the hub's `read`th, with the
/// body the instance had then, for what it builds to be worked out against off the hub's lock.
pub(crate) struct Job {
    pub(crate) key: Key,
    pub(crate) spec: Spec,
    pub(crate) args: JsonObject,
    read: u64,
    had: Option<Arc<ViewBody>>,
}

/// The instance and its view's name; the args an app sent, as their count.
impl std::fmt::Debug for Job {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Job")
            .field("key", &self.key)
            .field("spec", &self.spec.name)
            .field("args", &self.args.len())
            .field("read", &self.read)
            .field("had", &self.had.is_some())
            .finish()
    }
}

impl Job {
    /// What `built` comes to as of event `at`: its size, and its changes from the body the
    /// instance had as the job was handed out. Work for the builder's thread, not the hub's lock.
    pub(crate) fn made(self, at: u64, built: Result<ViewBody, BuildError>) -> Made {
        let built = built.map(|body| {
            let size = serde_json::to_vec(&body).map_or(usize::MAX, |bytes| bytes.len());
            let ops = match &self.had {
                Some(had) if size <= BODY_MAX_BYTES => Some(diff(had, &body)),
                _ => None,
            };
            Ready {
                body: Arc::new(body),
                size,
                against: self.had.filter(|_| ops.is_some()),
                ops,
            }
        });
        Made {
            key: self.key,
            read: self.read,
            at,
            built,
        }
    }

    /// The job's build, had its thread ended before it made anything.
    pub(crate) fn lost(&self) -> Made {
        Made {
            key: self.key.clone(),
            read: self.read,
            at: 0,
            built: Err(BuildError::Ended),
        }
    }

    /// The job's build failed, however it did, as of event `at`.
    pub(crate) fn failed(self, at: u64, err: BuildError) -> Made {
        Made {
            key: self.key,
            read: self.read,
            at,
            built: Err(err),
        }
    }
}

/// What a build made for an instance, ready for [`Views::offer`].
pub(crate) struct Made {
    key: Key,
    read: u64,
    at: u64,
    built: Result<Ready, BuildError>,
}

impl Made {
    /// The view the build was of.
    pub(crate) fn view(&self) -> &'static str {
        self.key.name
    }
}

/// The build by its counts: its body carries what the view shows.
impl std::fmt::Debug for Made {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Made")
            .field("key", &self.key)
            .field("read", &self.read)
            .field("at", &self.at)
            .field("size", &self.built.as_ref().map(|body| body.size))
            .finish_non_exhaustive()
    }
}

/// A body built, its size serialized, and its changes from `against`, the body the instance had
/// as its job was handed out; none for an instance that had none, or a body too large to send.
struct Ready {
    body: Arc<ViewBody>,
    size: usize,
    against: Option<Arc<ViewBody>>,
    ops: Option<Vec<ViewOp>>,
}

/// The views served, the open ones and the sockets they are sent on.
#[derive(Debug, Default)]
pub(crate) struct Views {
    /// The layers' views, besides the core's.
    layers: Vec<Spec>,
    /// The views an agent may read too.
    agents_read: Vec<&'static str>,
    /// What the layers add to `/v1/state`, each with what it owns.
    states: Vec<(&'static str, crate::layer::LayerState, Owner)>,
    hub: StdMutex<Hub>,
}

#[derive(Debug, Default)]
struct Hub {
    instances: HashMap<Key, Instance>,
    peers: HashMap<u64, Arc<Peer>>,
    next_peer: u64,
    /// How many jobs were handed out: each takes the next, so of two builds of an instance, the
    /// one handed out later read later.
    reads: u64,
}

struct Instance {
    spec: Spec,
    args: JsonObject,
    /// The last body sent, none until the first is built.
    body: Option<Arc<ViewBody>>,
    /// The event the body is as of.
    at: u64,
    /// The job the body was built for: a build handed out before it read older inputs.
    read: u64,
    subs: Vec<Subscription>,
}

/// The instance by its counts: its body carries what the view shows.
impl std::fmt::Debug for Instance {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Instance")
            .field("name", &self.spec.name)
            .field("built", &self.body.is_some())
            .field("at", &self.at)
            .field("read", &self.read)
            .field("subs", &self.subs)
            .finish_non_exhaustive()
    }
}

/// A subscription: the socket it is on, the id its app gave it there, the `gen` of the open it
/// answers, and, when it is owed its whole view, held back while its socket was at its cap, its
/// place in line for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Subscription {
    peer: u64,
    sub: u32,
    generation: u32,
    owed: Option<u64>,
}

/// A socket the views are sent on: the frames queued for its writer; whether a subscription on it
/// may be owed its whole view, sent once it drains; and whether it went past its limits, to be
/// closed.
#[derive(Debug, Default)]
pub(crate) struct Peer {
    id: u64,
    pub(crate) outbox: Outbox<Frame>,
    owing: AtomicBool,
    /// The bytes of `changes` queued while the socket owed a view, since its last refresh.
    queued_owing: AtomicUsize,
    /// The next place in line for a whole view owed.
    line: AtomicU64,
    drained: Notify,
    over: AtomicBool,
    overran: Notify,
}

impl Peer {
    /// The writer sent a frame and has `unsent` left: a socket that owes views and drained under
    /// half its cap is due them.
    pub(crate) fn sent(&self, unsent: Unsent) {
        if self.owing.load(Ordering::Relaxed) && unsent.bytes < SOCKET_CAP_BYTES / 2 {
            self.drained.notify_one();
        }
    }

    /// Resolves once the socket is due its views again.
    pub(crate) async fn drained(&self) {
        self.drained.notified().await;
    }

    /// Resolves once the socket went past its limits, to be closed.
    pub(crate) async fn overran(&self) {
        self.overran.notified().await;
    }

    /// The socket went past a limit, as `why` says: it is sent nothing more, what it has queued
    /// is dropped, and it is to be closed.
    fn overrun(&self, why: &'static str) {
        if self.over.swap(true, Ordering::Relaxed) {
            return;
        }
        let dropped = self.outbox.retain(|_| false);
        tracing::info!(
            peer = self.id,
            dropped,
            why,
            "a views socket went past its limits"
        );
        self.overran.notify_one();
    }

    /// Queues `sub`'s whole view, as of event `at`, while the socket holds less than its cap
    /// unsent; past it, `sub` is owed the view, sent once the socket drains. So a burst of whole
    /// views, as an app's opens after it reconnects, goes out a cap at a time and doesn't take a
    /// socket that reads past its limit.
    fn send_whole(&self, sub: &mut Subscription, at: u64, body: &ViewBody) {
        if self.outbox.unsent().bytes >= SOCKET_CAP_BYTES {
            return self.owe(sub);
        }
        sub.owed = None;
        self.send(&whole(*sub, at, body));
    }

    /// Puts `sub` at the back of the line for a whole view, unless it is already in it, to be
    /// sent once the socket drains.
    fn owe(&self, sub: &mut Subscription) {
        if sub.owed.is_none() {
            sub.owed = Some(self.line.fetch_add(1, Ordering::Relaxed));
        }
        self.owing.store(true, Ordering::Relaxed);
        // The writer may have drained since the caller's check, before `owing` could wake a refresh.
        self.sent(self.outbox.unsent());
    }

    /// Queues what changed in `sub`'s view as of event `at` while the socket keeps up: under its
    /// cap, and while it owes a view, with no more than half its cap of `changes` queued since,
    /// so they can't hold it from draining to its owed views. Changes past either are dropped,
    /// with every `changes` of `sub` queued, and `sub` is owed its whole view, which carries
    /// them; the socket's other subscriptions keep theirs.
    fn send_changes(&self, sub: &mut Subscription, at: u64, ops: &[ViewOp]) {
        let Some(text) = self.text(&ViewServerFrame::Changes {
            sub: sub.sub,
            generation: sub.generation,
            at,
            ops: ops.to_vec(),
        }) else {
            return;
        };
        let owing = self.owing.load(Ordering::Relaxed);
        let owed_since = self.queued_owing.load(Ordering::Relaxed);
        if self.outbox.unsent().bytes + text.len() > SOCKET_CAP_BYTES
            || owing && owed_since + text.len() > SOCKET_CAP_BYTES / 2
        {
            let dropped = self
                .outbox
                .retain(|frame| frame.changes_of != Some(sub.sub));
            tracing::info!(
                peer = self.id,
                dropped,
                "a slow app's view changes were dropped"
            );
            return self.owe(sub);
        }
        if owing {
            self.queued_owing.fetch_add(text.len(), Ordering::Relaxed);
        }
        self.queue(text, Some(sub.sub));
    }

    /// Answers a ping. An app that pings and never reads runs into the socket's limit.
    pub(crate) fn pong(&self) {
        self.send(&ViewServerFrame::Pong);
    }

    /// Queues `frame`, any but `changes`.
    fn send(&self, frame: &ViewServerFrame) {
        if let Some(text) = self.text(frame) {
            self.queue(text, None);
        }
    }

    /// `frame` serialized, unless the socket went past its limits.
    fn text(&self, frame: &ViewServerFrame) -> Option<String> {
        if self.over.load(Ordering::Relaxed) {
            return None;
        }
        serde_json::to_string(frame)
            .inspect_err(|_| tracing::error!("a view's frame didn't serialize"))
            .ok()
    }

    /// Queues `text`, the `changes` of `changes_of` if it carries any; a frame that would take the
    /// socket past its limit closes it.
    fn queue(&self, text: String, changes_of: Option<u32>) {
        if self.outbox.unsent().bytes + text.len() > SOCKET_MAX_BYTES {
            return self.overrun("an app that doesn't read its views");
        }
        self.outbox.send(Frame {
            message: Message::Text(text.into()),
            changes_of,
        });
    }
}

/// A frame for a socket's writer, and the subscription whose `changes` it carries, if it carries
/// any: a slow socket drops them.
pub(crate) struct Frame {
    pub(super) message: Message,
    changes_of: Option<u32>,
}

/// A frame by its kind and length alone: it carries what a view shows.
impl std::fmt::Debug for Frame {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (kind, len) = match &self.message {
            Message::Text(text) => ("Text", text.len()),
            Message::Binary(bytes) => ("Binary", bytes.len()),
            Message::Ping(_) => ("Ping", 0),
            Message::Pong(_) => ("Pong", 0),
            Message::Close(_) => ("Close", 0),
        };
        f.debug_struct("Frame")
            .field("message", &format_args!("{kind}({len})"))
            .field("changes_of", &self.changes_of)
            .finish()
    }
}

impl Queued for Frame {
    type Sent = ();

    fn message(&self) -> &Message {
        &self.message
    }

    fn into_parts(self) -> (Message, ()) {
        (self.message, ())
    }
}

impl From<Message> for Frame {
    fn from(message: Message) -> Self {
        Self {
            message,
            changes_of: None,
        }
    }
}

impl Views {
    /// The core's views and those `layers` serve, read through `store`'s gates.
    ///
    /// # Errors
    ///
    /// A line naming the first view a layer names as no view of its own, or twice, or a layer the
    /// store didn't open with.
    pub(crate) fn of(store: &Writer, layers_given: &[Layer]) -> Result<Self, String> {
        let layers = crate::layer::views(store, layers_given)?
            .into_iter()
            .map(|(view, owner)| Spec::layer(view, owner))
            .collect();
        Ok(Self {
            layers,
            agents_read: layers_given
                .iter()
                .flat_map(|l| l.agent_views)
                .copied()
                .collect(),
            states: crate::layer::states(store, layers_given)?,
            hub: StdMutex::default(),
        })
    }

    /// Adds to `snapshot` what each layer adds to `/v1/state`, read through its gate in the
    /// snapshot's transaction, `reads`.
    ///
    /// # Errors
    ///
    /// A line naming the first layer that fails, or gives rows of a section it doesn't fill, or a
    /// row its section can't take.
    pub(crate) fn fill(
        &self,
        reads: &bazhen_store::LayerReads<'_>,
        snapshot: &mut bazhen_protocol::agents::StateSnapshot,
    ) -> Result<(), String> {
        for (name, state, owner) in &self.states {
            let gated = reads.gated(*owner);
            let rows = (state.rows)(crate::layer::ViewReads::new(&gated))
                .map_err(|err| format!("layer {name}'s state: {err}"))?;
            for (section, rows) in rows {
                if !state.sections.contains(&section) {
                    return Err(format!(
                        "layer {name} gave rows of {section}, a section of /v1/state it doesn't fill"
                    ));
                }
                snapshot
                    .place(section, rows)
                    .map_err(|err| format!("layer {name}'s state: {err}"))?;
            }
        }
        Ok(())
    }

    /// The name of each view this daemon serves: the core's, then its layers'.
    #[cfg(any(test, feature = "testing"))]
    pub(crate) fn names(&self) -> Vec<&'static str> {
        CORE.iter()
            .chain(&self.layers)
            .map(|spec| spec.name)
            .collect()
    }

    /// Whether an agent may read the view named `name`.
    pub(crate) fn agents_read(&self, name: &str) -> bool {
        self.agents_read.contains(&name)
    }

    /// The view named `name`, if this daemon serves one.
    pub(crate) fn spec(&self, name: &str) -> Option<Spec> {
        CORE.iter()
            .chain(&self.layers)
            .find(|spec| spec.name == name)
            .copied()
    }

    /// Whether some app has the view named `name` open.
    pub(crate) fn is_open(&self, name: &str) -> bool {
        let hub = self.hub();
        let mut instances = hub.instances.iter();
        instances.any(|(key, instance)| key.name == name && !instance.subs.is_empty())
    }

    fn hub(&self) -> MutexGuard<'_, Hub> {
        self.hub.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A socket of its own for the views opened on it.
    pub(crate) fn join(&self) -> Arc<Peer> {
        let mut hub = self.hub();
        let id = hub.next_peer;
        hub.next_peer += 1;
        let peer = Arc::new(Peer {
            id,
            ..Peer::default()
        });
        hub.peers.insert(id, Arc::clone(&peer));
        peer
    }

    /// The socket `peer` has ended: its subscriptions go, and each instance left with none.
    pub(crate) fn leave(&self, peer: &Peer) {
        let mut hub = self.hub();
        hub.peers.remove(&peer.id);
        hub.instances.retain(|_, instance| {
            instance.subs.retain(|sub| sub.peer != peer.id);
            !instance.subs.is_empty()
        });
    }

    /// Opens the view `name` with `args` as `sub` on `peer`, for `viewer`, in place of what `sub`
    /// had open: sent the whole view at once if its instance has one, or once it is built. An
    /// instance new to the hub is returned, to be built at once. An open that would take `peer`
    /// past [`VIEW_SUBS_PER_SOCKET`] closes it.
    pub(crate) fn open(
        &self,
        peer: &Peer,
        viewer: ViewerClass,
        (sub, generation): (u32, u32),
        name: &str,
        args: &JsonObject,
    ) -> Option<Job> {
        let mut hub = self.hub();
        hub.unsubscribe(peer.id, sub);
        let held = hub.instances.values().flat_map(|instance| &instance.subs);
        if held.filter(|open| open.peer == peer.id).count() >= VIEW_SUBS_PER_SOCKET {
            peer.overrun("an app that opens more views than a socket holds");
            return None;
        }
        let gone = |reason| {
            peer.send(&ViewServerFrame::Gone {
                sub,
                generation,
                reason,
            });
            None
        };
        let Some(spec) = self.spec(name) else {
            return gone(GoneReason::UnknownView);
        };
        let Some(args) = (spec.args)(args) else {
            return gone(GoneReason::BadArgs);
        };
        let key = Key {
            name: spec.name,
            args: serde_json::Value::Object(args.clone()).to_string(),
            viewer,
        };
        let new = !hub.instances.contains_key(&key);
        hub.reads += 1;
        let read = hub.reads;
        let instance = hub.instances.entry(key.clone()).or_insert(Instance {
            spec,
            args: args.clone(),
            body: None,
            at: 0,
            read: 0,
            subs: Vec::new(),
        });
        let mut joining = Subscription {
            peer: peer.id,
            sub,
            generation,
            owed: None,
        };
        if let Some(body) = &instance.body {
            peer.send_whole(&mut joining, instance.at, body);
        }
        instance.subs.push(joining);
        new.then_some(Job {
            key,
            spec,
            args,
            read,
            had: None,
        })
    }

    /// Closes `sub` on `peer`.
    pub(crate) fn unsubscribe(&self, peer: &Peer, sub: u32) {
        self.hub().unsubscribe(peer.id, sub);
    }

    /// Every instance open, to build.
    pub(crate) fn jobs(&self) -> Vec<Job> {
        let mut hub = self.hub();
        hub.reads += 1;
        let read = hub.reads;
        hub.instances
            .iter()
            .map(|(key, instance)| Job {
                key: key.clone(),
                spec: instance.spec,
                args: instance.args.clone(),
                read,
                had: instance.body.clone(),
            })
            .collect()
    }

    /// What a build `made`: sent whole to each subscription if it is the instance's first body,
    /// otherwise what changed sent to each. A build handed out before the one whose body the
    /// instance has read older inputs, and is dropped. One that failed, or is too large to send,
    /// closes the instance's subscriptions and the instance.
    pub(crate) fn offer(&self, made: Made) {
        let mut hub = self.hub();
        let Hub {
            instances, peers, ..
        } = &mut *hub;
        let key = &made.key;
        let Some(instance) = instances.get_mut(key) else {
            return;
        };
        if made.read < instance.read {
            return;
        }
        // Read later but as of an earlier event, as a pass whose transaction began before an
        // open's: what it missed is a commit, which brings on a later pass. Sent, it would take
        // the view back to before what the app has.
        if made.at < instance.at {
            return;
        }
        let built = match made.built {
            Ok(built) => built,
            Err(BuildError::NotFound) => {
                return close_all(instances, peers, key, GoneReason::NotFound);
            }
            Err(err) => {
                tracing::warn!(view = key.name, args = %key.args, viewer = ?key.viewer, %err, "a view couldn't be built");
                return close_all(instances, peers, key, GoneReason::Unavailable);
            }
        };
        if built.size > BODY_MAX_BYTES {
            let size = built.size;
            tracing::warn!(view = key.name, args = %key.args, viewer = ?key.viewer, size, "a view is too large to send");
            return close_all(instances, peers, key, GoneReason::TooLarge);
        }
        // Worked out off the lock, unless the body changed since the job was handed out.
        let ops = instance
            .body
            .as_ref()
            .map(|now| match (&built.against, built.ops) {
                (Some(had), Some(ops)) if Arc::ptr_eq(had, now) => ops,
                _ => diff(now, &built.body),
            });
        (instance.at, instance.read) = (made.at, made.read);
        if ops.as_ref().is_some_and(Vec::is_empty) {
            return;
        }
        for sub in &mut instance.subs {
            let Some(peer) = peers.get(&sub.peer) else {
                continue;
            };
            match &ops {
                None => peer.send_whole(sub, made.at, &built.body),
                // Owed its whole view, which carries these.
                Some(_) if sub.owed.is_some() => {}
                Some(ops) => peer.send_changes(sub, made.at, ops),
            }
        }
        instance.body = Some(built.body);
    }

    /// Sends each subscription on `peer` the whole view it is owed, first owed first, after
    /// `peer` drained under half its cap, until it holds its cap again: the rest wait their turn
    /// for its next drain. A view owed again goes to the back of the line, so a view that keeps
    /// changing can't keep the others from their turn.
    pub(crate) fn refresh(&self, peer: &Peer) {
        let mut hub = self.hub();
        let owes = peer.owing.load(Ordering::Relaxed);
        if !owes || peer.outbox.unsent().bytes >= SOCKET_CAP_BYTES / 2 {
            return;
        }
        peer.owing.store(false, Ordering::Relaxed);
        peer.queued_owing.store(0, Ordering::Relaxed);
        let mut line = Vec::new();
        for (key, instance) in &hub.instances {
            for sub in instance.subs.iter().filter(|sub| sub.peer == peer.id) {
                if let Some(place) = sub.owed {
                    line.push((place, key.clone(), sub.sub));
                }
            }
        }
        line.sort_unstable_by_key(|(place, ..)| *place);
        for (_, key, owed) in line {
            let Some(instance) = hub.instances.get_mut(&key) else {
                continue;
            };
            let Instance { body, at, subs, .. } = instance;
            let (Some(body), Some(sub)) = (
                body,
                subs.iter_mut()
                    .find(|sub| sub.sub == owed && sub.peer == peer.id),
            ) else {
                continue;
            };
            peer.send_whole(sub, *at, body);
        }
    }
}

impl Hub {
    /// Drops `sub` on `peer`, and its instance if it was the last.
    fn unsubscribe(&mut self, peer: u64, sub: u32) {
        self.instances.retain(|_, instance| {
            instance
                .subs
                .retain(|open| (open.peer, open.sub) != (peer, sub));
            !instance.subs.is_empty()
        });
    }
}

/// Sends each subscription of the instance `key` a `gone` for `reason`, and drops the instance.
fn close_all(
    instances: &mut HashMap<Key, Instance>,
    peers: &HashMap<u64, Arc<Peer>>,
    key: &Key,
    reason: GoneReason,
) {
    let Some(instance) = instances.remove(key) else {
        return;
    };
    for sub in instance.subs {
        if let Some(peer) = peers.get(&sub.peer) {
            peer.send(&ViewServerFrame::Gone {
                sub: sub.sub,
                generation: sub.generation,
                reason,
            });
        }
    }
}

fn whole(sub: Subscription, at: u64, body: &ViewBody) -> ViewServerFrame {
    ViewServerFrame::View {
        sub: sub.sub,
        generation: sub.generation,
        at,
        body: body.clone(),
    }
}

#[cfg(test)]
mod tests {
    use axum::extract::ws::Message;
    use bazhen_protocol::views::{JsonObject, ViewBody};
    use bazhen_store::{ViewError, ViewerClass};
    use serde_json::{Value, json};

    use futures_util::FutureExt as _;

    use super::{Job, Key, Peer, Views};
    use crate::redaction::hides_the_secret;
    use crate::shells::tests::Said;
    use crate::views::{BuildError, SOCKET_CAP_BYTES, SOCKET_MAX_BYTES};

    fn object(value: Value) -> JsonObject {
        match value {
            Value::Object(object) => object,
            _ => JsonObject::new(),
        }
    }

    /// A body with `count` and a row for each of `summaries`, each its index as its id.
    fn body(count: u64, summaries: &[&str]) -> ViewBody {
        let rows = summaries
            .iter()
            .enumerate()
            .map(|(id, summary)| object(json!({ "id": id.to_string(), "summary": summary })))
            .collect();
        ViewBody::new(
            object(json!({ "closedCount": count })),
            [("open".to_owned(), rows)].into(),
        )
        .unwrap()
    }

    /// What `peer` was sent, as though its writer sent all of it.
    fn sent(peer: &Peer) -> Vec<Value> {
        peer.outbox
            .drain()
            .into_iter()
            .map(|frame| match frame.message {
                Message::Text(text) => serde_json::from_str(&text).unwrap(),
                other => panic!("not a view's frame: {other:?}"),
            })
            .collect()
    }

    /// `needs_you` opened as `sub` on `peer`, by the owner, with `args`; its instance's key.
    fn open(views: &Views, peer: &Peer, sub: u32, args: Value) -> Option<Key> {
        views
            .open(
                peer,
                ViewerClass::Owner,
                (sub, 7),
                "needs_you",
                &object(args),
            )
            .map(|job| job.key)
    }

    /// The job a pass would be handed for `key` now.
    fn job(views: &Views, key: &Key) -> Job {
        views
            .jobs()
            .into_iter()
            .find(|job| job.key == *key)
            .unwrap()
    }

    /// What a pass handed `key`'s job now built as of `at`, offered.
    fn offer(views: &Views, key: &Key, at: u64, built: Result<ViewBody, BuildError>) {
        views.offer(job(views, key).made(at, built));
    }

    /// Whether `peer` went past its limits, to be closed.
    fn overran(peer: &Peer) -> bool {
        peer.overran().now_or_never().is_some()
    }

    fn failed() -> BuildError {
        BuildError::Store(ViewError::Sqlite(rusqlite::Error::InvalidQuery))
    }

    #[test]
    fn sends_an_open_the_whole_view_then_only_what_changes() {
        let views = Views::default();
        let peer = views.join();
        let key = open(&views, &peer, 1, json!({})).unwrap();
        let unbuilt = sent(&peer);
        offer(&views, &key, 3, Ok(body(0, &["a"])));
        let first = sent(&peer);
        offer(&views, &key, 4, Ok(body(0, &["a"])));
        let unchanged = sent(&peer);
        offer(&views, &key, 5, Ok(body(1, &["a", "b"])));
        let changed = sent(&peer);
        assert_eq!(
            [unbuilt, first, unchanged, changed],
            [
                vec![],
                vec![json!({
                    "type": "view", "sub": 1, "gen": 7, "at": 3,
                    "body": { "fields": { "closedCount": 0 },
                              "lists": { "open": [{ "id": "0", "summary": "a" }] } },
                })],
                vec![],
                vec![json!({
                    "type": "changes", "sub": 1, "gen": 7, "at": 5,
                    "ops": [
                        { "op": "set", "field": "closedCount", "value": 1 },
                        { "op": "put", "list": "open", "row": { "id": "1", "summary": "b" } },
                    ],
                })],
            ]
        );
    }

    #[test]
    fn shares_an_instance_among_opens_of_one_view_args_read_alike_and_one_viewer_class() {
        let views = Views::default();
        let (one, two) = (views.join(), views.join());
        let first = open(&views, &one, 1, json!({}));
        offer(&views, first.as_ref().unwrap(), 3, Ok(body(0, &["a"])));
        sent(&one);
        let alike = open(&views, &two, 1, json!({ "closed": 0 }));
        let joined = sent(&two);
        let device = views.open(
            &two,
            ViewerClass::Device,
            (2, 1),
            "needs_you",
            &JsonObject::new(),
        );
        assert_eq!(
            (
                first.is_some(),
                alike,
                joined.len(),
                device.is_some(),
                views.jobs().len()
            ),
            (true, None, 1, true, 2)
        );
    }

    #[test]
    fn drops_a_view_read_before_the_one_it_sent_though_as_of_one_event() {
        let views = Views::default();
        let peer = views.join();
        let key = open(&views, &peer, 1, json!({})).unwrap();
        let (earlier, later) = (job(&views, &key), job(&views, &key));
        views.offer(later.made(5, Ok(body(0, &["a"]))));
        let sent_later = sent(&peer).len();
        views.offer(earlier.made(5, Ok(body(1, &[]))));
        assert_eq!((sent_later, sent(&peer)), (1, Vec::<Value>::new()));
    }

    #[test]
    fn drops_a_view_as_of_an_event_before_the_one_it_sent_though_read_after() {
        let views = Views::default();
        let peer = views.join();
        let key = open(&views, &peer, 1, json!({})).unwrap();
        let (earlier, later) = (job(&views, &key), job(&views, &key));
        views.offer(earlier.made(6, Ok(body(0, &["a"]))));
        let sent_earlier = sent(&peer).len();
        views.offer(later.made(5, Ok(body(1, &[]))));
        assert_eq!((sent_earlier, sent(&peer)), (1, Vec::<Value>::new()));
    }

    #[test]
    fn sends_what_changed_from_the_body_sent_though_it_changed_since_the_build_began() {
        let views = Views::default();
        let peer = views.join();
        let key = open(&views, &peer, 1, json!({})).unwrap();
        offer(&views, &key, 1, Ok(body(0, &["a"])));
        let (one, two) = (job(&views, &key), job(&views, &key));
        views.offer(one.made(2, Ok(body(1, &["a"]))));
        sent(&peer);
        views.offer(two.made(2, Ok(body(1, &["a", "b"]))));
        assert_eq!(
            sent(&peer),
            vec![json!({
                "type": "changes", "sub": 1, "gen": 7, "at": 2,
                "ops": [{ "op": "put", "list": "open", "row": { "id": "1", "summary": "b" } }],
            })]
        );
    }

    /// Each round of `peer`'s writer sending all it holds: what it sent, as `(type, sub, at)`,
    /// then the views it was owed, once it was due them, until a round sends nothing.
    fn rounds(views: &Views, peer: &Peer) -> Vec<Vec<(Value, Value, Value)>> {
        let mut rounds = Vec::new();
        loop {
            let frames = sent(peer);
            if frames.is_empty() {
                return rounds;
            }
            rounds.push(
                frames
                    .iter()
                    .map(|f| (f["type"].clone(), f["sub"].clone(), f["at"].clone()))
                    .collect(),
            );
            peer.sent(peer.outbox.unsent());
            if peer.drained().now_or_never().is_some() {
                views.refresh(peer);
            }
        }
    }

    #[test]
    fn sends_a_burst_of_whole_views_a_cap_at_a_time_as_the_socket_drains_and_never_closes_it() {
        let views = Views::default();
        let peer = views.join();
        let key = open(&views, &peer, 1, json!({})).unwrap();
        for sub in 2..=4 {
            open(&views, &peer, sub, json!({}));
        }
        let row = "x".repeat(SOCKET_MAX_BYTES / 5 + 1024);
        offer(&views, &key, 1, Ok(body(0, &[&row])));
        for sub in 5..=8 {
            open(&views, &peer, sub, json!({}));
        }
        let each: Vec<_> = (1..=8)
            .map(|sub| vec![(json!("view"), json!(sub), json!(1))])
            .collect();
        assert_eq!((rounds(&views, &peer), overran(&peer)), (each, false));
    }

    #[test]
    fn sends_the_views_it_owes_first_owed_first_however_often_a_view_sent_changes() {
        let views = Views::default();
        let peer = views.join();
        let key = open(&views, &peer, 1, json!({})).unwrap();
        for sub in 2..=3 {
            open(&views, &peer, sub, json!({}));
        }
        let row = "x".repeat(SOCKET_MAX_BYTES / 5);
        offer(&views, &key, 1, Ok(body(0, &[&row])));
        // Each change comes while a whole view is unsent: the socket drops it, and owes that view.
        let mut sent_whole = Vec::new();
        for at in 2..=5 {
            offer(&views, &key, at, Ok(body(at, &[&row])));
            sent_whole.push(
                sent(&peer)
                    .iter()
                    .map(|frame| frame["sub"].clone())
                    .collect::<Vec<_>>(),
            );
            peer.sent(peer.outbox.unsent());
            if peer.drained().now_or_never().is_some() {
                views.refresh(&peer);
            }
        }
        assert_eq!(sent_whole, [[json!(1)], [json!(2)], [json!(3)], [json!(1)]]);
    }

    #[test]
    fn sends_a_view_it_owes_no_changes_and_then_the_whole_view_as_last_built() {
        let views = Views::default();
        let peer = views.join();
        let key = open(&views, &peer, 1, json!({})).unwrap();
        for sub in 2..=3 {
            open(&views, &peer, sub, json!({}));
        }
        let row = "x".repeat(SOCKET_CAP_BYTES * 3 / 5);
        offer(&views, &key, 1, Ok(body(0, &[&row])));
        // The writer sends the first whole view: the socket is back under its cap but not due.
        let mut first = true;
        peer.outbox.retain(|_| !std::mem::take(&mut first));
        peer.sent(peer.outbox.unsent());
        offer(&views, &key, 2, Ok(body(1, &[&row])));
        let (view, changes) = (json!("view"), json!("changes"));
        assert_eq!(
            rounds(&views, &peer),
            vec![
                vec![
                    (view.clone(), json!(2), json!(1)),
                    (changes.clone(), json!(1), json!(2)),
                    (changes, json!(2), json!(2)),
                ],
                vec![(view, json!(3), json!(2))],
            ]
        );
    }

    #[test]
    fn owes_its_whole_view_again_only_to_the_subscription_whose_changes_it_dropped() {
        let views = Views::default();
        let peer = views.join();
        let busy = open(&views, &peer, 1, json!({})).unwrap();
        let other = open(&views, &peer, 2, json!({ "closed": 20 })).unwrap();
        offer(&views, &busy, 1, Ok(body(0, &[])));
        offer(&views, &other, 1, Ok(body(0, &[])));
        sent(&peer);
        offer(&views, &other, 2, Ok(body(1, &[])));
        // Each of the busy view's changes is over half the cap: its second doesn't fit.
        let row = "x".repeat(SOCKET_CAP_BYTES * 3 / 5);
        offer(&views, &busy, 2, Ok(body(0, &[&format!("a{row}")])));
        offer(&views, &busy, 3, Ok(body(0, &[&format!("b{row}")])));
        offer(&views, &other, 3, Ok(body(2, &[])));
        views.refresh(&peer);
        let (view, changes) = (json!("view"), json!("changes"));
        assert_eq!(
            rounds(&views, &peer),
            vec![vec![
                (changes.clone(), json!(2), json!(2)),
                (changes, json!(2), json!(3)),
                (view, json!(1), json!(3)),
            ]]
        );
    }

    /// The writer sending the oldest frame `peer` holds, as `(type, sub, at)`, then the views it
    /// was owed, if it was due them.
    fn send_one(views: &Views, peer: &Peer) -> Option<(Value, Value, Value)> {
        let mut oldest = None;
        peer.outbox.retain(|frame| {
            oldest.is_some() || {
                oldest = Some(frame.message.clone());
                false
            }
        });
        peer.sent(peer.outbox.unsent());
        if peer.drained().now_or_never().is_some() {
            views.refresh(peer);
        }
        oldest.map(|message| {
            let Message::Text(text) = message else {
                panic!("not a view's frame: {message:?}");
            };
            let frame: Value = serde_json::from_str(&text).unwrap();
            (
                frame["type"].clone(),
                frame["sub"].clone(),
                frame["at"].clone(),
            )
        })
    }

    #[test]
    fn sends_a_view_it_owes_however_steadily_the_others_change() {
        let views = Views::default();
        let peer = views.join();
        let busy = open(&views, &peer, 1, json!({})).unwrap();
        let owed = open(&views, &peer, 2, json!({ "closed": 20 })).unwrap();
        offer(&views, &busy, 1, Ok(body(0, &[])));
        offer(&views, &owed, 1, Ok(body(0, &[])));
        sent(&peer);
        // The busy view's changes, a fifth of the cap each, fill four fifths of it; the other
        // view's next change doesn't fit, and it is owed its whole view.
        let row = "x".repeat(SOCKET_CAP_BYTES / 5);
        let busy_at = |at: u64| body(0, &[&format!("{at}{row}")]);
        for at in 2..=5 {
            offer(&views, &busy, at, Ok(busy_at(at)));
        }
        let large = "y".repeat(SOCKET_CAP_BYTES * 3 / 10);
        offer(&views, &owed, 2, Ok(body(0, &[&large])));
        // The busy view changes once for each frame the writer sends: were its changes queued,
        // they would hold the socket between half its cap and its cap for good. Half the cap of
        // them at most is queued while the other view is owed; the next is dropped, and the socket
        // drains.
        let mut frames = Vec::new();
        for at in 6..=13 {
            frames.extend(send_one(&views, &peer));
            offer(&views, &busy, at, Ok(busy_at(at)));
        }
        let (view, changes) = (json!("view"), json!("changes"));
        assert_eq!(
            frames.get(..5),
            Some(
                &[
                    (changes.clone(), json!(1), json!(2)),
                    (changes.clone(), json!(1), json!(3)),
                    (changes, json!(1), json!(4)),
                    (view.clone(), json!(2), json!(2)),
                    (view, json!(1), json!(8)),
                ][..]
            )
        );
    }

    #[test]
    fn sends_a_view_owed_though_the_writer_drained_its_socket_just_before_it_was_owed() {
        let views = Views::default();
        let peer = views.join();
        let key = open(&views, &peer, 1, json!({})).unwrap();
        let row = "x".repeat(SOCKET_CAP_BYTES);
        offer(&views, &key, 1, Ok(body(0, &[&row])));
        // A change finds the socket past its cap, but before it owes its view, the writer sends
        // all the socket holds while nothing is owed: the socket isn't due its views.
        sent(&peer);
        peer.sent(peer.outbox.unsent());
        let due_before_owed = peer.drained().now_or_never().is_some();
        {
            let mut hub = views.hub();
            let sub = &mut hub.instances.get_mut(&key).unwrap().subs[0];
            peer.owe(sub);
        }
        if peer.drained().now_or_never().is_some() {
            views.refresh(&peer);
        }
        let frames: Vec<_> = sent(&peer)
            .iter()
            .map(|f| (f["type"].clone(), f["sub"].clone(), f["at"].clone()))
            .collect();
        assert_eq!(
            (due_before_owed, frames),
            (false, vec![(json!("view"), json!(1), json!(1))])
        );
    }

    #[test]
    fn closes_a_socket_that_would_hold_past_4_mib_unsent_and_drops_what_it_held() {
        let views = Views::default();
        let peer = views.join();
        let mut opens = 0_u32;
        let closed = loop {
            if overran(&peer) {
                break true;
            }
            if opens > 200_000 {
                break false;
            }
            let unknown = (opens, 1);
            views.open(
                &peer,
                ViewerClass::Owner,
                unknown,
                "fleet",
                &JsonObject::new(),
            );
            opens += 1;
        };
        assert_eq!(
            (
                closed,
                peer.outbox.unsent().frames,
                opens as usize > SOCKET_MAX_BYTES / 64
            ),
            (true, 0, true)
        );
    }

    #[test]
    fn closes_a_socket_that_opens_more_than_64_views() {
        let views = Views::default();
        let peer = views.join();
        for sub in 0..64 {
            open(&views, &peer, sub, json!({}));
        }
        open(&views, &peer, 0, json!({ "closed": 20 }));
        let at_64 = overran(&peer);
        let past = open(&views, &peer, 64, json!({ "closed": 40 }));
        assert_eq!(
            (at_64, past, overran(&peer), views.jobs().len()),
            (false, None, true, 2)
        );
    }

    #[test]
    fn closes_as_unavailable_only_the_view_that_failed_to_build() {
        let views = Views::default();
        let peer = views.join();
        let open_key = open(&views, &peer, 1, json!({})).unwrap();
        let closed_key = open(&views, &peer, 2, json!({ "closed": 20 })).unwrap();
        offer(&views, &open_key, 3, Ok(body(0, &[])));
        offer(&views, &closed_key, 3, Ok(body(0, &[])));
        sent(&peer);
        offer(&views, &closed_key, 4, Err(failed()));
        offer(&views, &open_key, 4, Ok(body(1, &[])));
        let frames = sent(&peer);
        assert_eq!(
            (frames, views.jobs().len()),
            (
                vec![
                    json!({ "type": "gone", "sub": 2, "gen": 7, "reason": "unavailable" }),
                    json!({
                        "type": "changes", "sub": 1, "gen": 7, "at": 4,
                        "ops": [{ "op": "set", "field": "closedCount", "value": 1 }],
                    }),
                ],
                1
            )
        );
    }

    #[test]
    fn closes_a_view_that_shows_nothing_the_store_has_as_not_found() {
        let views = Views::default();
        let peer = views.join();
        let key = open(&views, &peer, 1, json!({})).unwrap();
        offer(&views, &key, 3, Err(BuildError::NotFound));
        assert_eq!(
            sent(&peer),
            [json!({ "type": "gone", "sub": 1, "gen": 7, "reason": "not_found" })]
        );
    }

    #[test]
    fn closes_a_view_past_1_mib_as_too_large() {
        let views = Views::default();
        let peer = views.join();
        let key = open(&views, &peer, 1, json!({})).unwrap();
        let large = "x".repeat(1 << 20);
        offer(&views, &key, 3, Ok(body(0, &[&large])));
        assert_eq!(
            (sent(&peer), views.jobs().len()),
            (
                vec![json!({ "type": "gone", "sub": 1, "gen": 7, "reason": "too_large" })],
                0
            )
        );
    }

    #[test]
    fn answers_an_open_of_an_unknown_view_or_with_bad_args_with_gone() {
        let views = Views::default();
        let peer = views.join();
        let unknown = views.open(
            &peer,
            ViewerClass::Owner,
            (1, 2),
            "fleet",
            &JsonObject::new(),
        );
        let bad = open(&views, &peer, 2, json!({ "closed": 10 }));
        assert_eq!(
            (unknown.is_none(), bad, sent(&peer), views.jobs().len()),
            (
                true,
                None,
                vec![
                    json!({ "type": "gone", "sub": 1, "gen": 2, "reason": "unknown_view" }),
                    json!({ "type": "gone", "sub": 2, "gen": 7, "reason": "bad_args" }),
                ],
                0
            )
        );
    }

    #[test]
    fn drops_an_instance_once_its_last_sub_closes_reopens_or_leaves() {
        let views = Views::default();
        let (one, two) = (views.join(), views.join());
        open(&views, &one, 1, json!({}));
        open(&views, &two, 1, json!({}));
        open(&views, &one, 2, json!({ "closed": 20 }));
        views.unsubscribe(&one, 1);
        let one_closed = views.jobs().len();
        views.leave(&two);
        let two_left = views.jobs().len();
        open(&views, &one, 2, json!({ "closed": 40 }));
        let reopened = views.jobs().len();
        views.unsubscribe(&one, 2);
        assert_eq!(
            [one_closed, two_left, reopened, views.jobs().len()],
            [2, 1, 1, 0]
        );
    }

    #[test]
    fn drops_a_slow_apps_changes_past_its_cap_and_sends_its_views_whole_once_it_drains() {
        let views = Views::default();
        let (slow, quick) = (views.join(), views.join());
        let key = open(&views, &slow, 1, json!({})).unwrap();
        open(&views, &quick, 1, json!({}));
        offer(&views, &key, 1, Ok(body(0, &[])));
        let (_, _) = (sent(&slow), sent(&quick));
        // Each pass puts a row of a quarter of the cap: the slow socket's fourth goes past it.
        let row = "x".repeat(SOCKET_CAP_BYTES / 4);
        let mut quick_heard = 0;
        let mut queued = Vec::new();
        for at in 2..=6 {
            let rows: Vec<String> = (1..at).map(|n| format!("{n}{row}")).collect();
            let rows: Vec<&str> = rows.iter().map(String::as_str).collect();
            offer(&views, &key, at, Ok(body(0, &rows)));
            quick_heard += sent(&quick).len();
            queued.push(slow.outbox.unsent().frames);
        }
        views.refresh(&quick);
        let quick_refreshed = sent(&quick).len();
        views.refresh(&slow);
        let refreshed: Vec<_> = sent(&slow)
            .iter()
            .map(|frame| (frame["type"].clone(), frame["at"].clone()))
            .collect();
        assert_eq!(
            (quick_heard, queued, quick_refreshed, refreshed),
            (5, vec![1, 2, 3, 0, 0], 0, vec![(json!("view"), json!(6))])
        );
    }

    #[test]
    fn view_frames_never_show_their_content() {
        let views = Views::default();
        let peer = views.join();
        let key = open(&views, &peer, 1, json!({})).unwrap();
        offer(&views, &key, 1, Ok(body(0, &["s3cret"])));
        offer(&views, &key, 2, Ok(body(0, &["s3cret too", "s3cret"])));
        hides_the_secret(&peer, &["queued: 2"]);
        hides_the_secret(&views, &["needs_you", "built: true"]);
        let frames = peer.outbox.drain();
        hides_the_secret(&frames, &["Text(", "changes_of: Some(1)"]);
    }

    #[test]
    fn a_pass_logs_nothing_of_what_it_shows() {
        let said = Said::default();
        let _logging = said.logging_everything();
        let views = Views::default();
        let (slow, failing) = (views.join(), views.join());
        let key = open(&views, &slow, 1, json!({})).unwrap();
        let failed_key = open(&views, &failing, 1, json!({ "closed": 20 })).unwrap();
        let large_key = open(&views, &failing, 2, json!({ "closed": 40 })).unwrap();
        offer(&views, &key, 1, Ok(body(0, &["s3cret"])));
        let row = format!("s3cret{}", "x".repeat(SOCKET_CAP_BYTES / 2));
        offer(&views, &key, 2, Ok(body(0, &[&row, "s3cret"])));
        offer(&views, &key, 3, Ok(body(0, &[&row, &row])));
        offer(
            &views,
            &failed_key,
            3,
            Err(BuildError::Body(
                bazhen_protocol::views::BodyError::DuplicateId,
            )),
        );
        offer(
            &views,
            &large_key,
            3,
            Ok(body(0, &[&"s3cret".repeat(1 << 18)])),
        );
        let said = said.text();
        assert!(
            said.contains("dropped") && said.contains("too large"),
            "{said}"
        );
        assert!(!said.contains("s3cret"), "{said}");
    }
}
