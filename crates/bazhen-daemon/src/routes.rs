//! The API's routes and the layers in front of them: one router for the Unix socket, whose 0600
//! mode makes its caller the owner, and one for loopback HTTP, behind the Host/Origin guard and
//! the pairing gate. Each identifies its caller with one guard: the socket's peer, or the
//! processes holding a TCP caller's socket.

pub(crate) mod path_id;

pub(crate) use path_id::PathId;

use std::sync::{Arc, OnceLock};

use axum::body::Bytes;
use axum::extract::DefaultBodyLimit;
use axum::extract::rejection::QueryRejection;
use axum::extract::ws::WebSocketUpgrade;
use axum::extract::ws::rejection::WebSocketUpgradeRejection;
use axum::extract::{Query, Request, State};
use axum::http::{HeaderMap, Method, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{MethodRouter, any, get, post};
use axum::{Extension, Router};
use bazhen_protocol::agents::StateSnapshot;
use bazhen_protocol::daemon::{
    ErrorCode, ErrorResponse, HealthResponse, HealthStatus, StopResponse, StoreHealth,
};
use bazhen_protocol::events::EVENT_FRAME_MAX_BYTES;
use bazhen_protocol::ids::TaskId;
use bazhen_store::{NewTask, Reads, SnapshotError, SnapshotView, TaskReadError};
use tokio_util::sync::CancellationToken;

use crate::accept::Held;
use crate::agent_routes;
use crate::callers::{self, Caller};
use crate::events::{self, Streaming};
use crate::guard::{self, Allowlists, Arrival, Refusal};
use crate::heartbeat::{HEARTBEAT, Heartbeat};
use crate::keys::Keys;
use crate::layer::Routes;
use crate::paired::{self, Gated, Pairing, Viewer};
use crate::peer::Peers;
use crate::roles::Roles;
use crate::shell_routes;
use crate::shells::Shells;
use crate::tasks::{self, Refused};
use crate::terminal_routes;
use crate::waits::On;
use crate::writer::Writer;

/// Why the daemon stopped, as its last line says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Reason {
    Sigterm,
    Sigint,
    Requested,
}

impl Reason {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Sigterm => "SIGTERM",
            Self::Sigint => "SIGINT",
            Self::Requested => "requested",
        }
    }
}

/// A stop, from whichever asks first: a signal or `POST /v1/daemon/stop`.
#[derive(Debug, Clone, Default)]
pub(crate) struct Stop {
    token: CancellationToken,
    reason: Arc<OnceLock<Reason>>,
}

impl Stop {
    pub(crate) fn now(&self, reason: Reason) {
        // A later stop keeps the first one's reason.
        let _ = self.reason.set(reason);
        self.token.cancel();
    }

    pub(crate) fn token(&self) -> &CancellationToken {
        &self.token
    }

    pub(crate) fn reason(&self) -> Option<Reason> {
        self.reason.get().copied()
    }
}

/// What every route shares.
#[derive(Debug, Clone)]
pub(crate) struct Shared {
    pub(crate) health: Arc<HealthResponse>,
    pub(crate) stop: Stop,
    pub(crate) store: Writer,
    pub(crate) heartbeat: Heartbeat,
    /// Who is at the other end of a socket connection.
    pub(crate) peers: Peers,
    /// The live pairing code, and the streams paired devices hold.
    pub(crate) pairing: Pairing,
    /// The shells, where this daemon runs terminals.
    pub(crate) shells: Option<Arc<Shells>>,
    /// The agents, where this daemon runs terminals.
    pub(crate) agents: Option<Arc<crate::agents::Agents>>,
    /// What doctor says that was settled at start.
    pub(crate) doctor: Option<Arc<crate::doctor::Settled>>,
    /// What runs the harnesses' commands doctor asks of them.
    pub(crate) runs: Option<Arc<crate::doctor::Runs>>,
    /// What reads macOS's permission for the desktop notifier, where one shows them.
    pub(crate) permission: Option<Arc<crate::doctor::Permissions>>,
    /// This machine's name, as the state names its environment's host.
    pub(crate) host: Arc<str>,
    /// Where the web client's build is, which loopback HTTP serves off the API.
    pub(crate) web: Option<Arc<crate::web::Bundle>>,
    /// The folder whose files the human reads on `/v1/files`, where the daemon serves one.
    pub(crate) files: Option<Arc<crate::files::Tree>>,
    /// The terminals' live views, where this daemon runs terminals.
    pub(crate) streams: Option<crate::stream::route::Streams>,
    /// The roles in force: the built-ins, and the user's files once a config directory is given.
    pub(crate) roles: Arc<Roles>,
    /// What words one agent's message to another, as the layer that gives it words it.
    pub(crate) mail: crate::layer::WordMail,
    /// The user's key bindings, once a config directory is given.
    pub(crate) keys: Arc<Keys>,
    /// What the agents' hooks keep between requests.
    pub(crate) hooks: Arc<crate::hooks::Hooks>,
    /// What a harness that takes mail by push is handed it through; with none, its mail stays
    /// queued. No harness this daemon serves takes mail by push yet.
    pub(crate) push: Option<crate::mail::PushTo>,
    /// The waits held open, under each listener's cap and each caller's.
    pub(crate) waits: crate::waits::Waits,
    /// The kinds of wait the layers serve.
    pub(crate) layer_waits: crate::layer::WaitKinds,
    /// The layers' routes an agent may call.
    pub(crate) agent_open: crate::layer::AgentOpen,
    /// Which dashboards are in sight, as their event streams say.
    pub(crate) presence: Arc<crate::presence::Presence>,
    /// The human's views open on `/v1/views`, which a pass keeps up to date.
    pub(crate) views: Arc<crate::views::Views>,
}

impl Shared {
    pub(crate) fn new(protocol_id: &str, stop: Stop, store: Writer) -> Self {
        Self {
            health: Arc::new(HealthResponse {
                status: HealthStatus::Ok,
                app_version: env!("CARGO_PKG_VERSION").to_owned(),
                protocol_id: protocol_id.to_owned(),
                // Each runtime reports here once this daemon runs one.
                runtimes: Vec::new(),
                // Read as it is asked.
                store: None,
            }),
            stop,
            store,
            heartbeat: HEARTBEAT,
            peers: Peers::default(),
            pairing: Pairing::default(),
            shells: None,
            agents: None,
            doctor: None,
            runs: None,
            permission: None,
            host: Arc::from(hostname()),
            web: None,
            files: None,
            streams: None,
            roles: Arc::new(Roles::none()),
            mail: crate::mail::unworded(),
            keys: Arc::new(Keys::new(None)),
            hooks: Arc::new(crate::hooks::Hooks::default()),
            push: None,
            waits: crate::waits::Waits::new(
                crate::accept::SOCKET_MAX,
                crate::accept::HTTP.connections,
            ),
            presence: Arc::default(),
            views: Arc::default(),
            layer_waits: crate::layer::WaitKinds::default(),
            agent_open: Arc::from([]),
        }
    }

    /// The same, judging the layers' kinds of wait, `waits`.
    pub(crate) fn with_layer_waits(mut self, waits: crate::layer::WaitKinds) -> Self {
        self.layer_waits = waits;
        self
    }

    /// The same, letting an agent call the layers' routes in `open`.
    pub(crate) fn with_agent_open(mut self, open: crate::layer::AgentOpen) -> Self {
        self.agent_open = open;
        self
    }

    /// The same, holding waits on at most half of each listener's connections: the socket's
    /// `socket` and HTTP's `http`.
    pub(crate) fn with_waits(mut self, socket: usize, http: usize) -> Self {
        self.waits = crate::waits::Waits::new(socket, http);
        self
    }

    /// The same, reading the roles in force from `roles`.
    pub(crate) fn with_roles(mut self, roles: Roles) -> Self {
        self.roles = Arc::new(roles);
        self
    }

    /// The same, wording one agent's message to another by `mail`.
    pub(crate) fn with_mail(mut self, mail: crate::layer::WordMail) -> Self {
        self.mail = mail;
        self
    }

    /// The same, reading the user's key bindings from `file`.
    pub(crate) fn with_keys(mut self, file: std::path::PathBuf) -> Self {
        self.keys = Arc::new(Keys::new(Some(file)));
        self
    }

    /// The same, running terminals as `shells` does, with what doctor says of them.
    pub(crate) fn with_shells(
        mut self,
        shells: Arc<Shells>,
        doctor: crate::doctor::Settled,
    ) -> Self {
        self.shells = Some(shells);
        self.doctor = Some(Arc::new(doctor));
        self
    }

    /// The same, running the harnesses' commands doctor asks of them as `runs` does.
    pub(crate) fn with_runs(mut self, runs: crate::doctor::Runs) -> Self {
        self.runs = Some(Arc::new(runs));
        self
    }

    /// The same, with doctor reading macOS's permission for the desktop notifier from `asks`.
    pub(crate) fn with_permission(
        mut self,
        asks: Arc<dyn crate::notifier::AsksPermission>,
    ) -> Self {
        self.permission = Some(Arc::new(crate::doctor::Permissions::new(asks)));
        self
    }

    /// The same, launching agents as `agents` does. They answer a closed agent's waiter in
    /// the hooks they were built on, which are to be these.
    pub(crate) fn with_agents(mut self, agents: Arc<crate::agents::Agents>) -> Self {
        self.agents = Some(agents);
        self
    }

    /// The same, serving the hooks from `hooks`, as agents built before these were built on.
    #[cfg(feature = "testing")]
    pub(crate) fn with_hooks(mut self, hooks: Arc<crate::hooks::Hooks>) -> Self {
        self.hooks = hooks;
        self
    }

    /// The same, serving the web client `bundle` holds off the API.
    pub(crate) fn with_web(mut self, bundle: crate::web::Bundle) -> Self {
        self.web = Some(Arc::new(bundle));
        self
    }

    /// The same, serving the files of `tree` to the human.
    pub(crate) fn with_files(mut self, tree: crate::files::Tree) -> Self {
        self.files = Some(Arc::new(tree));
        self
    }

    /// The same, where a pairing code may also be entered at `origins`.
    pub(crate) fn with_external_origins(mut self, origins: Vec<String>) -> Self {
        self.pairing.origins = Arc::new(origins);
        self
    }
}

/// The HTTP listener's gate: whom it admits, and whether every request must be paired.
#[derive(Debug, Clone)]
pub(crate) struct Gate {
    pub(crate) allow: Allowlists,
    pub(crate) pairing_required: bool,
}

/// The protocol's error shape, made in this one place.
pub fn fail(status: StatusCode, error: ErrorCode, message: &str) -> Response {
    let body = ErrorResponse {
        error,
        message: message.to_owned(),
        busy: None,
    };
    (status, axum::Json(body)).into_response()
}

/// A 503 that asks the caller to try again in a second: its process changed while it was read, or
/// wasn't read in time, and soon it may be.
pub(crate) fn retry_soon(reason: &str) -> Response {
    let mut response = fail(
        StatusCode::SERVICE_UNAVAILABLE,
        ErrorCode::Unavailable,
        reason,
    );
    response
        .headers_mut()
        .insert("retry-after", axum::http::HeaderValue::from_static("1"));
    response
}

/// This machine's name, as `os.hostname()` gives it.
fn hostname() -> String {
    rustix::system::uname()
        .nodename()
        .to_string_lossy()
        .into_owned()
}

/// Why the store can't be read, as an agent is told it: why exactly names the store's files, and
/// goes to the human's clients alone.
pub(crate) const UNREADABLE: &str = "a connection of its own can't read it";

/// The daemon's health, with its runtime's read as it is asked, and why the store can't be opened
/// where it can't.
async fn health(
    State(shared): State<Shared>,
    caller: Option<Extension<callers::Caller>>,
) -> Response {
    let mut health = HealthResponse::clone(&shared.health);
    if let Some(shells) = &shared.shells {
        health.runtimes = vec![shells.terminals().health().await];
    }
    let store = shared.store.clone();
    let agent = callers::caller_of(caller).is_some();
    health.store = match tokio::task::spawn_blocking(move || store.unreadable()).await {
        Ok(unreadable) => unreadable.map(|unreadable| StoreHealth {
            unreadable: if agent {
                UNREADABLE.to_owned()
            } else {
                unreadable
            },
        }),
        Err(err) => return internal(&crate::joined::said(&err)),
    };
    axum::Json(health).into_response()
}

