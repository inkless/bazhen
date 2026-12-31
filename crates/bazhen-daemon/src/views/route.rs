//! `/v1/views`, the socket an app opens its views on, and `GET /v1/views/{name}`, one view's
//! body, both the human's alone.

use std::pin::{Pin, pin};
use std::sync::Arc;

use axum::Extension;
use axum::body::Bytes;
use axum::extract::rejection::QueryRejection;
use axum::extract::ws::rejection::WebSocketUpgradeRejection;
use axum::extract::ws::{Message, WebSocketUpgrade, close_code};
use axum::extract::{Query, State};
use axum::http::{StatusCode, header};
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
use super::{BODY_MAX_BYTES, BuildError, Inputs, Views, build};
use crate::accept::Held;
use crate::callers::{Caller, caller_of};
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
        Some(_) => ViewerClass::Device,
        None => ViewerClass::Owner,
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
        Some(Viewer { id, .. }) => {
            Some(shared.pairing.holds.hold(id.as_str(), shared.stop.token()))
        }
        None => None,
    };
    let watching = Watching {
        views: Arc::clone(&shared.views),
        inputs: Arc::new(Inputs::of(&shared)),
        viewer: class_of(viewer.as_ref()),
    };
    let how = Streaming {
        stop: shared.stop.token().clone(),
        device: device.as_ref().map(|hold| hold.cut().clone()),
        store: shared.store.clone(),
        heartbeat: shared.heartbeat,
        presence: shared.presence,
    };
    upgrade
        .protocols([crate::paired::SUBPROTOCOL])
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
pub(crate) async fn over<E>(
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
            () = peer.overran() => {
                send(closing(close_code::POLICY, "past its limits"));
                return Ending::Closing;
            }
        }
    }
}

/// What the app said in `message`: an open, a close, whether its page is in sight, or a ping. An open of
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
        ViewClientFrame::Ping => {
            peer.pong();
            None
        }
    }
}

/// Builds `job`'s instance on its own, for the open that made it, and offers what it made. A
/// build whose thread ends closes the view as unavailable.
async fn built_alone(job: Job, store: &Writer, watching: &Watching) {
    let lost = job.lost();
    let (store, inputs) = (store.clone(), Arc::clone(&watching.inputs));
    let made = tokio::task::spawn_blocking(move || {
        let built = store
            .reader()
            .and_then(|reader| build(&reader, job.spec, &inputs, &job.args, job.key.viewer));
        match built {
            Ok((at, body)) => job.made(at, body),
            Err(err) => job.failed(0, BuildError::from(err)),
        }
    })
    .await;
    let made = made.unwrap_or_else(|_| {
        tracing::error!(view = lost.view(), "a view's build ended");
        lost
    });
    watching.views.offer(made);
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
    caller: Extension<Caller>,
) -> Response {
    if caller_of(caller).is_some() && !shared.views.agents_read(&name) {
        return fail(
            StatusCode::FORBIDDEN,
            ErrorCode::Forbidden,
            &format!("an agent can't read the view {name}"),
        );
    }
    let Some(spec) = shared.views.spec(&name) else {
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
        let (at, body) = build(&store.reader()?, spec, &inputs, &args, viewer)?;
        Ok::<_, rusqlite::Error>(body.and_then(|body| {
            serde_json::to_vec(&ViewResponse { at, body }).map_err(|_| BuildError::Shape)
        }))
    })
    .await;
    match built {
        Ok(Ok(Ok(view))) if view.len() <= BODY_MAX_BYTES => {
            ([(header::CONTENT_TYPE, "application/json")], view).into_response()
        }
        Ok(Ok(Ok(view))) => {
            let size = view.len();
            tracing::warn!(
                view = spec.name,
                ?viewer,
                size,
                "a view is too large to send"
            );
            fail(
                StatusCode::SERVICE_UNAVAILABLE,
                ErrorCode::Unavailable,
                "the view is too large to send",
            )
        }
        Ok(Ok(Err(BuildError::NotFound))) => fail(
            StatusCode::NOT_FOUND,
            ErrorCode::NotFound,
            &format!("the view {name} shows nothing with those args"),
        ),
        Ok(Ok(Err(err))) => {
            tracing::warn!(view = spec.name, ?viewer, %err, "a view couldn't be built");
            fail(
                StatusCode::SERVICE_UNAVAILABLE,
                ErrorCode::Unavailable,
                "the view can't be built now",
            )
        }
        Ok(Err(err)) => internal(&err),
        // A panic's message may carry what the view shows.
        Err(_) => internal(&"a view's build ended"),
    }
}

#[cfg(test)]
mod tests {
    use crate::testing::Made as _;
    use std::sync::Arc;
    use std::time::Duration;

