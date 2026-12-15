//! The open views: each instance, by its name, args and viewer's class, with its last body and
//! the subscriptions sent it; and each socket's queue, which the frames go to.
//!
//! The hub's lock is taken before a socket's queue's, and never held across an `.await`.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex as StdMutex, MutexGuard, PoisonError};

use axum::extract::ws::Message;
use bazhen_protocol::views::{GoneReason, JsonObject, ViewBody, ViewServerFrame, diff};
use bazhen_store::ViewerClass;
use tokio::sync::Notify;

use super::{BODY_MAX_BYTES, BuildError, SOCKET_CAP_BYTES, Spec, spec};
use crate::socket::{Outbox, Queued, Unsent};

/// An instance: a view by its name, its args as it reads them, and the class of its viewer.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct Key {
    pub(crate) name: &'static str,
    /// The args, as JSON: ids and counts, which say nothing of what the view shows.
    pub(crate) args: String,
    pub(crate) viewer: ViewerClass,
}

/// What a pass, or an open, builds for one instance.
pub(crate) struct Job {
    pub(crate) key: Key,
    pub(crate) spec: &'static Spec,
    pub(crate) args: JsonObject,
}

/// The instance and its view's name; the args an app sent, as their count.
impl std::fmt::Debug for Job {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Job")
            .field("key", &self.key)
            .field("spec", &self.spec.name)
            .field("args", &self.args.len())
            .finish()
    }
}

/// The open views and the sockets they are sent on.
#[derive(Debug, Default)]
pub(crate) struct Views {
    hub: StdMutex<Hub>,
}

#[derive(Debug, Default)]
struct Hub {
    instances: HashMap<Key, Instance>,
    peers: HashMap<u64, Arc<Peer>>,
    next_peer: u64,
}

struct Instance {
    spec: &'static Spec,
    args: JsonObject,
    /// The last body sent, none until the first is built.
    body: Option<ViewBody>,
    /// The event the body is as of.
    at: u64,
    subs: Vec<Subscription>,
}

/// The instance by its counts: its body carries what the view shows.
impl std::fmt::Debug for Instance {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Instance")
            .field("name", &self.spec.name)
            .field("built", &self.body.is_some())
            .field("at", &self.at)
            .field("subs", &self.subs)
            .finish_non_exhaustive()
    }
}

/// A subscription: the socket it is on, the id its app gave it there, and the `gen` of the open
/// it answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Subscription {
    peer: u64,
    sub: u32,
    generation: u32,
}

/// A socket the views are sent on: the frames queued for its writer, and whether its `changes`
/// were dropped, so each of its subscriptions is sent its whole view once it drains.
#[derive(Debug, Default)]
pub(crate) struct Peer {
    id: u64,
    pub(crate) outbox: Outbox<Frame>,
    stale: AtomicBool,
    drained: Notify,
}

impl Peer {
    /// The writer sent a frame and has `unsent` left: a stale socket drained under half its cap
    /// is due its views again.
    pub(crate) fn sent(&self, unsent: Unsent) {
        if self.stale.load(Ordering::Relaxed) && unsent.bytes < SOCKET_CAP_BYTES / 2 {
            self.drained.notify_one();
        }
    }

    /// Resolves once the socket is due its views again.
    pub(crate) async fn drained(&self) {
        self.drained.notified().await;
    }

    /// Queues `frame`; a `changes` frame only while the socket keeps up. One that would take the
    /// socket past its cap drops every `changes` queued and marks the socket stale.
    fn send(&self, frame: &ViewServerFrame) {
        let changes = matches!(frame, ViewServerFrame::Changes { .. });
        if changes && self.stale.load(Ordering::Relaxed) {
            return;
        }
        let Ok(text) = serde_json::to_string(frame) else {
            tracing::error!("a view's frame didn't serialize");
            return;
        };
        if changes && self.outbox.unsent().bytes + text.len() > SOCKET_CAP_BYTES {
            let dropped = self.outbox.retain(|frame| !frame.changes);
            self.stale.store(true, Ordering::Relaxed);
            tracing::info!(
                peer = self.id,
                dropped,
                "a slow app's view changes were dropped"
            );
            self.sent(self.outbox.unsent());
            return;
        }
        self.outbox.send(Frame {
            message: Message::Text(text.into()),
            changes,
        });
    }
}

