//! `/v1/views`, the socket an app opens its views on, and `GET /v1/views/{name}`, one view's
//! body, both the human's alone.

use std::pin::{Pin, pin};
use std::sync::Arc;

use axum::Extension;
use axum::body::Bytes;
use axum::extract::rejection::QueryRejection;
use axum::extract::ws::rejection::WebSocketUpgradeRejection;
use axum::extract::ws::{Message, WebSocketUpgrade};
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use bazhen_protocol::daemon::ErrorCode;
use bazhen_protocol::views::{
    JsonObject, VIEW_CLIENT_FRAME_MAX_BYTES, ViewClientFrame, ViewResponse,
};
use bazhen_store::ViewerClass;
use futures_util::{Sink, Stream, StreamExt};
use serde_json::Value;
use tokio::time::{Instant, MissedTickBehavior};

use super::hub::{Frame, Job, Peer};
use super::{BuildError, Inputs, Views, build, spec};
use crate::accept::Held;
use crate::events::Streaming;
use crate::heartbeat::{Beat, Pulse};
use crate::paired::Viewer;
use crate::routes::{PathId, Shared, fail, internal, not_found};
use crate::socket::{Ending, closing, device_close, ended};
use crate::writer::Writer;

/// What a views socket builds with, besides what every stream has.
#[derive(Debug, Clone)]
pub(crate) struct Watching {
    pub(crate) views: Arc<Views>,
    pub(crate) inputs: Arc<Inputs>,
    pub(crate) viewer: ViewerClass,
}

/// The class of viewer `viewer` is: a paired device, or the owner.
fn class_of(viewer: Option<&Viewer>) -> ViewerClass {
    match viewer {
        Some(Viewer::Device { .. }) => ViewerClass::Device,
        _ => ViewerClass::Owner,
    }
}

/// The views socket. A request that isn't an upgrade reaches no route, as on `/v1/events`.
pub(crate) async fn socket(
    State(shared): State<Shared>,
    upgrade: Result<WebSocketUpgrade, WebSocketUpgradeRejection>,
    held: Option<Extension<Held>>,
    viewer: Option<Extension<Viewer>>,
) -> Response {
    let Ok(upgrade) = upgrade else {
        return not_found();
    };
    let viewer = viewer.map(|Extension(viewer)| viewer);
    // A device's socket is held, to close when the device is revoked or lapses.
    let device = match &viewer {
        Some(Viewer::Device { id, required, .. }) => Some(shared.pairing.holds.hold(
            id.as_str(),
            shared.stop.token(),
            *required,
        )),
        _ => None,
    };
    let watching = Watching {
        views: Arc::clone(&shared.views),
        inputs: Arc::new(Inputs::of(&shared)),
        viewer: class_of(viewer.as_ref()),
    };
    let how = Streaming {
        stop: shared.stop.token().clone(),
        device: device.as_ref().map(|hold| hold.cut().clone()),
        store: shared.store,
        heartbeat: shared.heartbeat,
        presence: shared.presence,
    };
    upgrade
        .max_message_size(VIEW_CLIENT_FRAME_MAX_BYTES)
        .max_frame_size(VIEW_CLIENT_FRAME_MAX_BYTES)
        .on_upgrade(move |socket| async move {
            let _device = device;
            let (sink, heard) = socket.split();
            over(sink, heard, how, watching, held.map(|Extension(held)| held)).await;
        })
}

/// The socket's subscriptions go with it, however it ends.
struct Joined<'a> {
    views: &'a Views,
    peer: Arc<Peer>,
}

impl Drop for Joined<'_> {
    fn drop(&mut self) {
        self.views.leave(&self.peer);
    }
}

/// Serves views on a socket, sending on `sink` and hearing from `heard`, until the app goes or
/// the daemon stops. `held` keeps the connection's place under its listener's cap and drain.
pub(super) async fn over<E>(
    sink: impl Sink<Message>,
    heard: impl Stream<Item = Result<Message, E>>,
    how: Streaming,
    watching: Watching,
    held: Option<Held>,
) {
    // First, so however the socket ends, its page stops counting as in sight.
    let view = how.presence.view();
    let _held = held;
    let joined = Joined {
        views: &watching.views,
        peer: watching.views.join(),
    };
    let peer = &joined.peer;
    let mut writing = pin!(crate::socket::write(
        sink,
        &peer.outbox,
        how.device.clone(),
        |(), unsent| peer.sent(unsent),
    ));
    let mut heard = pin!(heard);
    let ending = tokio::select! {
        ending = follow(heard.as_mut(), peer, &how, &watching, &view) => ending,
        () = &mut writing => return,
    };
    peer.outbox.end();
    let by = Instant::now() + how.heartbeat.close_within();
    crate::socket::end(ending, heard, writing, by).await;
}

