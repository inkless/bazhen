//! Where code outside the core joins the daemon. A layer is a value its binary hands to
//! [`run`](crate::run): the tables it owns and the migrations that make them, its routes, and what
//! it starts beside the daemon. It reaches the store only through its handles, whose SQL touches
//! only what it owns, and the core's typed reads: [`RouteCore`] for its routes, which writes only
//! as [`ActingCore`], for the caller the guard found, and [`WorkCore`] for what it starts, which
//! writes for the system. Only the daemon makes either, or a [`Caller`], so a layer can't say who
//! what it writes came from. The core reads each layer once, at start-up, and
//! refuses to start when the store refuses its layers as clashing, or a layer's routes would take
//! a path the core or another layer serves. A layer never holds the store, its `Writer` or a
//! connection.

use std::any::Any;
use std::ops::Deref;
use std::panic::{AssertUnwindSafe, catch_unwind};

use axum::Router;
pub use bazhen_store::{Actor, AppendError, EventKind, LayerEvent};
use bazhen_store::{Gated, Migration, Owner, Segment};
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;

pub use crate::callers::Caller;
pub use crate::routes::fail;
pub use crate::routes::path_id::PathId;
use crate::routes::{Gate, Shared, Stop, http_router_with, socket_router_with};
use crate::writer::Writer;

/// What a layer brings to the daemon.
#[derive(Debug, Clone, Copy)]
pub struct Layer {
    pub name: &'static str,
    /// The tables, views and triggers it made or adopted: its SQL may touch these alone.
    pub owns: &'static [&'static str],
    /// Its migrations, run after the core's in their order. A shipped one never changes.
    pub migrations: &'static [Migration],
    /// The event types it appends, through [`LayerTx::append`]: named as no core type and no other
    /// layer's is, or the daemon refuses to start. A frame of one keeps only the keys it streams.
    pub events: &'static [EventKind],
    /// Its routes, given the handle each request's caller acts through.
    pub routes: fn(RouteCore) -> Routes,
    /// Starts what it runs beside the daemon, on `TaskTracker`, which the daemon waits on as it
    /// stops, once the token is cancelled.
    pub start: fn(WorkCore, CancellationToken, &TaskTracker),
}

impl Layer {
    /// A layer named `name` that brings nothing yet.
    #[must_use]
    pub const fn named(name: &'static str) -> Self {
        Self {
            name,
            owns: &[],
            migrations: &[],
            events: &[],
            routes: |_| Routes::default(),
            start: |_, _, _| {},
        }
    }

    pub(crate) const fn segment(&self) -> Segment {
        Segment {
            name: self.name,
            owns: self.owns,
            migrations: self.migrations,
            events: self.events,
        }
    }
}

/// A layer's routes, their paths under `/v1`: those on the socket and loopback HTTP alike, and
/// those on the socket alone. The core's caller guard is on each, so an agent reaches none of them,
/// and a caller is the human's or refused.
#[derive(Debug, Default, Clone)]
pub struct Routes {
    pub both: Router,
    pub socket_only: Router,
}

/// What every handle of a layer's holds: the store, and what the layer owns there.
#[derive(Debug, Clone)]
struct Handle {
    store: Writer,
    owner: Owner,
}

/// A layer's routes' handle on the daemon's store: it reads, and writes only once
/// [`RouteCore::acting_for`] names the request's caller, so what a route writes is the caller's.
#[derive(Debug, Clone)]
pub struct RouteCore(Handle);

/// A handle writing for the human, whose request the caller guard let through.
#[derive(Debug, Clone)]
pub struct ActingCore(Handle);

/// The handle of what a layer starts beside the daemon, which writes for the system.
#[derive(Debug, Clone)]
pub struct WorkCore(Handle);

/// An agent called a layer's route: none may write through one yet, and an event has no actor
/// to name an agent by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("an agent can't act through a layer's route")]
pub struct AgentCaller;

/// The daemon's store has closed, as it does when the daemon stops, or a read panicked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("the daemon's store isn't open")]
pub struct Unavailable;

