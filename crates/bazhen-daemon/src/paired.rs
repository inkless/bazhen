//! Pairing, devices and notices over the API: the cookie gate in front of the HTTP API, the
//! exchange of a code for a device, the owner's device routes on the socket, and dismissing a
//! notice.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use axum::body::Bytes;
use axum::extract::{FromRequestParts, Request, State};
use axum::http::request::Parts;
use axum::http::{HeaderValue, Method, StatusCode, header::SET_COOKIE};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use bazhen_protocol::daemon::ErrorCode;
use bazhen_protocol::edge::{EdgeCheck, Refused, edge, object};
use bazhen_protocol::ids::DeviceId;
use bazhen_protocol::notices::{
    DevicesResponse, DismissNoticeRequest, PairRequest, PairResponse, PairingCodeResponse,
    RevokeDeviceResponse,
};
use bazhen_store::{DismissError, Dismissal, NewDevice, Paired, RevokeError, Revoked};
use tokio_util::sync::CancellationToken;

use crate::devices::{self, Holds, Standing, Stored};
use crate::guard;
use crate::pairing::{Attempt, Bucket, PairingCodes, random_bytes};
use crate::routes::{
    Gate, PathId, Shared, closed_if_refusing, fail, header, internal, refuse_upgrade, upgrading,
};

/// How often the streams of devices revoked or lapsed since they opened them are closed.
const CLOSE_EVERY: Duration = Duration::from_secs(60);

/// What pairing keeps between requests: the live code and the streams each device holds.
#[derive(Debug, Clone, Default)]
pub(crate) struct Pairing {
    pub(crate) codes: Arc<Mutex<PairingCodes>>,
    pub(crate) holds: Holds,
    /// The external origins a code may be entered at, which `bazhen devices pair` prints.
    pub(crate) origins: Arc<Vec<String>>,
}

/// Who a request is, as the routes that answer per viewer need it: a paired device, the owner
/// on loopback, or the owner on the socket.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Viewer {
    /// A paired device, by the name it was paired with, which views of terminals carry; and
    /// whether it was paired through a forwarder (`ThroughForwarder`).
    Device {
        id: DeviceId,
        name: String,
        required: bool,
        forwarded: bool,
    },
    OwnerLoopback,
}

/// The paired device a request is from, for a route that takes no one else, as what only the human
/// may decide: a program that runs as them can call loopback and the socket, but holds no device's
/// cookie.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PairedDevice(pub(crate) DeviceId);

/// Why a request has no [`PairedDevice`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("only a paired device can do this: pair this browser first")]
pub(crate) struct NotPaired;

impl IntoResponse for NotPaired {
    fn into_response(self) -> Response {
        fail(
            StatusCode::FORBIDDEN,
            ErrorCode::Forbidden,
            &self.to_string(),
        )
    }
}

impl<S: Sync> FromRequestParts<S> for PairedDevice {
    type Rejection = NotPaired;

    fn from_request_parts(
        parts: &mut Parts,
        _: &S,
    ) -> impl Future<Output = Result<Self, NotPaired>> {
        std::future::ready(match parts.extensions.get::<Viewer>() {
            Some(Viewer::Device { id, .. }) => Ok(Self(id.clone())),
            _ => Err(NotPaired),
        })
    }
}

/// Who may see and revoke the paired devices: the owner on the socket, or a paired device, whose id
/// it holds. A browser that never paired is refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct OwnerOrDevice(Option<DeviceId>);

impl<S: Sync> FromRequestParts<S> for OwnerOrDevice {
    type Rejection = NotPaired;

    fn from_request_parts(
        parts: &mut Parts,
        _: &S,
    ) -> impl Future<Output = Result<Self, NotPaired>> {
        std::future::ready(match parts.extensions.get::<Viewer>() {
            Some(Viewer::Device { id, .. }) => Ok(Self(Some(id.clone()))),
            Some(Viewer::OwnerLoopback) => Err(NotPaired),
            // No gate ran, so this came over the socket.
            None => Ok(Self(None)),
        })
    }
}

/// Marks a pairing request as one whose caller is a forwarder's: a loopback TCP caller whose
/// socket no readable process holds, each process that may hold it the human's. Only the caller
/// guard sets it, from how it read the caller, never from anything the request says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ThroughForwarder;

fn now_ms() -> i64 {
    jiff::Timestamp::now().as_millisecond()
}

/// Milliseconds since the daemon first asked, on a clock that only runs forward.
fn steady_ms() -> i64 {
    static START: std::sync::LazyLock<std::time::Instant> =
        std::sync::LazyLock::new(std::time::Instant::now);
    i64::try_from(START.elapsed().as_millis()).unwrap_or(i64::MAX)
}

pub(crate) fn iso(ms: i64) -> String {
    jiff::Timestamp::from_millisecond(ms).map_or_else(|_| String::new(), |at| format!("{at:.3}"))
}

/// The gate's state: the listener's allowlists and mode, and what every route shares.
#[derive(Debug, Clone)]
pub(crate) struct Gated {
    pub(crate) gate: Arc<Gate>,
    pub(crate) shared: Shared,
}

/// What the store says of the device a token names, read off the writer's thread.
async fn stored(
    shared: &Shared,
    token: &str,
) -> Result<Option<(DeviceId, String, Stored)>, Box<Response>> {
    let store = shared.store.clone();
    let hash = devices::hash_token(token);
    let read =
        tokio::task::spawn_blocking(move || store.reader()?.reads().device_by_token(&hash)).await;
    match read {
        Ok(Ok(found)) => Ok(found.map(|row| {
            (
                row.id,
                row.name,
                Stored {
                    revoked: row.revoked,
                    secure: row.secure,
                    last_seen_ms: row.last_seen_at_ms,
                    forwarded: row.forwarded,
                },
            )
        })),
        Ok(Err(err)) => Err(Box::new(internal(&err))),
        Err(err) => Err(Box::new(internal(&crate::joined::said(&err)))),
    }
}

fn is_safe(method: &Method) -> bool {
    matches!(*method, Method::GET | Method::HEAD | Method::OPTIONS)
}

/// The pairing gate, on the API only: the page holds no secret. A request that must pair needs a
/// paired device's cookie. `POST /v1/pairing`, which pairs one, is the one request it lets by. A
/// device that stands is the request's [`Viewer`], whether or not it had to pair; where its use is
/// recorded, its cookie is set again to restart its lifetime.
pub(crate) async fn gate(State(gated): State<Gated>, request: Request, next: Next) -> Response {
    let upgrade = upgrading(request.headers());
    closed_if_refusing(upgrade, pair_or_refuse(gated, request, next).await)
}

async fn pair_or_refuse(gated: Gated, mut request: Request, next: Next) -> Response {
    // The API is nested at `/v1`, so the path here is the rest of it.
    if request.method() == Method::POST && request.uri().path() == "/pairing" {
        return next.run(request).await;
    }
    let headers = request.headers();
    let (x_forwarded_for, forwarded_by) = (
        header(headers, "x-forwarded-for"),
        header(headers, "forwarded"),
    );
    let forwarded =
        guard::forwarded_from_elsewhere(x_forwarded_for.as_deref(), forwarded_by.as_deref());
    let required = guard::must_pair(
        gated.gate.pairing_required,
        x_forwarded_for.as_deref(),
        forwarded_by.as_deref(),
    );
    let origin = header(headers, "origin");
    let upgrade = upgrading(headers);
    if let Some(origin) = &origin
        && !gated.gate.allow.origins.contains(origin)
    {
        if required {
            return refused_origin(upgrade, origin);
        }
        request.extensions_mut().insert(Viewer::OwnerLoopback);
        return next.run(request).await;
    }
    let remote = forwarded || origin.as_deref().is_some_and(|o| o.starts_with("https:"));
    // A browser sends `Sec-Fetch-Site` with each request; only one from the page itself can be
    // given the cookie again, and an upgrade can't be given one at all.
    let touch =
        !upgrade && header(headers, "sec-fetch-site").is_none_or(|site| site == "same-origin");
    let presented = devices::token_from(devices::cookie_header(headers).as_deref())
        .filter(|p| devices::well_formed(&p.token));
    let mut verified = None;
    if let Some(presented) = &presented {
        let found = match stored(&gated.shared, &presented.token).await {
            Ok(found) => found,
            Err(response) => return *response,
        };
        let now = now_ms();
        let standing = devices::standing(
            found.as_ref().map(|(_, _, s)| s),
            presented.secure,
            remote,
            touch,
            now,
        );
        if let (Some((id, name, stored)), Standing::Stands | Standing::Touch) = (found, standing) {
            verified = Some((id, name, standing == Standing::Touch, stored.forwarded));
        }
    }
    if required && verified.is_none() {
        if upgrade {
            return refuse_upgrade(StatusCode::UNAUTHORIZED);
        }
        return fail(
            StatusCode::UNAUTHORIZED,
            ErrorCode::Unpaired,
            "pair this browser: run `bazhen devices pair`",
        );
    }
    if required && origin.is_none() && (upgrade || !is_safe(request.method())) {
        return refused_origin(upgrade, "");
    }
    let refresh = match &verified {
        Some((id, _, true, _)) => {
            let id = id.clone();
            match gated
                .shared
                .store
                .run(move |store| store.touch_device(&id))
                .await
            {
                Ok(Ok(())) => presented.as_ref(),
                Ok(Err(err)) => return internal(&err),
                Err(err) => return internal(&err),
            }
        }
        _ => None,
    };
    let viewer = verified.map_or(Viewer::OwnerLoopback, |(id, name, _, forwarded)| {
        Viewer::Device {
            id,
            name,
            required,
            forwarded,
        }
    });
    request.extensions_mut().insert(viewer);
    let mut response = next.run(request).await;
    if let Some(presented) = refresh
        && let Ok(cookie) =
            HeaderValue::from_str(&devices::device_cookie(&presented.token, presented.secure))
    {
        response.headers_mut().append(SET_COOKIE, cookie);
    }
    response
}