/// A frame for a socket's writer, and whether it carries `changes`, which a slow socket drops.
pub(crate) struct Frame {
    message: Message,
    changes: bool,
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
            .field("changes", &self.changes)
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
            changes: false,
        }
    }
}

impl Views {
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
    /// instance new to the hub is returned, to be built at once.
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
        let gone = |reason| {
            peer.send(&ViewServerFrame::Gone {
                sub,
                generation,
                reason,
            });
            None
        };
        let Some(spec) = spec(name) else {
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
        let instance = hub.instances.entry(key.clone()).or_insert(Instance {
            spec,
            args: args.clone(),
            body: None,
            at: 0,
            subs: Vec::new(),
        });
        let joining = Subscription {
            peer: peer.id,
            sub,
            generation,
        };
        instance.subs.push(joining);
        if let Some(body) = &instance.body {
            peer.send(&whole(joining, instance.at, body));
        }
        new.then_some(Job { key, spec, args })
    }

    /// Closes `sub` on `peer`.
    pub(crate) fn unsubscribe(&self, peer: &Peer, sub: u32) {
        self.hub().unsubscribe(peer.id, sub);
    }

    /// Every instance open, to build.
    pub(crate) fn jobs(&self) -> Vec<Job> {
        self.hub()
            .instances
            .iter()
            .map(|(key, instance)| Job {
                key: key.clone(),
                spec: instance.spec,
                args: instance.args.clone(),
            })
            .collect()
    }

    /// What was built for the instance `key` as of event `at`: sent whole to each subscription if
    /// it is the instance's first, otherwise what changed sent to each. One older than the body
    /// the instance has is dropped. One that failed, or is too large to send, closes the
    /// instance's subscriptions and the instance.
    pub(crate) fn offer(&self, key: &Key, at: u64, built: Result<ViewBody, BuildError>) {
        let mut hub = self.hub();
        let Hub {
            instances, peers, ..
        } = &mut *hub;
        let Some(instance) = instances.get_mut(key) else {
            return;
        };
        if instance.body.is_some() && at < instance.at {
            return;
        }
        let body = match built {
            Ok(body) => body,
            Err(err) => {
                tracing::warn!(view = key.name, args = %key.args, viewer = ?key.viewer, %err, "a view couldn't be built");
                return close_all(instances, peers, key, GoneReason::Unavailable);
            }
        };
        let ops = instance.body.as_ref().map(|old| diff(old, &body));
        if ops.as_ref().is_some_and(Vec::is_empty) {
            instance.at = at;
            return;
        }
        let size = serde_json::to_vec(&body).map_or(usize::MAX, |bytes| bytes.len());
        if size > BODY_MAX_BYTES {
            tracing::warn!(view = key.name, args = %key.args, viewer = ?key.viewer, size, "a view is too large to send");
            return close_all(instances, peers, key, GoneReason::TooLarge);
        }
        for sub in &instance.subs {
            let Some(peer) = peers.get(&sub.peer) else {
                continue;
            };
            match &ops {
                None => peer.send(&whole(*sub, at, &body)),
                Some(ops) => peer.send(&ViewServerFrame::Changes {
                    sub: sub.sub,
                    generation: sub.generation,
                    at,
                    ops: ops.clone(),
                }),
            }
        }
        instance.body = Some(body);
        instance.at = at;
    }