impl Handle {
    async fn write<T, E>(
        &self,
        actor: Actor,
        job: impl FnOnce(&LayerTx<'_>) -> Result<T, E> + Send + 'static,
    ) -> Result<Result<T, E>, Unavailable>
    where
        T: Send + 'static,
        E: From<rusqlite::Error> + Send + 'static,
    {
        let owner = self.owner;
        self.store
            .run(move |store| {
                store.write(|w| {
                    job(&LayerTx {
                        gated: w.gated(owner),
                        writer: w,
                        owner,
                        actor,
                    })
                })
            })
            .await
            .map_err(|_| Unavailable)
    }

    async fn reading<T: Send + 'static>(
        &self,
        job: impl FnOnce(&Gated<'_>) -> rusqlite::Result<T> + Send + 'static,
    ) -> Result<rusqlite::Result<T>, Unavailable> {
        let (store, owner) = (self.store.clone(), self.owner);
        tokio::task::spawn_blocking(move || job(&store.reader()?.gated(owner)))
            .await
            .map_err(|_| Unavailable)
    }

    fn committed(&self) -> watch::Receiver<u64> {
        self.store.committed()
    }
}

impl RouteCore {
    pub(crate) const fn new(store: Writer, owner: Owner) -> Self {
        Self(Handle { store, owner })
    }

    /// A handle writing for `caller`, the request's as the caller guard found it: the human.
    ///
    /// # Errors
    ///
    /// [`AgentCaller`], for an agent's call.
    pub fn acting_for(&self, caller: &Caller) -> Result<ActingCore, AgentCaller> {
        match caller.agent() {
            None => Ok(ActingCore(self.0.clone())),
            Some(_) => Err(AgentCaller),
        }
    }

    /// Runs `job` on a read-only connection of its own, off the async threads.
    ///
    /// # Errors
    ///
    /// [`Unavailable`]; otherwise what `job` answered, or `SQLite`'s opening the connection.
    pub async fn read<T: Send + 'static>(
        &self,
        job: impl FnOnce(&Gated<'_>) -> rusqlite::Result<T> + Send + 'static,
    ) -> Result<rusqlite::Result<T>, Unavailable> {
        self.0.reading(job).await
    }

    /// The id of the newest event committed, changing as each commit adds one.
    #[must_use]
    pub fn committed(&self) -> watch::Receiver<u64> {
        self.0.committed()
    }
}

impl ActingCore {
    /// Runs `job` in one write transaction on the writer's thread, committed only when it answers
    /// `Ok`. What it appends came from the human.
    ///
    /// # Errors
    ///
    /// [`Unavailable`]; otherwise what `job` answered.
    pub async fn write<T, E>(
        &self,
        job: impl FnOnce(&LayerTx<'_>) -> Result<T, E> + Send + 'static,
    ) -> Result<Result<T, E>, Unavailable>
    where
        T: Send + 'static,
        E: From<rusqlite::Error> + Send + 'static,
    {
        self.0.write(Actor::User, job).await
    }

    /// Runs `job` on a read-only connection of its own, off the async threads.
    ///
    /// # Errors
    ///
    /// [`Unavailable`]; otherwise what `job` answered, or `SQLite`'s opening the connection.
    pub async fn read<T: Send + 'static>(
        &self,
        job: impl FnOnce(&Gated<'_>) -> rusqlite::Result<T> + Send + 'static,
    ) -> Result<rusqlite::Result<T>, Unavailable> {
        self.0.reading(job).await
    }

    /// The id of the newest event committed, changing as each commit adds one.
    #[must_use]
    pub fn committed(&self) -> watch::Receiver<u64> {
        self.0.committed()
    }
}

impl WorkCore {
    pub(crate) const fn new(store: Writer, owner: Owner) -> Self {
        Self(Handle { store, owner })
    }