/// The roles in force, each user file read again if it changed since the last answer.
async fn roles(State(shared): State<Shared>) -> Response {
    let roles = Arc::clone(&shared.roles);
    match tokio::task::spawn_blocking(move || roles.current()).await {
        Ok(now) => axum::Json(now.response()).into_response(),
        Err(err) => internal(&crate::joined::said(&err)),
    }
}

/// The user's key bindings, the file read again if it changed since the last answer.
async fn keys(State(shared): State<Shared>) -> Response {
    let keys = Arc::clone(&shared.keys);
    match tokio::task::spawn_blocking(move || keys.current()).await {
        Ok(now) => axum::Json(now.as_ref()).into_response(),
        Err(err) => internal(&crate::joined::said(&err)),
    }
}

/// Stops the daemon once this answer is written: the listeners stop taking connections and finish
/// the ones they have, this one included.
async fn stop(State(shared): State<Shared>) -> axum::Json<StopResponse> {
    shared.stop.now(Reason::Requested);
    axum::Json(StopResponse {})
}

/// What a failure no route expects answers: the error is logged, and the client told nothing of
/// it, as Hono answers one.
pub(crate) fn internal(err: &dyn std::fmt::Display) -> Response {
    tracing::error!("bazhen: {err}");
    (StatusCode::INTERNAL_SERVER_ERROR, "Internal Server Error").into_response()
}

/// What a `/v1/state` snapshot is read with, as the daemon stands when it is taken.
pub(crate) struct Snapshotter {
    view: SnapshotView,
    agents: Option<Arc<crate::agents::Agents>>,
    inbox: crate::attention::Inbox,
}

impl Snapshotter {
    pub(crate) fn of(shared: &Shared) -> Self {
        Self {
            view: SnapshotView {
                host: shared.host.to_string(),
                restart_holders: shared
                    .shells
                    .as_ref()
                    .map_or_else(Default::default, |shells| shells.restarts().holders()),
                shells_report: shared
                    .shells
                    .as_ref()
                    .is_some_and(|shells| shells.reports()),
                opening_give_up: shared
                    .shells
                    .as_ref()
                    .map(|shells| shells.opening_give_up()),
            },
            agents: shared.agents.clone(),
            inbox: crate::attention::Inbox(
                Arc::clone(&shared.hooks.approvals),
                shared.store.kinds(),
            ),
        }
    }

    /// The snapshot, as the owner sees it, read through `reads`. The agents' roles are read here,
    /// from their directory, so a caller takes it off the async thread.
    pub(crate) fn take(&self, reads: Reads<'_>) -> Result<StateSnapshot, SnapshotError> {
        match &self.agents {
            Some(agents) => {
                reads.snapshot_with_agents(&self.view, &agents.view(), Some(&self.inbox))
            }
            None => reads.snapshot(&self.view),
        }
    }
}

/// Every read model a client draws, with the cursor its event stream resumes from.
pub(crate) async fn state(
    State(shared): State<Shared>,
    caller: Option<Extension<crate::callers::Caller>>,
    viewer: Option<Extension<Viewer>>,
) -> Response {
    let caller = crate::callers::caller_of(caller);
    let store = shared.store.clone();
    let snapshotter = Snapshotter::of(&shared);
    let read = tokio::task::spawn_blocking(move || -> Result<StateSnapshot, SnapshotError> {
        snapshotter.take(store.reader()?.reads())
    })
    .await;
    match read {
        Ok(Ok(mut snapshot)) => {
            // A device can only look: what to do about a notice is the owner's.
            if let Some(Extension(Viewer::Device { .. })) = viewer {
                for notice in &mut snapshot.notices {
                    notice.actions.clear();
                }
            }
            for shell in &mut snapshot.shells {
                crate::callers::shell_for(caller.as_ref(), shell);
            }
            for item in &mut snapshot.attention {
                crate::callers::attention_for(caller.as_ref(), item);
            }
            axum::Json(snapshot).into_response()
        }
        Ok(Err(needs @ SnapshotError::NeedsView(_))) => fail(
            StatusCode::SERVICE_UNAVAILABLE,
            ErrorCode::Unavailable,
            &needs.to_string(),
        ),
        Ok(Err(err)) => internal(&err),
        Err(err) => internal(&crate::joined::said(&err)),
    }
}

/// The event stream, from the cursor its query names. A request that isn't an upgrade reaches no
/// route, as on the TypeScript daemon, where only an upgrade was routed here.
async fn stream(
    State(shared): State<Shared>,
    query: Result<Query<Vec<(String, String)>>, QueryRejection>,
    upgrade: Result<WebSocketUpgrade, WebSocketUpgradeRejection>,
    held: Option<Extension<Held>>,
    viewer: Option<Extension<Viewer>>,
) -> Response {
    let Ok(upgrade) = upgrade else {
        return not_found();
    };
    let Some(cursor) = query.ok().and_then(|Query(query)| events::cursor(&query)) else {
        return refuse_upgrade(StatusCode::BAD_REQUEST);
    };
    // A device's stream is held, to close when the device is revoked or lapses.
    let device = match viewer {
        Some(Extension(Viewer::Device { id, required, .. })) => Some(shared.pairing.holds.hold(
            id.as_str(),
            shared.stop.token(),
            required,
        )),
        _ => None,
    };
    let how = Streaming {
        stop: shared.stop.token().clone(),
        device: device.as_ref().map(|hold| hold.cut().clone()),
        store: shared.store,
        heartbeat: shared.heartbeat,
        presence: shared.presence,
    };
    upgrade
        .max_message_size(EVENT_FRAME_MAX_BYTES)
        .max_frame_size(EVENT_FRAME_MAX_BYTES)
        .on_upgrade(move |socket| async move {
            let _device = device;
            events::stream(socket, cursor, how, held.map(|Extension(held)| held)).await;
        })
}

/// A task for its caller, made once per idempotency key, with the role the body asks to grant on
/// it, granted in the same write.
async fn create_task(
    State(shared): State<Shared>,
    caller: Option<Extension<Caller>>,
    body: Bytes,
) -> Response {
    let (task, assign) = match tasks::asked(&body) {
        Ok(asked) => asked,
        Err(Refused::Invalid(message)) => {
            return fail(StatusCode::BAD_REQUEST, ErrorCode::InvalidRequest, &message);
        }
    };
    let task = NewTask {
        caller: callers::caller_of(caller),
        ..task
    };
    crate::task_verbs::create(shared, task, assign).await
}

/// Task `id` in full, to any caller: its brief and note, every assignment it has had, its
/// subtasks and its notes.
async fn show_task(State(shared): State<Shared>, PathId(id): PathId) -> Response {
    let unknown = |id: &str| {
        fail(
            StatusCode::NOT_FOUND,
            ErrorCode::NotFound,
            &format!("no task {id}"),
        )
    };
    let Some(task) = TaskId::parse(&id) else {
        return unknown(&id);
    };
    let store = shared.store.clone();
    let read = tokio::task::spawn_blocking(move || -> Result<_, TaskReadError> {
        store.reader()?.reads().task_detail(&task)
    })
    .await;
    match read {
        Ok(Ok(Some(detail))) => axum::Json(detail).into_response(),
        Ok(Ok(None)) => unknown(&id),
        Ok(Err(err)) => internal(&err),
        Err(err) => internal(&crate::joined::said(&err)),
    }
}

pub(crate) fn not_found() -> Response {
    (StatusCode::NOT_FOUND, "404 Not Found").into_response()
}

/// What a path no route serves answers. An upgrade there is refused bare, as the TypeScript
/// daemon refused an upgrade it routed nowhere.
pub(crate) async fn unrouted(headers: HeaderMap) -> Response {
    if upgrading(&headers) {
        return refuse_upgrade(StatusCode::NOT_FOUND);
    }
    not_found()
}

/// Whether `headers` ask to upgrade the connection: an `Upgrade` the `Connection` header names,
/// as RFC 9110 §7.8 and RFC 6455 §4.2.1 have it and Node takes it. An `Upgrade` without that is
/// no request to upgrade, which a server may ignore, and is answered as any other request is.
pub(crate) fn upgrading(headers: &HeaderMap) -> bool {
    headers.contains_key(axum::http::header::UPGRADE)
        && headers
            .get_all(axum::http::header::CONNECTION)
            .iter()
            .filter_map(|line| line.to_str().ok())
            .flat_map(|line| line.split(','))
            .any(|token| token.trim().eq_ignore_ascii_case("upgrade"))
}

/// The routes an upgrade is served on. An upgrade to any other API route is refused 404 alone, as
/// one to a path no route serves is.
const UPGRADE_ROUTES: [&str; 3] = ["/v1/events", "/v1/terminals/{id}/stream", "/v1/views"];

/// A layer's routes, each refusing an upgrade as the core's that serve none do, an agent as the
/// core's do unless the route is opened to agents, and a method it doesn't serve with the
/// protocol's error.
fn switching_none(shared: &Shared, layers: Router) -> Router {
    if layers.has_routes() {
        layers
            .route_layer(middleware::from_fn_with_state(
                shared.clone(),
                callers::opened_routes_only,
            ))
            .route_layer(middleware::from_fn(upgrade_routes_only))
            .method_not_allowed_fallback(unrouted)
    } else {
        layers
    }
}

/// Holds an upgrade to the API's `UPGRADE_ROUTES`, and a request that isn't an `upgrading` one
/// to nothing that can switch protocols. Layered on the routes, inside the guards, so who an
/// upgrade is, and whether its host and origin are admitted, are answered first as for any route.
///
/// The guards take a request for an upgrade by `upgrading`, and a WebSocket route by what axum's
/// extractor reads of `Connection`, which is looser (a substring of its first line). A request the
/// one calls no upgrade and the other accepts would pass the guards as an ordinary request and
/// be switched. Here a request that isn't `upgrading` loses hyper's hold on its connection, which
/// is what the extractor needs, so every request that can be switched is one every guard took for
/// an upgrade.
async fn upgrade_routes_only(mut request: Request, next: Next) -> Response {
    if !upgrading(request.headers()) {
        request
            .extensions_mut()
            .remove::<hyper::upgrade::OnUpgrade>();
        return next.run(request).await;
    }
    let serves_upgrades = request
        .extensions()
        .get::<axum::extract::MatchedPath>()
        .is_some_and(|matched| UPGRADE_ROUTES.contains(&matched.as_str()));
    if !serves_upgrades {
        return refuse_upgrade(StatusCode::NOT_FOUND);
    }
    next.run(request).await
}

/// `response`, with the connection closed once it is written if it refuses an `upgrade`: any
/// answer to one but the 101 that switches.
pub(crate) fn closed_if_refusing(upgrade: bool, mut response: Response) -> Response {
    if upgrade && response.status() != StatusCode::SWITCHING_PROTOCOLS {
        response.headers_mut().insert(
            axum::http::header::CONNECTION,
            axum::http::HeaderValue::from_static("close"),
        );
    }
    response
}

/// A refused upgrade: the status with an empty body, as the TypeScript daemon sent it, and the
/// connection closed once it is written. The headers differ: TypeScript wrote the status line
/// alone and ended the socket, where hyper adds `content-length: 0` and closes the connection on
/// `Connection: close`.
pub(crate) fn refuse_upgrade(status: StatusCode) -> Response {
    (status, [(axum::http::header::CONNECTION, "close")]).into_response()
}

/// Which listeners serve a core route. A route is on both unless being on one alone is its point.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reach {
    Both,
    SocketOnly,
    HttpOnly,
}

impl Reach {
    fn serves(self, on: On) -> bool {
        matches!(
            (self, on),
            (Self::Both, _) | (Self::SocketOnly, On::Socket) | (Self::HttpOnly, On::Http)
        )
    }
}

/// The core's routes for one listener as they are added, with every route's path and reach,
/// served there or not, which axum doesn't tell.
struct Listed {
    on: On,
    router: Router<Shared>,
    reaches: Vec<(&'static str, Reach)>,
}

impl Listed {
    fn new(on: On) -> Self {
        Self {
            on,
            router: Router::new(),
            reaches: Vec::new(),
        }
    }

