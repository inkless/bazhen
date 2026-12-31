//! The API's routes and the layers in front of them: one router for the Unix socket, whose 0600
//! mode makes its caller the owner, and one for loopback HTTP, behind the Host/Origin guard and
//! the pairing gate. Each identifies its caller with one guard: the process at the socket's other
//! end, or the pass an HTTP request shows.

#[cfg(test)]
mod path_id;

use std::sync::Arc;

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
pub use bazhen_answers::{PathId, fail, fail_fields, internal};
pub(crate) use bazhen_answers::{header, retry_soon};
use bazhen_protocol::agents::StateSnapshot;
use bazhen_protocol::daemon::{
    ErrorCode, ErrorResponse, HealthResponse, HealthStatus, StopResponse, StoreHealth,
};
use bazhen_protocol::events::EVENT_FRAME_MAX_BYTES;
use bazhen_protocol::remote::REMOTE_VERSION;
use bazhen_store::{LayerReads, Reader, SnapshotError, SnapshotView};

use crate::accept::Held;
use crate::agent_routes;
use crate::agents_shared::AgentsShared;
use crate::approver_routes;
use crate::away::AwayShared;
use crate::callers;
use crate::computer_settings as computers;
use crate::events::{self, Streaming};
use crate::guard::{self, Allowlists, Arrival, Refusal, Wants};
use crate::heartbeat::{HEARTBEAT, Heartbeat};
use crate::in_force::Live;
use crate::keys::Keys;
use crate::layer::Routes;
use crate::paired::{self, Gated, Pairing, Viewer};
use crate::plugin_routes;
use crate::shell_routes;
use crate::shells::Shells;
use crate::stays::Stays;
pub(crate) use crate::stop::{Reason, Stop};
use crate::terminal_routes;
use crate::waits::On;
use crate::writer::Writer;

/// What every route shares.
#[derive(Debug, Clone)]
pub(crate) struct Shared {
    /// What the messages between computers share, and the agents under them, which is lent as if it
    /// were this one's own.
    pub(crate) for_away: AwayShared,
    pub(crate) heartbeat: Heartbeat,
    /// The live pairing code, and the streams paired devices hold.
    pub(crate) pairing: Pairing,
    /// The shells, where this daemon runs terminals.
    pub(crate) shells: Option<Arc<Shells>>,
    /// What doctor says that was settled at start.
    pub(crate) doctor: Option<Arc<crate::doctor::Settled>>,
    /// What runs the harnesses' commands doctor asks of them.
    pub(crate) runs: Option<Arc<crate::doctor::Runs>>,
    /// Where the web client's build is, which loopback HTTP serves off the API.
    pub(crate) web: Option<Arc<crate::web::Bundle>>,
    /// The folder whose files the human reads on `/v1/files`, where the daemon serves one.
    pub(crate) files: Option<Arc<crate::files::Tree>>,
    /// The terminals' live views, where this daemon runs terminals.
    pub(crate) streams: Option<crate::stream_route::Streams>,
    /// What an agent is told at a launch that gives it no prompt of its own.
    pub(crate) told: crate::layer::Told,
    /// The folder each agent may use beyond its own.
    pub(crate) folders: crate::layer::Folders,
    /// The user's key bindings, once a config directory is given.
    pub(crate) keys: Arc<Keys>,
    /// The plugins the human keeps and confirmed.
    pub(crate) plugins: Arc<crate::plugins::Plugins>,
    /// What applies the config file, where this daemon runs terminals.
    pub(crate) applier: Option<Arc<crate::in_force::Applier>>,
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
    /// The daily look for a newer Bazhen.
    pub(crate) updates: Arc<crate::updates::Updates>,
    /// What this daemon was started with.
    pub(crate) started: Arc<bazhen_protocol::daemon::DaemonStarted>,
}

impl std::ops::Deref for Shared {
    type Target = AwayShared;

    fn deref(&self) -> &AwayShared {
        &self.for_away
    }
}

impl std::ops::DerefMut for Shared {
    fn deref_mut(&mut self) -> &mut AwayShared {
        &mut self.for_away
    }
}

/// So a handler of the messages between computers is given their state alone.
impl axum::extract::FromRef<Shared> for AwayShared {
    fn from_ref(shared: &Shared) -> Self {
        shared.for_away.clone()
    }
}

/// So a handler of the agents' is given their state alone.
impl axum::extract::FromRef<Shared> for AgentsShared {
    fn from_ref(shared: &Shared) -> Self {
        shared.for_agents.clone()
    }
}

impl Shared {
    pub(crate) fn new(protocol_id: &str, stop: Stop, store: Writer) -> Self {
        Self {
            for_away: AwayShared {
                health: Arc::new(HealthResponse {
                    status: HealthStatus::Ok,
                    app_version: env!("CARGO_PKG_VERSION").to_owned(),
                    protocol_id: protocol_id.to_owned(),
                    v: Some(REMOTE_VERSION),
                    // Each runtime reports here once this daemon runs one.
                    runtimes: Vec::new(),
                    page: None,
                    daemon_id: store.host().cloned(),
                    // Each read as it is asked.
                    computer_name: None,
                    build: None,
                    store: None,
                }),
                for_agents: AgentsShared::new(stop, store),
                lines: crate::away::Lines::default(),
                host: Arc::from(hostname()),
                closes_within: HEARTBEAT.close_within(),
            },
            heartbeat: HEARTBEAT,
            pairing: Pairing::default(),
            shells: None,
            doctor: None,
            runs: None,
            web: None,
            files: None,
            streams: None,
            told: crate::layer::Told::nothing(),
            folders: crate::layer::Folders::default(),
            keys: Arc::default(),
            plugins: Arc::default(),
            applier: None,
            waits: crate::waits::Waits::new(
                crate::accept::SOCKET_MAX,
                crate::accept::HTTP.connections,
            ),
            presence: Arc::default(),
            views: Arc::default(),
            updates: Arc::default(),
            started: Arc::new(crate::started::started(None, |_| None)),
            layer_waits: crate::layer::WaitKinds::default(),
            agent_open: Arc::from([]),
        }
    }