fn refused_origin(upgrade: bool, origin: &str) -> Response {
    if upgrade {
        return refuse_upgrade(StatusCode::FORBIDDEN);
    }
    fail(StatusCode::FORBIDDEN, ErrorCode::OriginNotAllowed, origin)
}

/// A code to pair a browser with, replacing any earlier one.
pub(crate) async fn issue(State(shared): State<Shared>) -> Response {
    let issued = shared
        .pairing
        .codes
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .issue(steady_ms());
    match issued {
        Ok(code) => Json(PairingCodeResponse {
            code,
            expires_at: iso(now_ms() + crate::pairing::CODE_LIFETIME_MS),
            origins: shared.pairing.origins.to_vec(),
        })
        .into_response(),
        Err(err) => internal(&err),
    }
}

/// A pairing code traded for a device and the cookie that carries its token.
pub(crate) async fn pair(State(shared): State<Shared>, request: Request) -> Response {
    let Some(origin) = header(request.headers(), "origin") else {
        return fail(StatusCode::FORBIDDEN, ErrorCode::OriginNotAllowed, "");
    };
    let forwarded = request.extensions().get::<ThroughForwarder>().is_some();
    let Ok(body) = axum::body::to_bytes(request.into_body(), 64 * 1024).await else {
        return fail(
            StatusCode::BAD_REQUEST,
            ErrorCode::InvalidRequest,
            "the body can't be read",
        );
    };
    let PairRequest { code, name } = match edge::<PairRequest>(&body) {
        Ok(asked) => asked,
        Err(Refused(rule)) => {
            return fail(StatusCode::BAD_REQUEST, ErrorCode::InvalidRequest, &rule);
        }
    };
    let attempt = shared
        .pairing
        .codes
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .attempt(&code, &origin, Bucket::Loopback, steady_ms());
    match attempt {
        Attempt::RateLimited {
            retry_after_seconds,
        } => {
            let mut response = fail(
                StatusCode::TOO_MANY_REQUESTS,
                ErrorCode::RateLimited,
                "too many attempts; wait a minute",
            );
            response
                .headers_mut()
                .insert("retry-after", HeaderValue::from(retry_after_seconds));
            response
        }
        Attempt::Failed => fail(
            StatusCode::UNAUTHORIZED,
            ErrorCode::PairingFailed,
            "that code is wrong or has expired",
        ),
        Attempt::Paired => paired(&shared, name.as_deref(), &origin, forwarded).await,
    }
}

/// Records a device for a code that matched, and hands its token to the browser, once: one paired
/// through a forwarder, when `forwarded`.
async fn paired(
    shared: &Shared,
    requested: Option<&str>,
    origin: &str,
    forwarded: bool,
) -> Response {
    let token = match random_bytes::<32>() {
        Ok(random) => devices::token_of(random),
        Err(err) => return internal(&err),
    };
    let secure = origin.starts_with("https:");
    let device = NewDevice {
        name: devices::device_name(requested),
        token_hash: devices::hash_token(&token),
        secure,
        origin: origin.to_owned(),
        forwarded,
    };
    let made = match shared
        .store
        .run(move |store| store.pair_device(&device))
        .await
    {
        Ok(Ok(made)) => made,
        Ok(Err(err)) => return internal(&err),
        Err(err) => return internal(&err),
    };
    tracing::info!(
        "bazhen: paired a device, {} ({})",
        serde_json::Value::from(made.name.as_str()),
        made.device_id
    );
    handing_over(made, &token, secure)
}

/// Pairs the desktop app on this computer, which asks over the socket, so its window never shows
/// the pairing form. Its token replaces the one before.
pub(crate) async fn pair_desktop(State(shared): State<Shared>) -> Response {
    let token = match random_bytes::<32>() {
        Ok(random) => devices::token_of(random),
        Err(err) => return internal(&err),
    };
    let hash = devices::hash_token(&token);
    match shared
        .store
        .run(move |store| store.pair_desktop(&hash))
        .await
    {
        Ok(Ok(made)) => {
            tracing::info!("bazhen: paired the desktop app");
            handing_over(made, &token, false)
        }
        Ok(Err(err)) => internal(&err),
        Err(err) => internal(&err),
    }
}

/// The answer that names a device just paired and sets the cookie with its token.
fn handing_over(made: Paired, token: &str, secure: bool) -> Response {
    let mut response = Json(PairResponse {
        device_id: made.device_id,
        name: made.name,
    })
    .into_response();
    if let Ok(cookie) = HeaderValue::from_str(&devices::device_cookie(token, secure)) {
        response.headers_mut().append(SET_COOKIE, cookie);
    }
    response
}

/// The devices still paired, each with when it lapses unless used, and which of them asks. The
/// desktop app isn't one a person paired or could keep out, so it is left out.
pub(crate) async fn list(
    State(shared): State<Shared>,
    OwnerOrDevice(this_device): OwnerOrDevice,
) -> Response {
    let store = shared.store.clone();
    let read = tokio::task::spawn_blocking(move || store.reader()?.reads().devices()).await;
    match read {
        Ok(Ok(devices)) => Json(DevicesResponse {
            devices: devices
                .into_iter()
                .filter(|d| !bazhen_store::is_desktop(d.id.as_str()))
                .collect(),
            this_device,
        })
        .into_response(),
        Ok(Err(err)) => internal(&err),
        Err(err) => internal(&crate::joined::said(&err)),
    }
}

/// Revokes a device and closes every stream it holds, so it can't keep watching. A paired device may
/// revoke any, itself included, but the desktop app, which would pair again at once.
pub(crate) async fn revoke(
    State(shared): State<Shared>,
    PathId(id): PathId,
    _: OwnerOrDevice,
) -> Response {
    if bazhen_store::is_desktop(&id) {
        let unknown = RevokeError::Unknown(id).to_string();
        return fail(StatusCode::NOT_FOUND, ErrorCode::NotFound, &unknown);
    }
    let revoking = id.clone();
    match shared
        .store
        .run(move |store| store.revoke_device(&revoking))
        .await
    {
        Ok(Ok(Revoked::Now | Revoked::Already)) => {
            shared.pairing.holds.revoke(&id);
            tracing::info!("bazhen: revoked device {id}");
            Json(RevokeDeviceResponse {}).into_response()
        }
        Ok(Err(err @ RevokeError::Unknown(_))) => {
            fail(StatusCode::NOT_FOUND, ErrorCode::NotFound, &err.to_string())
        }
        Ok(Err(err)) => internal(&err),
        Err(err) => internal(&err),
    }
}