    fn both(self, path: &'static str, route: MethodRouter<Shared>) -> Self {
        self.route(path, Reach::Both, route)
    }

    fn socket_only(self, path: &'static str, route: MethodRouter<Shared>) -> Self {
        self.route(path, Reach::SocketOnly, route)
    }

    fn http_only(self, path: &'static str, route: MethodRouter<Shared>) -> Self {
        self.route(path, Reach::HttpOnly, route)
    }

    fn route(mut self, path: &'static str, reach: Reach, route: MethodRouter<Shared>) -> Self {
        if reach.serves(self.on) {
            self.router = self.router.route(path, route);
        }
        self.reaches.push((path, reach));
        self
    }
}

/// The path of every route the core serves, on the socket or over HTTP, under `/v1`.
pub(crate) fn core_paths() -> Vec<String> {
    core_routes(On::Socket)
        .reaches
        .into_iter()
        .map(|(path, _)| format!("/v1{path}"))
        .collect()
}

/// The core's routes, their paths under `/v1`, each listed once with the listeners it is on, as
/// `on` serves them.
fn core_routes(on: On) -> Listed {
    Listed::new(on)
        .both("/health", get(health))
        .both("/caller", get(callers::caller))
        .both("/state", get(state))
        .both("/roles", get(roles))
        .both("/keys", get(keys))
        .both("/events", get(stream))
        .both("/views", get(crate::views::socket))
        .both("/views/{name}", get(crate::views::one))
        .both("/files/{*path}", crate::files::route())
        .both("/terminals/{id}/stream", get(crate::stream::route::stream))
        .both("/tasks", post(create_task))
        .both("/tasks/{id}", get(show_task))
        .both("/tasks/{id}/notes", post(crate::task_verbs::note))
        .both("/tasks/{id}/assign", post(crate::task_verbs::assign))
        .both("/tasks/{id}/messages", post(crate::task_verbs::broadcast))
        .both("/tasks/{id}/unassign", post(crate::task_verbs::unassign))
        .both("/escalations", post(crate::task_verbs::escalate))
        .both("/tasks/delegate", post(crate::task_verbs::delegate))
        .both("/tasks/{id}/finish", post(crate::task_verbs::finish))
        // Whoever pairs and revokes devices is the owner at this machine: over HTTP, a paired
        // device could let in another, or keep out the owner's.
        .socket_only("/pairing/codes", post(paired::issue))
        .socket_only("/devices", get(paired::list))
        .socket_only("/devices/{id}/revoke", post(paired::revoke))
        // How a browser pairs. A caller on the socket is the owner already.
        .http_only("/pairing", post(paired::pair))
        .both("/notices/{id}/dismiss", post(paired::dismiss))
        .both("/agents", post(agent_routes::launch))
        .both("/agents/default-name", post(agent_routes::default_name))
        .both(
            "/harnesses/{harness}/sessions",
            get(agent_routes::past_sessions),
        )
        .both("/agents/{id}/rename", post(agent_routes::rename))
        .both("/agents/{id}/close", post(agent_routes::close))
        .both("/agents/{id}/signal", post(agent_routes::signal))
        .both("/agents/{id}/respawn", post(agent_routes::respawn))
        .both("/agents/{id}/relaunch", post(agent_routes::relaunch))
        .both(
            "/agents/{id}/messages",
            get(crate::mail::messages).post(crate::mail::send),
        )
        .both("/messages/wait", post(crate::waits::messages))
        .both("/waits", post(crate::waits::condition::wait))
        .both("/attention/{id}/answer", post(crate::attention::answer))
        .both("/attention/{id}/reply", post(crate::attention::reply))
        .both("/attention/{id}/dismiss", post(crate::attention::dismiss))
        .both("/attention/{id}/resend", post(crate::attention::resend))
        // A hook names its agent itself, past the caller guard (`SELF_IDENTIFIED`), so only the
        // owner's socket may carry one. It carries what its harness sent, such as a whole file an
        // edit wrote, and the TypeScript daemon bounded neither body.
        .socket_only(
            "/hooks",
            post(crate::hooks::hook).layer(DefaultBodyLimit::disable()),
        )
        .socket_only(
            "/hooks/ack",
            post(crate::hooks::ack).layer(DefaultBodyLimit::disable()),
        )
        .both("/shells", post(shell_routes::open))
        .both("/shells/{id}/close", post(shell_routes::close))
        .both("/shells/{id}/restart", post(shell_routes::restart))
        .both("/shells/{id}/rename", post(shell_routes::rename))
        .both("/shells/{id}/unlink", post(shell_routes::unlink))
        // A shell's integration reports from inside the shell, over the socket only, never HTTP.
        .socket_only(
            "/shells/{id}/report",
            post(shell_routes::report).layer(DefaultBodyLimit::max(shell_routes::REPORT_MAX_BYTES)),
        )
        .socket_only(
            "/shells/{id}/prompt",
            post(shell_routes::prompt).layer(DefaultBodyLimit::max(shell_routes::PROMPT_MAX_BYTES)),
        )
        .socket_only(
            "/shells/{id}/decline",
            post(shell_routes::decline)
                .layer(DefaultBodyLimit::max(shell_routes::PROMPT_MAX_BYTES)),
        )
        .both("/terminals/{id}/screen", get(terminal_routes::screen))
        // The runtime and its holders as they are, for the CLI on this machine.
        .socket_only("/daemon/doctor", get(crate::doctor::doctor))
        // The user's whole environment: the socket's alone, and never logged.
        .socket_only("/daemon/env", post(crate::doctor::refresh_env))
        // Over HTTP, anything able to send a request could end the daemon.
        .socket_only("/daemon/stop", post(stop))
}

/// The core's routes for the listener `on` and `layers`', under `/v1`: each refusing an upgrade
/// but to `UPGRADE_ROUTES`, an agent but on a route opened to agents, and a method it doesn't
/// serve with the protocol's error.
fn api(shared: &Shared, on: On, layers: Router) -> Router {
    core_routes(on)
        .router
        .route_layer(middleware::from_fn_with_state(
            shared.clone(),
            callers::opened_routes_only,
        ))
        .route_layer(middleware::from_fn(upgrade_routes_only))
        .fallback(unrouted)
        .method_not_allowed_fallback(unrouted)
        .with_state(shared.clone())
        .merge(switching_none(shared, layers))
        .layer(Extension(on))
}

/// The socket's routes.
#[cfg(test)]
pub(crate) fn socket_router(shared: Shared) -> Router {
    socket_router_with(shared, Routes::default())
}

/// The socket's routes and the layers', every route behind the same guard. The API is nested at
/// `/v1` as over HTTP, and every other path, `/v1/` itself included, is `unrouted`.
pub(crate) fn socket_router_with(shared: Shared, layers: Routes) -> Router {
    let api = api(&shared, On::Socket, layers.both.merge(layers.socket_only));
    Router::new()
        .nest("/v1", api)
        .fallback(unrouted)
        .layer(middleware::from_fn_with_state(shared, callers::guard))
}

/// The loopback HTTP listener's routes, behind the guard. The API is a router nested at `/v1`,
/// and the pairing gate is on it, then the caller guard, so whatever axum routes there, its
/// fallback included, is gated and its caller identified: no test of the path's text can miss
/// one. Every other path is the web client's, served to a
/// browser yet to pair so it can.
#[cfg(test)]
pub(crate) fn http_router(shared: Shared, gate: Gate) -> Router {
    http_router_with(shared, gate, Router::new())
}

/// The loopback HTTP listener's routes with `layers`', their paths under `/v1`, behind the same
/// gates.
pub(crate) fn http_router_with(shared: Shared, gate: Gate, layers: Router) -> Router {
    let web = shared.web.clone();
    let gate = Arc::new(gate);
    let gated = Gated {
        gate: Arc::clone(&gate),
        shared: shared.clone(),
    };
    let api = api(&shared, On::Http, layers)
        // Past the pairing gate, the caller's process: an agent is refused as on the socket.
        .layer(middleware::from_fn_with_state(
            shared.clone(),
            callers::http_guard,
        ))
        .layer(middleware::from_fn_with_state(gated.clone(), paired::gate));
    // The nest takes `/v1` and `/v1/<rest>` but not `/v1/` itself, which gets the same gates here.
    let bare = any(unrouted)
        .layer(middleware::from_fn_with_state(shared, callers::http_guard))
        .layer(middleware::from_fn_with_state(gated, paired::gate));
    let router = Router::new().nest("/v1", api).route("/v1/", bare);
    let router = match web {
        Some(bundle) => {
            router.fallback(move |request: Request| crate::web::page(Arc::clone(&bundle), request))
        }
        None => router.fallback(unrouted),
    };
    router.layer(middleware::from_fn_with_state(gate, guarded))
}

/// A header as Node gave it to the TypeScript daemon: every line of it joined with ", ", each
/// byte read as latin1. A value that isn't ASCII is still there, and a line ahead of a proxy's
/// doesn't hide it.
pub(crate) fn header(headers: &HeaderMap, name: &str) -> Option<String> {
    let mut lines = headers.get_all(name).iter().peekable();
    lines.peek()?;
    let latin1 = lines.map(|line| {
        line.as_bytes()
            .iter()
            .map(|&b| char::from(b))
            .collect::<String>()
    });
    Some(latin1.collect::<Vec<_>>().join(", "))
}

fn is_safe(method: &Method) -> bool {
    matches!(*method, Method::GET | Method::HEAD | Method::OPTIONS)
}

/// The Host and Origin allowlists: 421 for a Host the daemon isn't, 403 for an action from an
/// origin it doesn't admit. A refused upgrade is told the status alone.
async fn guarded(State(gate): State<Arc<Gate>>, request: Request, next: Next) -> Response {
    let headers = request.headers();
    let host = header(headers, "host");
    let origin = header(headers, "origin");
    let upgrade = upgrading(headers);
    let acting = !is_safe(request.method()) || upgrade;
    let Some(refusal) = guard::refusal(
        &gate.allow,
        Arrival {
            host: host.as_deref(),
            origin: origin.as_deref(),
            acting,
        },
    ) else {
        return next.run(request).await;
    };
    let (status, error, named) = match refusal {
        Refusal::HostNotAllowed => (
            StatusCode::MISDIRECTED_REQUEST,
            ErrorCode::HostNotAllowed,
            host,
        ),
        Refusal::OriginNotAllowed => (StatusCode::FORBIDDEN, ErrorCode::OriginNotAllowed, origin),
    };
    if upgrade {
        return refuse_upgrade(status);
    }
    fail(status, error, named.as_deref().unwrap_or_default())
}

#[cfg(test)]
mod edge;

#[cfg(test)]
mod tests {
    use super::*;

    use axum::body::Body;
    use bazhen_protocol::keys::KeysResponse;
    use bazhen_protocol::roles::RolesResponse;
    use serde_json::{Value, json};
    use tower::ServiceExt;

    const HOST: &str = "127.0.0.1:7900";

    fn shared() -> Shared {
        Shared::new("f".repeat(64).as_str(), Stop::default(), Writer::closed())
            .with_roles(crate::testing::roles())
    }

    /// The state a router answers, from a store of its own after `seed` writes to it.
    fn state_after(
        seed: &str,
        router: impl FnOnce(Shared) -> Router,
        headers: &[(&str, &str)],
    ) -> (u16, Value) {
        let dir = crate::testing::TempDir::new("routes-state");
        let path = dir.path().join("bazhen.db");
        drop(bazhen_store::Store::open(&path).unwrap());
        rusqlite::Connection::open(&path)
            .unwrap()
            .execute_batch(seed)
            .unwrap();
        let (store, thread) =
            crate::writer::start(bazhen_store::Store::open(&path).unwrap(), &path).unwrap();
        let shared = Shared::new("f".repeat(64).as_str(), Stop::default(), store);
        let answer = send(router(shared), request("GET", "/v1/state", headers));
        thread.finish();
        answer
    }

    #[test]
    fn answers_the_state_with_its_cursor_on_the_socket() {
        let (status, body) = state_after("", socket_router, &[]);
        assert_eq!(
            (status, &body["eventId"], &body["tasks"], &body["agents"]),
            (200, &json!(0), &json!([]), &json!([]))
        );
        assert_eq!(body["epoch"].as_str().map(str::len), Some(32), "{body}");
    }