    /// The same, going by the settings in `live`.
    pub(crate) fn with_live(mut self, live: Live) -> Self {
        self.live = live;
        self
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

    /// The same, serving the layers' views, `views`, beside the core's.
    pub(crate) fn with_views(mut self, views: crate::views::Views) -> Self {
        self.views = Arc::new(views);
        self
    }

    /// The same, telling an agent launched with no prompt of its own what `told` words.
    pub(crate) fn with_told(mut self, told: crate::layer::Told) -> Self {
        self.told = told;
        self
    }

    /// The same, giving each agent the folder `folders` names beyond its own.
    pub(crate) fn with_folders(mut self, folders: crate::layer::Folders) -> Self {
        self.folders = folders;
        self
    }

    /// The same, wording one agent's message to another by `mail`.
    pub(crate) fn with_mail(mut self, mail: crate::layer::WordMail) -> Self {
        self.mail = mail;
        self
    }

    /// The same, running the layers' hooks on their items, `on_items`.
    pub(crate) fn with_on_items(mut self, on_items: crate::layer::OnItems) -> Self {
        self.on_items = on_items;
        self
    }

    /// The same, reminding agents as `reminders` does.
    pub(crate) fn with_reminders(mut self, reminders: crate::reminders::Reminders) -> Self {
        self.reminders = Arc::new(reminders);
        self
    }

    /// The same, serving the user's key bindings, `keys`.
    pub(crate) fn with_keys(mut self, keys: Keys) -> Self {
        self.keys = Arc::new(keys);
        self
    }

    /// The same, with the automatic approver.
    #[must_use]
    pub(crate) fn with_own_approver(mut self, own: crate::approver::Own) -> Self {
        self.own = Some(Arc::new(own));
        self
    }

    /// The same, reading and running the human's `plugins`.
    pub(crate) fn with_plugins(mut self, plugins: crate::plugins::Plugins) -> Self {
        self.plugins = Arc::new(plugins);
        self
    }

    /// The same, looking for a newer Bazhen as `updates` may.
    pub(crate) fn with_updates(mut self, updates: crate::updates::Updates) -> Self {
        self.updates = Arc::new(updates);
        self
    }

    /// The same, telling that it was started with `started`.
    pub(crate) fn with_started(mut self, started: bazhen_protocol::daemon::DaemonStarted) -> Self {
        self.started = Arc::new(started);
        self
    }

    /// The same, its config file applied by `applier`.
    pub(crate) fn with_applier(mut self, applier: crate::in_force::Applier) -> Self {
        self.applier = Some(Arc::new(applier));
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

    /// The same, launching agents as `agents` does. They answer a closed agent's waiter in
    /// the hooks they were built on, which are to be these.
    pub(crate) fn with_agents(mut self, agents: Arc<crate::agents::Agents>) -> Self {
        self.agents = Some(agents);
        self
    }

    /// The same, serving the hooks from `hooks`, as agents built before these were built on.
    #[cfg(test)]
    pub(crate) fn with_hooks(mut self, hooks: Arc<crate::hooks::Hooks>) -> Self {
        self.hooks = hooks;
        self
    }

    /// The same, saying it is the build `version`.
    pub(crate) fn with_version(mut self, version: &str) -> Self {
        version.clone_into(&mut Arc::make_mut(&mut self.health).app_version);
        self
    }

    /// The same, saying in health that `address` serves loopback HTTP, the web client's page with it.
    pub(crate) fn with_page(mut self, address: std::net::SocketAddr) -> Self {
        Arc::make_mut(&mut self.health).page = Some(format!("http://{address}"));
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

/// [`fail`] for a close that stands, as it was recorded before it failed: `stays` finishes it.
pub(crate) fn fail_closing(
    status: StatusCode,
    error: ErrorCode,
    message: &str,
    stays: &Stays,
) -> Response {
    let body = ErrorResponse {
        error,
        message: message.to_owned(),
        busy: None,
        fields: None,
        closing: Some(stays.alone()),
    };
    (status, axum::Json(body)).into_response()
}

/// This machine's name, as `os.hostname()` gives it.
pub(crate) fn hostname() -> String {
    rustix::system::uname()
        .nodename()
        .to_string_lossy()
        .into_owned()
}

/// Why the store can't be read, as an agent is told it: why exactly names the store's files, and
/// goes to the human's clients alone.
pub(crate) const UNREADABLE: &str = "a connection of its own can't read it";

/// The daemon's health, with its runtime's and the served page's build read as it is asked, and why
/// the store can't be opened where it can't.
async fn health(State(shared): State<Shared>, caller: Extension<callers::Caller>) -> Response {
    let mut health = HealthResponse::clone(&shared.health);
    if let Some(shells) = &shared.shells {
        health.runtimes = vec![shells.terminals().health().await];
    }
    let store = shared.store.clone();
    let web = shared.web.clone();
    let agent = callers::caller_of(caller).is_some();
    let read = move || {
        let named = store.reader().and_then(|of| of.reads().computer_name());
        (
            store.unreadable(),
            named,
            web.and_then(|bundle| bundle.build()),
        )
    };
    let (unreadable, named, build) = match tokio::task::spawn_blocking(read).await {
        Ok(read) => read,
        Err(err) => return internal(&crate::joined::said(&err)),
    };
    health.build = build;
    // Why it can't be read is what the store's own health says.
    health.computer_name = named.unwrap_or_default();
    health.store = unreadable.map(|unreadable| StoreHealth {
        unreadable: if agent {
            UNREADABLE.to_owned()
        } else {
            unreadable
        },
    });
    axum::Json(health).into_response()
}

/// The user's key bindings, as they are in force now.
async fn keys(State(shared): State<Shared>) -> Response {
    axum::Json(shared.keys.current().as_ref()).into_response()
}

/// Stops the daemon once this answer is written: the listeners stop taking connections and finish
/// the ones they have, this one included.
async fn stop(State(shared): State<Shared>) -> axum::Json<StopResponse> {
    shared.stop.now(Reason::Requested);
    axum::Json(StopResponse {})
}

/// What a `/v1/state` snapshot is read with, as the daemon stands when it is taken.
pub(crate) struct Snapshotter {
    view: SnapshotView,
    agents: Option<Arc<crate::agents::Agents>>,
    inbox: crate::attention::Inbox,
    /// What the layers add to it.
    views: Arc<crate::views::Views>,
}

/// What a snapshot needs of the daemon now: this machine's name, and what `shells` hold of
/// each shell.
pub(crate) fn snapshot_view(host: &str, shells: Option<&Shells>) -> SnapshotView {
    SnapshotView {
        host: host.to_owned(),
        restart_holders: shells.map_or_else(Default::default, |shells| shells.restarts().holders()),
        shells_report: shells.is_some_and(Shells::reports),
        opening_give_up: shells.map(Shells::opening_give_up),
    }
}

impl Snapshotter {
    pub(crate) fn of(shared: &Shared) -> Self {
        Self {
            view: snapshot_view(&shared.host, shared.shells.as_deref()),
            agents: shared.agents.clone(),
            inbox: crate::attention::Inbox(
                Arc::clone(&shared.hooks.approvals),
                shared.store.kinds(),
            ),
            views: Arc::clone(&shared.views),
        }
    }

    /// The snapshot, as the owner sees it, with what the layers add to it, read through
    /// `reader`, which a caller takes off the async thread.
    pub(crate) fn take(&self, reader: &Reader) -> Result<StateSnapshot, SnapshotError> {
        let mut fill =
            |reads: &LayerReads<'_>, snapshot: &mut StateSnapshot| self.views.fill(reads, snapshot);
        match &self.agents {
            Some(agents) => reader.snapshot_with_layers(
                &self.view,
                Some(&agents.view()),
                Some(&self.inbox),
                &mut fill,
            ),
            None => reader.snapshot_with_layers(&self.view, None, None, &mut fill),
        }
    }
}

/// Every read model a client draws, with the cursor its event stream resumes from.
pub(crate) async fn state(
    State(shared): State<Shared>,
    caller: Extension<crate::callers::Caller>,
) -> Response {
    let caller = crate::callers::caller_of(caller);
    let store = shared.store.clone();
    let snapshotter = Snapshotter::of(&shared);
    let read = tokio::task::spawn_blocking(move || -> Result<StateSnapshot, SnapshotError> {
        snapshotter.take(&store.reader()?)
    })
    .await;
    match read {
        Ok(Ok(mut snapshot)) => {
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
        Some(Extension(Viewer { id, .. })) => {
            Some(shared.pairing.holds.hold(id.as_str(), shared.stop.token()))
        }
        None => None,
    };
    let how = Streaming {
        stop: shared.stop.token().clone(),
        device: device.as_ref().map(|hold| hold.cut().clone()),
        store: shared.store.clone(),
        heartbeat: shared.heartbeat,
        presence: shared.presence,
    };
    upgrade
        .protocols([paired::SUBPROTOCOL])
        .max_message_size(EVENT_FRAME_MAX_BYTES)
        .max_frame_size(EVENT_FRAME_MAX_BYTES)
        .on_upgrade(move |socket| async move {
            let _device = device;
            events::stream(socket, cursor, how, held.map(|Extension(held)| held)).await;
        })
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
const UPGRADE_ROUTES: [&str; 5] = [
    "/v1/events",
    "/v1/terminals/{id}/stream",
    "/v1/views",
    "/v1/pass/computer",
    "/v1/computers/line",
];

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

    /// What the human decides in Settings, from a paired device alone.
    fn humans_settings(self) -> Self {
        self
            // A plugin is confirmed on the paired device that showed its files, which only HTTP has.
            .http_only("/plugins/{name}/offer", get(plugin_routes::offer))
            .http_only("/plugins/{name}/confirm", post(plugin_routes::confirm))
            .http_only("/plugins/{name}/stop", post(plugin_routes::stop))
            .http_only("/approver/try", post(approver_routes::try_now))
            // The human turns one on from the paired device that showed what ssh gets, and names this
            // one there.
            .http_only("/computer/name", post(computers::name))
            .http_only("/computers/{id}/connect", post(computers::connect))
            .http_only("/computers/{id}/change", post(computers::change))
            .http_only("/computers/{id}/disconnect", post(computers::disconnect))
            .http_only("/computers/{id}/retry", post(computers::retry))
            .http_only("/updates/look", post(crate::updates::routes::switch))
            .http_only("/updates/close", post(crate::updates::routes::close))
            .http_only("/updates/restart", post(crate::updates::routes::restart))
    }

    /// How this machine looks after the daemon itself, and what Settings asks of the same.
    fn of_the_daemon(self) -> Self {
        self
            // The runtime and its holders as they are, for the CLI on this machine.
            .socket_only("/daemon/doctor", get(crate::doctor::doctor))
            // The user's whole environment: the socket's alone, and never logged.
            .socket_only("/daemon/env", post(crate::doctor::refresh_env))
            // For `bazhen restart` alone, before it stops this one.
            .socket_only("/daemon/started", get(crate::started::told))
            // Over HTTP, anything able to send a request could end the daemon.
            .socket_only("/daemon/stop", post(stop))
            // Only the command on this machine applies it.
            .socket_only("/config/apply", post(crate::in_force_routes::apply))
            // The same for Settings, on a paired device, which only HTTP has.
            .http_only("/config/reload", post(crate::in_force_routes::reload))
            // What `bazhen env refresh` does on this machine, for the page.
            .http_only("/daemon/env/ask", post(crate::doctor::look_again))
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
        .both("/keys", get(keys))
        .both("/events", get(stream))
        .both("/views", get(crate::views::socket))
        .both("/views/{name}", get(crate::views::one))
        .both("/files/{*path}", crate::files::route())
        .both("/terminals/{id}/stream", get(crate::stream_route::stream))
        // A new device takes a code made at this machine: over HTTP, a paired one could let in
        // another.
        .socket_only("/pairing/codes", post(paired::issue))
        // The desktop app needs no key because it can ask here, where no page can.
        .socket_only("/pass/desktop", post(paired::desktop_pass))
        // Nor does another computer's, which ssh let in to run a command that asks here.
        .socket_only("/pass/computer", get(crate::computer::passes))
        // Whoever holds a line speaks for another computer's agents, so only a login here may.
        .socket_only("/computers/line", get(crate::away::dialled))
        .both("/computers", get(crate::away::list))
        .both("/devices", get(paired::list))
        .both("/devices/{id}/revoke", post(paired::revoke))
        // How a browser pairs. A caller on the socket is the owner already.
        .http_only("/pairing", post(paired::pair))
        // How a paired one proves itself, for the same reason.
        .http_only("/pass/challenge", post(paired::challenge))
        .http_only("/pass", post(paired::pass))
        .humans_settings()
        .both("/approver", post(approver_routes::switch))
        .both("/notices/{id}/dismiss", post(paired::dismiss))
        .both("/agents", post(agent_routes::launch))
        .both("/agents/default-name", post(agent_routes::default_name))
        .both(
            "/harnesses/{harness}/sessions",
            get(agent_routes::past_sessions),
        )
        .both("/harnesses/{harness}/models", get(agent_routes::models))
        .both("/launchers", get(agent_routes::launchers))
        .both("/launchers/{name}/sessions", get(agent_routes::sessions_at))
        .both("/launchers/{name}/models", get(agent_routes::models_at))
        .both(
            "/launchers/{name}/connect",
            get(agent_routes::connection_at).post(agent_routes::connect_at),
        )
        .both("/worktrees", get(crate::worktree_routes::list))
        .both("/worktrees/root", get(crate::worktree_routes::root))
        .both(
            "/worktrees/{name}/remove",
            post(crate::worktree_routes::remove),
        )
        .both("/agents/{id}/rename", post(agent_routes::rename))
        .both("/agents/{id}/pin", post(agent_routes::pin))
        .both("/agents/{id}/close", post(agent_routes::close))
        .both("/agents/{id}/signal", post(agent_routes::signal))
        .both("/agents/{id}/respawn", post(agent_routes::respawn))
        .both("/agents/{id}/restart", post(agent_routes::restart))
        .both("/agents/{id}/relaunch", post(agent_routes::relaunch))
        .both("/agents/{id}/changes", get(crate::change_routes::changes))
        .both("/agents/{id}/told", get(crate::agent_routes::told))
        .both(
            "/agents/{id}/messages",
            get(crate::mail::messages).post(crate::away::send_message),
        )
        .both("/observed-messages/{id}", get(crate::hooks::observed::text))
        .both("/messages/wait", post(crate::waits::messages))
        .both("/waits", post(crate::waits::condition::wait))
        .both("/attention/{id}/answer", post(crate::attention::answer))
        .both("/attention/{id}/reply", post(crate::attention::reply))
        .both("/attention/{id}/dismiss", post(crate::attention::dismiss))
        .both("/attention/{id}/resend", post(crate::attention::resend))
        .both("/needs/{id}/reopen", post(crate::needs::reopen))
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
        .both("/theme", post(shell_routes::choose_theme))
        .both("/theme/colours", post(shell_routes::choose_colours))
        .both("/theme/look", post(shell_routes::use_page_look))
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
        .of_the_daemon()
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

/// The loopback HTTP listener's routes, behind the guards. The API is a router nested at `/v1`, and
/// the pairing gate is on it, so whatever axum routes there, its fallback included, is gated: no
/// test of the path's text can miss one. Every other path is the web client's, served to a browser
/// yet to pair so it can.
#[cfg(test)]
pub(crate) fn http_router(shared: &Shared, allow: Allowlists) -> Router {
    http_router_with(shared, allow, Router::new())
}

/// The loopback HTTP listener's routes with `layers`', their paths under `/v1`, behind the same
/// gates.
pub(crate) fn http_router_with(shared: &Shared, allow: Allowlists, layers: Router) -> Router {
    let web = shared.web.clone();
    let allow = Arc::new(allow);
    let gated = Gated {
        allow: Arc::clone(&allow),
        shared: shared.clone(),
    };
    let api = api(shared, On::Http, layers)
        .layer(middleware::from_fn_with_state(gated.clone(), paired::gate));
    // The nest takes `/v1` and `/v1/<rest>` but not `/v1/` itself, which gets the same gate here.
    let bare = any(unrouted).layer(middleware::from_fn_with_state(gated, paired::gate));
    let router = Router::new().nest("/v1", api).route("/v1/", bare);
    let router = match web {
        Some(bundle) => {
            router.fallback(move |request: Request| crate::web::page(Arc::clone(&bundle), request))
        }
        None => router.fallback(unrouted),
    };
    router.layer(middleware::from_fn_with_state(allow, guarded))
}

fn is_safe(method: &Method) -> bool {
    matches!(*method, Method::GET | Method::HEAD | Method::OPTIONS)
}

/// The Host and Origin allowlists: 421 for a Host the daemon isn't, 403 for an action from an
/// origin it doesn't admit. A refused upgrade is told the status alone.
async fn guarded(State(allow): State<Arc<Allowlists>>, request: Request, next: Next) -> Response {
    let headers = request.headers();
    let host = header(headers, "host");
    let origin = header(headers, "origin");
    let upgrade = upgrading(headers);
    let acting = !is_safe(request.method()) || upgrade;
    let path = request.uri().path();
    let wants = if path != "/v1" && !path.starts_with("/v1/") {
        Wants::Page
    } else {
        Wants::Api
    };
    let Some(refusal) = guard::refusal(
        &allow,
        Arrival {
            host: host.as_deref(),
            origin: origin.as_deref(),
            acting,
            wants,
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
    use crate::testing::Made as _;
    use crate::testing::agents::Asked as _;
    use crate::testing::fake::Acts as _;
    use crate::testing::shells::Asked as _;

    use axum::body::Body;
    use bazhen_protocol::ids::AgentId;
    use bazhen_protocol::keys::KeysResponse;
    use serde_json::{Value, json};
    use tower::ServiceExt;

    const HOST: &str = "127.0.0.1:7900";

    fn shared() -> Shared {
        Shared::new("f".repeat(64).as_str(), Stop::default(), Writer::closed())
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
    fn tells_another_computer_the_version_health_says() {
        use crate::testing::away::Far as _;

        let runs = "0.1.0-dev+abc";
        let mut computer = bazhen_away::testing::Computer::try_named("pc").unwrap();
        let (stop, store) = (computer.shared.stop.clone(), computer.shared.store.clone());
        let mut daemon = Shared::new("f".repeat(64).as_str(), stop, store).with_version(runs);
        daemon.for_away.for_agents = computer.shared.for_agents.clone();
        computer.shared = daemon.for_away.clone();
        let side = bazhen_away::line::Side::dialled();
        let (serving, mut far) = bazhen_away::testing::ByHand::of(&computer, side);
        let (_, first) = crate::testing::runtime()
            .block_on(async { tokio::join!(serving, async move { far.hear().await }) });
        let told = first.greeting.unwrap().version;
        assert_eq!(
            (told.as_str(), daemon.health.app_version.as_str()),
            (runs, runs)
        );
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
        let http = |shared| http_router(&shared, guard::allowlists(7900, &[], &[]));
        let (open, body) = state_after(
            "",
            |shared| crate::testing::let_in(shared, http),
            &[("host", HOST)],
        );
        assert_eq!((open, &body["eventId"]), (200, &json!(0)));
        let (refused, body) = state_after("", http, &[("host", HOST)]);
        assert_eq!((refused, &body["error"]), (401, &json!("unpaired")));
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
    fn state_router(store: Writer, agents: Option<&crate::testing::agents::Fixture>) -> Router {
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
        let f = crate::testing::agents::stubbed(&StubHarness::new(pull()));
        let launched = crate::testing::runtime()
            .block_on(f.launch(crate::testing::agents::request("k-1")))
            .unwrap();
        let agent = launched.agent_id.clone();
        let asked = crate::testing::runtime()
            .block_on(f.store.run(move |store| {
                store.write(|w| {
                    let asked = bazhen_store::Asked {
                        kind: AttentionKind::Approval,
                        summary: "run it",
                        detail: None,
                        asks: Vec::new(),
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
        let h = crate::testing::shells::setup(100);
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
        let h = crate::testing::shells::setup(100);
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
        let f = crate::testing::agents::stubbed(&StubHarness::new(pull()));
        let runtime = crate::testing::runtime();
        let launched = runtime
            .block_on(f.launch(crate::testing::agents::request("k-1")))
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
        let f = crate::testing::agents::stubbed(&StubHarness::new(pull()));
        let launched = crate::testing::runtime()
            .block_on(f.launch(crate::testing::agents::request("k-1")))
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
    fn refuses_a_launch_naming_a_role_with_the_route_that_launches_one_starting_nothing() {
        use crate::testing::stub_harness::{StubHarness, pull};
        let stub = StubHarness::new(pull());
        let f = crate::testing::agents::stubbed(&stub);
        let shared = Shared::new("f".repeat(64).as_str(), Stop::default(), f.store.clone())
            .with_hooks(Arc::clone(f.agents.hooks()))
            .with_agents(Arc::clone(&f.agents));
        let router = socket_router(shared);
        let ask = serde_json::to_string(&crate::testing::agents::request("k-1")).unwrap();
        let nested = format!(r#""worker","x":{}{}"#, "[".repeat(200), "]".repeat(200));
        let named = [
            r#""worker""#,
            "null",
            r#""worker","preset":"lead""#,
            r#""worker","x":"\ud800""#,
            r#""worker","x":1e999"#,
            &nested,
        ];
        let answers = named.map(|preset| {
            let mut asked = request("POST", "/v1/agents", &[]);
            let body = format!(r#"{},"preset":{preset}}}"#, ask.strip_suffix('}').unwrap());
            *asked.body_mut() = Body::from(body);
            send(router.clone(), asked)
        });
        let why =
            "a launch names no preset: POST /v1/presets/{preset}/agents launches an agent in one";
        let refused = (400, json!({ "error": "invalid_request", "message": why }));
        assert_eq!(answers, named.map(|_| refused.clone()));
        let events = f.store.reader().unwrap().reads().events(0, 100).unwrap();
        assert_eq!((events.len(), stub.launches.lock().unwrap().len()), (0, 0));
    }

    #[test]
    fn signals_an_agent_named_by_its_id_or_live_name_reading_its_body_before_the_agent() {
        use crate::testing::stub_harness::{StubHarness, pull};
        let f = crate::testing::agents::stubbed(&StubHarness::new(pull()));
        let launched = crate::testing::runtime()
            .block_on(f.launch(bazhen_protocol::agents::LaunchAgentRequest {
                name: Some(bazhen_protocol::names::AgentName::parse("lead").unwrap()),
                ..crate::testing::agents::request("k-1")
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
        use crate::testing::shells::beside;
        use crate::testing::stub_harness::{StubHarness, pull};
        use bazhen_protocol::shells::TerminalState;
        let f = crate::testing::agents::stubbed(&StubHarness::new(pull()));
        let shells = f.shells();
        let (agent, generation, taken, kept) = crate::testing::runtime().block_on(async {
            let agent = f
                .launch(crate::testing::agents::request("k-1"))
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
        let f = crate::testing::agents::stubbed(&StubHarness::new(pull()));
        let (agent, generation) = crate::testing::runtime().block_on(async {
            let agent = f
                .launch(crate::testing::agents::request("k-1"))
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
        let waiting = shared.hooks.waited(&agent);
        let body = json!({ "idempotencyKey": "c-1", "generation": generation + ahead });
        let (status, _) = send(
            socket_router(shared),
            post(&format!("/v1/agents/{agent}/close"), &[], &body),
        );
        let answered = crate::testing::runtime()
            .block_on(async { tokio::time::timeout(within, waiting).await });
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

    /// Asks for `command` on `agent` over the socket, its body `extra` beside a key and the
    /// generation: as the agent `by`, or the human for none.
    fn commanded(
        f: &crate::testing::agents::Fixture,
        by: Option<&AgentId>,
        agent: &AgentId,
        command: &str,
        extra: &Value,
    ) -> (u16, Value) {
        let mut shared = Shared::new("f".repeat(64).as_str(), Stop::default(), f.store.clone())
            .with_hooks(Arc::clone(f.agents.hooks()))
            .with_agents(Arc::clone(&f.agents));
        shared.shells = Some(f.shells());
        let mut body = json!({
            "idempotencyKey": format!("{command}-{agent}-{extra}"),
            "generation": 0,
        });
        body.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        let token = by.map(|by| f.token_of(by));
        let headers: Vec<(&str, &str)> = token
            .iter()
            .map(|token| ("bazhen-agent-token", token.as_str()))
            .collect();
        send(
            socket_router(shared),
            post(&format!("/v1/agents/{agent}/{command}"), &headers, &body),
        )
    }

    #[test]
    fn answers_a_close_as_busy_naming_what_runs_in_the_agents_shells_until_it_is_confirmed() {
        use crate::testing::stub_harness::{StubHarness, pull};
        let f = crate::testing::agents::stubbed(&StubHarness::new(pull()));
        let agent = f.launched_by(None, "k-1");
        let shell = crate::testing::runtime()
            .block_on(
                f.shells()
                    .open(&crate::testing::shells::beside("s-1", &agent), None),
            )
            .unwrap()
            .terminal_id;
        f.fake().run_in_foreground(shell.as_str(), "vim");
        let [unconfirmed, confirmed] = [false, true].map(|confirmed| {
            let extra = json!({ "confirmBusy": confirmed });
            commanded(&f, None, &agent, "close", &extra)
        });
        assert_eq!(
            (
                unconfirmed.0,
                &unconfirmed.1["error"],
                &unconfirmed.1["busy"],
                confirmed.0,
            ),
            (
                409,
                &json!("busy"),
                &json!([{ "terminalId": shell, "program": "vim" }]),
                200,
            )
        );
    }

    /// Who closed each agent closed, as its `kind` events record it, oldest first.
    fn closers(f: &crate::testing::agents::Fixture, kind: &str) -> Vec<(String, String)> {
        let reader = f.store.reader().unwrap();
        let events = reader.reads().events(0, 1000).unwrap();
        events
            .into_iter()
            .filter(|e| e.kind == kind)
            .map(|e| (e.entity_id, e.actor))
            .collect()
    }

    #[test]
    fn closes_any_agent_for_an_agent_itself_included_and_records_who_closed_it() {
        use crate::testing::stub_harness::{StubHarness, pull};
        let f = crate::testing::agents::stubbed(&StubHarness::new(pull()));
        let [own, humans, by_human] = ["k-1", "k-2", "k-3"].map(|key| f.launched_by(None, key));
        let anothers = f.launched_by(Some(&humans), "k-4");
        let caller = f.launched_by(Some(&own), "k-5");
        let close = |by, agent| commanded(&f, by, agent, "close", &json!({})).0;
        let mut answered = vec![close(None, &by_human)];
        let mut who = vec![(by_human.to_string(), "user".to_owned())];
        for agent in [&anothers, &humans, &own, &caller] {
            answered.push(close(Some(&caller), agent));
            who.push((agent.to_string(), caller.to_string()));
        }
        assert_eq!(
            (
                answered,
                closers(&f, "agent.closing"),
                closers(&f, "agent.closed")
            ),
            (vec![200; 5], who.clone(), who)
        );
    }

    /// The kinds of the events recorded as `by`'s, oldest first.
    fn done_by(f: &crate::testing::agents::Fixture, by: &AgentId) -> Vec<String> {
        let reader = f.store.reader().unwrap();
        let events = reader.reads().events(0, 1000).unwrap();
        let theirs = events.into_iter().filter(|e| e.actor == by.as_str());
        theirs.map(|e| e.kind).collect()
    }

    #[test]
    fn starts_a_lost_agent_again_for_any_agent_recording_who_asked_and_whose_start_failed() {
        use crate::testing::stub_harness::{StubHarness, pull};
        let asked = |refused: Option<crate::terminals::TerminalError>| {
            let stub = StubHarness::new(pull()).resuming();
            let (f, agent, generation) = crate::testing::agents::lost(&stub);
            let by = f.launched_by(None, "k-9");
            f.fake().set(|state| state.creates_refused = refused);
            let at = json!({ "generation": generation });
            let (status, _) = commanded(&f, Some(&by), &agent, "relaunch", &at);
            (status == 200, done_by(&f, &by))
        };
        assert_eq!(
            [asked(None), asked(Some(crate::terminals::fake::refused())),],
            [
                (true, "agent.relaunched"),
                (false, "agent.relaunch_rejected")
            ]
            .map(|(ok, then)| (
                ok,
                vec!["agent.relaunch_requested".to_owned(), then.to_owned()]
            ))
        );
    }

    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn starts_an_exited_agent_again_and_signals_it_for_any_agent_recording_who_asked() {
        bazhen_test_signal::require_sandbox().unwrap();
        let stub =
            crate::testing::stub_harness::StubHarness::new(crate::testing::stub_harness::pull())
                .resuming();
        let (f, agent, generation) = crate::testing::agents::exited(&stub);
        let by = f.launched_by(None, "k-9");
        let ask = |command, extra| commanded(&f, Some(&by), &agent, command, &extra).0;
        let answered = [
            ask("respawn", json!({ "generation": generation })),
            ask(
                "signal",
                json!({ "generation": generation + 1, "signal": "SIGINT" }),
            ),
        ];
        assert_eq!(
            (answered, done_by(&f, &by)),
            (
                [200, 200],
                [
                    "agent.respawn_requested",
                    "agent.respawned",
                    "agent.signalled"
                ]
                .map(str::to_owned)
                .to_vec()
            )
        );
    }

    #[test]
    fn refuses_an_agents_close_that_carries_any_option() {
        use crate::testing::stub_harness::{StubHarness, pull};
        let f = crate::testing::agents::stubbed(&StubHarness::new(pull()));
        let launcher = f.launched_by(None, "k-1");
        let agent = f.launched_by(Some(&launcher), "k-2");
        let options = [
            json!({ "force": true }),
            json!({ "confirmBusy": true }),
            json!({ "confirmedBusy": [] }),
            json!({ "keepShells": [] }),
        ];
        let answers = options
            .each_ref()
            .map(|option| commanded(&f, Some(&launcher), &agent, "close", option));
        let refusal = (
            403,
            refused(
                "forbidden",
                "an agent's close takes no options: forcing it, and what becomes of the shells \
                 beside the agent, are the human's",
            ),
        );
        assert_eq!(answers, options.map(|_| refusal.clone()));
        assert_eq!(closers(&f, "agent.closing"), []);
    }

    #[test]
    fn refuses_an_agents_close_while_a_program_runs_in_a_shell_beside_the_agent() {
        use crate::testing::stub_harness::{StubHarness, pull};
        let f = crate::testing::agents::stubbed(&StubHarness::new(pull()));
        let launcher = f.launched_by(None, "k-1");
        let agent = f.launched_by(Some(&launcher), "k-2");
        let shells = f.shells();
        let shell = crate::testing::runtime()
            .block_on(shells.open(&crate::testing::shells::beside("s-1", &agent), None))
            .unwrap()
            .terminal_id;
        f.fake().run_in_foreground(shell.as_str(), "vim");
        let (status, body) = commanded(&f, Some(&launcher), &agent, "close", &json!({}));
        assert_eq!(
            (status, &body["error"], &body["message"]),
            (
                409,
                &json!("conflict"),
                &json!(format!(
                    "vim runs in agent {agent}'s shells, which only the human may end: ask them \
                     to close the agent"
                ))
            )
        );
        assert_eq!(closers(&f, "agent.closing"), []);
    }

    #[test]
    fn sends_an_agent_to_the_human_where_nothing_shows_what_it_closes_has_ended() {
        use crate::terminals::TerminalError;
        use crate::testing::stub_harness::{StubHarness, pull};
        let f = crate::testing::agents::stubbed(&StubHarness::new(pull()));
        let launcher = f.launched_by(None, "k-1");
        let agents = ["k-2", "k-3", "k-4"].map(|key| f.launched_by(Some(&launcher), key));
        let close = |agent| commanded(&f, Some(&launcher), agent, "close", &json!({}));
        let unconfirmed = || Some(TerminalError::Unconfirmed("no answer".to_owned()));
        let [lost, unservable, beside_lost] = &agents;

        f.fake().set(|state| state.closes_refused = unconfirmed());
        let first = close(lost);
        f.fake().set(|state| {
            state.closes_refused = Some(TerminalError::Unservable {
                protocol: vec!["0".to_owned()],
                holder_pid: Some(4321),
            });
        });
        let second = close(unservable);
        crate::testing::runtime()
            .block_on(
                f.shells()
                    .open(&crate::testing::shells::beside("s-1", beside_lost), None),
            )
            .unwrap();
        f.fake().set(|state| {
            state.closes_refused = None;
            state.reads_refused = unconfirmed();
        });
        let third = close(beside_lost);

        let stays = |agent: &AgentId| {
            let message = format!(
                "agent {agent} stays closing, and nothing shows yet that all it runs has ended. \
                 Bazhen finishes the close by itself once the terminal answers. If it stays so, \
                 only the human can settle it: ask them."
            );
            (409, stands("server_unconfirmed", &message))
        };
        // Refused before anything was recorded, as its shell can't be read.
        let nothing_done = refused(
            "server_unconfirmed",
            &format!(
                "nothing shows that all agent {beside_lost} runs has ended, which only the human \
                 can settle: ask them to close the agent"
            ),
        );
        assert_eq!(
            [first, second, third],
            [stays(lost), stays(unservable), (409, nothing_done)]
        );
    }

    /// What a close that stands is answered with, saying `message`.
    fn stands(error: &str, message: &str) -> Value {
        let closing = "Bazhen finishes the close by itself once the terminal answers.";
        json!({ "error": error, "message": message, "closing": closing })
    }

    #[test]
    fn says_an_agents_close_it_couldnt_finish_stands_and_the_watch_finishes_it() {
        use crate::testing::stub_harness::{StubHarness, pull};
        let f = crate::testing::agents::stubbed(&StubHarness::new(pull()));
        let agent = f.launched_by(None, "k-1");
        f.fake().set(|state| state.fail_closes = true);
        let answered = commanded(&f, None, &agent, "close", &json!({}));
        let tick = || {
            crate::testing::runtime().block_on(f.agents.tick());
            closers(&f, "agent.closed").len()
        };
        let still = tick();
        f.fake().set(|state| state.fail_closes = false);
        assert_eq!(
            (answered, still, tick()),
            (
                (
                    503,
                    stands(
                        "unavailable",
                        &format!(
                            "could not reach the environment running agent {agent}: the fake is \
                             unreachable. It stays closing. Bazhen finishes the close by itself \
                             once the terminal answers."
                        )
                    )
                ),
                0,
                1
            )
        );
    }

    #[test]
    fn says_a_shells_close_it_couldnt_finish_stands_and_a_later_tick_finishes_it() {
        use bazhen_protocol::shells::TerminalState;
        let h = crate::testing::shells::setup(100);
        let id = crate::testing::runtime().block_on(h.open("o")).unwrap();
        let mut shared = Shared::new("f".repeat(64).as_str(), Stop::default(), h.store.clone());
        shared.shells = Some(Arc::clone(&h.shells));
        h.fake.set(|state| state.fail_closes = true);
        let body = json!({ "idempotencyKey": "c-1", "generation": 0 });
        let answered = send(
            socket_router(shared),
            post(&format!("/v1/shells/{id}/close"), &[], &body),
        );
        let tick = || {
            crate::testing::runtime().block_on(h.shells.reconcile_again());
            h.state_of(&id)
        };
        let still = tick();
        h.fake.set(|state| state.fail_closes = false);
        assert_eq!(
            (answered, still, tick()),
            (
                (
                    503,
                    stands(
                        "unavailable",
                        &format!(
                            "could not reach the environment running shell {id}: the fake is \
                             unreachable. It stays closing. Bazhen finishes the close by itself \
                             once the terminal answers."
                        )
                    )
                ),
                Some(TerminalState::Closing),
                Some(TerminalState::Closed)
            )
        );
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
            crate::testing::agents::exited(&StubHarness::new(pull()).resuming());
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
        let (f, agent, generation) = crate::testing::agents::lost(&StubHarness::new(pull()));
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
        let (f, agent, generation) = crate::testing::agents::exited(&StubHarness::new(pull()));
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
        crate::testing::agents::Fixture,
        bazhen_protocol::ids::AgentId,
        bazhen_protocol::ids::AgentId,
        u64,
    ) {
        use crate::testing::stub_harness::{StubHarness, pull};
        let stub = StubHarness::new(pull()).resuming();
        let stub = if alone { stub.held_alone() } else { stub };
        let (f, agent, generation) = crate::testing::agents::exited(&stub);
        let other = crate::testing::runtime()
            .block_on(f.launch(crate::testing::agents::request("k-2")))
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

    /// The web port's router, as a browser yet to pair asks it.
    fn unpaired_http() -> Router {
        crate::testing::on_an_empty_store(|writer| {
            let shared = Shared::new("f".repeat(64).as_str(), Stop::default(), writer);
            http_router(&shared, guard::allowlists(7900, &[], &[]))
        })
    }

    /// The web port's router, as a paired browser asks it.
    fn http() -> Router {
        crate::testing::on_an_empty_store(|writer| {
            let shared = Shared::new("f".repeat(64).as_str(), Stop::default(), writer);
            crate::testing::let_in(shared, |shared| {
                http_router(&shared, guard::allowlists(7900, &[], &[]))
            })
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
            .map(crate::testing::Runtime::from)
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
        let router = socket_router(Shared::new(
            "f".repeat(64).as_str(),
            Stop::default(),
            writer,
        ));
        (dir, path, router, thread)
    }

    #[test]
    fn the_socket_answers_health_with_the_protocol_it_speaks() {
        let (_dir, path, router, thread) = on_a_store_in_data();
        let answered = send(router, request("GET", "/v1/health", &[]));
        thread.finish();
        let store = bazhen_store::Store::open(&path).unwrap();
        assert_eq!(
            answered,
            (
                200,
                json!({
                    "status": "ok",
                    "appVersion": env!("CARGO_PKG_VERSION"),
                    "protocolId": "f".repeat(64),
                    "v": REMOTE_VERSION,
                    "runtimes": [],
                    "daemonId": store.host_id().unwrap(),
                })
            )
        );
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
                "/pass/desktop",
                "/pass/computer",
                "/computers/line",
                "/hooks",
                "/hooks/ack",
                "/shells/{id}/report",
                "/shells/{id}/prompt",
                "/shells/{id}/decline",
                "/daemon/doctor",
                "/daemon/env",
                "/daemon/started",
                "/daemon/stop",
                "/config/apply",
            ]
        );
        assert_eq!(
            reaching(Reach::HttpOnly),
            [
                "/pairing",
                "/pass/challenge",
                "/pass",
                "/plugins/{name}/offer",
                "/plugins/{name}/confirm",
                "/plugins/{name}/stop",
                "/approver/try",
                "/computer/name",
                "/computers/{id}/connect",
                "/computers/{id}/change",
                "/computers/{id}/disconnect",
                "/computers/{id}/retry",
                "/updates/look",
                "/updates/close",
                "/updates/restart",
                "/config/reload",
                "/daemon/env/ask",
            ]
        );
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
    fn answers_no_key_bindings_for_a_daemon_given_none() {
        let empty = (200, json!({ "app": [], "terminal": [], "problems": [] }));
        let socket = send(socket_router(shared()), request("GET", "/v1/keys", &[]));
        assert!(
            serde_json::from_value::<KeysResponse>(socket.1.clone()).is_ok(),
            "{socket:?}"
        );
        assert_eq!(socket, empty);
        let loopback = send(http(), request("GET", "/v1/keys", &[("host", HOST)]));
        assert_eq!(loopback, empty);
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
        let allow = guard::allowlists(7900, &[], &[]);
        let router = crate::testing::on_an_empty_store(|writer| {
            let shared = Shared::new("f".repeat(64).as_str(), stop.clone(), writer);
            crate::testing::let_in(shared, |shared| http_router(&shared, allow))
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
            .map(crate::testing::Runtime::from)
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

    /// An upgrade to a route that doesn't upgrade is refused 404 alone, on either listener, for a
    /// route of any method; the same request that doesn't upgrade is served as it was.
    #[test]
    fn refuses_an_upgrade_to_a_route_that_doesnt_upgrade_with_404_alone() {
        let on = [("host", HOST), UPGRADE, CONNECTION];
        let socket = || socket_router(shared());
        assert_eq!(
            [
                answer(http(), request("GET", "/v1/health", &on)),
                answer(http(), request("GET", "/v1/state", &on)),
                answer(http(), request("POST", "/v1/tasks", &on)),
                answer(
                    socket(),
                    request("GET", "/v1/health", &[UPGRADE, CONNECTION])
                ),
                answer(
                    socket(),
                    request("GET", "/v1/state", &[UPGRADE, CONNECTION])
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
                answer(http(), request("GET", "/v1/health", &[("host", HOST)])).0,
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
                    http(),
                    request(
                        "GET",
                        "/v1/health",
                        &[("host", "evil.example"), UPGRADE, CONNECTION]
                    )
                ),
                answer(
                    unpaired_http(),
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
        let said = refused("forbidden", "the caller's process can't be read for sure").to_string();
        let unread = "the store can't be read, so the caller can't be told apart from an agent; \
                      restart the daemon";
        let token = ("bazhen-agent-token", "t");
        assert_eq!(
            [
                answer(
                    socket_router(shared()),
                    request("GET", "/v1/events", &[token, UPGRADE, CONNECTION])
                ),
                answer(
                    socket_router(shared()),
                    request("GET", "/v1/events", &[token])
                ),
            ],
            [
                (403, Some("close".to_owned()), said),
                (503, None, refused("unavailable", unread).to_string()),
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
                answer(http(), request("GET", "/v1/health", &evil)),
                answer(
                    unpaired_http(),
                    request("GET", "/v1/health", &[("host", HOST), UPGRADE])
                ),
                answer(
                    http(),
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
                    unpaired_http(),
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
                send(http(), request("GET", "/v1/health", &elsewhere)),
                send(http(), request("GET", "/v1/health", &[])),
                send(http(), request("POST", "/v1/health", &evil)),
            ],
            [
                (421, refused("host_not_allowed", "evil.example")),
                (421, refused("host_not_allowed", "")),
                (403, refused("origin_not_allowed", "https://evil.example")),
            ]
        );
        assert_eq!(
            [
                answer(http(), request("GET", "/v1/health", &elsewhere)).1,
                answer(http(), request("POST", "/v1/health", &evil)).1,
            ],
            [None, None]
        );
        assert_eq!(
            [
                answer(
                    http(),
                    request("GET", "/v1/events", &[elsewhere[0], UPGRADE, CONNECTION])
                ),
                answer(http(), request("GET", "/v1/events", &[UPGRADE, CONNECTION])),
                answer(
                    http(),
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

    /// Where pairing is required, an upgrade with no device's pass is told 401 alone, and the
    /// same request that doesn't upgrade is still told to pair.
    #[test]
    fn refuses_an_unpaired_upgrade_with_401_alone_and_tells_a_request_to_pair() {
        assert_eq!(
            answer(
                unpaired_http(),
                request("GET", "/v1/events", &[("host", HOST), UPGRADE, CONNECTION])
            ),
            bare(401)
        );
        assert_eq!(
            answer(
                unpaired_http(),
                request("GET", "/v1/events", &[("host", HOST)])
            ),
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
                    http(),
                    request("GET", "/v1/nowhere", &[("host", HOST), UPGRADE, CONNECTION])
                ),
                answer(
                    http(),
                    request("GET", "/v1/", &[("host", HOST), UPGRADE, CONNECTION])
                ),
                answer(
                    http(),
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
                answer(http(), request("GET", "/v1/nowhere", &[("host", HOST)])),
                answer(http(), request("GET", "/v1/", &[("host", HOST)])),
                answer(http(), request("GET", "/v1/tasks", &[("host", HOST)])),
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
                send(http(), request("GET", "/v1/health", &evil)).0,
                send(unpaired_http(), request("GET", "/v1/health", &evil)).0,
            ],
            [200, 401]
        );
    }

    /// An API request with no device's pass is refused, but the one that pairs a device, which the
    /// gate lets by to be read.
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
                send(
                    unpaired_http(),
                    request("GET", "/v1/health", &[("host", HOST)])
                ),
                send(unpaired_http(), request("GET", "/v1/health", &own)),
                send(unpaired_http(), request("GET", "/v1/pairing", &own)),
                send(unpaired_http(), request("GET", "/v1/health", &forwarded)),
                send(unpaired_http(), request("GET", "/v1/health", &proxied)),
                send(unpaired_http(), request("POST", "/v1/pairing", &own)),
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
    /// so neither a line a client sends ahead of a proxy's nor a byte the client picks hides a Host
    /// or an Origin.
    #[test]
    fn reads_every_line_of_a_header_and_every_byte_of_it_as_node_does() {
        let host: (&str, &[u8]) = ("host", HOST.as_bytes());
        assert_eq!(
            [
                send(
                    http(),
                    raw_request("POST", &[host, ("origin", b"http://evil\xe9")])
                ),
                send(
                    http(),
                    raw_request("GET", &[host, ("host", b"evil.example")])
                ),
            ],
            [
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
        let get = |path: &str| send(unpaired_http(), request("GET", path, &[("host", HOST)]));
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
            send(unpaired_http(), request("GET", "/", &[("host", HOST)])).0,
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
        let allow = guard::allowlists(7900, &[], &[]);
        let http = crate::testing::let_in(shared.clone(), |shared| http_router(&shared, allow));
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
    fn pins_an_agent_for_the_human_on_either_listener_by_its_id_or_its_name() {
        let (socket, http, path, _finish) = over_two_agents();
        let ask = |key: &str, pinned: bool| json!({ "idempotencyKey": key, "pinned": pinned });
        let by_id = send(
            socket,
            post(&format!("/v1/agents/{LEAD}/pin"), &[], &ask("a", true)),
        );
        let by_name = send(
            http,
            post(
                "/v1/agents/LEAD/pin",
                &[LOCAL[0], LOCAL[1]],
                &ask("b", false),
            ),
        );
        let store = bazhen_store::Store::open(&path).unwrap();
        let events = store.reads().events(0, 100).unwrap();
        let recorded: Vec<(u64, &str, &str)> = events
            .iter()
            .filter(|e| e.entity_id == LEAD)
            .map(|e| (e.id, e.kind.as_str(), e.actor.as_str()))
            .collect();
        let [pinned, unpinned] = [&by_id, &by_name].map(|(_, body)| body["eventIds"][0].as_u64());
        assert_eq!([by_id.0, by_name.0], [200, 200], "{by_id:?} {by_name:?}");
        assert_eq!(
            recorded,
            [
                (pinned.unwrap(), "agent.pinned", "user"),
                (unpinned.unwrap(), "agent.unpinned", "user"),
            ]
        );
    }

    #[test]
    fn answers_a_pin_with_the_protocols_error_for_each_way_it_fails() {
        use crate::testing::stub_harness::{StubHarness, pull};
        let f = crate::testing::agents::stubbed(&StubHarness::new(pull()));
        let [one, other] = ["k-1", "k-2"].map(|key| f.launched_by(None, key));
        let pin = |by: Option<&AgentId>, agent: &AgentId, extra: Value| {
            let (status, body) = commanded(&f, by, agent, "pin", &extra);
            (status, body["error"].clone(), body["message"].clone())
        };
        let gone = AgentId::parse("agent_01900000000070008000000000000009").unwrap();
        let reused = json!({ "pinned": true, "idempotencyKey": "k" });
        assert_eq!(pin(Some(&one), &other, reused.clone()).0, 200);
        let closed = commanded(&f, None, &other, "close", &json!({}));
        assert_eq!(closed.0, 200, "{closed:?}");
        assert_eq!(
            [
                pin(None, &gone, json!({ "pinned": true })),
                pin(None, &one, reused),
                pin(None, &other, json!({ "pinned": true })),
            ],
            [
                (404, json!("not_found"), json!(format!("no agent {gone}"))),
                (
                    409,
                    json!("conflict"),
                    json!("idempotency key k was first used for a different request")
                ),
                (
                    409,
                    json!("conflict"),
                    json!(format!(
                        "agent {other} is closed; only an agent not ended can be pinned"
                    ))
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
                send(router(), request("GET", "/v1/keys", &presenting)),
                (
                    403,
                    refused(
                        "forbidden",
                        &format!("an agent can't read the human's key bindings: {reason}")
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
    /// A Claude Code agent on the session `session-1`, and the daemon that serves it.
    struct Claude {
        f: crate::testing::agents::Fixture,
        shared: Shared,
        agent: AgentId,
    }

    impl Claude {
        fn launched() -> Self {
            use crate::testing::agents::{Setup, request, setup_with};
            let f = setup_with(Setup {
                harnesses: crate::testing::stub_harness::production_with_cli_for_test(),
                ..Setup::default()
            });
            let agent = crate::testing::runtime()
                .block_on(f.launch(request("k-1")))
                .unwrap();
            let shared = Shared::new(&"f".repeat(64), Stop::default(), f.store.clone())
                .with_hooks(Arc::clone(f.agents.hooks()))
                .with_agents(Arc::clone(&f.agents));
            Self {
                f,
                shared,
                agent: agent.agent_id,
            }
        }

        /// `body` posted to `path` over the socket, the agent's token beside it.
        async fn post(&self, path: &str, body: &Value) -> Response {
            let request = Request::post(path)
                .header("content-type", "application/json")
                .header("bazhen-agent-token", self.f.token_of(&self.agent))
                .body(Body::from(body.to_string()))
                .unwrap();
            let router = socket_router(self.shared.clone());
            router.oneshot(request).await.unwrap()
        }

        /// The body of the hook `event` with `payload`, from the agent's TUI.
        fn hook(&self, event: &str, payload: &Value) -> Value {
            json!({
                "protocolVersion": bazhen_protocol::mail::HOOK_PROTOCOL_VERSION,
                "agentId": self.agent.as_str(), "event": event, "pid": 77,
                "ppid": crate::terminals::fake::FIRST_CHILD_PID, "payload": payload,
            })
        }
    }

    async fn text_of(response: Response) -> String {
        let body = axum::body::to_bytes(response.into_body(), 1 << 20).await;
        String::from_utf8(body.unwrap().to_vec()).unwrap()
    }

    /// A hook past axum's default body limit, as the agent's token alone presents it: the hook
    /// routes have no limit, and what the agent did is recorded.
    #[test]
    fn ingests_a_hook_past_axums_default_body_limit_as_the_typescript_daemon_does() {
        let claude = Claude::launched();
        // A `PostToolUse` for an edit carries the whole file it wrote.
        let file = "x".repeat(3 << 20);
        let hook = claude.hook(
            "PostToolUse",
            &json!({
                "hook_event_name": "PostToolUse", "session_id": "session-1",
                "tool_use_id": "toolu_1", "prompt_id": "prompt-1", "tool_name": "Write",
                "tool_input": { "content": file }, "tool_response": { "type": "create" },
            }),
        );
        let hooked = crate::testing::runtime().block_on(claude.post("/v1/hooks", &hook));
        let doing = claude.f.last_of("agent.activity");
        let doing = doing.map(|doing| json!([doing["value"], doing["source"]]));
        assert_eq!(
            (hooked.status().as_u16(), doing),
            (200, Some(json!(["working", "native"])))
        );
    }

    /// An ack of no offers changes nothing a test can read, so this proves only that its body is
    /// taken and answered, not that it is acted on.
    #[test]
    fn answers_an_ack_past_axums_default_body_limit() {
        let claude = Claude::launched();
        let pad = "x".repeat(3 << 20);
        let ack = json!({ "agentId": claude.agent.as_str(), "offered": [], "pad": pad });
        let answer = crate::testing::runtime().block_on(async {
            let acked = claude.post("/v1/hooks/ack", &ack).await;
            (acked.status().as_u16(), text_of(acked).await)
        });
        assert_eq!(answer, (200, "{}".to_owned()));
    }

    #[test]
    fn refuses_an_agents_answer_over_http_and_keeps_its_hook_held_for_the_humans() {
        let claude = Claude::launched();
        let hook = claude.hook(
            "PermissionRequest",
            &json!({
                "hook_event_name": "PermissionRequest", "session_id": "session-1",
                "tool_name": "Bash", "tool_input": { "command": "ls" },
            }),
        );
        let held = || {
            let reader = claude.shared.store.reader().unwrap();
            let open = reader
                .reads()
                .open_attention(claude.agent.as_str())
                .unwrap();
            let approvals = &claude.shared.hooks.approvals;
            let held = open.into_iter().map(|item| item.id);
            held.filter(|id| approvals.held(id)).collect::<Vec<_>>()
        };
        let answers = async {
            while held().is_empty() {
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
            let asked = held();
            let path = format!("/v1/attention/{}/answer", asked[0]);
            let allow = |key: &str| {
                let body = json!({ "idempotencyKey": key, "decision": "allow" }).to_string();
                Request::post(path.as_str())
                    .header("host", "127.0.0.1:7900")
                    .header("content-type", "application/json")
                    .body(Body::from(body))
                    .unwrap()
            };
            let http = http_router(&claude.shared, crate::guard::allowlists(7900, &[], &[]));
            let by_agent = http.oneshot(allow("k")).await.unwrap().status().as_u16();
            let kept = held() == asked;
            let socket = socket_router(claude.shared.clone());
            let by_human = socket.oneshot(allow("k2")).await.unwrap().status().as_u16();
            (by_agent, kept, by_human)
        };
        let (answered, hooked) =
            crate::testing::runtime().block_on(crate::testing::bounded(async {
                let (hooked, answered) = tokio::join!(claude.post("/v1/hooks", &hook), answers);
                (answered, text_of(hooked).await)
            }));
        let told: Value = serde_json::from_str(&hooked).unwrap();
        assert_eq!(
            (
                answered,
                &told["hookSpecificOutput"]["decision"]["behavior"]
            ),
            ((401, true, 200), &json!("allow"))
        );
    }
}