/// Hears the app's frames and keeps its socket alive, until the socket ends.
async fn follow<E>(
    mut heard: Pin<&mut impl Stream<Item = Result<Message, E>>>,
    peer: &Peer,
    how: &Streaming,
    watching: &Watching,
    view: &crate::presence::View,
) -> Ending {
    let send = |message: Message| peer.outbox.send(Frame::from(message));
    let close = || {
        send(closing(device_close(how.device.as_ref()), ""));
        Ending::Closing
    };
    let mut pulse = Pulse::new(how.heartbeat.patience);
    let every = how.heartbeat.every;
    let mut beat = tokio::time::interval_at(Instant::now() + every, every);
    beat.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            () = how.stop.cancelled() => return close(),
            () = ended(how.device.as_ref()) => return close(),
            message = heard.next() => match message {
                None | Some(Err(_)) => return Ending::Gone,
                Some(Ok(Message::Close(_))) => return Ending::Answering,
                Some(Ok(message)) => {
                    pulse.heard();
                    if let Some(job) = said(&message, peer, watching, view) {
                        built_alone(job, &how.store, watching).await;
                    }
                }
            },
            _ = beat.tick() => match pulse.beat(peer.outbox.unsent().frames) {
                Beat::Ping => send(Message::Ping(Bytes::new())),
                Beat::Gone => return Ending::Gone,
            },
            () = peer.drained() => watching.views.refresh(peer),
        }
    }
}

/// What the app said in `message`: an open, a close, or whether its page is in sight. An open of
/// a view no other socket has open is returned, to build. A frame this build doesn't read is
/// skipped, as on `/v1/events`.
fn said(
    message: &Message,
    peer: &Peer,
    watching: &Watching,
    view: &crate::presence::View,
) -> Option<Job> {
    let Message::Text(text) = message else {
        return None;
    };
    match serde_json::from_str::<ViewClientFrame>(text).ok()? {
        ViewClientFrame::Open {
            sub,
            generation,
            view: name,
            args,
        } => watching.views.open(
            peer,
            watching.viewer,
            (sub, generation),
            name.as_str(),
            &args,
        ),
        ViewClientFrame::Close { sub } => {
            watching.views.unsubscribe(peer, sub);
            None
        }
        ViewClientFrame::Visibility { visible } => {
            view.report(visible, Instant::now());
            None
        }
    }
}

/// Builds `job`'s instance on its own, for the open that made it, and offers what it built.
async fn built_alone(job: Job, store: &Writer, watching: &Watching) {
    let (key, store, inputs) = (job.key.clone(), store.clone(), Arc::clone(&watching.inputs));
    let built = tokio::task::spawn_blocking(move || {
        store.reader()?.reads().as_of(|at, reads| {
            let body = build(job.spec, reads, &inputs, &job.args, job.key.viewer);
            (at, body)
        })
    })
    .await;
    let (at, body) = match built {
        Ok(Ok(built)) => built,
        Ok(Err(err)) => (0, Err(BuildError::from(err))),
        Err(err) => {
            tracing::error!(view = key.name, %err, "a view's build ended");
            (0, Err(BuildError::Shape))
        }
    };
    watching.views.offer(&key, at, body);
}

/// Query `pairs` as a view's args: each value JSON where it reads as JSON, text where it doesn't.
/// None where a name comes twice.
fn args_of(pairs: Vec<(String, String)>) -> Option<JsonObject> {
    let mut args = JsonObject::new();
    for (name, value) in pairs {
        let value = serde_json::from_str(&value).unwrap_or(Value::String(value));
        if args.insert(name, value).is_some() {
            return None;
        }
    }
    Some(args)
}