/// Closes a notice for its viewer. Over the socket the owner may name the paired device it acts
/// from, in `Bazhen-Device-Id`.
pub(crate) async fn dismiss(
    State(shared): State<Shared>,
    PathId(notice): PathId,
    viewer: Option<Extension<Viewer>>,
    headers: axum::http::HeaderMap,
    body: Bytes,
) -> Response {
    let Ok(asked) = object::<DismissNoticeRequest>(&body) else {
        return fail(
            StatusCode::BAD_REQUEST,
            ErrorCode::InvalidRequest,
            "the body must carry an idempotencyKey",
        );
    };
    let asked = match asked.checked() {
        Ok(asked) => asked,
        Err(Refused(rule)) => {
            return fail(StatusCode::BAD_REQUEST, ErrorCode::InvalidRequest, &rule);
        }
    };
    let (by, named) = match viewer.map(|Extension(v)| v) {
        Some(Viewer::Device { id, .. }) => (bazhen_store::Viewer::Device(id), None),
        Some(Viewer::OwnerLoopback) => (bazhen_store::Viewer::OwnerLoopback, None),
        // No gate ran, so this came over the socket.
        None => (
            bazhen_store::Viewer::OwnerSocket,
            header(&headers, "bazhen-device-id"),
        ),
    };
    let key = asked.idempotency_key;
    let answer = shared
        .store
        .run(move |store| {
            store.dismiss_notice(&Dismissal {
                notice,
                key,
                by,
                // The store records it only if that device was ever paired.
                from_device: named.as_deref().and_then(DeviceId::parse),
            })
        })
        .await;
    match answer {
        Ok(Ok(dismissed)) => Json(dismissed).into_response(),
        Ok(Err(err @ DismissError::NotOpen(_))) => {
            fail(StatusCode::CONFLICT, ErrorCode::Conflict, &err.to_string())
        }
        Ok(Err(DismissError::Once(bazhen_store::OnceError::Conflict(key)))) => fail(
            StatusCode::CONFLICT,
            ErrorCode::Conflict,
            &format!("idempotency key {key} was first used for a different request"),
        ),
        Ok(Err(err)) => internal(&err),
        Err(err) => internal(&err),
    }
}

/// Every minute until `stop`, closes the streams of each device revoked since it opened them, and
/// of each lapsed one the streams it had to pair to open.
pub(crate) async fn close_lapsed_every_minute(shared: Shared, stop: CancellationToken) {
    let mut ticks = tokio::time::interval(CLOSE_EVERY);
    ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    ticks.tick().await;
    loop {
        tokio::select! {
            () = stop.cancelled() => return,
            _ = ticks.tick() => close_lapsed(&shared).await,
        }
    }
}