    /// Runs `job` in one write transaction on the writer's thread, committed only when it answers
    /// `Ok`. What it appends came from the system.
    ///
    /// # Errors
    ///
    /// [`Unavailable`]; otherwise what `job` answered.
    pub async fn write<T, E>(
        &self,
        job: impl FnOnce(&LayerTx<'_>) -> Result<T, E> + Send + 'static,
    ) -> Result<Result<T, E>, Unavailable>
    where
        T: Send + 'static,
        E: From<rusqlite::Error> + Send + 'static,
    {
        self.0.write(Actor::System, job).await
    }

    /// Runs `job` on a read-only connection of its own, off the async threads.
    ///
    /// # Errors
    ///
    /// [`Unavailable`]; otherwise what `job` answered, or `SQLite`'s opening the connection.
    pub async fn read<T: Send + 'static>(
        &self,
        job: impl FnOnce(&Gated<'_>) -> rusqlite::Result<T> + Send + 'static,
    ) -> Result<rusqlite::Result<T>, Unavailable> {
        self.0.reading(job).await
    }

    /// The id of the newest event committed, changing as each commit adds one.
    #[must_use]
    pub fn committed(&self) -> watch::Receiver<u64> {
        self.0.committed()
    }
}

/// A layer's write transaction: its own SQL, and the core's typed reads.
#[derive(Debug)]
pub struct LayerTx<'a> {
    gated: Gated<'a>,
    writer: &'a bazhen_store::Writer<'a>,
    owner: Owner,
    actor: Actor,
}

impl LayerTx<'_> {
    /// Appends `event`, of a type the layer appends, in this transaction, from the human or the
    /// system as its handle writes for, answering its id. Once it commits, the event stream sends
    /// it, its payload cut to the keys its type streams.
    ///
    /// # Errors
    ///
    /// [`AppendError`]: refused for a type the layer doesn't append.
    pub fn append(&self, event: &LayerEvent) -> Result<u64, AppendError> {
        self.writer.append_layer(self.owner, self.actor, event)
    }
}

impl<'a> Deref for LayerTx<'a> {
    type Target = Gated<'a>;

    fn deref(&self) -> &Gated<'a> {
        &self.gated
    }
}

/// Each of `layers`, with what it owns in the store.
///
/// # Errors
///
/// A line naming a layer the store didn't open with, which owns nothing there.
fn owners<'l>(store: &Writer, layers: &'l [Layer]) -> Result<Vec<(&'l Layer, Owner)>, String> {
    layers
        .iter()
        .map(|layer| match store.owner(layer.name) {
            Some(owner) => Ok((layer, owner)),
            None => Err(format!(
                "layer {} isn't one its store opened with",
                layer.name
            )),
        })
        .collect()
}

/// What axum said as it refused to merge routes, when it said it in a string.
fn said(refusal: &(dyn Any + Send)) -> &str {
    refusal
        .downcast_ref::<String>()
        .map(String::as_str)
        .or_else(|| refusal.downcast_ref::<&str>().copied())
        .unwrap_or("routes that overlap")
}

/// Whether `routes` join both of the core's routers. axum panics at a path served twice and at a
/// second fallback; its panic is caught here, said in the line it returns, so a layer's routes
/// refuse the daemon's start instead of ending it.
fn joining(store: &Writer, routes: &Routes) -> Result<(), String> {
    let shared = Shared::new("", Stop::default(), store.clone());
    let gate = Gate {
        allow: crate::guard::allowlists(0, None, &[]),
        pairing_required: false,
    };
    let (socket, http) = (routes.clone(), routes.both.clone());
    catch_unwind(AssertUnwindSafe(move || {
        drop(socket_router_with(shared.clone(), socket));
        drop(http_router_with(shared, gate, http));
    }))
    .map_err(|refusal| said(refusal.as_ref()).to_owned())
}