    #[test]
    fn answers_the_state_over_http_only_past_the_gate() {
        let gated = |pairing_required| {
            move |shared| {
                let allow = guard::allowlists(7900, None, &[]);
                crate::testing::connected(http_router(
                    shared,
                    Gate {
                        allow,
                        pairing_required,
                    },
                ))
            }
        };
        let (open, body) = state_after("", gated(false), &[("host", HOST)]);
        assert_eq!((open, &body["eventId"]), (200, &json!(0)));
        let (paired, body) = state_after("", gated(true), &[("host", HOST)]);
        assert_eq!((paired, &body["error"]), (401, &json!("unpaired")));
    }

    #[test]
    fn answers_unavailable_rather_than_a_state_that_leaves_out_what_it_cant_describe() {
        let (status, body) = state_after(
            "INSERT INTO events (host_id, ts, type, entity_type, entity_id, actor, payload)
               VALUES ((SELECT id FROM host), '2026-11-01T00:00:00.000Z', 'environment.created',
                 'environment', 'env_1', 'system', '{}');
             INSERT INTO environments (id, kind, created_event_id) VALUES ('env_1', 'local', 1);
             INSERT INTO agent_sessions (id, environment_id, harness, project, cwd, state,
               created_event_id, updated_event_id)
               VALUES ('agent_1', 'env_1', 'codex', 'p', '/', 'running', 1, 1);",
            socket_router,
            &[],
        );
        assert_eq!(
            (status, body),
            (
                503,
                refused("unavailable", "this daemon can't describe agents yet")
            )
        );
    }

    /// The router over `store`, with the agents and the hooks they raise items through, or none.
    fn state_router(store: Writer, agents: Option<&crate::agents::tests::Fixture>) -> Router {
        let shared = Shared::new("f".repeat(64).as_str(), Stop::default(), store);
        socket_router(match agents {
            Some(f) => shared
                .with_hooks(Arc::clone(f.agents.hooks()))
                .with_agents(Arc::clone(&f.agents)),
            None => shared,
        })
    }

    #[test]
    fn answers_unavailable_for_an_item_for_the_human_it_cant_describe() {
        use crate::testing::stub_harness::{StubHarness, pull};
        use bazhen_protocol::mail::AttentionKind;
        let f = crate::agents::tests::stubbed(&StubHarness::new(pull()));
        let launched = crate::testing::runtime()
            .block_on(f.launch(crate::agents::tests::request("k-1")))
            .unwrap();
        let agent = launched.agent_id.clone();
        let asked = crate::testing::runtime()
            .block_on(f.store.run(move |store| {
                store.write(|w| {
                    let asked = bazhen_store::Asked {
                        kind: AttentionKind::Approval,
                        summary: "run it",
                        detail: None,
                        tool_use_id: None,
                        main_agent: true,
                    };
                    w.ask_attention(&agent, asked)
                })
            }))
            .unwrap()
            .unwrap()
            .unwrap();

        let (status, body) = send(
            state_router(f.store.clone(), None),
            request("GET", "/v1/state", &[]),
        );
        assert_eq!(
            (status, body),
            (
                503,
                refused(
                    "unavailable",
                    "this daemon can't describe agents, attention yet"
                )
            )
        );

        let (status, body) = send(
            state_router(f.store.clone(), Some(&f)),
            request("GET", "/v1/state", &[]),
        );
        assert_eq!(
            (status, &body["attention"][0]["id"]),
            (200, &json!(asked.as_str())),
            "{body}"
        );
    }

    #[test]
    fn offers_a_shell_in_the_state_the_commands_its_state_takes() {
        let h = crate::shells::tests::setup(100);
        let runtime = crate::testing::runtime();
        let running = runtime.block_on(h.open("k-running")).unwrap();
        let lost = runtime.block_on(h.lost(bazhen_protocol::shells::TuiTheme::Dark));
        let (status, body) = send(
            state_router(h.store.clone(), None),
            request("GET", "/v1/state", &[]),
        );
        let commands = |id: &str| {
            body["shells"]
                .as_array()
                .and_then(|shells| shells.iter().find(|shell| shell["id"] == id))
                .map(|shell| shell["commands"].clone())
        };
        assert_eq!(status, 200, "{body}");
        assert_eq!(
            commands(&running),
            Some(json!(["close", "rename"])),
            "{body}"
        );
        assert_eq!(
            commands(&lost),
            Some(json!(["close", "restart", "rename"])),
            "{body}"
        );
    }

    /// A new store made at the store's path, by a second daemon, a reinstall or a user, knows none
    /// of the shells: the state is refused, not read from it as though none ran.
    #[test]
    fn refuses_the_state_once_a_new_store_is_made_at_the_stores_path() {
        let h = crate::shells::tests::setup(100);
        let running = crate::testing::runtime()
            .block_on(h.open("k-running"))
            .unwrap();
        let shells = || {
            let (status, body) = send(
                state_router(h.store.clone(), None),
                request("GET", "/v1/state", &[]),
            );
            let ids = body["shells"].as_array().map(|shells| {
                shells
                    .iter()
                    .map(|shell| shell["id"].clone())
                    .collect::<Vec<_>>()
            });
            (status, ids)
        };
        let before = shells();
        let path = h.dir.path().join("bazhen.db");
        for file in ["bazhen.db", "bazhen.db-wal", "bazhen.db-shm"] {
            match std::fs::remove_file(h.dir.path().join(file)) {
                Err(err) if err.kind() != std::io::ErrorKind::NotFound => panic!("{err}"),
                _ => {}
            }
        }
        drop(bazhen_store::Store::open(&path).unwrap());
        assert_eq!(
            (before, shells()),
            ((200, Some(vec![json!(running)])), (500, None))
        );
    }

    #[test]
    fn offers_an_agent_in_the_state_the_commands_its_state_takes() {
        use crate::testing::stub_harness::{StubHarness, pull};
        use bazhen_protocol::agent_events::{AgentReady, ReadySign};
        use bazhen_store::{Actor, AgentChange, NewEvent};
        let f = crate::agents::tests::stubbed(&StubHarness::new(pull()));
        let runtime = crate::testing::runtime();
        let launched = runtime
            .block_on(f.launch(crate::agents::tests::request("k-1")))
            .unwrap();
        let commands = || {
            let (status, body) = send(
                state_router(f.store.clone(), Some(&f)),
                request("GET", "/v1/state", &[]),
            );
            assert_eq!(status, 200, "{body}");
            (
                body["agents"][0]["state"].clone(),
                body["agents"][0]["commands"].clone(),
            )
        };
        let mark = |change: AgentChange| {
            let agent = launched.agent_id.clone();
            runtime
                .block_on(f.store.run(move |store| {
                    store.write(|w| {
                        w.append(&NewEvent::Agent {
                            agent,
                            actor: Actor::System.as_str().to_owned(),
                            change,
                        })
                    })
                }))
                .unwrap()
                .unwrap();
        };
        mark(AgentChange::Ready(AgentReady {
            sign: ReadySign::ClaudeHook,
        }));
        assert_eq!(commands(), (json!("running"), json!(["close", "signal"])));
        mark(AgentChange::Lost);
        assert_eq!(commands(), (json!("lost"), json!(["close", "relaunch"])));
    }

    #[test]
    fn describes_the_agents_it_runs_in_the_state_as_their_harness_says() {
        use crate::testing::stub_harness::{StubHarness, pull};
        let f = crate::agents::tests::stubbed(&StubHarness::new(pull()));
        let launched = crate::testing::runtime()
            .block_on(f.launch(crate::agents::tests::request("k-1")))
            .unwrap();
        let shared = Shared::new("f".repeat(64).as_str(), Stop::default(), f.store.clone())
            .with_hooks(Arc::clone(f.agents.hooks()))
            .with_agents(Arc::clone(&f.agents));
        let (status, body) = send(socket_router(shared), request("GET", "/v1/state", &[]));
        assert_eq!(
            (
                status,
                &body["agents"][0]["id"],
                &body["agents"][0]["themes"],
                &body["agents"][0]["resumable"],
            ),
            (
                200,
                &json!(launched.agent_id.as_str()),
                &json!(["dark"]),
                &json!(false)
            ),
            "{body}"
        );
    }

    #[test]
    fn signals_an_agent_named_by_its_id_or_live_name_reading_its_body_before_the_agent() {
        use crate::testing::stub_harness::{StubHarness, pull};
        let f = crate::agents::tests::stubbed(&StubHarness::new(pull()));
        let launched = crate::testing::runtime()
            .block_on(f.launch(bazhen_protocol::agents::LaunchAgentRequest {
                name: Some(bazhen_protocol::names::AgentName::parse("lead").unwrap()),
                ..crate::agents::tests::request("k-1")
            }))
            .unwrap();
        let agent = launched.agent_id.as_str();
        let generation = f
            .store
            .reader()
            .unwrap()
            .reads()
            .agent_terminal(agent)
            .unwrap()
            .and_then(|found| found.generation)
            .unwrap();
        let shared = Shared::new("f".repeat(64).as_str(), Stop::default(), f.store.clone())
            .with_hooks(Arc::clone(f.agents.hooks()))
            .with_agents(Arc::clone(&f.agents));
        let signal = |reference: &str, key: &str| {
            let body =
                json!({ "idempotencyKey": key, "generation": generation, "signal": "SIGINT" });
            send(
                socket_router(shared.clone()),
                post(&format!("/v1/agents/{reference}/signal"), &[], &body),
            )
        };
        let unknown = "agent_0190a1b2c3d47abc8def0123456789a1";
        assert_eq!(
            [
                signal("LEAD", "s-1"),
                signal(agent, "s-1"),
                signal("nobody", "s-2"),
                signal(unknown, "s-2"),
                signal("nobody", ""),
            ],
            [
                (
                    200,
                    json!({ "agentId": agent, "eventIds": [f.types().len()] })
                ),
                (
                    200,
                    json!({ "agentId": agent, "eventIds": [f.types().len()] })
                ),
                (404, refused("not_found", "no agent nobody by that name")),
                (404, refused("not_found", &format!("no agent {unknown}"))),
                (
                    400,
                    refused(
                        "invalid_request",
                        "idempotencyKey is 1 to 200 characters, and doesn't start with layer:"
                    )
                ),
            ]
        );
    }

    #[test]
    fn closes_an_agent_with_its_linked_shells_keeping_those_it_names_standalone() {
        use crate::shells::tests::beside;
        use crate::testing::stub_harness::{StubHarness, pull};
        use bazhen_protocol::shells::TerminalState;
        let f = crate::agents::tests::stubbed(&StubHarness::new(pull()));
        let shells = f.shells();
        let (agent, generation, taken, kept) = crate::testing::runtime().block_on(async {
            let agent = f
                .launch(crate::agents::tests::request("k-1"))
                .await
                .unwrap()
                .agent_id;
            let generation = f
                .store
                .reader()
                .unwrap()
                .reads()
                .agent_terminal(agent.as_str())
                .unwrap()
                .and_then(|found| found.generation)
                .unwrap();
            let [taken, kept] = [
                shells.open(&beside("s-1", &agent), None).await,
                shells.open(&beside("s-2", &agent), None).await,
            ]
            .map(|opened| opened.unwrap().terminal_id);
            (agent, generation, taken, kept)
        });
        let mut shared = Shared::new("f".repeat(64).as_str(), Stop::default(), f.store.clone())
            .with_hooks(Arc::clone(f.agents.hooks()))
            .with_agents(Arc::clone(&f.agents));
        shared.shells = Some(shells);
        let body = json!({
            "idempotencyKey": "c-1",
            "generation": generation,
            "keepShells": [kept.as_str()],
        });
        let (status, _) = send(
            socket_router(shared),
            post(&format!("/v1/agents/{agent}/close"), &[], &body),
        );
        let reader = f.store.reader().unwrap();
        let reads = reader.reads();
        let linked: Vec<String> = reads
            .linked_shells(agent.as_str())
            .unwrap()
            .into_iter()
            .map(|row| row.id.as_str().to_owned())
            .collect();
        assert_eq!(
            (
                status,
                reads.agent_state(agent.as_str()).unwrap(),
                reads.terminal_state(taken.as_str()).unwrap(),
                reads.terminal_state(kept.as_str()).unwrap(),
                linked,
            ),
            (
                200,
                Some("closed".to_owned()),
                Some(TerminalState::Closed),
                Some(TerminalState::Running),
                Vec::new(),
            )
        );
    }