    /// Sends each subscription on `peer` its whole view, once `peer` is stale and has drained
    /// under half its cap.
    pub(crate) fn refresh(&self, peer: &Peer) {
        let hub = self.hub();
        if !peer.stale.load(Ordering::Relaxed) || peer.outbox.unsent().bytes >= SOCKET_CAP_BYTES / 2
        {
            return;
        }
        peer.stale.store(false, Ordering::Relaxed);
        for instance in hub.instances.values() {
            let Some(body) = &instance.body else {
                continue;
            };
            for sub in instance.subs.iter().filter(|sub| sub.peer == peer.id) {
                peer.send(&whole(*sub, instance.at, body));
            }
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

    use super::{Key, Peer, Views};
    use crate::redaction::hides_the_secret;
    use crate::shells::tests::Said;
    use crate::views::{BuildError, SOCKET_CAP_BYTES};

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

    fn failed() -> BuildError {
        BuildError::Store(ViewError::Sqlite(rusqlite::Error::InvalidQuery))
    }

    #[test]
    fn sends_an_open_the_whole_view_then_only_what_changes() {
        let views = Views::default();
        let peer = views.join();
        let key = open(&views, &peer, 1, json!({})).unwrap();
        let unbuilt = sent(&peer);
        views.offer(&key, 3, Ok(body(0, &["a"])));
        let first = sent(&peer);
        views.offer(&key, 4, Ok(body(0, &["a"])));
        let unchanged = sent(&peer);
        views.offer(&key, 5, Ok(body(1, &["a", "b"])));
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
        views.offer(first.as_ref().unwrap(), 3, Ok(body(0, &["a"])));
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
    fn drops_a_view_built_before_the_one_it_sent() {
        let views = Views::default();
        let peer = views.join();
        let key = open(&views, &peer, 1, json!({})).unwrap();
        views.offer(&key, 5, Ok(body(0, &["a"])));
        sent(&peer);
        views.offer(&key, 4, Ok(body(1, &[])));
        assert_eq!(sent(&peer), Vec::<Value>::new());
    }

    #[test]
    fn closes_as_unavailable_only_the_view_that_failed_to_build() {
        let views = Views::default();
        let peer = views.join();
        let open_key = open(&views, &peer, 1, json!({})).unwrap();
        let closed_key = open(&views, &peer, 2, json!({ "closed": 20 })).unwrap();
        views.offer(&open_key, 3, Ok(body(0, &[])));
        views.offer(&closed_key, 3, Ok(body(0, &[])));
        sent(&peer);
        views.offer(&closed_key, 4, Err(failed()));
        views.offer(&open_key, 4, Ok(body(1, &[])));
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
    fn closes_a_view_past_1_mib_as_too_large() {
        let views = Views::default();
        let peer = views.join();
        let key = open(&views, &peer, 1, json!({})).unwrap();
        let large = "x".repeat(1 << 20);
        views.offer(&key, 3, Ok(body(0, &[&large])));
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
        views.offer(&key, 1, Ok(body(0, &[])));
        let (_, _) = (sent(&slow), sent(&quick));
        // Each pass puts a row of a quarter of the cap: the slow socket's fourth goes past it.
        let row = "x".repeat(SOCKET_CAP_BYTES / 4);
        let mut quick_heard = 0;
        let mut queued = Vec::new();
        for at in 2..=6 {
            let rows: Vec<String> = (1..at).map(|n| format!("{n}{row}")).collect();
            let rows: Vec<&str> = rows.iter().map(String::as_str).collect();
            views.offer(&key, at, Ok(body(0, &rows)));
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
        views.offer(&key, 1, Ok(body(0, &["s3cret"])));
        views.offer(&key, 2, Ok(body(0, &["s3cret too", "s3cret"])));
        hides_the_secret(&peer, &["queued: 2"]);
        hides_the_secret(&views, &["needs_you", "built: true"]);
        let frames = peer.outbox.drain();
        hides_the_secret(&frames, &["Text(", "changes: true"]);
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
        views.offer(&key, 1, Ok(body(0, &["s3cret"])));
        let row = format!("s3cret{}", "x".repeat(SOCKET_CAP_BYTES / 2));
        views.offer(&key, 2, Ok(body(0, &[&row, "s3cret"])));
        views.offer(&key, 3, Ok(body(0, &[&row, &row])));
        views.offer(
            &failed_key,
            3,
            Err(BuildError::Body(
                bazhen_protocol::views::BodyError::DuplicateId,
            )),
        );
        views.offer(&large_key, 3, Ok(body(0, &[&"s3cret".repeat(1 << 18)])));
        let said = said.text();
        assert!(
            said.contains("dropped") && said.contains("too large"),
            "{said}"
        );
        assert!(!said.contains("s3cret"), "{said}");
    }
}