/// Each layer's routes, each layer given a handle of its own, joined, in `layers`' order.
///
/// # Errors
///
/// A line naming the first layer the store didn't open with, or whose routes take a path the core
/// or an earlier layer serves, or bring a fallback of their own.
pub(crate) fn routes(store: &Writer, layers: &[Layer]) -> Result<Routes, String> {
    let mut all = Routes::default();
    for (layer, owner) in owners(store, layers)? {
        let core = RouteCore::new(store.clone(), owner);
        let own = catch_unwind(AssertUnwindSafe(|| (layer.routes)(core))).map_err(|refusal| {
            format!(
                "layer {}'s routes can't be built: {}",
                layer.name,
                said(refusal.as_ref())
            )
        })?;
        joining(store, &own).map_err(|said| {
            format!(
                "layer {}'s routes clash with the core's: {said}",
                layer.name
            )
        })?;
        let joined = catch_unwind(AssertUnwindSafe(|| Routes {
            both: all.both.clone().merge(own.both.clone()),
            socket_only: all.socket_only.clone().merge(own.socket_only.clone()),
        }))
        .map_err(|refusal| said(refusal.as_ref()).to_owned())
        .and_then(|joined| joining(store, &joined).map(|()| joined))
        .map_err(|said| {
            format!(
                "layer {}'s routes clash with an earlier layer's: {said}",
                layer.name
            )
        })?;
        all = joined;
    }
    Ok(all)
}