    /// What a waiter `agent` held was answered with, after a close `ahead` of its generation over the
    /// socket: its status, and the answer, where one came within `within`.
    fn closed_holding(
        ahead: u64,
        within: std::time::Duration,
    ) -> (
        u16,
        Result<bazhen_protocol::mail::HookReply, tokio::time::error::Elapsed>,
    ) {
        use crate::testing::stub_harness::{StubHarness, pull};
        let f = crate::agents::tests::stubbed(&StubHarness::new(pull()));
        let (agent, generation) = crate::testing::runtime().block_on(async {
            let agent = f
                .launch(crate::agents::tests::request("k-1"))
                .await
                .unwrap()
                .agent_id;
            let generation = f
                .store
                .reader()
                .unwrap()
                .reads()
                .agent_terminal(agent.as_str())
                .unwrap()
                .and_then(|found| found.generation)
                .unwrap();
            (agent, generation)
        });
        let shared = Shared::new("f".repeat(64).as_str(), Stop::default(), f.store.clone())
            .with_hooks(Arc::clone(f.agents.hooks()))
            .with_agents(Arc::clone(&f.agents));
        let mut waiting = shared.hooks.waiter(&agent);
        let body = json!({ "idempotencyKey": "c-1", "generation": generation + ahead });
        let (status, _) = send(
            socket_router(shared),
            post(&format!("/v1/agents/{agent}/close"), &[], &body),
        );
        let answered = crate::testing::runtime()
            .block_on(async { tokio::time::timeout(within, waiting.answered()).await });
        (status, answered)
    }

    #[test]
    fn answers_the_waiter_a_closed_agent_held_quiet() {
        assert_eq!(
            closed_holding(0, std::time::Duration::from_secs(5)),
            (
                200,
                Ok(bazhen_protocol::mail::HookReply {
                    exit_code: 0,
                    stdout: String::new(),
                    stderr: String::new(),
                    offered: Vec::new(),
                })
            )
        );
    }

    #[test]
    fn keeps_the_waiter_of_an_agent_its_close_left_open() {
        let (status, answered) = closed_holding(1, std::time::Duration::from_millis(200));
        assert_eq!((status, answered.ok()), (409, None));
    }

    /// Respawns `agent` over the socket with `key` at `generation`.
    fn respawn(shared: &Shared, agent: &str, key: &str, generation: u64) -> (u16, Value) {
        let body = json!({ "idempotencyKey": key, "generation": generation });
        send(
            socket_router(shared.clone()),
            post(&format!("/v1/agents/{agent}/respawn"), &[], &body),
        )
    }

    #[test]
    fn starts_an_exited_agent_again_answering_a_repeat_as_the_first_and_refusing_it_while_it_starts()
     {
        use crate::testing::stub_harness::{StubHarness, pull};
        let (f, agent, generation) =
            crate::agents::restart::tests::exited(&StubHarness::new(pull()).resuming());
        let shared = Shared::new("f".repeat(64).as_str(), Stop::default(), f.store.clone())
            .with_hooks(Arc::clone(f.agents.hooks()))
            .with_agents(Arc::clone(&f.agents));
        let before = f.types().len() as u64;
        let id = agent.as_str();
        let answered = json!({ "agentId": id, "eventIds": [before + 1, before + 2] });
        assert_eq!(
            [
                respawn(&shared, id, "r-1", generation),
                respawn(&shared, id, "r-1", generation),
                respawn(&shared, id, "r-2", generation),
            ],
            [
                (200, answered.clone()),
                (200, answered),
                (409, refused("conflict", &format!("agent {id} is starting"))),
            ]
        );
    }

    /// Relaunches `agent` over the socket with `key` at `generation`, on a fresh session.
    fn relaunch_fresh(shared: &Shared, agent: &str, key: &str, generation: u64) -> (u16, Value) {
        let body = json!({ "idempotencyKey": key, "generation": generation, "fresh": true });
        send(
            socket_router(shared.clone()),
            post(&format!("/v1/agents/{agent}/relaunch"), &[], &body),
        )
    }

    #[test]
    fn relaunches_a_lost_agent_fresh_answering_a_repeat_as_the_first_and_refusing_it_while_it_starts()
     {
        use crate::testing::stub_harness::{StubHarness, pull};
        let (f, agent, generation) = crate::agents::restart::tests::lost(&StubHarness::new(pull()));
        let shared = Shared::new("f".repeat(64).as_str(), Stop::default(), f.store.clone())
            .with_hooks(Arc::clone(f.agents.hooks()))
            .with_agents(Arc::clone(&f.agents));
        let before = f.types().len() as u64;
        let id = agent.as_str();
        let answered = json!({ "agentId": id, "eventIds": [before + 1, before + 2] });
        assert_eq!(
            [
                relaunch_fresh(&shared, id, "r-1", generation),
                relaunch_fresh(&shared, id, "r-1", generation),
                relaunch_fresh(&shared, id, "r-2", generation),
            ],
            [
                (200, answered.clone()),
                (200, answered),
                (409, refused("conflict", &format!("agent {id} is starting"))),
            ]
        );
    }

    #[test]
    fn refuses_to_start_again_an_agent_whose_harness_has_no_conversation_to_resume() {
        use crate::testing::stub_harness::{StubHarness, pull};
        let (f, agent, generation) =
            crate::agents::restart::tests::exited(&StubHarness::new(pull()));
        let shared = Shared::new("f".repeat(64).as_str(), Stop::default(), f.store.clone())
            .with_hooks(Arc::clone(f.agents.hooks()))
            .with_agents(Arc::clone(&f.agents));
        let id = agent.as_str();
        assert_eq!(
            respawn(&shared, id, "r-1", generation),
            (
                409,
                refused(
                    "not_resumable",
                    &format!(
                        "agent {id}'s harness has no conversation of its session to resume yet"
                    )
                )
            )
        );
    }

    /// An exited agent and another bound to the same session on a harness that resumes, as
    /// `alone` says its sessions are held; with the exited one's generation.
    fn sharing_a_session(
        alone: bool,
    ) -> (
        crate::agents::tests::Fixture,
        bazhen_protocol::ids::AgentId,
        bazhen_protocol::ids::AgentId,
        u64,
    ) {
        use crate::testing::stub_harness::{StubHarness, pull};
        let stub = StubHarness::new(pull()).resuming();
        let stub = if alone { stub.held_alone() } else { stub };
        let (f, agent, generation) = crate::agents::restart::tests::exited(&stub);
        let other = crate::testing::runtime()
            .block_on(f.launch(crate::agents::tests::request("k-2")))
            .unwrap()
            .agent_id;
        let bound = [agent.as_str().to_owned(), other.as_str().to_owned()];
        crate::testing::runtime()
            .block_on(f.store.run(move |store| {
                store.write(|w| {
                    for id in &bound {
                        w.connection().execute(
                            "UPDATE agent_sessions SET external_ref =
                               json_set(external_ref, '$.id', 't-1')
                             WHERE id = ?",
                            [id],
                        )?;
                    }
                    Ok::<_, rusqlite::Error>(())
                })
            }))
            .unwrap()
            .unwrap();
        (f, agent, other, generation)
    }

    #[test]
    fn refuses_to_start_again_an_agent_on_a_session_another_agent_holds_alone() {
        let (f, agent, other, generation) = sharing_a_session(true);
        let shared = Shared::new("f".repeat(64).as_str(), Stop::default(), f.store.clone())
            .with_hooks(Arc::clone(f.agents.hooks()))
            .with_agents(Arc::clone(&f.agents));
        let before = f.types().len();
        let id = agent.as_str();
        assert_eq!(
            (respawn(&shared, id, "r-1", generation), f.types().len()),
            (
                (
                    409,
                    refused(
                        "not_resumable",
                        &format!("agent {id} can't resume session t-1: {other} is on it too")
                    )
                ),
                before
            )
        );
    }

    #[test]
    fn starts_an_agent_again_on_a_session_another_holds_where_its_harness_shares_sessions() {
        let (f, agent, _other, generation) = sharing_a_session(false);
        let shared = Shared::new("f".repeat(64).as_str(), Stop::default(), f.store.clone())
            .with_hooks(Arc::clone(f.agents.hooks()))
            .with_agents(Arc::clone(&f.agents));
        assert_eq!(respawn(&shared, agent.as_str(), "r-1", generation).0, 200);
    }

    fn http(pairing_required: bool) -> Router {
        let gate = Gate {
            allow: guard::allowlists(7900, None, &[]),
            pairing_required,
        };
        crate::testing::on_an_empty_store(|writer| {
            let shared = Shared::new("f".repeat(64).as_str(), Stop::default(), writer)
                .with_roles(crate::testing::roles());
            crate::testing::connected(http_router(shared, gate))
        })
    }

    fn request(method: &str, path: &str, headers: &[(&str, &str)]) -> Request {
        let mut builder = Request::builder().method(method).uri(path);
        for (name, value) in headers {
            builder = builder.header(*name, *value);
        }
        builder.body(Body::empty()).unwrap()
    }