/// `GET /v1/views/{name}`: the view's body, with its args from the query, as of the event it was
/// read at.
pub(crate) async fn one(
    State(shared): State<Shared>,
    PathId(name): PathId,
    query: Result<Query<Vec<(String, String)>>, QueryRejection>,
    viewer: Option<Extension<Viewer>>,
) -> Response {
    let Some(spec) = spec(&name) else {
        return fail(
            StatusCode::NOT_FOUND,
            ErrorCode::NotFound,
            &format!("no view {name}"),
        );
    };
    let Some(args) = query
        .ok()
        .and_then(|Query(pairs)| args_of(pairs))
        .and_then(|args| (spec.args)(&args))
    else {
        return fail(
            StatusCode::BAD_REQUEST,
            ErrorCode::InvalidRequest,
            &format!("args the view {name} doesn't take"),
        );
    };
    let viewer = class_of(viewer.as_ref().map(|Extension(viewer)| viewer));
    let (store, inputs) = (shared.store.clone(), Inputs::of(&shared));
    let built = tokio::task::spawn_blocking(move || {
        store.reader()?.reads().as_of(|at, reads| {
            build(spec, reads, &inputs, &args, viewer).map(|body| ViewResponse { at, body })
        })
    })
    .await;
    match built {
        Ok(Ok(Ok(view))) => axum::Json(view).into_response(),
        Ok(Ok(Err(err))) => {
            tracing::warn!(view = spec.name, ?viewer, %err, "a view couldn't be built");
            fail(
                StatusCode::SERVICE_UNAVAILABLE,
                ErrorCode::Unavailable,
                "the view can't be built now",
            )
        }
        Ok(Err(err)) => internal(&err),
        Err(err) => internal(&err),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use axum::body::Body;
    use axum::extract::Request;
    use axum::extract::ws::Message;
    use bazhen_store::{Store, ViewerClass};
    use serde_json::{Value, json};
    use tokio::sync::mpsc;
    use tokio::time::Instant;
    use tokio_util::sync::CancellationToken;
    use tower::ServiceExt;

    use super::{Watching, over};
    use crate::attention::Inbox;
    use crate::events::Streaming;
    use crate::heartbeat::HEARTBEAT;
    use crate::routes::{Shared, Stop, socket_router};
    use crate::testing::{TempDir, runtime};
    use crate::views::{Inputs, Views};

    fn frame(message: Option<Message>) -> Value {
        match message {
            Some(Message::Text(text)) => serde_json::from_str(&text).unwrap(),
            other => panic!("not a view's frame: {other:?}"),
        }
    }

    #[test]
    fn serves_a_view_opened_on_its_socket_and_lets_it_go_with_the_socket() {
        runtime().block_on(serves_a_view_on_its_socket());
    }

    async fn serves_a_view_on_its_socket() {
        let dir = TempDir::new("views-socket");
        let path = dir.path().join("bazhen.db");
        let (store, thread) = crate::writer::start(Store::open(&path).unwrap(), &path).unwrap();
        let views = Arc::new(Views::default());
        let kinds = store.kinds();
        let watching = Watching {
            views: Arc::clone(&views),
            inputs: Arc::new(Inputs {
                inbox: Inbox(Arc::default(), Arc::clone(&kinds)),
                kinds,
            }),
            viewer: ViewerClass::Owner,
        };
        let (to_peer, mut gets) = mpsc::unbounded_channel::<Message>();
        let (says, from_peer) = mpsc::unbounded_channel::<Message>();
        let sink = futures_util::sink::unfold(to_peer, |to, message| async move {
            to.send(message).map(|()| to)
        });
        let heard = futures_util::stream::unfold(from_peer, |mut from| async move {
            let message = from.recv().await?;
            Some((Ok::<_, std::convert::Infallible>(message), from))
        });
        let presence = Arc::new(crate::presence::Presence::default());
        let how = Streaming {
            store: store.clone(),
            stop: CancellationToken::new(),
            device: None,
            heartbeat: HEARTBEAT,
            presence: Arc::clone(&presence),
        };
        let tasks = tokio_util::task::TaskTracker::new();
        let ended = tasks.spawn(over(sink, heard, how, watching, None));
        let say = |frame: Value| says.send(Message::text(frame.to_string())).unwrap();
        say(
            json!({ "type": "open", "sub": 1, "gen": 4, "view": "needs_you", "args": { "closed": 20 } }),
        );
        say(json!({ "type": "visibility", "visible": true }));
        say(json!({ "type": "open", "sub": 2, "gen": 1, "view": "fleet" }));
        let (opened, unknown) = (frame(gets.recv().await), frame(gets.recv().await));
        let (seen, open) = (presence.seen(Instant::now()), views.jobs().len());
        drop(says);
        ended.await.unwrap();
        assert_eq!(
            (opened, unknown, seen, open, views.jobs().len()),
            (
                json!({
                    "type": "view", "sub": 1, "gen": 4, "at": 0,
                    "body": { "fields": { "closedCount": 0 }, "lists": { "closed": [], "open": [] } },
                }),
                json!({ "type": "gone", "sub": 2, "gen": 1, "reason": "unknown_view" }),
                true,
                1,
                0
            )
        );
        thread.finish();
    }

    #[test]
    fn answers_a_get_with_the_view_and_refuses_args_it_doesnt_take_and_views_it_doesnt_serve() {
        runtime().block_on(answers_a_get());
    }

    async fn answers_a_get() {
        let router = crate::testing::on_an_empty_store(|writer| {
            let shared = Shared::new("f".repeat(64).as_str(), Stop::default(), writer);
            crate::testing::connected(socket_router(shared))
        });
        let mut answers = Vec::new();
        for uri in [
            "/v1/views/needs_you?closed=20",
            "/v1/views/needs_you?closed=10",
            "/v1/views/needs_you?closed=20&closed=40",
            "/v1/views/needs_you?open=1",
            "/v1/views/fleet",
            "/v1/views",
        ] {
            let request = Request::builder().uri(uri).body(Body::empty()).unwrap();
            let response = router.clone().oneshot(request).await.unwrap();
            let status = response.status().as_u16();
            let bytes = axum::body::to_bytes(response.into_body(), 1 << 20)
                .await
                .unwrap();
            let body = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
            answers.push((status, body["body"].clone(), body["error"].clone()));
        }
        let fields =
            json!({ "fields": { "closedCount": 0 }, "lists": { "closed": [], "open": [] } });
        let refused = |status, error: &str| (status, Value::Null, json!(error));
        assert_eq!(
            answers,
            [
                (200, fields, Value::Null),
                refused(400, "invalid_request"),
                refused(400, "invalid_request"),
                refused(400, "invalid_request"),
                refused(404, "not_found"),
                (404, Value::Null, Value::Null),
            ]
        );
    }
}