/// Starts each layer's work on `tracker`.
///
/// # Errors
///
/// As [`owners`], before any layer's work starts.
pub(crate) fn start(
    store: &Writer,
    layers: &[Layer],
    token: &CancellationToken,
    tracker: &TaskTracker,
) -> Result<(), String> {
    for (layer, owner) in owners(store, layers)? {
        (layer.start)(WorkCore::new(store.clone(), owner), token.clone(), tracker);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use axum::Extension;
    use axum::body::Body;
    use axum::extract::{Request, State};
    use axum::http::StatusCode;
    use axum::routing::{get, post};
    use bazhen_protocol::ids::AgentId;
    use tower::ServiceExt as _;

    use super::*;
    use crate::events::{Cursor, Feed, Next};
    use crate::routes::{Shared, Stop, http_router_with, socket_router_with};
    use crate::testing::{TempDir, runtime};

    const NOTES: &[Migration] = &[Migration {
        name: "2026-12-13-notes",
        sql: "CREATE TABLE notes (id INTEGER PRIMARY KEY, body TEXT NOT NULL)",
        run: None,
    }];

    const KEPT: EventKind = EventKind {
        name: "note.kept",
        entity: "note",
        streamed: &["title"],
    };

    const LAYER: Layer = Layer {
        owns: &["notes"],
        migrations: NOTES,
        events: &[KEPT],
        routes: notes,
        ..Layer::named("notes")
    };

    fn notes(core: RouteCore) -> Routes {
        Routes {
            both: Router::new()
                .route("/notes", get(count).post(add))
                .route("/notes/kept", post(keep))
                .with_state(core.clone()),
            socket_only: Router::new()
                .route("/notes/terminals", post(reach))
                .with_state(core),
        }
    }

    async fn add(
        State(core): State<RouteCore>,
        Extension(caller): Extension<Caller>,
    ) -> StatusCode {
        let Ok(acting) = core.acting_for(&caller) else {
            return StatusCode::FORBIDDEN;
        };
        match acting
            .write(|tx| tx.execute("INSERT INTO notes (body) VALUES ('a')", ()))
            .await
        {
            Ok(Ok(_)) => StatusCode::CREATED,
            _ => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }

    /// A `note.kept` event, about the one note.
    fn kept() -> LayerEvent {
        let payload = serde_json::json!({"title": "Ship", "body": "kept back"});
        LayerEvent {
            kind: "note.kept",
            entity_id: "note_0190a7b2c3d47e8f9a0b1c2d3e4f5a6b".to_owned(),
            payload: payload.as_object().unwrap().clone(),
        }
    }

    async fn keep(
        State(core): State<RouteCore>,
        Extension(caller): Extension<Caller>,
    ) -> StatusCode {
        let Ok(acting) = core.acting_for(&caller) else {
            return StatusCode::FORBIDDEN;
        };
        match acting.write(|tx| tx.append(&kept())).await {
            Ok(Ok(_)) => StatusCode::CREATED,
            _ => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }

    async fn count(State(core): State<RouteCore>) -> String {
        let read = core
            .read(|db| db.query_row("SELECT count(*) FROM notes", (), |row| row.get::<_, i64>(0)))
            .await;
        format!("{read:?}")
    }

    /// A core table, which the layer doesn't own.
    async fn reach(State(core): State<RouteCore>, Extension(caller): Extension<Caller>) -> String {
        let Ok(acting) = core.acting_for(&caller) else {
            return "an agent".to_owned();
        };
        let wrote = acting
            .write(|tx| tx.execute("DELETE FROM terminals", ()))
            .await;
        format!(
            "{:?}",
            wrote.map(|done| done.map_err(|e| e.sqlite_error_code()))
        )
    }

    /// The status and body `router` answers `method` on `path` with, sent with `headers`.
    async fn sent(
        router: &Router,
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
    ) -> (u16, String) {
        let mut request = Request::builder()
            .method(method)
            .uri(path)
            .header("host", "127.0.0.1:7900");
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let response = router
            .clone()
            .oneshot(request.body(Body::empty()).unwrap())
            .await
            .unwrap();
        let status = response.status().as_u16();
        let body = axum::body::to_bytes(response.into_body(), 1 << 16)
            .await
            .unwrap();
        (status, String::from_utf8_lossy(&body).into_owned())
    }

    async fn send(router: &Router, method: &str, path: &str) -> (u16, String) {
        sent(router, method, path, &[]).await
    }

    /// A writer on a store migrated for `LAYER`, in `dir`.
    fn layered_store(dir: &TempDir) -> Writer {
        let path = dir.path().join("bazhen.db");
        let store = bazhen_store::Store::open_layered(&path, &[LAYER.segment()]).unwrap();
        crate::writer::start(store, &path).unwrap().0
    }

    /// The socket's router and loopback HTTP's, the human's caller on each, with `LAYER`'s
    /// routes.
    fn routers(writer: &Writer) -> (Router, Router) {
        let layered = routes(writer, &[LAYER]).unwrap();
        let shared = Shared::new("f".repeat(64).as_str(), Stop::default(), writer.clone());
        let gate = crate::routes::Gate {
            allow: crate::guard::allowlists(7900, None, &[]),
            pairing_required: false,
        };
        let http =
            crate::testing::connected(http_router_with(shared.clone(), gate, layered.both.clone()));
        (socket_router_with(shared, layered), http)
    }

    #[test]
    fn serves_a_layer_s_routes_on_its_own_tables_and_refuses_it_the_core_s() {
        let dir = TempDir::new("layer-routes");
        let (socket, http) = routers(&layered_store(&dir));
        let seen = runtime().block_on(async {
            [
                send(&socket, "POST", "/v1/notes").await,
                send(&http, "POST", "/v1/notes").await,
                send(&socket, "GET", "/v1/notes").await,
                send(&socket, "POST", "/v1/notes/terminals").await,
                send(&http, "POST", "/v1/notes/terminals").await,
                send(&http, "POST", "/v1/nowhere").await,
                send(&socket, "DELETE", "/v1/notes").await,
            ]
        });
        assert_eq!(
            seen,
            [
                (201, String::new()),
                (201, String::new()),
                (200, "Ok(Ok(2))".to_owned()),
                (
                    200,
                    "Ok(Err(Some(AuthorizationForStatementDenied)))".to_owned()
                ),
                (404, "404 Not Found".to_owned()),
                (404, "404 Not Found".to_owned()),
                (404, "404 Not Found".to_owned()),
            ]
        );
    }

    #[test]
    fn streams_the_event_a_layer_s_job_appends_with_only_the_keys_its_type_streams() {
        let dir = TempDir::new("layer-events");
        let writer = layered_store(&dir);
        let core = RouteCore::new(writer.clone(), writer.owner("notes").unwrap())
            .acting_for(&Caller(None))
            .unwrap();
        let id = runtime()
            .block_on(core.write(|tx| tx.append(&kept())))
            .unwrap()
            .unwrap();
        let reader = writer.reader().unwrap();
        let cursor = Cursor {
            epoch: reader.reads().epoch().unwrap(),
            after: id - 1,
        };
        let mut feed = Feed::new(cursor, 10, writer.kinds());
        let Next::Send(frames) = feed.next(reader.reads()).unwrap() else {
            panic!("no page");
        };
        let frame: serde_json::Value = serde_json::from_str(&frames[0]).unwrap();
        assert_eq!(frame["event"]["type"], "note.kept");
        assert_eq!(
            frame["event"]["payload"],
            serde_json::json!({"title": "Ship"})
        );
    }

    #[test]
    fn switches_no_connection_on_a_layer_s_route() {
        let dir = TempDir::new("layer-upgrade");
        let (socket, http) = routers(&layered_store(&dir));
        let upgrade = [
            ("connection", "upgrade"),
            ("upgrade", "websocket"),
            ("sec-websocket-version", "13"),
            ("sec-websocket-key", "dGhlIHNhbXBsZSBub25jZQ=="),
        ];
        let seen = runtime().block_on(async {
            [
                sent(&socket, "GET", "/v1/notes", &upgrade).await.0,
                sent(&http, "GET", "/v1/notes", &upgrade).await.0,
                sent(&socket, "GET", "/v1/notes", &[]).await.0,
            ]
        });
        assert_eq!(seen, [404, 404, 200]);
    }

    /// Notes one note once `token` is cancelled, on `tasks`.
    fn note_once_cancelled(core: WorkCore, token: CancellationToken, tasks: &TaskTracker) {
        tasks.spawn(async move {
            token.cancelled().await;
            core.write(|tx| tx.execute("INSERT INTO notes (body) VALUES ('b')", ()))
                .await
        });
    }

    fn keep_once_cancelled(core: WorkCore, token: CancellationToken, tasks: &TaskTracker) {
        tasks.spawn(async move {
            token.cancelled().await;
            core.write(|tx| tx.append(&kept())).await
        });
    }

    /// How many notes `writer`'s store holds.
    fn notes_in(writer: &Writer) -> Result<rusqlite::Result<i64>, Unavailable> {
        runtime().block_on(
            RouteCore::new(writer.clone(), writer.owner(LAYER.name).unwrap())
                .read(|db| db.query_row("SELECT count(*) FROM notes", (), |row| row.get(0))),
        )
    }

    #[test]
    fn starts_each_layer_s_work_on_the_daemon_s_tracker() {
        let dir = TempDir::new("layer-start");
        let writer = layered_store(&dir);
        let working = Layer {
            start: note_once_cancelled,
            ..LAYER
        };
        let token = CancellationToken::new();
        let tracker = TaskTracker::new();
        runtime().block_on(async {
            start(&writer, &[working], &token, &tracker).unwrap();
            tracker.close();
            token.cancel();
            tracker.wait().await;
        });
        assert_eq!(notes_in(&writer), Ok(Ok(1)));
    }

    /// Who each event `writer`'s store holds came from, in order.
    fn actors(writer: &Writer) -> Vec<String> {
        writer
            .reader()
            .unwrap()
            .reads()
            .events(0, 10)
            .unwrap()
            .into_iter()
            .map(|event| event.actor)
            .collect()
    }

    #[test]
    fn credits_what_a_route_appends_for_the_human_s_call_to_the_human() {
        let dir = TempDir::new("layer-actor-route");
        let writer = layered_store(&dir);
        let (socket, _) = routers(&writer);
        let sent = runtime().block_on(send(&socket, "POST", "/v1/notes/kept"));
        assert_eq!(sent, (201, String::new()));
        assert_eq!(actors(&writer), ["user"]);
    }

    #[test]
    fn credits_what_a_layer_s_started_work_appends_to_the_system() {
        let dir = TempDir::new("layer-actor-start");
        let writer = layered_store(&dir);
        let keeping = Layer {
            start: keep_once_cancelled,
            ..LAYER
        };
        let token = CancellationToken::new();
        let tracker = TaskTracker::new();
        runtime().block_on(async {
            start(&writer, &[keeping], &token, &tracker).unwrap();
            tracker.close();
            token.cancel();
            tracker.wait().await;
        });
        assert_eq!(actors(&writer), ["system"]);
    }

    #[test]
    fn refuses_an_agent_s_call_to_a_layer_s_route_and_writes_nothing() {
        let dir = TempDir::new("layer-actor-refused");
        let writer = layered_store(&dir);
        let core = RouteCore::new(writer.clone(), writer.owner(LAYER.name).unwrap());
        let agent = Caller(Some(AgentId::mint(1, [1; 16])));
        let status = runtime().block_on(keep(State(core.clone()), Extension(agent.clone())));
        assert_eq!(
            (status, core.acting_for(&agent).map(|_| ())),
            (StatusCode::FORBIDDEN, Err(AgentCaller))
        );
        assert_eq!(actors(&writer), Vec::<String>::new());
    }

    const OTHERS: &[Migration] = &[Migration {
        name: "2026-12-13-others",
        sql: "CREATE TABLE others (id INTEGER PRIMARY KEY)",
        run: None,
    }];

    /// A writer on a store migrated for `LAYER` and a layer named `other` owning `others`.
    fn two_layered_store(dir: &TempDir) -> Writer {
        let path = dir.path().join("bazhen.db");
        let other = Segment {
            name: "other",
            owns: &["others"],
            migrations: OTHERS,
            events: &[],
        };
        let store = bazhen_store::Store::open_layered(&path, &[LAYER.segment(), other]).unwrap();
        crate::writer::start(store, &path).unwrap().0
    }

    async fn made() -> StatusCode {
        StatusCode::CREATED
    }

    fn on_health(_: RouteCore) -> Routes {
        Routes {
            both: Router::new().route("/health", get(made)),
            socket_only: Router::new(),
        }
    }

    fn on_notes(_: RouteCore) -> Routes {
        Routes {
            both: Router::new(),
            socket_only: Router::new().route("/notes", post(made)),
        }
    }

    fn falling_back(_: RouteCore) -> Routes {
        Routes {
            both: Router::new().route("/others", get(made)).fallback(made),
            socket_only: Router::new(),
        }
    }

    #[test]
    fn refuses_a_layer_serving_a_path_the_core_or_an_earlier_layer_serves_naming_it() {
        let dir = TempDir::new("layer-clash");
        let writer = two_layered_store(&dir);
        let other = |routes| Layer {
            owns: &["others"],
            migrations: OTHERS,
            routes,
            ..Layer::named("other")
        };
        let refusals = [
            routes(&writer, &[LAYER, other(on_health)]).map(drop),
            routes(&writer, &[LAYER, other(on_notes)]).map(drop),
            routes(&writer, &[LAYER, other(falling_back)]).map(drop),
            routes(&writer, &[LAYER, Layer::named("ghost")]).map(drop),
        ];
        assert_eq!(
            refusals,
            [
                Err("layer other's routes clash with the core's: Overlapping method route. \
                     Handler for `GET /v1/health` already exists"
                    .to_owned()),
                Err(
                    "layer other's routes clash with an earlier layer's: Overlapping method route. \
                     Handler for `POST /notes` already exists"
                        .to_owned()
                ),
                Err("layer other's routes clash with the core's: Cannot merge two `Router`s that \
                     both have a fallback"
                    .to_owned()),
                Err("layer ghost isn't one its store opened with".to_owned()),
            ]
        );
    }

    fn unrooted(_: RouteCore) -> Routes {
        Routes {
            both: Router::new().route("notes", get(made)),
            socket_only: Router::new(),
        }
    }

    fn twice(_: RouteCore) -> Routes {
        Routes {
            both: Router::new()
                .route("/others", get(made))
                .route("/others", get(made)),
            socket_only: Router::new(),
        }
    }

    #[test]
    fn refuses_a_layer_whose_own_routes_cant_be_built_naming_it() {
        let dir = TempDir::new("layer-unbuilt");
        let writer = two_layered_store(&dir);
        let other = |routes| Layer {
            owns: &["others"],
            migrations: OTHERS,
            routes,
            ..Layer::named("other")
        };
        let refusals = [
            routes(&writer, &[LAYER, other(unrooted)]).map(drop),
            routes(&writer, &[LAYER, other(twice)]).map(drop),
        ];
        assert_eq!(
            refusals,
            [
                Err("layer other's routes can't be built: Paths must start with a `/`".to_owned()),
                Err(
                    "layer other's routes can't be built: Overlapping method route. Handler for \
                     `GET /others` already exists"
                        .to_owned()
                ),
            ]
        );
    }
}