    use axum::body::Body;
    use axum::extract::Request;
    use axum::extract::ws::{Message, close_code};
    use bazhen_protocol::views::JsonObject;
    use bazhen_store::{NewEvent, Store, ViewerClass};
    use serde_json::{Value, json};
    use tokio::sync::mpsc;
    use tokio::time::Instant;
    use tokio_util::sync::CancellationToken;
    use tower::ServiceExt;

    use super::{Watching, over};
    use crate::events::Streaming;
    use crate::heartbeat::HEARTBEAT;
    use crate::layer::{Layer, LayerView};
    use crate::routes::{Shared, Stop, socket_router};
    use crate::socket::closing;
    use crate::testing::{TempDir, runtime};
    use crate::views::{BODY_MAX_BYTES, Inputs, Views};
    use crate::writer::Writer;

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

    /// A views socket on `store` and `views`, served on channels: the app's end, what it hears,
    /// and the presence its page reports to.
    struct App {
        says: mpsc::UnboundedSender<Message>,
        gets: mpsc::UnboundedReceiver<Message>,
        presence: Arc<crate::presence::Presence>,
    }

    fn serve(store: &Writer, views: &Arc<Views>) -> (impl Future<Output = ()> + use<>, App) {
        let kinds = store.kinds();
        let watching = Watching {
            views: Arc::clone(views),
            inputs: Arc::new(Inputs::bare(kinds)),
            viewer: ViewerClass::Owner,
        };
        let (to_peer, gets) = mpsc::unbounded_channel::<Message>();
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
        let serving = over(sink, heard, how, watching, None);
        (
            serving,
            App {
                says,
                gets,
                presence,
            },
        )
    }