    /// The status and body a router answers `request` with; a body that isn't JSON is its text.
    fn send(router: Router, request: Request) -> (u16, Value) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            let response = router.oneshot(request).await.unwrap();
            let status = response.status().as_u16();
            let bytes = axum::body::to_bytes(response.into_body(), 1 << 20)
                .await
                .unwrap();
            let body = serde_json::from_slice(&bytes)
                .unwrap_or_else(|_| json!(String::from_utf8_lossy(&bytes)));
            (status, body)
        })
    }

    fn refused(error: &str, message: &str) -> Value {
        json!({ "error": error, "message": message })
    }

    /// A socket router on a new store in `data` under a directory of its own, and the store's
    /// path.
    fn on_a_store_in_data() -> (
        crate::testing::TempDir,
        std::path::PathBuf,
        Router,
        crate::writer::Thread,
    ) {
        let dir = crate::testing::TempDir::new("routes-health");
        let data = dir.path().join("data");
        std::fs::create_dir(&data).unwrap();
        let path = data.join("bazhen.db");
        let (writer, thread) =
            crate::writer::start(bazhen_store::Store::open(&path).unwrap(), &path).unwrap();
        let router = socket_router(
            Shared::new("f".repeat(64).as_str(), Stop::default(), writer)
                .with_roles(crate::testing::roles()),
        );
        (dir, path, router, thread)
    }

    #[test]
    fn the_socket_answers_health_with_the_protocol_it_speaks() {
        let (_dir, _path, router, thread) = on_a_store_in_data();
        assert_eq!(
            send(router, request("GET", "/v1/health", &[])),
            (
                200,
                json!({
                    "status": "ok",
                    "appVersion": env!("CARGO_PKG_VERSION"),
                    "protocolId": "f".repeat(64),
                    "runtimes": [],
                })
            )
        );
        thread.finish();
    }

    /// Health says why the store can't be opened once its files were removed from under the
    /// daemon, and still answers "ok": the daemon answers, and can be told to stop.
    #[test]
    fn says_in_health_why_a_store_whose_files_were_removed_cant_be_opened() {
        let (dir, path, router, thread) = on_a_store_in_data();
        std::fs::remove_dir_all(dir.path().join("data")).unwrap();
        let (status, body) = send(router, request("GET", "/v1/health", &[]));
        assert_eq!(
            (
                status,
                &body["status"],
                body["store"]["unreadable"].as_str()
            ),
            (
                200,
                &json!("ok"),
                Some(format!("unable to open database file: {}", path.display()).as_str())
            ),
            "{body}"
        );
        thread.finish();
    }

    /// Each core route is on both listeners but those whose being on one alone is their point:
    /// the owner's devices, hooks, a shell's integration and the daemon's controls on the
    /// socket, and pairing a browser over HTTP.
    #[test]
    fn serves_every_core_route_on_both_listeners_but_those_named_one_s_alone() {
        let reaching = |wanted| {
            core_routes(On::Socket)
                .reaches
                .into_iter()
                .filter(|&(_, reach)| reach == wanted)
                .map(|(path, _)| path)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            reaching(Reach::SocketOnly),
            [
                "/pairing/codes",
                "/devices",
                "/devices/{id}/revoke",
                "/hooks",
                "/hooks/ack",
                "/shells/{id}/report",
                "/shells/{id}/prompt",
                "/shells/{id}/decline",
                "/daemon/doctor",
                "/daemon/env",
                "/daemon/stop",
            ]
        );
        assert_eq!(reaching(Reach::HttpOnly), ["/pairing"]);
    }

    /// The socket serves the API nested at `/v1`, as HTTP does: its own routes and the shared
    /// ones at their whole paths, and neither HTTP's alone nor a path outside the nest.
    #[test]
    fn the_socket_serves_its_routes_at_their_whole_paths_and_none_of_http_s_alone() {
        let answered = |method, path| send(socket_router(shared()), request(method, path, &[]));
        let unrouted = (404, json!("404 Not Found"));
        assert_eq!(answered("GET", "/v1/health").0, 200);
        assert_ne!(answered("GET", "/v1/daemon/doctor"), unrouted);
        assert_eq!(
            [
                answered("POST", "/v1/pairing"),
                answered("GET", "/health"),
                answered("GET", "/v1"),
                answered("GET", "/v1/"),
            ],
            [
                unrouted.clone(),
                unrouted.clone(),
                unrouted.clone(),
                unrouted
            ]
        );
    }

    #[test]
    fn answers_no_key_bindings_for_a_daemon_given_no_config_directory() {
        let empty = (200, json!({ "app": [], "terminal": [], "problems": [] }));
        let socket = send(socket_router(shared()), request("GET", "/v1/keys", &[]));
        assert!(
            serde_json::from_value::<KeysResponse>(socket.1.clone()).is_ok(),
            "{socket:?}"
        );
        assert_eq!(socket, empty);
        let loopback = send(http(false), request("GET", "/v1/keys", &[("host", HOST)]));
        assert_eq!(loopback, empty);
    }

    #[test]
    fn answers_the_roles_in_force_on_the_socket_and_on_loopback() {
        let keys = |(status, body): (u16, Value)| {
            let roles = body["roles"].as_array().cloned().unwrap_or_default();
            let keys: Vec<Value> = roles.iter().map(|r| r["key"].clone()).collect();
            (status, keys, body["problems"].clone())
        };
        let want = (
            200,
            vec![
                json!("coordinator"),
                json!("lead"),
                json!("worker"),
                json!("reviewer"),
            ],
            json!([]),
        );
        let socket = send(socket_router(shared()), request("GET", "/v1/roles", &[]));
        assert!(
            serde_json::from_value::<RolesResponse>(socket.1.clone()).is_ok(),
            "{socket:?}"
        );
        assert_eq!(keys(socket), want);
        let loopback = send(http(false), request("GET", "/v1/roles", &[("host", HOST)]));
        assert_eq!(keys(loopback), want);
    }

    #[test]
    fn a_stop_over_the_socket_answers_then_stops_and_the_first_reason_stands() {
        let shared = shared();
        let stop = shared.stop.clone();
        let answer = send(
            socket_router(shared),
            request("POST", "/v1/daemon/stop", &[]),
        );
        stop.now(Reason::Sigterm);
        assert_eq!(
            (answer, stop.token().is_cancelled(), stop.reason()),
            ((200, json!({})), true, Some(Reason::Requested))
        );
    }

    #[test]
    fn http_has_no_stop_or_environment_refresh_and_answers_health_to_its_own_host_on_get_only() {
        let stop = Stop::default();
        let gate = Gate {
            allow: guard::allowlists(7900, None, &[]),
            pairing_required: false,
        };
        let router = crate::testing::on_an_empty_store(|writer| {
            let shared = Shared::new("f".repeat(64).as_str(), stop.clone(), writer);
            crate::testing::connected(http_router(shared, gate))
        });
        assert_eq!(
            [
                send(
                    router.clone(),
                    request("POST", "/v1/daemon/stop", &[("host", HOST)])
                )
                .0,
                send(
                    router.clone(),
                    request("POST", "/v1/daemon/env", &[("host", HOST)])
                )
                .0,
                send(
                    router.clone(),
                    request("DELETE", "/v1/health", &[("host", HOST)])
                )
                .0,
                send(router, request("GET", "/v1/health", &[("host", HOST)])).0,
            ],
            [404, 404, 404, 200]
        );
        assert!(!stop.token().is_cancelled());
    }

    const UPGRADE: (&str, &str) = ("upgrade", "websocket");
    const CONNECTION: (&str, &str) = ("connection", "upgrade");

    /// What a router answers `request` with as the wire carries it: the status, the `Connection`
    /// header, and the body's text.
    fn answer(router: Router, request: Request) -> (u16, Option<String>, String) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            let response = router.oneshot(request).await.unwrap();
            let status = response.status().as_u16();
            let connection = response
                .headers()
                .get("connection")
                .map(|v| v.to_str().unwrap().to_owned());
            let bytes = axum::body::to_bytes(response.into_body(), 1 << 20)
                .await
                .unwrap();
            (
                status,
                connection,
                String::from_utf8_lossy(&bytes).into_owned(),
            )
        })
    }

    fn http_unconnected() -> Router {
        let gate = Gate {
            allow: guard::allowlists(7900, None, &[]),
            pairing_required: false,
        };
        crate::testing::on_an_empty_store(|writer| {
            http_router(
                Shared::new("f".repeat(64).as_str(), Stop::default(), writer),
                gate,
            )
        })
    }

    /// An upgrade to a route that doesn't upgrade is refused 404 alone, on either listener, for a
    /// route of any method; the same request that doesn't upgrade is served as it was.
    #[test]
    fn refuses_an_upgrade_to_a_route_that_doesnt_upgrade_with_404_alone() {
        let on = [("host", HOST), UPGRADE, CONNECTION];
        let socket = || socket_router(shared());
        assert_eq!(
            [
                answer(http(false), request("GET", "/v1/health", &on)),
                answer(http(false), request("GET", "/v1/state", &on)),
                answer(http(false), request("POST", "/v1/tasks", &on)),
                answer(
                    socket(),
                    request("GET", "/v1/health", &[UPGRADE, CONNECTION])
                ),
                answer(
                    socket(),
                    request("GET", "/v1/roles", &[UPGRADE, CONNECTION])
                ),
                answer(
                    socket(),
                    request("POST", "/v1/tasks", &[UPGRADE, CONNECTION])
                ),
            ],
            [
                bare(404),
                bare(404),
                bare(404),
                bare(404),
                bare(404),
                bare(404)
            ]
        );
        assert_eq!(
            [
                answer(http(false), request("GET", "/v1/health", &[("host", HOST)])).0,
                answer(socket(), request("GET", "/v1/health", &[])).0,
            ],
            [200, 200]
        );
    }

    /// The caller guard, and the host, origin and pairing guards, answer an upgrade before the
    /// route is looked at, so an upgrade to a route that doesn't upgrade is refused for who it is
    /// first.
    #[test]
    fn refuses_an_upgrade_to_a_route_that_doesnt_upgrade_for_who_it_is_before_telling_it_404() {
        let agent = [("bazhen-agent-token", "t"), UPGRADE, CONNECTION];
        let (_, connection, body) = answer(
            socket_router(shared()),
            request("GET", "/v1/health", &agent),
        );
        assert_eq!(
            (connection.as_deref(), body),
            (
                Some("close"),
                refused("forbidden", "the caller's process can't be read for sure").to_string()
            )
        );
        assert_eq!(
            [
                answer(
                    http(false),
                    request(
                        "GET",
                        "/v1/health",
                        &[("host", "evil.example"), UPGRADE, CONNECTION]
                    )
                ),
                answer(
                    http(true),
                    request("GET", "/v1/health", &[("host", HOST), UPGRADE, CONNECTION])
                ),
            ],
            [bare(421), bare(401)]
        );
    }

    /// A refusal of an upgrade by the caller guard closes the connection, as every refusal of one
    /// does, and says what it said before, in JSON, for the caller to read.
    #[test]
    fn closes_the_connection_of_an_upgrade_the_caller_guard_refuses_and_says_why_in_json() {
        let said = refused("forbidden", "the caller's connection can't be read").to_string();
        assert_eq!(
            [
                answer(
                    http_unconnected(),
                    request("GET", "/v1/events", &[("host", HOST), UPGRADE, CONNECTION])
                ),
                answer(
                    http_unconnected(),
                    request("GET", "/v1/health", &[("host", HOST)])
                ),
            ],
            [
                (403, Some("close".to_owned()), said.clone()),
                (403, None, said),
            ]
        );
    }

    /// `Upgrade` with no `Connection: upgrade` is no upgrade, as Node takes it: the host, origin
    /// and pairing guards answer it as they do any request, and a stream route no upgrade
    /// reaches answers it 404 in words.
    #[test]
    fn takes_a_request_whose_connection_doesnt_name_upgrade_for_no_upgrade() {
        let evil = [("host", HOST), ("origin", "https://evil.example"), UPGRADE];
        assert_eq!(
            [
                answer(http(false), request("GET", "/v1/health", &evil)),
                answer(
                    http(true),
                    request("GET", "/v1/health", &[("host", HOST), UPGRADE])
                ),
                answer(
                    http(false),
                    request(
                        "GET",
                        "/v1/health",
                        &[("host", HOST), UPGRADE, ("connection", "keep-alive")]
                    )
                ),
            ]
            .map(|answered| answered.0),
            [200, 401, 200]
        );
        assert_eq!(
            answer(
                socket_router(shared()),
                request("GET", "/v1/events", &[UPGRADE])
            ),
            (404, None, "404 Not Found".to_owned())
        );
        for named in ["Upgrade", "keep-alive, Upgrade", "UPGRADE"] {
            assert_eq!(
                answer(
                    http(true),
                    request(
                        "GET",
                        "/v1/health",
                        &[("host", HOST), UPGRADE, ("connection", named)]
                    )
                ),
                bare(401),
                "{named}"
            );
        }
    }

    /// The status alone, on a connection then closed, as the TypeScript daemon refused an upgrade.
    fn bare(status: u16) -> (u16, Option<String>, String) {
        (status, Some("close".to_owned()), String::new())
    }

    #[test]
    fn refuses_another_host_with_421_and_an_action_from_another_origin_with_403() {
        let evil = [("host", HOST), ("origin", "https://evil.example")];
        let elsewhere = [("host", "evil.example")];
        assert_eq!(
            [
                send(http(false), request("GET", "/v1/health", &elsewhere)),
                send(http(false), request("GET", "/v1/health", &[])),
                send(http(false), request("POST", "/v1/health", &evil)),
            ],
            [
                (421, refused("host_not_allowed", "evil.example")),
                (421, refused("host_not_allowed", "")),
                (403, refused("origin_not_allowed", "https://evil.example")),
            ]
        );
        assert_eq!(
            [
                answer(http(false), request("GET", "/v1/health", &elsewhere)).1,
                answer(http(false), request("POST", "/v1/health", &evil)).1,
            ],
            [None, None]
        );
        assert_eq!(
            [
                answer(
                    http(false),
                    request("GET", "/v1/events", &[elsewhere[0], UPGRADE, CONNECTION])
                ),
                answer(
                    http(false),
                    request("GET", "/v1/events", &[UPGRADE, CONNECTION])
                ),
                answer(
                    http(false),
                    request(
                        "GET",
                        "/v1/events",
                        &[evil[0], evil[1], UPGRADE, CONNECTION]
                    )
                ),
            ],
            [bare(421), bare(421), bare(403)]
        );
    }

    /// Where pairing is required, an upgrade with no device's cookie is told 401 alone, and the
    /// same request that doesn't upgrade is still told to pair.
    #[test]
    fn refuses_an_unpaired_upgrade_with_401_alone_and_tells_a_request_to_pair() {
        assert_eq!(
            answer(
                http(true),
                request("GET", "/v1/events", &[("host", HOST), UPGRADE, CONNECTION])
            ),
            bare(401)
        );
        assert_eq!(
            answer(http(true), request("GET", "/v1/events", &[("host", HOST)])),
            (
                401,
                None,
                refused("unpaired", "pair this browser: run `bazhen devices pair`").to_string()
            )
        );
    }

    /// An upgrade to a path no route serves is told 404 alone on either listener, and a request
    /// that doesn't upgrade is told it in words, as Hono tells it.
    #[test]
    fn refuses_an_upgrade_no_route_serves_with_404_alone_on_either_listener() {
        let not_found = (404, None, "404 Not Found".to_owned());
        assert_eq!(
            [
                answer(
                    http(false),
                    request("GET", "/v1/nowhere", &[("host", HOST), UPGRADE, CONNECTION])
                ),
                answer(
                    http(false),
                    request("GET", "/v1/", &[("host", HOST), UPGRADE, CONNECTION])
                ),
                answer(
                    http(false),
                    request("GET", "/v1/tasks", &[("host", HOST), UPGRADE, CONNECTION])
                ),
                answer(
                    socket_router(shared()),
                    request("GET", "/v1/nowhere", &[UPGRADE, CONNECTION])
                ),
            ],
            [bare(404), bare(404), bare(404), bare(404)]
        );
        assert_eq!(
            [
                answer(
                    http(false),
                    request("GET", "/v1/nowhere", &[("host", HOST)])
                ),
                answer(http(false), request("GET", "/v1/", &[("host", HOST)])),
                answer(http(false), request("GET", "/v1/tasks", &[("host", HOST)])),
                answer(socket_router(shared()), request("GET", "/v1/nowhere", &[])),
            ],
            [
                not_found.clone(),
                not_found.clone(),
                not_found.clone(),
                not_found
            ]
        );
    }

    #[test]
    fn a_page_elsewhere_reads_on_loopback_only_where_pairing_isnt_required() {
        let evil = [("host", HOST), ("origin", "https://evil.example")];
        assert_eq!(
            [
                send(http(false), request("GET", "/v1/health", &evil)).0,
                send(http(true), request("GET", "/v1/health", &evil)).0,
            ],
            [200, 403]
        );
    }

    /// Wherever pairing is required, an API request with no device's cookie is refused, but the
    /// one that pairs a device, which the gate lets by to be read.
    #[test]
    fn where_pairing_is_required_refuses_every_api_request_but_pairing_as_unpaired() {
        let unpaired = (
            401,
            refused("unpaired", "pair this browser: run `bazhen devices pair`"),
        );
        let own = [("host", HOST), ("origin", "http://127.0.0.1:7900")];
        let forwarded = [("host", HOST), ("x-forwarded-for", "192.168.1.30")];
        let proxied = [("host", HOST), ("forwarded", "for=10.0.0.1")];
        assert_eq!(
            [
                send(http(true), request("GET", "/v1/health", &[("host", HOST)])),
                send(http(true), request("GET", "/v1/health", &own)),
                send(http(true), request("GET", "/v1/pairing", &own)),
                send(http(false), request("GET", "/v1/health", &forwarded)),
                send(http(false), request("GET", "/v1/health", &proxied)),
                send(http(true), request("POST", "/v1/pairing", &own)),
            ],
            [
                unpaired.clone(),
                unpaired.clone(),
                unpaired.clone(),
                unpaired.clone(),
                unpaired,
                (
                    400,
                    refused("invalid_request", "the body is not a JSON object")
                ),
            ]
        );
    }

    /// A request with `headers` sent as raw bytes, each pair its own line, as a proxy that adds a
    /// line of its own sends them.
    fn raw_request(method: &str, headers: &[(&str, &[u8])]) -> Request {
        let mut builder = Request::builder().method(method).uri("/v1/health");
        for (name, value) in headers {
            builder = builder.header(*name, axum::http::HeaderValue::from_bytes(value).unwrap());
        }
        builder.body(Body::empty()).unwrap()
    }

    /// Node joins a header sent on several lines with ", ", and reads bytes past ASCII as latin1,
    /// so neither a line a client sends ahead of a proxy's nor a byte the client picks hides the
    /// proxy's hop, nor an Origin.
    #[test]
    fn reads_every_line_of_a_header_and_every_byte_of_it_as_node_does() {
        let unpaired = (
            401,
            refused("unpaired", "pair this browser: run `bazhen devices pair`"),
        );
        let host: (&str, &[u8]) = ("host", HOST.as_bytes());
        assert_eq!(
            [
                send(
                    http(false),
                    raw_request(
                        "GET",
                        &[
                            host,
                            ("x-forwarded-for", b"127.0.0.1"),
                            ("x-forwarded-for", b"192.168.1.30"),
                        ]
                    )
                ),
                send(
                    http(false),
                    raw_request(
                        "GET",
                        &[
                            host,
                            ("forwarded", b"for=127.0.0.1"),
                            ("forwarded", b"for=10.0.0.1")
                        ]
                    )
                ),
                send(
                    http(false),
                    raw_request("GET", &[host, ("x-forwarded-for", b"\xff,192.168.1.30")])
                ),
                send(
                    http(false),
                    raw_request("GET", &[host, ("x-forwarded-for", b"\x85")])
                ),
                send(
                    http(false),
                    raw_request("GET", &[host, ("x-forwarded-for", b"127.0.0.1\x85")])
                ),
                send(
                    http(false),
                    raw_request("GET", &[host, ("forwarded", b"for=\x85")])
                ),
                send(
                    http(false),
                    raw_request("POST", &[host, ("origin", b"http://evil\xe9")])
                ),
                send(
                    http(false),
                    raw_request("GET", &[host, ("host", b"evil.example")])
                ),
            ],
            [
                unpaired.clone(),
                unpaired.clone(),
                unpaired.clone(),
                unpaired.clone(),
                unpaired.clone(),
                unpaired,
                (403, refused("origin_not_allowed", "http://evil\u{e9}")),
                (
                    421,
                    refused("host_not_allowed", "127.0.0.1:7900, evil.example")
                ),
            ]
        );
    }

    /// The gate is on the router the API is nested in, not a test of the path's text, so a path
    /// that only looks like the API reaches no route, and every one the API matches is gated.
    #[test]
    fn a_path_that_only_looks_like_the_api_reaches_no_route_and_the_api_is_gated_whole() {
        let unpaired = (
            401,
            refused("unpaired", "pair this browser: run `bazhen devices pair`"),
        );
        let get = |path: &str| send(http(true), request("GET", path, &[("host", HOST)]));
        assert_eq!(
            [
                get("//v1/health").0,
                get("/V1/health").0,
                get("/%761/health").0,
                get("/v1health").0,
            ],
            [404; 4]
        );
        assert_eq!(
            [
                get("/v1"),
                get("/v1/"),
                get("/v1/health"),
                get("/v1/nothing/here")
            ],
            [
                unpaired.clone(),
                unpaired.clone(),
                unpaired.clone(),
                unpaired
            ]
        );
    }

    #[test]
    fn the_gate_stands_in_front_of_the_api_only() {
        assert_eq!(
            send(http(true), request("GET", "/", &[("host", HOST)])).0,
            404
        );
    }

    /// A socket router and an HTTP one over one store of their own, with what to finish them by.
    fn over_a_store() -> (Router, Router, std::path::PathBuf, Finish) {
        let dir = crate::testing::TempDir::new("routes-tasks");
        let path = dir.path().join("bazhen.db");
        let (store, thread) =
            crate::writer::start(bazhen_store::Store::open(&path).unwrap(), &path).unwrap();
        let shared = Shared::new("f".repeat(64).as_str(), Stop::default(), store);
        let gate = Gate {
            allow: guard::allowlists(7900, None, &[]),
            pairing_required: false,
        };
        let http = crate::testing::connected(http_router(shared.clone(), gate));
        (
            socket_router(shared),
            http,
            path,
            Finish {
                thread: Some(thread),
                _dir: dir,
            },
        )
    }

    /// Finishes the writer, then removes its directory.
    struct Finish {
        thread: Option<crate::writer::Thread>,
        _dir: crate::testing::TempDir,
    }

    impl Drop for Finish {
        fn drop(&mut self) {
            if let Some(thread) = self.thread.take() {
                thread.finish();
            }
        }
    }

    fn post(path: &str, headers: &[(&str, &str)], body: &Value) -> Request {
        let mut request = request("POST", path, headers);
        *request.body_mut() = Body::from(serde_json::to_vec(body).unwrap());
        request
    }

    const LOCAL: [(&str, &str); 2] = [("host", HOST), ("origin", "http://127.0.0.1:7900")];

    const LEAD: &str = "agent_01900000000070008000000000000001";
    const PEER: &str = "agent_01900000000070008000000000000002";

    /// Both listeners over a store holding two live agents, `lead` and `peer`.
    fn over_two_agents() -> (Router, Router, std::path::PathBuf, Finish) {
        let (socket, http, path, finish) = over_a_store();
        rusqlite::Connection::open(&path)
            .unwrap()
            .execute_batch(&format!(
                "INSERT INTO events (host_id, ts, type, entity_type, entity_id, actor, payload)
                   SELECT id, '2026-11-20T00:00:00.000Z', 'x', 'x', 'x', 'system', '{{}}' FROM host;
                 INSERT INTO environments (id, kind, created_event_id) VALUES ('env_local', 'local', 1);
                 INSERT INTO agent_sessions (id, environment_id, harness, project, cwd, state, name,
                   created_event_id, updated_event_id) VALUES
                   ('{LEAD}', 'env_local', 'claude-code', 'p', '/', 'running', 'lead', 1, 1),
                   ('{PEER}', 'env_local', 'claude-code', 'p', '/', 'running', 'peer', 1, 1);"
            ))
            .unwrap();
        (socket, http, path, finish)
    }

    /// Each `agent.renamed`, as its actor and payload.
    fn renamed(path: &std::path::Path) -> Vec<(String, Value)> {
        let store = bazhen_store::Store::open(path).unwrap();
        store
            .reads()
            .events(0, 100)
            .unwrap()
            .into_iter()
            .filter(|e| e.kind == "agent.renamed")
            .map(|e| (e.actor, serde_json::from_str(&e.payload).unwrap()))
            .collect()
    }

    #[test]
    fn renames_an_agent_for_the_human_on_either_listener_by_its_id_or_its_name() {
        let (socket, http, path, _finish) = over_two_agents();
        let by_id = send(
            socket,
            post(
                &format!("/v1/agents/{LEAD}/rename"),
                &[],
                &json!({ "idempotencyKey": "a", "name": "reviewer" }),
            ),
        );
        let by_name = send(
            http,
            post(
                "/v1/agents/REVIEWER/rename",
                &[LOCAL[0], LOCAL[1]],
                &json!({ "idempotencyKey": "b", "name": "lead" }),
            ),
        );
        assert_eq!(
            [by_id.0, by_name.0],
            [200, 200],
            "{} {}",
            by_id.1,
            by_name.1
        );
        assert_eq!(by_id.1["agentId"], LEAD);
        assert_eq!(
            renamed(&path),
            [
                (
                    "user".to_owned(),
                    json!({ "name": "reviewer", "previous": "lead" })
                ),
                (
                    "user".to_owned(),
                    json!({ "name": "lead", "previous": "reviewer" })
                ),
            ]
        );
    }

    #[test]
    fn answers_a_rename_with_the_protocols_error_for_each_way_it_fails() {
        let (socket, _http, path, _finish) = over_two_agents();
        let rename = |agent: &str, key: &str, name: &str| {
            let (status, body) = send(
                socket.clone(),
                post(
                    &format!("/v1/agents/{agent}/rename"),
                    &[],
                    &json!({ "idempotencyKey": key, "name": name }),
                ),
            );
            (status, body["error"].clone(), body["message"].clone())
        };
        let gone = "agent_01900000000070008000000000000009";
        let first = rename(LEAD, "k", "first");
        let answered = [
            rename(LEAD, "t", "PEER"),
            rename(LEAD, "x", "-x"),
            rename(gone, "u", "x"),
            rename("nobody", "v", "x"),
            rename(LEAD, "k", "other"),
        ];
        assert_eq!(first.0, 200);
        assert_eq!(
            answered,
            [
                (
                    409,
                    json!("conflict"),
                    json!("another agent is named PEER; close it or pick another name")
                ),
                (
                    400,
                    json!("invalid_request"),
                    json!("not an agent's name: -x at line 1 column 34")
                ),
                (404, json!("not_found"), json!(format!("no agent {gone}"))),
                (
                    404,
                    json!("not_found"),
                    json!("no agent nobody by that name")
                ),
                (
                    409,
                    json!("conflict"),
                    json!("idempotency key k was first used for a different request")
                ),
            ]
        );
        assert_eq!(renamed(&path).len(), 1);
    }

    #[test]
    fn makes_a_task_for_the_human_once_per_key_on_either_listener() {
        let (socket, http, _, _finish) = over_a_store();
        let ask = json!({ "idempotencyKey": "a", "title": " Ship ", "brief": "b" });
        let (status, made) = send(socket.clone(), post("/v1/tasks", &[], &ask));
        assert_eq!(status, 200, "{made}");
        let task = made["taskId"].as_str().unwrap().to_owned();
        assert!(
            bazhen_protocol::ids::TaskId::parse(&task).is_some(),
            "{task}"
        );
        assert_eq!(
            made,
            json!({ "taskId": task, "assignmentId": null, "eventIds": [1] })
        );
        assert_eq!(
            send(socket.clone(), post("/v1/tasks", &[], &ask)),
            (200, made)
        );
        let child =
            json!({ "idempotencyKey": "b", "title": "C", "brief": "b", "parentTaskId": task });
        let (status, under) = send(http, post("/v1/tasks", &LOCAL, &child));
        assert_eq!((status, &under["eventIds"]), (200, &json!([2])), "{under}");
        let other = json!({ "idempotencyKey": "a", "title": "Ship", "brief": "else" });
        assert_eq!(
            send(socket, post("/v1/tasks", &[], &other)),
            (
                409,
                refused(
                    "conflict",
                    "idempotency key a was first used for a different request"
                )
            )
        );
    }

    #[test]
    fn makes_a_task_whose_title_and_brief_are_astral_text_at_their_bounds() {
        let (socket, _, _, _finish) = over_a_store();
        let emoji = |n: usize| "\u{1f600}".repeat(n);
        let ask = |key: &str, title: String, brief: String| {
            let body = json!({ "idempotencyKey": key, "title": title, "brief": brief });
            let (status, answer) = send(socket.clone(), post("/v1/tasks", &[], &body));
            (status, answer["error"].clone())
        };
        assert_eq!(
            [
                ask("t", emoji(200), "b".to_owned()),
                ask("b", "T".to_owned(), emoji(20_000)),
                ask("t2", emoji(201), "b".to_owned()),
                ask("b2", "T".to_owned(), emoji(20_001)),
            ],
            [
                (200, Value::Null),
                (200, Value::Null),
                (400, json!("invalid_request")),
                (400, json!("invalid_request")),
            ]
        );
    }

    #[test]
    fn refuses_a_task_it_cant_make_as_the_typescript_daemon_does() {
        let (socket, _, path, _finish) = over_a_store();
        let missing = "task_01900000000070008000000000000009";
        let ask = |key: &str, more: Value| {
            let mut body = json!({ "idempotencyKey": key, "title": "T", "brief": "b" });
            body.as_object_mut()
                .unwrap()
                .extend(more.as_object().unwrap().clone());
            post("/v1/tasks", &[], &body)
        };
        assert_eq!(
            send(socket.clone(), ask("a", json!({ "parentTaskId": missing }))),
            (404, refused("not_found", &format!("no task {missing}")))
        );
        let (_, made) = send(socket.clone(), ask("b", json!({})));
        rusqlite::Connection::open(&path)
            .unwrap()
            .execute("UPDATE tasks SET state = 'cancelled'", ())
            .unwrap();
        let under = json!({ "parentTaskId": made["taskId"] });
        assert_eq!(
            send(socket.clone(), ask("c", under)),
            (409, refused("conflict", "the parent task is cancelled"))
        );
        let grant = json!({ "assign": { "agentId": "reviewer-1", "role": "worker" } });
        assert_eq!(
            send(socket.clone(), ask("d", grant)),
            (503, refused("unavailable", "this daemon runs no terminals"))
        );
        let (status, invalid) = send(socket, ask("e", json!({ "brief": "" })));
        assert_eq!(
            (status, &invalid["error"]),
            (400, &json!("invalid_request"))
        );
    }

    #[test]
    fn refuses_an_unassign_it_cant_read_or_run_without_agents() {
        let (socket, http, _path, _finish) = over_a_store();
        let path = "/v1/tasks/task_01900000000070008000000000000009/unassign";
        let asgn = "asgn_01900000000070008000000000000009";
        let (status, invalid) = send(
            socket.clone(),
            post(path, &[], &json!({ "idempotencyKey": "a" })),
        );
        let asked = |router: Router, headers: &[(&str, &str)], key: &str| {
            let body = json!({ "idempotencyKey": key, "assignmentId": asgn });
            let (status, answer) = send(router, post(path, headers, &body));
            (status, answer["message"].clone())
        };
        assert_eq!(
            [
                (status, invalid["error"].clone()),
                asked(socket, &[], "b"),
                asked(http, &LOCAL, "c"),
            ],
            [
                (400, json!("invalid_request")),
                (503, json!("this daemon runs no terminals")),
                (503, json!("this daemon runs no terminals")),
            ]
        );
    }

    #[test]
    fn refuses_a_delegation_it_cant_read_or_without_agents_a_launch_too_over_either_listener() {
        let (socket, http, _path, _finish) = over_a_store();
        let path = "/v1/tasks/delegate";
        let body = |key: &str, launch: bool| {
            let mut body = json!({ "idempotencyKey": key, "title": "Pin Node", "brief": "b" });
            if launch {
                body["launch"] = json!({ "harness": "claude-code" });
            } else {
                body["agentId"] = json!("peer");
            }
            body
        };
        let asked = |router: Router, headers: &[(&str, &str)], body: &Value| {
            let (status, answer) = send(router, post(path, headers, body));
            (status, answer["error"].clone())
        };
        let shown = send(socket.clone(), request("GET", path, &[]));
        // No task is shown at the path: it answers the bare 404 of a path nothing routes, not a
        // task read's "no task delegate".
        assert_eq!(shown, (404, json!("404 Not Found")));
        assert_eq!(
            [
                asked(socket.clone(), &[], &json!({ "idempotencyKey": "a" })),
                asked(socket.clone(), &[], &body("b", true)),
                asked(http.clone(), &LOCAL, &body("c", true)),
                asked(socket, &[], &body("d", false)),
                asked(http, &LOCAL, &body("e", false)),
            ],
            [
                (400, json!("invalid_request")),
                (503, json!("unavailable")),
                (503, json!("unavailable")),
                (503, json!("unavailable")),
                (503, json!("unavailable")),
            ]
        );
    }

    #[test]
    fn refuses_an_escalation_it_cant_read_and_the_humans_over_either_listener() {
        let (socket, http, _path, _finish) = over_a_store();
        let path = "/v1/escalations";
        let (status, invalid) = send(
            socket.clone(),
            post(path, &[], &json!({ "idempotencyKey": "a", "summary": " " })),
        );
        let asked = |router: Router, headers: &[(&str, &str)], key: &str| {
            let body = json!({ "idempotencyKey": key, "summary": "Pin 24 or 26?" });
            let (status, answer) = send(router, post(path, headers, &body));
            (status, answer["message"].clone())
        };
        assert_eq!(
            [
                (status, invalid["error"].clone()),
                asked(socket, &[], "b"),
                asked(http, &LOCAL, "c"),
            ],
            [
                (400, json!("invalid_request")),
                (403, json!("only an agent escalates")),
                (403, json!("only an agent escalates")),
            ]
        );
    }

    #[test]
    fn refuses_a_finish_it_cant_read_or_run_without_agents() {
        let (socket, http, _path, _finish) = over_a_store();
        let path = "/v1/tasks/task_01900000000070008000000000000009/finish";
        let (status, invalid) = send(
            socket.clone(),
            post(
                path,
                &[],
                &json!({ "idempotencyKey": "a", "outcome": "finished" }),
            ),
        );
        let asked = |router: Router, headers: &[(&str, &str)], key: &str| {
            let body = json!({ "idempotencyKey": key, "outcome": "done" });
            let (status, answer) = send(router, post(path, headers, &body));
            (status, answer["message"].clone())
        };
        assert_eq!(
            [
                (status, invalid["error"].clone()),
                asked(socket, &[], "b"),
                asked(http, &LOCAL, "c"),
            ],
            [
                (400, json!("invalid_request")),
                (503, json!("this daemon runs no terminals")),
                (503, json!("this daemon runs no terminals")),
            ]
        );
    }

    #[test]
    fn refuses_on_the_socket_whoever_presents_an_agents_credentials_and_takes_the_rest_as_human() {
        let dir = crate::testing::TempDir::new("routes-callers");
        let path = dir.path().join("bazhen.db");
        let (store, thread) =
            crate::writer::start(bazhen_store::Store::open(&path).unwrap(), &path).unwrap();
        let router = || {
            socket_router(Shared::new(
                "f".repeat(64).as_str(),
                Stop::default(),
                store.clone(),
            ))
        };
        let agent = "agent_01900000000070008000000000000002";
        let cases = [
            (
                "bazhen-agent-token",
                "t".to_owned(),
                "the agent token is no live agent's".to_owned(),
            ),
            (
                "bazhen-agent-token",
                String::new(),
                "the agent token is no live agent's".to_owned(),
            ),
            (
                "bazhen-agent-id",
                agent.to_owned(),
                format!("agent {agent} must present its agent token"),
            ),
            (
                "bazhen-agent-id",
                "me".to_owned(),
                "not an agent id: me".to_owned(),
            ),
        ];
        for (name, value, reason) in cases {
            let presenting = [(name, value.as_str())];
            for (method, path) in [
                ("GET", "/v1/health"),
                ("GET", "/v1/state"),
                ("GET", "/v1/nowhere"),
            ] {
                assert_eq!(
                    send(router(), request(method, path, &presenting)),
                    (403, refused("forbidden", &reason)),
                    "{name}: {value} on {path}"
                );
            }
            let upgrade = [
                (name, value.as_str()),
                ("upgrade", "websocket"),
                ("connection", "upgrade"),
            ];
            assert_eq!(
                send(router(), request("GET", "/v1/events", &upgrade)),
                (403, refused("forbidden", &reason))
            );
            assert_eq!(
                send(router(), request("POST", "/v1/daemon/stop", &presenting)),
                (
                    403,
                    refused(
                        "forbidden",
                        &format!("an agent can't stop the daemon: {reason}")
                    )
                )
            );
            assert_eq!(
                send(router(), request("GET", "/elsewhere", &presenting)).0,
                404
            );
        }
        for human in [vec![], vec![("bazhen-agent-id", "")]] {
            assert_eq!(send(router(), request("GET", "/v1/health", &human)).0, 200);
        }
        // A Codex thread named by a caller no Codex command's reading backs is never the human.
        for thread_named in [
            vec![("bazhen-codex-thread", "0199-thread")],
            vec![
                ("bazhen-codex-thread", "0199-thread"),
                ("bazhen-thread-agent", agent),
            ],
        ] {
            assert_eq!(
                send(router(), request("GET", "/v1/health", &thread_named)),
                (
                    403,
                    refused(
                        "forbidden",
                        "a call naming a Codex thread runs under no Codex app-server and no thread marks it, so it is no command of that thread's"
                    )
                )
            );
        }
        thread.finish();
    }

    #[test]
    fn reads_the_roles_for_the_state_off_the_routes_thread() {
        let f = crate::mail::tests::fixture(crate::mail::tests::pull());
        f.roles_read_on();
        let status = f
            .runtime
            .block_on(state(State(f.shared.clone()), None, None))
            .status();
        let read_on = f.roles_read_on();
        assert_eq!(status, StatusCode::OK);
        assert!(!read_on.is_empty(), "the state read no roles");
        assert!(
            !read_on.contains(&std::thread::current().id()),
            "the state read the roles on the route's thread"
        );
    }
}