async fn close_lapsed(shared: &Shared) {
    let holding = shared.pairing.holds.devices();
    if holding.is_empty() {
        return;
    }
    let store = shared.store.clone();
    let read = tokio::task::spawn_blocking(move || store.reader()?.reads().devices()).await;
    // A reader refused, as when the file at the store's path isn't the store, leaves the writer's
    // own connection, which still reads the store, so a lapsed device's streams still end.
    let live = if let Ok(Ok(live)) = read {
        live
    } else {
        let held = shared.store.run(|store| store.reads().devices()).await;
        let Ok(Ok(live)) = held else {
            tracing::warn!("bazhen: can't read the paired devices to close their lapsed streams");
            return;
        };
        live
    };
    let now = now_ms();
    for id in holding {
        match live.iter().find(|d| d.id.as_str() == id) {
            None => shared.pairing.holds.revoke(&id),
            Some(device) => {
                let lapses = device.expires_at.parse::<jiff::Timestamp>().ok();
                if lapses.is_some_and(|at| now >= at.as_millisecond()) {
                    shared.pairing.holds.end_required(&id);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use axum::Router;
    use axum::body::Body;
    use serde_json::{Value, json};
    use tower::ServiceExt as _;

    use crate::routes::{Stop, http_router, socket_router};

    const HOST: &str = "127.0.0.1:7900";
    const OWN: &str = "http://127.0.0.1:7900";

    /// The socket's router and an HTTP one that requires pairing, over one store of their own.
    struct Daemon {
        socket: Router,
        http: Router,
        /// The HTTP router as a caller through a forwarder, such as `ssh -L`, reaches it.
        forwarder: Router,
        /// The same, the processes that may hold its socket unseen changing while they are read.
        changing: Router,
        shared: Shared,
        path: std::path::PathBuf,
        thread: Option<crate::writer::Thread>,
        _dir: crate::testing::TempDir,
    }

    impl Drop for Daemon {
        fn drop(&mut self) {
            if let Some(thread) = self.thread.take() {
                thread.finish();
            }
        }
    }

    fn over_a_store(pairing_required: bool) -> Daemon {
        admitting(pairing_required, &[])
    }

    /// The same, admitting `external` origins too.
    fn admitting(pairing_required: bool, external: &[String]) -> Daemon {
        let dir = crate::testing::TempDir::new("paired");
        let path = dir.path().join("bazhen.db");
        let (store, thread) =
            crate::writer::start(bazhen_store::Store::open(&path).unwrap(), &path).unwrap();
        let shared = Shared::new("f".repeat(64).as_str(), Stop::default(), store);
        let gate = Gate {
            allow: guard::allowlists(7900, &[], external),
            pairing_required,
        };
        let through = |peers| Shared {
            peers,
            ..shared.clone()
        };
        Daemon {
            socket: socket_router(shared.clone()),
            forwarder: crate::testing::from_port_1000(http_router(
                through(crate::peer::through_a_forwarder(vec![960])),
                gate.clone(),
            )),
            changing: crate::testing::from_port_1000(http_router(
                through(
                    crate::peer::through_a_forwarder(vec![951]).within(Duration::from_millis(50)),
                ),
                gate.clone(),
            )),
            http: crate::testing::connected(http_router(shared.clone(), gate)),
            shared,
            path,
            thread: Some(thread),
            _dir: dir,
        }
    }

    /// What a request was answered: its status, its `Set-Cookie`, `Retry-After` and `Connection`,
    /// and its body.
    #[derive(Debug, PartialEq)]
    struct Answer {
        status: u16,
        cookie: Option<String>,
        retry_after: Option<String>,
        connection: Option<String>,
        body: Value,
    }

    fn send(
        router: &Router,
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: Option<Value>,
    ) -> Answer {
        let mut request = axum::http::Request::builder().method(method).uri(path);
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let body = body.map_or_else(Body::empty, |b| Body::from(serde_json::to_vec(&b).unwrap()));
        let request = request.body(body).unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            let response = router.clone().oneshot(request).await.unwrap();
            let text = |name: &str| {
                response
                    .headers()
                    .get(name)
                    .map(|v| v.to_str().unwrap().to_owned())
            };
            let (cookie, retry_after, connection) =
                (text("set-cookie"), text("retry-after"), text("connection"));
            let status = response.status().as_u16();
            let bytes = axum::body::to_bytes(response.into_body(), 1 << 20)
                .await
                .unwrap();
            let body = serde_json::from_slice(&bytes)
                .unwrap_or_else(|_| json!(String::from_utf8_lossy(&bytes)));
            Answer {
                status,
                cookie,
                retry_after,
                connection,
                body,
            }
        })
    }

    impl Daemon {
        /// Records a running agent whose terminal's process is pid 100, which pid 950 runs under.
        fn runs_an_agent_under_pid_100(&self) {
            rusqlite::Connection::open(&self.path)
                .unwrap()
                .execute_batch(
                    "INSERT INTO events (host_id, ts, type, entity_type, entity_id, actor, payload)
                       SELECT id, '2026-11-20T00:00:00.000Z', 'x', 'x', 'x', 'system', '{}' FROM host;
                     INSERT OR IGNORE INTO environments (id, kind, created_event_id)
                       SELECT 'env_local', 'local', max(id) FROM events;
                     INSERT INTO agent_sessions (id, environment_id, harness, project, cwd, state,
                       untokened, created_event_id, updated_event_id)
                       SELECT 'agent_00000000000070008000000000000001', 'env_local', 'claude-code',
                         'p', '/', 'running', 1, max(id), max(id) FROM events;
                     INSERT INTO terminals (id, host_id, state, generation, locator, kind,
                       agent_session_id, created_event_id, updated_event_id)
                       SELECT 'term_1', host.id, 'running', 0,
                         '{\"childPid\":\"100\",\"holderPid\":\"10\"}', 'agent',
                         'agent_00000000000070008000000000000001', last.id, last.id
                       FROM host, (SELECT max(id) AS id FROM events) AS last;",
                )
                .unwrap();
        }

        fn code(&self) -> String {
            let issued = send(&self.socket, "POST", "/v1/pairing/codes", &[], None);
            issued.body["code"].as_str().unwrap().to_owned()
        }

        fn pair(&self, code: &str, origin: &str) -> Answer {
            send(
                &self.http,
                "POST",
                "/v1/pairing",
                &[("host", HOST), ("origin", origin)],
                Some(json!({"code": code, "name": "Phone"})),
            )
        }

        /// The cookie a fresh pairing sets, as a browser sends it back, and the device's id.
        fn paired(&self) -> (String, String) {
            let paired = self.pair(&self.code(), OWN);
            let cookie = paired.cookie.unwrap();
            let sent = cookie.split(';').next().unwrap().to_owned();
            (sent, paired.body["deviceId"].as_str().unwrap().to_owned())
        }

        /// Revokes `device` over HTTP, as the browser whose cookie is `cookie`.
        fn revoke(&self, cookie: &str, device: &str) -> Answer {
            let mut headers = vec![("host", HOST), ("origin", OWN)];
            if !cookie.is_empty() {
                headers.push(("cookie", cookie));
            }
            let path = format!("/v1/devices/{device}/revoke");
            send(&self.http, "POST", &path, &headers, None)
        }

        /// The ids of the devices that browser is shown, sorted, and which it is told it is.
        fn listed(&self, cookie: &str) -> (Vec<String>, Value) {
            let body = self.get("/v1/devices", &[("cookie", cookie)]).body;
            let devices = body["devices"].as_array().unwrap();
            let id = |d: &Value| d["id"].as_str().unwrap().to_owned();
            let mut ids: Vec<String> = devices.iter().map(id).collect();
            ids.sort();
            (ids, body["thisDevice"].clone())
        }

        /// Opens a notice that `program` fails; its id.
        fn notice(&self, program: &'static str) -> String {
            let store = self.shared.store.clone();
            let opened = tokio::runtime::Builder::new_current_thread()
                .build()
                .unwrap()
                .block_on(store.run(move |store| store.program_failed(program, "it exited 1")));
            assert!(opened.unwrap().unwrap());
            let state = send(&self.socket, "GET", "/v1/state", &[], None);
            let notices = state.body["notices"].as_array().unwrap();
            let of = |n: &&Value| n["summary"].as_str().unwrap().contains(program);
            let notice = notices.iter().find(of).unwrap();
            notice["id"].as_str().unwrap().to_owned()
        }

        fn get(&self, path: &str, headers: &[(&str, &str)]) -> Answer {
            let mut all = vec![("host", HOST)];
            all.extend_from_slice(headers);
            send(&self.http, "GET", path, &all, None)
        }
    }

    impl Daemon {
        /// The status a real connection to the HTTP router is answered with, as it asks
        /// `/v1/events` for a WebSocket with `extra` headers, each a name and its bytes.
        fn handshake(&self, extra: &[(&str, &[u8])]) -> u16 {
            use std::io::{Read, Write};
            let runtime = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build()
                .unwrap();
            let listener = runtime
                .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
                .unwrap();
            let address = listener.local_addr().unwrap();
            let stop = CancellationToken::new();
            runtime.spawn(crate::accept::serve_on(
                listener,
                self.http.clone(),
                crate::accept::SOCKET,
                stop.clone(),
                tokio_util::task::TaskTracker::new(),
                || {},
            ));
            let epoch = self.shared.store.reader().unwrap().reads().epoch().unwrap();
            let mut head = format!(
                "GET /v1/events?epoch={epoch}&after=0 HTTP/1.1\r\nhost: {HOST}\r\n\
                 upgrade: websocket\r\nsec-websocket-version: 13\r\n\
                 sec-websocket-key: dGhlIHNhbXBsZSBub25jZQ==\r\n"
            )
            .into_bytes();
            for (name, value) in extra {
                head.extend_from_slice(format!("{name}: ").as_bytes());
                head.extend_from_slice(value);
                head.extend_from_slice(b"\r\n");
            }
            head.extend_from_slice(b"\r\n");
            let mut tcp = std::net::TcpStream::connect(address).unwrap();
            tcp.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            tcp.write_all(&head).unwrap();
            let mut line = [0; 12];
            tcp.read_exact(&mut line).unwrap();
            stop.cancel();
            String::from_utf8_lossy(&line[9..]).parse().unwrap()
        }
    }

    /// What axum's WebSocket extractor accepts of `Connection` is looser than what the guards take
    /// for an upgrade, so a handshake the guards took for an ordinary request, and let by the
    /// host, origin and pairing checks an upgrade is held to, must still not be switched.
    #[test]
    fn switches_no_handshake_the_guards_didnt_take_for_an_upgrade() {
        let evil = ("origin", b"https://evil.example".as_slice());
        let own = ("origin", OWN.as_bytes());
        let not_upgrades: [&[u8]; 4] = [
            b"upgradex",
            b"x-upgrade",
            b"upgrade;",
            "upgrade, é".as_bytes(),
        ];
        let open = over_a_store(false);
        assert_eq!(
            [
                open.handshake(&[own, ("connection", b"upgrade")]),
                open.handshake(&[evil, ("connection", b"Keep-Alive, Upgrade")]),
            ],
            [101, 403],
            "an upgrade is switched where its origin is its own, and refused where it isn't"
        );
        let paired = over_a_store(true);
        let (cookie, _) = paired.paired();
        let cookie = ("cookie", cookie.as_bytes());
        assert_eq!(
            [
                paired.handshake(&[cookie, own, ("connection", b"upgrade")]),
                paired.handshake(&[cookie, ("connection", b"upgrade")]),
            ],
            [101, 403],
            "a paired device's upgrade is switched with its origin and refused without"
        );
        let answered = not_upgrades.map(|connection| {
            [
                open.handshake(&[evil, ("connection", connection)]),
                paired.handshake(&[cookie, ("connection", connection)]),
            ]
        });
        assert_eq!(
            answered,
            [[404, 404]; 4],
            "answers to Connection: upgradex, x-upgrade, upgrade; and upgrade, é"
        );
    }

    /// The gate sits outside the caller guard, so a store failing as it reads a device's cookie
    /// closes an upgrade's connection itself.
    #[test]
    fn closes_the_connection_of_an_upgrade_when_the_store_fails_reading_its_device() {
        let daemon = over_a_store(true);
        let (cookie, _) = daemon.paired();
        rusqlite::Connection::open(&daemon.path)
            .unwrap()
            .execute_batch("ALTER TABLE devices RENAME TO devices_gone")
            .unwrap();
        let seen = |answer: Answer| (answer.status, answer.connection);
        let cookie = ("cookie", cookie.as_str());
        assert_eq!(
            [
                seen(daemon.get(
                    "/v1/events",
                    &[cookie, ("upgrade", "websocket"), ("connection", "upgrade")]
                )),
                seen(daemon.get("/v1/events", &[cookie])),
            ],
            [(500, Some("close".to_owned())), (500, None)]
        );
    }

    fn unpaired() -> Value {
        json!({"error": "unpaired", "message": "pair this browser: run `bazhen devices pair`"})
    }

    #[test]
    fn trades_a_code_once_for_a_device_whose_cookie_the_gate_then_lets_by() {
        let daemon = over_a_store(true);
        let code = daemon.code();
        let first = daemon.pair(&code, OWN);
        let again = daemon.pair(&code, OWN);
        let cookie = first.cookie.clone().unwrap();
        let sent = cookie.split(';').next().unwrap();
        assert_eq!(
            (
                first.status,
                &first.body["name"],
                first.body["deviceId"]
                    .as_str()
                    .map(|id| id.starts_with("dev_")),
                cookie
                    .strip_prefix("bazhen_device=")
                    .and_then(|rest| rest.split(';').next())
                    .map(devices::well_formed),
                cookie.ends_with("; Path=/v1; Max-Age=86400; HttpOnly; SameSite=Strict"),
                (again.status, again.body),
                daemon.get("/v1/state", &[("cookie", sent)]).status,
                daemon.get("/v1/state", &[]).body,
            ),
            (
                200,
                &json!("Phone"),
                Some(true),
                Some(true),
                true,
                (
                    401,
                    json!({"error": "pairing_failed", "message": "that code is wrong or has expired"})
                ),
                200,
                unpaired(),
            )
        );
    }

    /// The views are the human's, so a paired device reads them, and an unpaired browser doesn't.
    #[test]
    fn lets_a_paired_device_read_the_human_s_views_and_no_unpaired_browser() {
        let daemon = over_a_store(true);
        let (cookie, _) = daemon.paired();
        let read = |headers: &[(&str, &str)]| {
            let answer = daemon.get("/v1/views/needs_you", headers);
            (answer.status, answer.body.get("body").is_some())
        };
        assert_eq!(
            [read(&[("cookie", cookie.as_str())]), read(&[])],
            [(200, true), (401, false)]
        );
    }

    /// A caller whose socket no readable process holds, each that may hold it the human's, as a
    /// browser's through `ssh -L` is, is the human only with the cookie of a device paired the
    /// same way: not with none, not with one paired on the host, and not with one whose pairing
    /// only said, in its headers, that it came through a proxy.
    #[test]
    fn lets_a_caller_through_a_forwarder_by_only_with_a_device_paired_through_one() {
        let daemon = over_a_store(false);
        let pair = |router: &Router, headers: &[(&str, &str)]| {
            let mut all = vec![("host", HOST), ("origin", OWN)];
            all.extend_from_slice(headers);
            let paired = send(
                router,
                "POST",
                "/v1/pairing",
                &all,
                Some(json!({"code": daemon.code(), "name": "Phone"})),
            );
            let cookie = paired.cookie.unwrap();
            cookie.split(';').next().unwrap().to_owned()
        };
        let through = pair(&daemon.forwarder, &[]);
        let on_the_host = pair(&daemon.http, &[]);
        let said = pair(
            &daemon.http,
            &[
                ("x-forwarded-for", "127.0.0.1"),
                ("forwarded", "for=127.0.0.1"),
            ],
        );
        let state = |cookie: Option<&str>| {
            let mut headers = vec![("host", HOST)];
            headers.extend(cookie.map(|c| ("cookie", c)));
            let answer = send(&daemon.forwarder, "GET", "/v1/state", &headers, None);
            (answer.status, answer.body)
        };
        let (let_by, answered) = state(Some(&through));
        assert_eq!((let_by, answered.get("error")), (200, None));
        let refused = (401, unpaired_through_a_forwarder());
        assert_eq!(
            [state(None), state(Some(&on_the_host)), state(Some(&said)),],
            [refused.clone(), refused.clone(), refused]
        );
    }

    /// What a caller through a forwarder is told until it has paired through it.
    fn unpaired_through_a_forwarder() -> Value {
        json!({"error": "unpaired", "message": crate::callers::UNHELD})
    }

    /// A route only the human may use says to pair as any other does, not that an agent can't use
    /// it, and an upgrade is told by its status alone, on a connection closed after it.
    #[test]
    fn tells_an_unpaired_caller_through_a_forwarder_to_pair_on_a_humans_route_and_an_upgrade() {
        let daemon = over_a_store(false);
        let own = [("host", HOST), ("origin", OWN)];
        let upgrade = [
            &own[..],
            &[("connection", "upgrade"), ("upgrade", "websocket")],
        ]
        .concat();
        let told = |method: &str, path: &str, headers: &[(&str, &str)]| {
            let answer = send(&daemon.forwarder, method, path, headers, None);
            (answer.status, answer.connection, answer.body)
        };
        assert_eq!(
            [
                told("POST", "/v1/pairing/codes", &own),
                told("GET", "/v1/views", &upgrade),
            ],
            [
                (401, None, unpaired_through_a_forwarder()),
                (401, Some("close".to_owned()), json!("")),
            ]
        );
    }

    /// A caller through a forwarder whose socket an agent's process may hold unseen is let in
    /// nowhere, nor told to pair, on a request and on an upgrade, though it carries the cookie of a
    /// device paired through one: it is told to try again, in words that name no process.
    #[test]
    fn refuses_a_caller_through_a_forwarder_an_agent_may_be_and_never_tells_it_to_pair() {
        let daemon = over_a_store(false);
        let own = [("host", HOST), ("origin", OWN)];
        let paired = send(
            &daemon.forwarder,
            "POST",
            "/v1/pairing",
            &own,
            Some(json!({"code": daemon.code(), "name": "Phone"})),
        );
        let cookie = paired.cookie.unwrap();
        let carried = [&own[..], &[("cookie", cookie.split(';').next().unwrap())]].concat();
        let upgrade = [
            &carried[..],
            &[("connection", "upgrade"), ("upgrade", "websocket")],
        ]
        .concat();
        daemon.runs_an_agent_under_pid_100();
        let maybe_an_agents = crate::testing::from_port_1000(http_router(
            Shared {
                peers: crate::peer::through_a_forwarder(vec![960, 950]),
                ..daemon.shared.clone()
            },
            Gate {
                allow: guard::allowlists(7900, &[], &[]),
                pairing_required: false,
            },
        ));
        let told = |path: &str, headers: &[(&str, &str)]| {
            let answer = send(&maybe_an_agents, "GET", path, headers, None);
            (answer.status, answer.retry_after, answer.body)
        };
        let why = "Bazhen couldn't tell whether you or one of your agents is asking; \
                   try again in a moment";
        let again = (
            503,
            Some("1".to_owned()),
            json!({"error": "unavailable", "message": why}),
        );
        assert_eq!(
            [
                told("/v1/state", &own),
                told("/v1/state", &carried),
                told("/v1/views", &upgrade),
            ],
            [again.clone(), again.clone(), again]
        );
    }

    /// Where no process that may hold a caller's socket unseen is read, as on macOS, a caller
    /// whose socket no readable process holds is refused, the one whose descriptors are hidden
    /// unread: even from a device paired through a forwarder, which is let through where it is.
    #[test]
    fn refuses_a_forwarded_devices_caller_no_readable_process_holds_where_none_unseen_is_read() {
        let daemon = over_a_store(false);
        let paired = send(
            &daemon.forwarder,
            "POST",
            "/v1/pairing",
            &[("host", HOST), ("origin", OWN)],
            Some(json!({"code": daemon.code(), "name": "Phone"})),
        );
        let cookie = paired.cookie.unwrap();
        let cookie = cookie.split(';').next().unwrap();
        let unread = crate::testing::from_port_1000(http_router(
            Shared {
                peers: crate::peer::through_a_forwarder_reading_no_candidate(vec![960]),
                ..daemon.shared.clone()
            },
            Gate {
                allow: guard::allowlists(7900, &[], &[]),
                pairing_required: false,
            },
        ));
        let state = |router: &Router| {
            let answer = send(
                router,
                "GET",
                "/v1/state",
                &[("host", HOST), ("cookie", cookie)],
                None,
            );
            (answer.status, answer.body["error"].clone())
        };
        assert_eq!(
            [state(&daemon.forwarder), state(&unread)],
            [(200, Value::Null), (403, json!("forbidden"))]
        );
    }

    /// A caller that changed while it was read is told to try again in a second, as one read
    /// again soon may be read for sure.
    #[test]
    fn tells_a_caller_that_changed_while_it_was_read_to_try_again_in_a_second() {
        let daemon = over_a_store(false);
        let answer = send(
            &daemon.changing,
            "GET",
            "/v1/state",
            &[("host", HOST)],
            None,
        );
        assert_eq!(
            (
                answer.status,
                answer.retry_after,
                answer.body["error"].clone()
            ),
            (503, Some("1".to_owned()), json!("unavailable"))
        );
    }

    #[test]
    fn refuses_a_pairing_naming_the_rule_it_breaks_and_counts_each_bound_in_code_points() {
        let daemon = over_a_store(true);
        let ask = |body: Value| {
            let answer = send(
                &daemon.http,
                "POST",
                "/v1/pairing",
                &[("host", HOST), ("origin", OWN)],
                Some(body),
            );
            (answer.status, answer.body)
        };
        let invalid =
            |message: &str| (400, json!({"error": "invalid_request", "message": message}));
        let emoji = |n: usize| "\u{1f600}".repeat(n);
        assert_eq!(
            [
                ask(json!({"code": emoji(32), "name": emoji(64)})),
                ask(json!({"code": emoji(33)})),
                ask(json!({"code": "c", "name": emoji(65)})),
                ask(json!({"code": "c", "name": null})),
                ask(json!({"name": "n"})),
                ask(json!({"code": 5})),
                ask(json!(["c"])),
            ],
            [
                (
                    401,
                    json!({"error": "pairing_failed", "message": "that code is wrong or has expired"})
                ),
                invalid("code is at most 32 characters"),
                invalid("name is at most 64 characters"),
                invalid("invalid type: null, expected a string at line 1 column 23"),
                invalid("missing field `code` at line 1 column 12"),
                invalid("invalid type: integer `5`, expected a string at line 1 column 9"),
                invalid("the body is not a JSON object"),
            ]
        );
    }

    #[test]
    fn refuses_a_dismissal_whose_key_is_past_its_bound_or_that_is_no_object() {
        let daemon = over_a_store(true);
        let dismiss = |body: Value| {
            let answer = send(
                &daemon.socket,
                "POST",
                "/v1/notices/notice_1/dismiss",
                &[],
                Some(body),
            );
            (answer.status, answer.body)
        };
        let invalid =
            |message: &str| (400, json!({"error": "invalid_request", "message": message}));
        // No notice is open, so a key the edge takes reaches the store, which answers a conflict.
        assert_eq!(
            [
                dismiss(json!({"idempotencyKey": "\u{1f600}".repeat(200)})).1["error"].clone(),
                dismiss(json!({"idempotencyKey": "\u{1f600}".repeat(201)})).1["error"].clone(),
            ],
            [json!("conflict"), json!("invalid_request")]
        );
        assert_eq!(
            [
                dismiss(json!({"idempotencyKey": "k".repeat(201)})),
                dismiss(json!({"idempotencyKey": ""})),
                dismiss(json!(["k"])),
            ],
            [
                invalid("idempotencyKey is 1 to 200 characters, and doesn't start with layer:"),
                invalid("idempotencyKey is 1 to 200 characters, and doesn't start with layer:"),
                invalid("the body must carry an idempotencyKey"),
            ]
        );
    }

    #[test]
    fn pairs_over_https_with_the_host_cookie_and_needs_an_origin() {
        let daemon = admitting(true, &["https://bazhen.example.com".to_owned()]);
        let https = daemon.pair(&daemon.code(), "https://bazhen.example.com");
        let no_origin = send(
            &daemon.http,
            "POST",
            "/v1/pairing",
            &[("host", HOST)],
            Some(json!({"code": daemon.code()})),
        );
        assert_eq!(
            (
                https
                    .cookie
                    .as_deref()
                    .map(|c| c.starts_with("__Host-bazhen_device=")
                        && c.ends_with(
                            "; Secure; Path=/; Max-Age=2592000; HttpOnly; SameSite=Strict"
                        )),
                (no_origin.status, no_origin.body),
            ),
            (
                Some(true),
                (403, json!({"error": "origin_not_allowed", "message": ""}))
            )
        );
    }

    #[test]
    fn dismisses_a_notice_for_a_paired_device_as_for_the_owner_a_pairing_opening_none() {
        let daemon = over_a_store(true);
        let (cookie, device) = daemon.paired();
        let state = || send(&daemon.socket, "GET", "/v1/state", &[], None).body;
        assert_eq!(state()["notices"], json!([]));
        let theirs = daemon.notice("notify");
        let ours = daemon.notice("approve");
        let seen = daemon.get("/v1/state", &[("cookie", &cookie)]);
        assert_eq!(seen.body["notices"][0]["actions"], json!(["dismiss"]));
        let by_device = send(
            &daemon.http,
            "POST",
            &format!("/v1/notices/{theirs}/dismiss"),
            &[("host", HOST), ("origin", OWN), ("cookie", &cookie)],
            Some(json!({"idempotencyKey": "k1"})),
        );
        let by_owner = || {
            send(
                &daemon.socket,
                "POST",
                &format!("/v1/notices/{ours}/dismiss"),
                &[],
                Some(json!({"idempotencyKey": "k2"})),
            )
        };
        let (dismissed, replayed) = (by_owner(), by_owner());
        assert_eq!(
            (by_device.status, dismissed.status, replayed.body),
            (200, 200, dismissed.body)
        );
        let after = state();
        let closed = |n: usize| {
            let notice = &after["notices"][n];
            (&notice["state"], &notice["closedFrom"]["id"])
        };
        assert_eq!(
            [closed(0), closed(1)],
            [
                (&json!("closed"), &json!(device)),
                (&json!("closed"), &Value::Null)
            ]
        );
    }

    #[test]
    fn opens_again_a_dismissed_notice_only_for_the_owner_never_a_paired_device() {
        let daemon = over_a_store(true);
        let (cookie, _) = daemon.paired();
        let notice = daemon.notice("notify");
        let key = |key: &str| Some(json!({ "idempotencyKey": key }));
        let dismissed = send(
            &daemon.socket,
            "POST",
            &format!("/v1/notices/{notice}/dismiss"),
            &[],
            key("d"),
        );
        let path = format!("/v1/needs/{notice}/reopen");
        let by_device = send(
            &daemon.http,
            "POST",
            &path,
            &[("host", HOST), ("origin", OWN), ("cookie", &cookie)],
            key("r1"),
        );
        let by_owner = send(&daemon.socket, "POST", &path, &[], key("r2"));
        let after = send(&daemon.socket, "GET", "/v1/state", &[], None);
        assert_eq!(
            (
                dismissed.status,
                (by_device.status, by_device.body),
                by_owner.status,
                &after.body["notices"][0]["state"],
            ),
            (
                200,
                (
                    409,
                    json!({
                        "error": "conflict",
                        "message": format!("notice {notice} can't be opened again by this device")
                    })
                ),
                200,
                &json!("open"),
            )
        );
    }

    #[test]
    fn finds_a_paired_device_only_in_a_request_the_gate_let_through_as_one() {
        let id = DeviceId::parse("dev_0190a7b2c3d47e8f9a0b1c2d3e4f5a6b").unwrap();
        let device = Viewer::Device {
            id: id.clone(),
            name: "Phone".to_owned(),
            required: true,
            forwarded: false,
        };
        let runtime = crate::testing::try_runtime().unwrap();
        let found = [Some(device), Some(Viewer::OwnerLoopback), None].map(|viewer| {
            let mut request = Request::new(Body::empty());
            if let Some(viewer) = viewer {
                request.extensions_mut().insert(viewer);
            }
            let (mut parts, _) = request.into_parts();
            runtime.block_on(PairedDevice::from_request_parts(&mut parts, &()))
        });
        assert_eq!(
            found,
            [Ok(PairedDevice(id)), Err(NotPaired), Err(NotPaired)]
        );
    }

    #[test]
    fn switches_the_approver_on_only_from_a_paired_device_and_off_from_the_socket() {
        let daemon = over_a_store(false);
        let (cookie, _) = daemon.paired();
        let on = || {
            let store = daemon.shared.store.reader().unwrap();
            store.reads().approver_on().unwrap()
        };
        let switched = |router, on: Value, cookie: Option<&str>| {
            let mut headers = vec![("host", HOST), ("origin", OWN)];
            headers.extend(cookie.map(|cookie| ("cookie", cookie)));
            let body = Some(json!({ "on": on }));
            let answer = send(router, "POST", "/v1/approver", &headers, body);
            (answer.status, answer.body)
        };
        let unpaired = (
            403,
            json!({
                "error": "forbidden",
                "message": "only a paired device can do this: pair this browser first",
            }),
        );
        let refused = [
            switched(&daemon.socket, json!(true), None),
            switched(&daemon.http, json!(true), None),
        ];
        assert_eq!((refused, on()), ([unpaired.clone(), unpaired], false));
        let unread = switched(&daemon.http, json!("yes"), Some(&cookie));
        assert_eq!((unread.0, on()), (400, false));
        let done = (200, json!({}));
        assert_eq!(
            (switched(&daemon.http, json!(true), Some(&cookie)), on()),
            (done.clone(), true)
        );
        assert_eq!(
            (switched(&daemon.socket, json!(false), None), on()),
            (done, false)
        );
    }

    #[test]
    fn tries_the_approver_only_from_a_paired_device() {
        let daemon = over_a_store(false);
        let (cookie, _) = daemon.paired();
        let tried = |router, cookie: Option<&str>| {
            let mut headers = vec![("host", HOST), ("origin", OWN)];
            headers.extend(cookie.map(|cookie| ("cookie", cookie)));
            let answer = send(router, "POST", "/v1/approver/try", &headers, None);
            (answer.status, answer.body["error"].clone())
        };
        assert_eq!(
            [
                tried(&daemon.socket, None),
                tried(&daemon.http, None),
                // This daemon has no approver, which only one let through is told.
                tried(&daemon.http, Some(&cookie)),
            ],
            [
                (404, Value::Null),
                (403, json!("forbidden")),
                (503, json!("unavailable")),
            ]
        );
    }

    #[test]
    fn revokes_a_device_so_its_cookie_no_longer_passes_and_lists_it_no_more() {
        let daemon = over_a_store(true);
        let (cookie, device) = daemon.paired();
        let listed = send(&daemon.socket, "GET", "/v1/devices", &[], None);
        let revoked = send(
            &daemon.socket,
            "POST",
            &format!("/v1/devices/{device}/revoke"),
            &[],
            None,
        );
        let unknown = send(
            &daemon.socket,
            "POST",
            "/v1/devices/dev_nobody/revoke",
            &[],
            None,
        );
        assert_eq!(
            (
                listed.body["devices"].as_array().map(Vec::len),
                (revoked.status, revoked.body),
                daemon.get("/v1/state", &[("cookie", &cookie)]).body,
                send(&daemon.socket, "GET", "/v1/devices", &[], None).body,
                (unknown.status, unknown.body),
            ),
            (
                Some(1),
                (200, json!({})),
                unpaired(),
                json!({"devices": [], "thisDevice": null}),
                (
                    404,
                    json!({"error": "not_found", "message": "no device dev_nobody"})
                ),
            )
        );
    }

    #[test]
    fn pairs_the_desktop_app_over_the_socket_alone_and_never_lists_or_revokes_it() {
        let daemon = over_a_store(true);
        let ask =
            |router, headers: &[_]| send(router, "POST", "/v1/pairing/desktop", headers, None);
        let stranger = ask(&daemon.http, &[("host", HOST), ("origin", OWN)]);
        let (phone, phone_id) = daemon.paired();
        let over_http = ask(
            &daemon.http,
            &[("host", HOST), ("origin", OWN), ("cookie", &phone)],
        );
        let sent = |answer: &Answer| {
            let cookie = answer.cookie.clone().unwrap();
            cookie.split(';').next().unwrap().to_owned()
        };
        let first = ask(&daemon.socket, &[]);
        let second = ask(&daemon.socket, &[]);
        let id = second.body["deviceId"].as_str().unwrap().to_owned();
        let status = |cookie: &str| daemon.get("/v1/state", &[("cookie", cookie)]).status;
        assert_eq!((stranger.status, over_http.status), (401, 404));
        assert_eq!(
            [
                status(&sent(&first)),
                status(&sent(&second)),
                status(&phone)
            ],
            [401, 200, 200]
        );
        assert_eq!(
            daemon.listed(&sent(&second)),
            (vec![phone_id], json!(id.clone()))
        );
        assert_eq!(daemon.revoke(&phone, &id).status, 404);
        assert_eq!(status(&sent(&second)), 200);
    }

    /// The app pairs by itself, so it must not end the code a person is typing in on their phone.
    #[test]
    fn leaves_a_live_code_good_when_the_desktop_app_pairs() {
        let daemon = over_a_store(true);
        let code = daemon.code();
        let desktop = send(&daemon.socket, "POST", "/v1/pairing/desktop", &[], None);
        assert_eq!((desktop.status, daemon.pair(&code, OWN).status), (200, 200));
    }

    /// A copy of the store put at its path, as one restored from before a device was revoked,
    /// holds the device unrevoked: its cookie is still refused, as the gate reads no file but the
    /// store's. Health reads none of the store's rows past the gate, so only the gate refuses it.
    #[test]
    fn refuses_a_revoked_devices_cookie_once_an_older_copy_of_the_store_is_put_at_its_path() {
        let daemon = over_a_store(true);
        let (cookie, device) = daemon.paired();
        let elsewhere = crate::testing::TempDir::new("paired-copy");
        let copy = elsewhere.path().join("copy.db");
        rusqlite::Connection::open(&daemon.path)
            .unwrap()
            .execute("VACUUM INTO ?1", [copy.to_str().unwrap()])
            .unwrap();
        let revoked = send(
            &daemon.socket,
            "POST",
            &format!("/v1/devices/{device}/revoke"),
            &[],
            None,
        );
        let dir = daemon.path.parent().unwrap();
        std::fs::remove_dir_all(dir).unwrap();
        std::fs::create_dir_all(dir).unwrap();
        std::fs::copy(&copy, &daemon.path).unwrap();
        let cookie = [("cookie", cookie.as_str())];
        assert_eq!(
            (
                revoked.status,
                daemon.get("/v1/health", &cookie).status,
                daemon.get("/v1/state", &cookie).status
            ),
            (200, 500, 500)
        );
    }

    #[test]
    fn tells_a_client_past_its_attempts_when_to_try_again() {
        let daemon = over_a_store(true);
        let code = daemon.code();
        for _ in 0..5 {
            daemon.pair("WRONGONE", OWN);
        }
        let limited = daemon.pair(&code, OWN);
        assert_eq!(
            (limited.status, limited.retry_after.is_some(), limited.body),
            (
                429,
                true,
                json!({"error": "rate_limited", "message": "too many attempts; wait a minute"})
            )
        );
    }

    #[test]
    fn refuses_a_paired_write_that_names_no_origin_where_pairing_is_required() {
        let daemon = over_a_store(true);
        let (cookie, _) = daemon.paired();
        // No notice is open, so a write past the guard reaches the store, which answers a conflict.
        let dismissal = json!({"idempotencyKey": "d1"});
        let write = |origin: Option<&str>| {
            let mut headers = vec![("host", HOST), ("cookie", cookie.as_str())];
            headers.extend(origin.map(|o| ("origin", o)));
            send(
                &daemon.http,
                "POST",
                "/v1/notices/notice_1/dismiss",
                &headers,
                Some(dismissal.clone()),
            )
            .status
        };
        assert_eq!(
            (
                write(None),
                write(Some(OWN)),
                over_a_store(false).get("/v1/health", &[]).status
            ),
            (403, 409, 200)
        );
    }

    /// A paired device's upgrade that names no origin is told 403 alone, as the TypeScript daemon
    /// refused it; the same request that doesn't upgrade reads as it did, and a write that names
    /// no origin is still told why.
    #[test]
    fn refuses_a_paired_upgrade_that_names_no_origin_with_403_alone() {
        let daemon = over_a_store(true);
        let (cookie, _) = daemon.paired();
        let seen = |answer: Answer| (answer.status, answer.connection, answer.body);
        let paired = [("cookie", cookie.as_str())];
        assert_eq!(
            [
                seen(daemon.get(
                    "/v1/events",
                    &[
                        paired[0],
                        ("upgrade", "websocket"),
                        ("connection", "upgrade")
                    ]
                )),
                seen(daemon.get("/v1/events", &paired)),
                seen(send(
                    &daemon.http,
                    "POST",
                    "/v1/notices/notice_1/dismiss",
                    &[("host", HOST), paired[0]],
                    Some(json!({"idempotencyKey": "d1"})),
                )),
            ],
            [
                (403, Some("close".to_owned()), json!("")),
                (404, None, json!("404 Not Found")),
                (
                    403,
                    None,
                    json!({"error": "origin_not_allowed", "message": ""})
                ),
            ]
        );
    }

    #[test]
    fn sets_the_cookie_again_an_hour_on_only_for_the_page_itself() {
        let daemon = over_a_store(true);
        let (cookie, device) = daemon.paired();
        let fresh = daemon.get("/v1/state", &[("cookie", &cookie)]);
        rusqlite::Connection::open(&daemon.path)
            .unwrap()
            .execute(
                "UPDATE devices SET last_seen_at = '2020-01-01T00:00:00.000Z' WHERE id = ?",
                [&device],
            )
            .unwrap();
        // Long idle on loopback has lapsed it; an hour and a bit hasn't.
        let lapsed = daemon.get("/v1/state", &[("cookie", &cookie)]);
        let hour_ago = format!(
            "{:.3}",
            jiff::Timestamp::now() - jiff::SignedDuration::from_mins(61)
        );
        rusqlite::Connection::open(&daemon.path)
            .unwrap()
            .execute(
                "UPDATE devices SET last_seen_at = ? WHERE id = ?",
                [&hour_ago, &device],
            )
            .unwrap();
        let cross = daemon.get(
            "/v1/state",
            &[("cookie", &cookie), ("sec-fetch-site", "cross-site")],
        );
        let own = daemon.get(
            "/v1/state",
            &[("cookie", &cookie), ("sec-fetch-site", "same-origin")],
        );
        let then = daemon.get("/v1/state", &[("cookie", &cookie)]);
        assert_eq!(
            (
                fresh.cookie,
                lapsed.status,
                (cross.status, cross.cookie),
                own.cookie.map(|c| c.starts_with(&format!("{cookie};"))),
                then.cookie,
            ),
            (None, 401, (200, None), Some(true), None)
        );
    }

    /// Lets `device` lapse: last seen long ago, over loopback.
    fn lapse(daemon: &Daemon, device: &str) {
        rusqlite::Connection::open(&daemon.path)
            .unwrap()
            .execute(
                "UPDATE devices SET last_seen_at = '2020-01-01T00:00:00.000Z' WHERE id = ?",
                [device],
            )
            .unwrap();
    }

    type Client = tungstenite::WebSocket<std::net::TcpStream>;

    /// The daemon's HTTP API served on a port of its own, until dropped.
    struct Listening {
        address: std::net::SocketAddr,
        stop: CancellationToken,
        runtime: tokio::runtime::Runtime,
    }

    impl Drop for Listening {
        fn drop(&mut self) {
            self.stop.cancel();
        }
    }

    fn listen(daemon: &Daemon, pairing_required: bool) -> Listening {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let listener = runtime
            .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
            .unwrap();
        let address = listener.local_addr().unwrap();
        let gate = Gate {
            allow: guard::allowlists(address.port(), &[], &[]),
            pairing_required,
        };
        let stop = CancellationToken::new();
        runtime.spawn(crate::accept::serve_on(
            listener,
            crate::testing::connected(http_router(daemon.shared.clone(), gate)),
            crate::accept::HTTP,
            stop.clone(),
            tokio_util::task::TaskTracker::new(),
            || {},
        ));
        Listening {
            address,
            stop,
            runtime,
        }
    }

    impl Listening {
        /// The event stream a page holding `cookie` opens.
        fn watch(&self, daemon: &Daemon, cookie: &str) -> Client {
            use tungstenite::client::IntoClientRequest as _;
            let epoch = daemon
                .shared
                .store
                .reader()
                .unwrap()
                .reads()
                .epoch()
                .unwrap();
            let url = format!("ws://{}/v1/events?epoch={epoch}&after=0", self.address);
            let mut request = url.into_client_request().unwrap();
            let origin = format!("http://{}", self.address);
            request
                .headers_mut()
                .insert("origin", origin.parse().unwrap());
            request
                .headers_mut()
                .insert("cookie", cookie.parse().unwrap());
            let tcp = std::net::TcpStream::connect(self.address).unwrap();
            tungstenite::client(request, tcp).unwrap().0
        }
    }

    /// The code of the close frame `ws` is sent within `wait`, skipping every other frame;
    /// `None` if it stays open.
    fn closed_with(ws: &mut Client, wait: Duration) -> Option<u16> {
        ws.get_ref().set_read_timeout(Some(wait)).unwrap();
        loop {
            match ws.read() {
                Ok(tungstenite::Message::Close(frame)) => {
                    return Some(frame.map_or(1005, |f| u16::from(f.code)));
                }
                Ok(_) => {}
                Err(_) => return None,
            }
        }
    }

    const HEARD: Duration = Duration::from_secs(5);
    const QUIET: Duration = Duration::from_millis(300);

    #[test]
    fn ends_a_revoked_devices_streams_as_a_policy_close() {
        let daemon = over_a_store(true);
        let (cookie, device) = daemon.paired();
        let (other, _) = daemon.paired();
        let listening = listen(&daemon, true);
        let mut revoked = listening.watch(&daemon, &cookie);
        let mut kept = listening.watch(&daemon, &other);
        let open = closed_with(&mut revoked, QUIET);
        send(
            &daemon.socket,
            "POST",
            &format!("/v1/devices/{device}/revoke"),
            &[],
            None,
        );
        assert_eq!(
            (
                open,
                closed_with(&mut revoked, HEARD),
                closed_with(&mut kept, QUIET),
            ),
            (None, Some(1008), None)
        );
    }

    /// A device leaves the list only by losing its way in, the streams it holds open included.
    #[test]
    fn a_paired_device_that_removes_itself_from_the_list_is_cut_off() {
        let daemon = over_a_store(true);
        let (cookie, device) = daemon.paired();
        let (other, kept) = daemon.paired();
        let listening = listen(&daemon, true);
        let mut own = listening.watch(&daemon, &cookie);
        let mut others = listening.watch(&daemon, &other);
        let open = closed_with(&mut own, QUIET);
        let revoked = daemon.revoke(&cookie, &device);
        assert_eq!((open, revoked.status, revoked.body), (None, 200, json!({})));
        assert_eq!(
            (
                daemon.get("/v1/state", &[("cookie", &cookie)]).body,
                closed_with(&mut own, HEARD),
                closed_with(&mut others, QUIET),
                daemon.listed(&other),
            ),
            (
                unpaired(),
                Some(1008),
                None,
                (vec![kept.clone()], json!(kept))
            )
        );
    }

    #[test]
    fn a_paired_device_lists_every_device_and_which_it_is_and_removes_another() {
        let daemon = over_a_store(true);
        let (cookie, device) = daemon.paired();
        let (theirs, other) = daemon.paired();
        lapse(&daemon, &other);
        // One past its time is listed still.
        let both = (vec![device.clone(), other.clone()], json!(device));
        assert_eq!(daemon.listed(&cookie), both);
        assert_eq!(daemon.revoke(&cookie, &other).status, 200);
        assert_eq!(
            (
                daemon.listed(&cookie),
                daemon.get("/v1/state", &[("cookie", &theirs)]).body
            ),
            ((vec![device.clone()], json!(device)), unpaired())
        );
    }

    #[test]
    fn a_browser_never_paired_neither_lists_nor_removes_a_device() {
        let daemon = over_a_store(false);
        let (cookie, device) = daemon.paired();
        let listed = daemon.get("/v1/devices", &[]);
        let revoked = daemon.revoke("", &device);
        assert_eq!(
            [
                (listed.status, &listed.body["error"]),
                (revoked.status, &revoked.body["error"])
            ],
            [(403, &json!("forbidden")), (403, &json!("forbidden"))]
        );
        assert_eq!(
            daemon.listed(&cookie),
            (vec![device.clone()], json!(device))
        );
    }

    #[test]
    fn a_paired_device_gets_no_pairing_code() {
        let daemon = over_a_store(true);
        let (cookie, _) = daemon.paired();
        let asked = send(
            &daemon.http,
            "POST",
            "/v1/pairing/codes",
            &[("host", HOST), ("origin", OWN), ("cookie", &cookie)],
            None,
        );
        assert_eq!((asked.status, &asked.body["code"]), (404, &Value::Null));
    }

    #[test]
    fn ends_a_lapsed_devices_streams_that_had_to_pair_and_keeps_those_that_needn_t() {
        let daemon = over_a_store(true);
        let (cookie, device) = daemon.paired();
        let (required, free) = (listen(&daemon, true), listen(&daemon, false));
        let mut needed = required.watch(&daemon, &cookie);
        let mut kept = free.watch(&daemon, &cookie);
        required.runtime.block_on(close_lapsed(&daemon.shared));
        let fresh = closed_with(&mut needed, QUIET);
        lapse(&daemon, &device);
        required.runtime.block_on(close_lapsed(&daemon.shared));
        assert_eq!(
            (
                fresh,
                closed_with(&mut needed, HEARD),
                closed_with(&mut kept, QUIET)
            ),
            (None, Some(1008), None)
        );
    }

    /// A new store made at the store's path knows no device, so a reader of it is refused: the
    /// writer's own connection still reads the store, and a lapsed device's streams still end.
    #[test]
    fn ends_a_lapsed_devices_streams_once_a_new_store_is_made_at_its_path() {
        let daemon = over_a_store(true);
        let (_, device) = daemon.paired();
        lapse(&daemon, &device);
        let streams = CancellationToken::new();
        let hold = daemon.shared.pairing.holds.hold(&device, &streams, true);
        let dir = daemon.path.parent().unwrap();
        std::fs::remove_dir_all(dir).unwrap();
        std::fs::create_dir_all(dir).unwrap();
        drop(bazhen_store::Store::open(&daemon.path).unwrap());
        crate::testing::runtime().block_on(close_lapsed(&daemon.shared));
        assert!(
            hold.cut().has_ended(),
            "the lapsed device's streams were kept"
        );
    }

    #[test]
    fn looks_for_lapsed_devices_a_minute_on_and_stops_when_told() {
        let daemon = over_a_store(true);
        let (_, device) = daemon.paired();
        lapse(&daemon, &device);
        let streams = CancellationToken::new();
        let hold = daemon.shared.pairing.holds.hold(&device, &streams, true);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .start_paused(true)
            .build()
            .unwrap();
        // A blocking task holds paused time still, so each wait here lets the loop catch up.
        let settle =
            || tokio::task::spawn_blocking(|| std::thread::sleep(Duration::from_millis(20)));
        let stop = CancellationToken::new();
        let tasks = tokio_util::task::TaskTracker::new();
        let seen = runtime.block_on(async {
            let looking = tasks.spawn(close_lapsed_every_minute(
                daemon.shared.clone(),
                stop.clone(),
            ));
            tokio::time::sleep(CLOSE_EVERY.saturating_sub(Duration::from_secs(1))).await;
            settle().await.unwrap();
            let early = hold.cut().has_ended();
            tokio::time::sleep(Duration::from_secs(2)).await;
            for _ in 0..100 {
                if hold.cut().has_ended() {
                    break;
                }
                settle().await.unwrap();
            }
            stop.cancel();
            let stopped = tokio::time::timeout(Duration::from_secs(1), looking)
                .await
                .is_ok();
            (early, hold.cut().has_ended(), stopped)
        });
        assert_eq!(seen, (false, true, true));
    }
}