    async fn serves_a_view_on_its_socket() {
        let dir = TempDir::new("views-socket");
        let path = dir.path().join("bazhen.db");
        let (store, thread) = crate::writer::start(Store::open(&path).unwrap(), &path).unwrap();
        let views = Arc::new(Views::default());
        let (
            serving,
            App {
                says,
                mut gets,
                presence,
            },
        ) = serve(&store, &views);
        let tasks = tokio_util::task::TaskTracker::new();
        let ended = tasks.spawn(serving);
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
                    "body": { "fields": { "approverOn": false, "closedCount": 0, "openCount": 0, "openings": [], "unansweredAt": [] }, "lists": { "closed": [], "open": [] } },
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
    fn answers_a_ping_with_one_pong() {
        runtime().block_on(answers_a_ping());
    }

    async fn answers_a_ping() {
        let dir = TempDir::new("views-ping");
        let path = dir.path().join("bazhen.db");
        let (store, thread) = crate::writer::start(Store::open(&path).unwrap(), &path).unwrap();
        let views = Arc::new(Views::default());
        let (serving, App { says, mut gets, .. }) = serve(&store, &views);
        let tasks = tokio_util::task::TaskTracker::new();
        let ended = tasks.spawn(serving);
        // The unknown view's answer comes after the pong, so a ping no one answers fails here too.
        for said in [
            json!({ "type": "ping" }),
            json!({ "type": "open", "sub": 1, "gen": 1, "view": "fleet" }),
        ] {
            says.send(Message::text(said.to_string())).unwrap();
        }
        let first = frame(gets.recv().await);
        drop(says);
        ended.await.unwrap();
        assert_eq!(first, json!({ "type": "pong" }));
        thread.finish();
    }

    #[test]
    fn closes_a_socket_past_its_limits_with_a_policy_close() {
        runtime().block_on(closes_past_its_limits());
    }

    async fn closes_past_its_limits() {
        let dir = TempDir::new("views-limits");
        let path = dir.path().join("bazhen.db");
        let (store, thread) = crate::writer::start(Store::open(&path).unwrap(), &path).unwrap();
        let views = Arc::new(Views::default());
        let (serving, App { says, mut gets, .. }) = serve(&store, &views);
        let tasks = tokio_util::task::TaskTracker::new();
        let ended = tasks.spawn(serving);
        for sub in 0..=64 {
            let open = json!({ "type": "open", "sub": sub, "gen": 1, "view": "needs_you" });
            says.send(Message::text(open.to_string())).unwrap();
        }
        // Well inside the 10 s a test gets under a break, so a socket left open fails here.
        let closed = tokio::time::timeout(Duration::from_secs(5), async {
            while let Some(message) = gets.recv().await {
                if let Message::Close(_) = message {
                    return Some(message);
                }
            }
            None
        })
        .await;
        drop(says);
        ended.await.unwrap();
        assert_eq!(
            (closed.ok().flatten(), views.jobs().len()),
            (Some(closing(close_code::POLICY, "past its limits")), 0)
        );
        thread.finish();
    }

    #[test]
    fn answers_a_get_of_a_view_past_1_mib_as_unavailable() {
        runtime().block_on(answers_a_large_get());
    }

    /// A layer serving a view past what a body may be.
    const LARGE: Layer = Layer {
        views: &[LayerView {
            name: "notes.large",
            args: |args| args.is_empty().then(JsonObject::new),
            build: |_, _| {
                let text = "s".repeat(BODY_MAX_BYTES);
                Ok(Some(json!({ "fields": { "text": text }, "lists": {} })))
            },
        }],
        ..Layer::named("notes")
    };

    async fn answers_a_large_get() {
        let dir = TempDir::new("views-large");
        let path = dir.path().join("bazhen.db");
        let opened = Store::open_layered(&path, &[LARGE.segment()]).unwrap();
        let (writer, thread) = crate::writer::start(opened, &path).unwrap();
        let views = Views::of(&writer, &[LARGE]).unwrap();
        let shared =
            Shared::new("f".repeat(64).as_str(), Stop::default(), writer).with_views(views);
        let router = crate::testing::connected(socket_router(shared));
        let request = Request::builder()
            .uri("/v1/views/notes.large")
            .body(Body::empty())
            .unwrap();
        let response = router.oneshot(request).await.unwrap();
        let status = response.status().as_u16();
        let bytes = axum::body::to_bytes(response.into_body(), 4 << 20)
            .await
            .unwrap();
        let body: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(
            (status, body["error"].clone(), body["message"].clone()),
            (
                503,
                json!("unavailable"),
                json!("the view is too large to send")
            )
        );
        thread.finish();
    }

    #[test]
    fn answers_a_get_of_the_shells_shown_in_steps_of_twenty_up_to_two_hundred() {
        use crate::testing::stub_harness::{StubHarness, pull};
        let f = crate::testing::agents::stubbed(&StubHarness::new(pull()));
        let shared = Shared::new("f".repeat(64).as_str(), Stop::default(), f.store.clone())
            .with_hooks(Arc::clone(f.agents.hooks()));
        let router = crate::testing::connected(socket_router(shared));
        let answers: Vec<(u16, Value, Value)> = runtime().block_on(async {
            let mut answers = Vec::new();
            for uri in [
                "/v1/views/shells",
                "/v1/views/shells?shown=200",
                "/v1/views/shells?shown=30",
                "/v1/views/shells?shown=220",
            ] {
                let request = Request::builder().uri(uri).body(Body::empty()).unwrap();
                let response = router.clone().oneshot(request).await.unwrap();
                let status = response.status().as_u16();
                let bytes = axum::body::to_bytes(response.into_body(), 1 << 20)
                    .await
                    .unwrap();
                let body: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
                answers.push((
                    status,
                    body["body"]["fields"]["shellCount"].clone(),
                    body["error"].clone(),
                ));
            }
            answers
        });
        let refused = |status, error: &str| (status, Value::Null, json!(error));
        assert_eq!(
            answers,
            [
                (200, json!(0), Value::Null),
                (200, json!(0), Value::Null),
                refused(400, "invalid_request"),
                refused(400, "invalid_request"),
            ]
        );
    }

    #[test]
    fn answers_a_get_of_an_open_shell_and_not_found_once_it_is_closed() {
        use bazhen_protocol::events::{TerminalClosed, TerminalClosedReason, TerminalOpened};
        use bazhen_store::{Actor, AppendError, TerminalChange};
        let dir = TempDir::new("views-shell");
        let path = dir.path().join("bazhen.db");
        let mut store = Store::open(&path).unwrap();
        let shell = store
            .write(|w| -> Result<_, AppendError> {
                let terminal = w.mint_terminal()?;
                let environment_id = w.local_environment()?;
                w.append(&NewEvent::Terminal {
                    terminal: terminal.clone(),
                    actor: Actor::User,
                    change: TerminalChange::Opened(TerminalOpened {
                        environment_id,
                        cwd: "/w".to_owned(),
                        linked_agent_id: None,
                        theme: None,
                        restart_of: None,
                        runtime: Some("holder".to_owned()),
                    }),
                })?;
                Ok(terminal)
            })
            .unwrap();
        let (writer, thread) = crate::writer::start(store, &path).unwrap();
        let shared = Shared::new("f".repeat(64).as_str(), Stop::default(), writer.clone());
        let router = crate::testing::connected(socket_router(shared));
        let id = shell.as_str().to_owned();
        let get = async |query: String| {
            let uri = format!("/v1/views/shell{query}");
            let request = Request::builder().uri(uri).body(Body::empty()).unwrap();
            let response = router.clone().oneshot(request).await.unwrap();
            let status = response.status().as_u16();
            let bytes = axum::body::to_bytes(response.into_body(), 1 << 20)
                .await
                .unwrap();
            let body: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
            (
                status,
                body["body"]["lists"]["shell"][0]["id"].clone(),
                body["error"].clone(),
            )
        };
        let answers = runtime().block_on(async {
            let open = get(format!("?id={id}")).await;
            let no_id = get(String::new()).await;
            let not_taken = get(format!("?id={id}&shown=20")).await;
            writer
                .run(move |store| {
                    store.write(|w| {
                        let closed = TerminalChange::Closed(TerminalClosed {
                            reason: TerminalClosedReason::User,
                        });
                        for change in [TerminalChange::Closing, closed] {
                            w.append(&NewEvent::Terminal {
                                terminal: shell.clone(),
                                actor: Actor::User,
                                change,
                            })?;
                        }
                        Ok::<_, AppendError>(())
                    })
                })
                .await
                .unwrap()
                .unwrap();
            [open, no_id, not_taken, get(format!("?id={id}")).await]
        });
        let refused = |status, error: &str| (status, Value::Null, json!(error));
        assert_eq!(
            answers,
            [
                (200, json!(id), Value::Null),
                refused(400, "invalid_request"),
                refused(400, "invalid_request"),
                refused(404, "not_found"),
            ]
        );
        thread.finish();
    }

    #[test]
    fn answers_a_get_of_an_agent_it_has_and_not_found_for_one_it_never_had() {
        use crate::testing::stub_harness::{StubHarness, pull};
        let f = crate::testing::agents::stubbed(&StubHarness::new(pull()));
        let launched = runtime()
            .block_on(f.launch(crate::testing::agents::request("k-1")))
            .unwrap();
        let agent = launched.agent_id.as_str().to_owned();
        let shared = Shared::new("f".repeat(64).as_str(), Stop::default(), f.store.clone())
            .with_hooks(Arc::clone(f.agents.hooks()))
            .with_agents(Arc::clone(&f.agents));
        let router = crate::testing::connected(socket_router(shared));
        let unknown = "agent_0190a1b2c3d47abc8def0123456789a1";
        let answers: Vec<(u16, Value, Value)> = runtime().block_on(async {
            let mut answers = Vec::new();
            for uri in [
                format!("/v1/views/agent?id={agent}"),
                format!("/v1/views/agent?id={unknown}"),
                format!("/v1/views/agent?id={agent}&observed=100"),
                format!("/v1/views/agent?id={agent}&observed=30"),
                format!("/v1/views/agent?id={agent}&observed=120"),
            ] {
                let request = Request::builder().uri(uri).body(Body::empty()).unwrap();
                let response = router.clone().oneshot(request).await.unwrap();
                let status = response.status().as_u16();
                let bytes = axum::body::to_bytes(response.into_body(), 1 << 20)
                    .await
                    .unwrap();
                let body: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
                answers.push((
                    status,
                    body["body"]["lists"]["agent"][0]["id"].clone(),
                    body["error"].clone(),
                ));
            }
            answers
        });
        let refused = |status, error: &str| (status, Value::Null, json!(error));
        assert_eq!(
            answers,
            [
                (200, json!(agent), Value::Null),
                refused(404, "not_found"),
                (200, json!(agent), Value::Null),
                refused(400, "invalid_request"),
                refused(400, "invalid_request"),
            ]
        );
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
            "/v1/views/keys",
            "/v1/views/keys?closed=0",
            "/v1/views/agents?live=40",
            "/v1/views/agents?live=30",
            "/v1/views/agents?ended=20",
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
        let fields = json!({ "fields": { "approverOn": false, "closedCount": 0, "openCount": 0, "openings": [], "unansweredAt": [] }, "lists": { "closed": [], "open": [] } });
        let keys = json!({ "fields": { "problemCount": 0, "keysFileLeft": false }, "lists": { "app": [], "problems": [], "terminal": [] } });
        let agents = json!({
            "fields": { "liveCount": 0 },
            "lists": { "agents": [], "groups": [] }
        });
        let refused = |status, error: &str| (status, Value::Null, json!(error));
        assert_eq!(
            answers,
            [
                (200, fields, Value::Null),
                refused(400, "invalid_request"),
                refused(400, "invalid_request"),
                refused(400, "invalid_request"),
                (200, keys, Value::Null),
                refused(400, "invalid_request"),
                (200, agents, Value::Null),
                refused(400, "invalid_request"),
                refused(400, "invalid_request"),
                refused(404, "not_found"),
                (404, Value::Null, Value::Null),
            ]
        );
    }
}
