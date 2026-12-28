//! Pairing, devices and notices over the API: the gate in front of the HTTP API, which lets a paired
//! device in by its pass, the exchange of a code for a device and of a proof for a pass, the owner's
//! device routes, and dismissing a notice.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use axum::body::Bytes;
use axum::extract::{FromRequestParts, Request, State};
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, Uri, header::SET_COOKIE};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use bazhen_protocol::daemon::ErrorCode;
use bazhen_protocol::edge::{EdgeCheck, Refused, edge, object};
use bazhen_protocol::ids::DeviceId;
use bazhen_protocol::notices::{
    ChallengeResponse, DevicesResponse, DismissNoticeRequest, FileTicketResponse, PairRequest,
    PairResponse, PairingCodeResponse, PassResponse, RevokeDeviceResponse,
};
use bazhen_store::{DeviceRow, DismissError, Dismissal, NewDevice, RevokeError, Revoked};
use tokio_util::sync::CancellationToken;

use crate::devices::{self, Holds};
use crate::guard;
use crate::pairing::PairingCodes;
use crate::passes::{Held, PASS_LIFETIME_MS, Passes};
use crate::proof;
use crate::routes::{
    Gate, PathId, Shared, closed_if_refusing, fail, header, internal, refuse_upgrade, upgrading,
};

/// How often the streams of devices revoked or lapsed since they opened them are closed.
const CLOSE_EVERY: Duration = Duration::from_secs(60);

/// The subprotocol every socket answers; a page can set no header on one, so it sends its pass as
/// another, `bazhen.pass.<pass>`, beside it.
pub(crate) const SUBPROTOCOL: &str = "bazhen";
const PASS_SUBPROTOCOL: &str = "bazhen.pass.";

/// What a request is told that needs a paired device and shows none.
pub(crate) const UNPAIRED: &str = "pair this browser: run `bazhen devices pair`";
/// What a device paired on this computer is told where its caller isn't seen to be on it.
pub(crate) const UNPAIRED_FROM_HERE: &str = "this browser was paired on Bazhen's own computer, and \
     counts only there: pair it again from here, with a code from `bazhen devices pair`";
/// Why nothing pairs, nor gets a pass, on a computer whose processor can't check a proof.
const TOO_OLD: Unproven = Unproven(
    StatusCode::UNPROCESSABLE_ENTITY,
    ErrorCode::Unsupported,
    "This computer's processor is too old to pair browsers",
);
const DPOP: HeaderName = HeaderName::from_static("dpop");
const DPOP_NONCE: HeaderName = HeaderName::from_static("dpop-nonce");

/// The cookies a browser paired before its key did, each as the browser is told to forget it.
const OLD_COOKIES: [&str; 2] = [
    "__Host-bazhen_device=; Secure; Path=/; Max-Age=0; HttpOnly; SameSite=Strict",
    "bazhen_device=; Path=/v1; Max-Age=0; HttpOnly; SameSite=Strict",
];

/// What pairing keeps between requests: the live code, the passes given, and the streams each
/// device holds.
#[derive(Debug, Clone)]
pub(crate) struct Pairing {
    /// Whether this computer's processor can check a proof. Without it nothing pairs or gets a
    /// pass, and the rest of the daemon works as ever.
    pub(crate) can_check: bool,
    pub(crate) codes: Arc<Mutex<PairingCodes>>,
    pub(crate) passes: Passes,
    pub(crate) holds: Holds,
    /// The external origins a code may be entered at, which `bazhen devices pair` prints.
    pub(crate) origins: Arc<Vec<String>>,
}

impl Default for Pairing {
    fn default() -> Self {
        Self {
            can_check: proof::can_check(),
            codes: Arc::default(),
            passes: Passes::default(),
            holds: Holds::default(),
            origins: Arc::default(),
        }
    }
}

/// Who a request is, as the routes that answer per viewer need it: a paired device, the owner
/// on loopback, or the owner on the socket.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Viewer {
    /// A paired device, by the name it was paired with, which views of terminals carry.
    Device {
        id: DeviceId,
        name: String,
    },
    OwnerLoopback,
}

/// The paired device a request is from, for a route that takes no one else, as what only the human
/// may decide: a program that runs as them can call loopback and the socket, but holds no device's
/// pass.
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

/// Marks a request whose caller was seen to be the human's own process on this computer. Only the
/// caller guard sets it, from how it read the caller, never from anything the request says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SeenHere;

/// Marks a request the gate let in by a proof of its own, so that nobody looks at what process
/// sent it. Only the gate sets it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Settled;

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

/// What `read` answers of the store, off the writer's thread.
async fn from_store<T: Send + 'static>(
    shared: &Shared,
    read: impl FnOnce(bazhen_store::Reads<'_>) -> rusqlite::Result<T> + Send + 'static,
) -> Result<T, Box<Response>> {
    let store = shared.store.clone();
    match tokio::task::spawn_blocking(move || read(store.reader()?.reads())).await {
        Ok(Ok(found)) => Ok(found),
        Ok(Err(err)) => Err(Box::new(internal(&err))),
        Err(err) => Err(Box::new(internal(&crate::joined::said(&err)))),
    }
}

/// `device`, where it is one still paired; its use is recorded, at most hourly.
async fn standing(
    shared: &Shared,
    device: Option<DeviceRow>,
) -> Result<Option<DeviceRow>, Box<Response>> {
    let now = now_ms();
    let Some(device) = device.filter(|device| !device.revoked && !device.has_lapsed(now)) else {
        return Ok(None);
    };
    let stale = i64::try_from(bazhen_store::TOUCH_EVERY.as_millis()).unwrap_or(i64::MAX);
    if now.saturating_sub(device.last_seen_at_ms) >= stale {
        let id = device.id.clone();
        match shared.store.run(move |store| store.touch_device(&id)).await {
            Ok(Ok(())) => {}
            Ok(Err(err)) => return Err(Box::new(internal(&err))),
            Err(err) => return Err(Box::new(internal(&err))),
        }
    }
    Ok(Some(device))
}

/// The pass a request shows, good or not.
fn pass_of(headers: &HeaderMap) -> Option<String> {
    let bearer = header(headers, "authorization").and_then(|said| {
        let (scheme, pass) = said.split_once(' ')?;
        scheme
            .eq_ignore_ascii_case("bearer")
            .then(|| pass.trim().to_owned())
    });
    bearer.or_else(|| {
        header(headers, "sec-websocket-protocol")?
            .split(',')
            .find_map(|protocol| protocol.trim().strip_prefix(PASS_SUBPROTOCOL))
            .map(str::to_owned)
    })
}

/// The file a request asks for by a link, as its path names it, and the ticket the link carries.
/// `path` is the whole path.
fn ticket_of<'a>(method: &Method, path: &'a str, uri: &'a Uri) -> Option<(&'a str, &'a str)> {
    let address = path.strip_prefix("/v1/files/")?;
    let ticket = uri
        .query()?
        .split('&')
        .find_map(|pair| pair.strip_prefix("ticket="))?;
    matches!(*method, Method::GET | Method::HEAD).then_some((address, ticket))
}

/// Whether a request asks for what a proof in the request itself gives, so that no pass is asked.
fn is_open(method: &Method, path: &str) -> bool {
    method == Method::POST && matches!(path, "/v1/pairing" | "/v1/pass/challenge" | "/v1/pass")
}

/// Whether a request brings a proof of its own, good or not, which the gate then judges alone.
pub(crate) fn proves_itself(request: &Request) -> bool {
    let (method, path) = (request.method(), request.uri().path());
    is_open(method, path)
        || pass_of(request.headers()).is_some()
        || ticket_of(method, path, request.uri()).is_some()
}

/// The pairing gate, on the API only: the page holds no secret. A request that shows a pass is let
/// in by it, or refused: one that doesn't stand never counts as none. A device that stands is the
/// request's [`Viewer`], and where it was paired from elsewhere, nothing more is asked. A request
/// with none goes on to be told by its process, but not where a proxy sent it on or every browser
/// must pair.
pub(crate) async fn gate(State(gated): State<Gated>, request: Request, next: Next) -> Response {
    let upgrade = upgrading(request.headers());
    closed_if_refusing(upgrade, pair_or_refuse(gated, request, next, upgrade).await)
}

async fn pair_or_refuse(gated: Gated, mut request: Request, next: Next, upgrade: bool) -> Response {
    // The API is nested at `/v1`, so the path here is the rest of it.
    let path = format!("/v1{}", request.uri().path());
    let headers = request.headers();
    let forwarded = is_forwarded(headers);
    if is_open(request.method(), &path) {
        if path == "/v1/pairing" {
            // Such a key would lie on this computer, and nothing would say so.
            if forwarded && says_it_is_from_here(headers) {
                let warned = gated.shared.peers.warned();
                warned.not_paired("a proxy on this computer names this computer as its sender");
                return fail(
                    StatusCode::FORBIDDEN,
                    ErrorCode::Forbidden,
                    &open_it_directly(&gated.gate.allow),
                );
            }
        } else {
            request.extensions_mut().insert(Settled);
        }
        return next.run(request).await;
    }
    if let Some(pass) = pass_of(headers) {
        let found = by_pass(&gated, &pass, headers, forwarded).await;
        return match found {
            Ok(device) => {
                if !device.here {
                    request.extensions_mut().insert(Settled);
                }
                request.extensions_mut().insert(Viewer::Device {
                    id: device.id,
                    name: device.name,
                });
                next.run(request).await
            }
            Err(NoWay::Told(_, _)) if upgrade => refuse_upgrade(StatusCode::UNAUTHORIZED),
            Err(NoWay::Told(code, why)) => fail(StatusCode::UNAUTHORIZED, code, why),
            Err(NoWay::Failed(response)) => *response,
        };
    }
    if let Some((address, ticket)) = ticket_of(request.method(), &path, request.uri())
        && !upgrade
    {
        if !gated
            .shared
            .pairing
            .passes
            .opens(ticket, address, steady_ms())
        {
            return crate::files::run_out();
        }
        request.extensions_mut().insert(Settled);
        return next.run(request).await;
    }
    if forwarded || gated.gate.pairing_required {
        if upgrade {
            return refuse_upgrade(StatusCode::UNAUTHORIZED);
        }
        return fail(StatusCode::UNAUTHORIZED, ErrorCode::Unpaired, UNPAIRED);
    }
    request.extensions_mut().insert(Viewer::OwnerLoopback);
    next.run(request).await
}

/// Why a pass lets nobody in.
enum NoWay {
    Told(ErrorCode, &'static str),
    /// The store couldn't say.
    Failed(Box<Response>),
}

/// The device `pass` lets in with a request of `headers`.
async fn by_pass(
    gated: &Gated,
    pass: &str,
    headers: &HeaderMap,
    forwarded: bool,
) -> Result<DeviceRow, NoWay> {
    let (host, origin) = (header(headers, "host"), header(headers, "origin"));
    let held = gated
        .shared
        .pairing
        .passes
        .held(pass, steady_ms())
        .filter(|held| {
            held.origin.as_deref().is_none_or(|bound| {
                guard::counts_at(&gated.gate.allow, bound, host.as_deref(), origin.as_deref())
            })
        })
        .ok_or(NoWay::Told(ErrorCode::PassExpired, "ask for a new pass"))?;
    let device = from_store(&gated.shared, move |reads| reads.device(&held.device))
        .await
        .map_err(NoWay::Failed)?;
    let device = standing(&gated.shared, device)
        .await
        .map_err(NoWay::Failed)?
        .ok_or(NoWay::Told(ErrorCode::Unpaired, UNPAIRED))?;
    if device.here && forwarded {
        return Err(NoWay::Told(ErrorCode::Unpaired, UNPAIRED_FROM_HERE));
    }
    Ok(device)
}

/// Whether a proxy says it sent this request on.
fn is_forwarded(headers: &HeaderMap) -> bool {
    guard::FORWARDING
        .iter()
        .any(|name| headers.contains_key(*name))
}

/// Whether the proxy that sent this request on names this computer alone as where it came from.
fn says_it_is_from_here(headers: &HeaderMap) -> bool {
    guard::from_this_computer(
        header(headers, "x-forwarded-for").as_deref(),
        header(headers, "forwarded").as_deref(),
        header(headers, "x-real-ip").as_deref(),
        guard::is_ours,
    )
}

fn open_it_directly(allow: &guard::Allowlists) -> String {
    let own = allow.hosts.first().map_or("127.0.0.1", String::as_str);
    format!("On Bazhen's computer open http://{own}. From another, forward to that port instead.")
}

/// Why a request proves no key, in words that hold nothing of what it sent.
struct Unproven(StatusCode, ErrorCode, &'static str);

impl Unproven {
    const fn bad(why: &'static str) -> Self {
        Self(StatusCode::BAD_REQUEST, ErrorCode::InvalidRequest, why)
    }
}

impl IntoResponse for Unproven {
    fn into_response(self) -> Response {
        fail(self.0, self.1, self.2)
    }
}

/// The key that signed a request's proof, for a `POST` to `path` from the page of `origin`. The
/// proof's nonce is used up.
fn proven(
    shared: &Shared,
    headers: &HeaderMap,
    origin: &str,
    path: &str,
) -> Result<[u8; 65], Unproven> {
    if !shared.pairing.can_check {
        return Err(TOO_OLD);
    }
    let mut proofs = headers.get_all(DPOP).iter();
    let (Some(sent), None) = (proofs.next(), proofs.next()) else {
        return Err(Unproven::bad("the request needs one DPoP header"));
    };
    let checked = sent
        .to_str()
        .map_err(|_| proof::Refused::Malformed)
        .and_then(|sent| proof::check(sent, &format!("{origin}{path}")))
        .map_err(|refused| Unproven::bad(refused.why()))?;
    if shared.pairing.passes.spend(&checked.nonce, steady_ms()) {
        Ok(checked.key)
    } else {
        Err(Unproven(
            StatusCode::UNAUTHORIZED,
            ErrorCode::PassExpired,
            "the proof's nonce is used up: ask for another",
        ))
    }
}

fn no_origin() -> Response {
    fail(StatusCode::FORBIDDEN, ErrorCode::OriginNotAllowed, "")
}

/// `POST /v1/pass/challenge`: a nonce to prove a key with, and which daemon asks.
pub(crate) async fn challenge(State(shared): State<Shared>) -> Response {
    if !shared.pairing.can_check {
        return TOO_OLD.into_response();
    }
    let daemon_id = match shared.store.run(|store| store.host_id().cloned()).await {
        Ok(Some(id)) => id,
        Ok(None) => return internal(&"the store has no host"),
        Err(err) => return internal(&err),
    };
    let nonce = match shared.pairing.passes.nonce(steady_ms()) {
        Ok(nonce) => nonce,
        Err(err) => return internal(&err),
    };
    let mut response = Json(ChallengeResponse { daemon_id }).into_response();
    if let Ok(nonce) = HeaderValue::from_str(&nonce) {
        response.headers_mut().insert(DPOP_NONCE, nonce);
    }
    response
}

/// `POST /v1/pass`: a pass for the browser whose key signed the request's proof, at the address it
/// was paired at.
pub(crate) async fn pass(State(shared): State<Shared>, headers: HeaderMap) -> Response {
    let Some(origin) = header(&headers, "origin") else {
        return no_origin();
    };
    let key = match proven(&shared, &headers, &origin, "/v1/pass") {
        Ok(key) => key,
        Err(unproven) => return unproven.into_response(),
    };
    let found = match from_store(&shared, move |reads| reads.device_by_key(&key)).await {
        Ok(found) => found.filter(|device| device.origin.as_deref() == Some(&origin)),
        Err(failed) => return *failed,
    };
    match standing(&shared, found).await {
        Ok(Some(device)) => giving(&shared, device.id, Some(origin)),
        Ok(None) => fail(StatusCode::UNAUTHORIZED, ErrorCode::Unpaired, UNPAIRED),
        Err(failed) => *failed,
    }
}

/// `POST /v1/pass/desktop`: a pass for the desktop app on this computer, which asks over the
/// socket, so its window never shows the pairing form.
pub(crate) async fn desktop_pass(State(shared): State<Shared>) -> Response {
    match shared.store.run(bazhen_store::Store::desktop_device).await {
        Ok(Ok(device)) => giving(&shared, device, None),
        Ok(Err(err)) => internal(&err),
        Err(err) => internal(&err),
    }
}

/// A pass for `device`, which counts at `origin` alone where one is named.
pub(crate) fn give(
    shared: &Shared,
    device: DeviceId,
    origin: Option<String>,
) -> std::io::Result<PassResponse> {
    let pass = shared
        .pairing
        .passes
        .give(Held { device, origin }, steady_ms())?;
    Ok(PassResponse {
        pass,
        expires_in_ms: PASS_LIFETIME_MS,
    })
}

/// The answer that gives `device` a pass, as [`give`] does.
fn giving(shared: &Shared, device: DeviceId, origin: Option<String>) -> Response {
    match give(shared, device, origin) {
        Ok(given) => Json(given).into_response(),
        Err(err) => internal(&err),
    }
}

/// `POST /v1/files/<path>`: a ticket that opens that one file by a link.
pub(crate) async fn ticket(State(shared): State<Shared>, uri: Uri) -> Response {
    let address = uri.path().strip_prefix("/files/").unwrap_or_default();
    if crate::files::below(address).is_none() {
        return crate::files::missing();
    }
    match shared.pairing.passes.ticket(address, steady_ms()) {
        Ok(ticket) => Json(FileTicketResponse { ticket }).into_response(),
        Err(err) => internal(&err),
    }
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
        Ok(code) => {
            tracing::info!("bazhen: gave out a pairing code, in place of any before it");
            Json(PairingCodeResponse {
                code,
                expires_at: iso(now_ms() + crate::pairing::CODE_LIFETIME_MS),
                origins: shared.pairing.origins.to_vec(),
            })
            .into_response()
        }
        Err(err) => internal(&err),
    }
}

/// A pairing code traded for a device under the key that signed the request's proof. The code is
/// tried last, so that a request refused for anything else leaves it good. The log says why one is
/// refused, and nothing it sent.
pub(crate) async fn pair(State(shared): State<Shared>, request: Request) -> Response {
    let warned = shared.peers.warned();
    let Some(origin) = header(request.headers(), "origin") else {
        warned.not_paired("its request named no origin");
        return no_origin();
    };
    let here = request.extensions().get::<SeenHere>().is_some() && !is_forwarded(request.headers());
    let (parts, body) = request.into_parts();
    let Ok(body) = axum::body::to_bytes(body, 64 * 1024).await else {
        warned.not_paired("its request couldn't be read");
        return fail(
            StatusCode::BAD_REQUEST,
            ErrorCode::InvalidRequest,
            "the body can't be read",
        );
    };
    let PairRequest { code, name } = match edge::<PairRequest>(&body) {
        Ok(asked) => asked,
        Err(Refused(rule)) => {
            // The rule may quote what was sent.
            warned.not_paired("its request isn't one the pairing form sends");
            return fail(StatusCode::BAD_REQUEST, ErrorCode::InvalidRequest, &rule);
        }
    };
    if !parts.headers.contains_key(DPOP) {
        warned.not_paired("its page is of an older build, which pairs without a key");
        // A page of the build before pairs without a key, and shows these words.
        return fail(
            StatusCode::UNPROCESSABLE_ENTITY,
            ErrorCode::Unsupported,
            "Bazhen was updated: reload this page",
        );
    }
    let public_key = match proven(&shared, &parts.headers, &origin, "/v1/pairing") {
        Ok(key) => key,
        Err(unproven) => {
            warned.not_paired(unproven.2);
            return unproven.into_response();
        }
    };
    let taken = shared
        .pairing
        .codes
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take(&code, steady_ms());
    if let Err(why) = taken {
        warned.not_paired(why.logged());
        return fail(
            StatusCode::UNAUTHORIZED,
            ErrorCode::PairingFailed,
            &why.to_string(),
        );
    }
    let device = NewDevice {
        name: devices::device_name(name.as_deref()),
        public_key,
        origin,
        here,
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
    let mut response = Json(PairResponse {
        device_id: made.device_id,
        name: made.name,
    })
    .into_response();
    for forgotten in OLD_COOKIES {
        response
            .headers_mut()
            .append(SET_COOKIE, HeaderValue::from_static(forgotten));
    }
    response
}

/// The devices still paired, each with when it lapses unless used, and which of them asks. This
/// computer's desktop app isn't one a person paired or could keep out, so it is left out.
pub(crate) async fn list(
    State(shared): State<Shared>,
    OwnerOrDevice(this_device): OwnerOrDevice,
) -> Response {
    let store = shared.store.clone();
    let read = tokio::task::spawn_blocking(move || store.reader()?.reads().devices()).await;
    match read {
        Ok(Ok(devices)) => Json(DevicesResponse {
            devices,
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

/// Every minute until `stop`, closes the streams of each device revoked or lapsed since it opened
/// them.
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
    // The desktop app is no browser and never lapses.
    for id in holding
        .into_iter()
        .filter(|id| !bazhen_store::is_desktop(id))
    {
        match live.iter().find(|d| d.id.as_str() == id) {
            None => shared.pairing.holds.revoke(&id),
            Some(device) => {
                // Another computer's desktop app never lapses, and has no such time.
                let lapses = device.expires_at.as_deref();
                let lapses = lapses.and_then(|at| at.parse::<jiff::Timestamp>().ok());
                if lapses.is_some_and(|at| now >= at.as_millisecond()) {
                    shared.pairing.holds.end(&id);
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
    use crate::testing::Browser;

    const HOST: &str = "127.0.0.1:7900";
    const OWN: &str = "http://127.0.0.1:7900";

    /// The socket's router and an HTTP one that requires pairing, over one store of their own.
    struct Daemon {
        socket: Router,
        http: Router,
        /// The HTTP router as a caller through a forwarder, such as `ssh -L`, reaches it: nobody is
        /// seen to hold its socket.
        forwarder: Router,
        /// The same, but whoever is looked at changes meanwhile, so that one whose process is asked
        /// for is told to try again.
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
                through(crate::peer::through_a_forwarder_reading_no_candidate(vec![
                    960,
                ])),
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

    /// What a request was answered: its status, the cookies it sets, its `DPoP-Nonce`,
    /// `Retry-After` and `Connection`, and its body.
    #[derive(Debug, PartialEq)]
    struct Answer {
        status: u16,
        cookies: Vec<String>,
        nonce: Option<String>,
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
            let cookies = response.headers().get_all("set-cookie").iter();
            let cookies = cookies.map(|v| v.to_str().unwrap().to_owned()).collect();
            let (nonce, retry_after, connection) =
                (text("dpop-nonce"), text("retry-after"), text("connection"));
            let status = response.status().as_u16();
            let bytes = axum::body::to_bytes(response.into_body(), 1 << 20)
                .await
                .unwrap();
            let body = serde_json::from_slice(&bytes)
                .unwrap_or_else(|_| json!(String::from_utf8_lossy(&bytes)));
            Answer {
                status,
                cookies,
                nonce,
                retry_after,
                connection,
                body,
            }
        })
    }

    impl Daemon {
        fn code(&self) -> String {
            let issued = send(&self.socket, "POST", "/v1/pairing/codes", &[], None);
            issued.body["code"].as_str().unwrap().to_owned()
        }

        fn pair(&self, code: &str, origin: &str) -> Answer {
            let page = Page::at(&self.http, HOST, origin);
            page.pair(&Browser::new(), code)
        }

        /// The daemon's own page on this computer, as a browser seen there asks from it.
        fn here(&self) -> Page<'_> {
            Page::at(&self.http, HOST, OWN)
        }

        /// The same page through a forwarder.
        fn elsewhere(&self) -> Page<'_> {
            Page::at(&self.forwarder, HOST, OWN)
        }

        /// The `Authorization` header a browser just paired sends, and its device's id.
        fn paired(&self) -> (String, String) {
            self.here().paired(&Browser::new(), &self.code())
        }

        /// Revokes `device` over HTTP, as the browser that shows `pass`.
        fn revoke(&self, pass: &str, device: &str) -> Answer {
            let mut headers = vec![("host", HOST), ("origin", OWN)];
            if !pass.is_empty() {
                headers.push(("authorization", pass));
            }
            let path = format!("/v1/devices/{device}/revoke");
            send(&self.http, "POST", &path, &headers, None)
        }

        /// The ids of the devices that browser is shown, sorted, and which it is told it is.
        fn listed(&self, pass: &str) -> (Vec<String>, Value) {
            let body = self.get("/v1/devices", &[("authorization", pass)]).body;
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

    /// A page of the daemon's, as its browser reaches it.
    struct Page<'a> {
        router: &'a Router,
        /// What every request of it says: its host, its origin and what a proxy adds.
        says: Vec<(&'a str, &'a str)>,
        origin: &'a str,
    }

    impl<'a> Page<'a> {
        fn at(router: &'a Router, host: &'a str, origin: &'a str) -> Self {
            Self {
                router,
                says: vec![("host", host), ("origin", origin)],
                origin,
            }
        }

        fn saying(mut self, header: (&'a str, &'a str)) -> Self {
            self.says.push(header);
            self
        }

        fn post(&self, path: &str, more: &[(&str, &str)], body: Option<Value>) -> Answer {
            send(
                self.router,
                "POST",
                path,
                &[&self.says, more].concat(),
                body,
            )
        }

        fn proof(&self, browser: &Browser, path: &str) -> String {
            let nonce = self.post("/v1/pass/challenge", &[], None).nonce.unwrap();
            let url = format!("{}{path}", self.origin);
            browser.proof(&url, &nonce).unwrap()
        }

        fn pair(&self, browser: &Browser, code: &str) -> Answer {
            let proof = self.proof(browser, "/v1/pairing");
            let asked = json!({"code": code, "name": "Phone"});
            self.post("/v1/pairing", &[("dpop", &proof)], Some(asked))
        }

        fn pass(&self, browser: &Browser) -> Answer {
            let proof = self.proof(browser, "/v1/pass");
            self.post("/v1/pass", &[("dpop", &proof)], None)
        }

        /// The `Authorization` header of a pass just given to `browser`.
        fn shown(&self, browser: &Browser) -> String {
            let given = self.pass(browser);
            assert_eq!(given.status, 200, "{given:?}");
            format!("Bearer {}", given.body["pass"].as_str().unwrap())
        }

        /// Pairs `browser` with `code`: what it shows then, and its device's id.
        fn paired(&self, browser: &Browser, code: &str) -> (String, String) {
            let paired = self.pair(browser, code);
            assert_eq!(paired.status, 200, "{paired:?}");
            let id = paired.body["deviceId"].as_str().unwrap().to_owned();
            (self.shown(browser), id)
        }

        /// What reading the state is answered with `pass`: its status and error.
        fn state(&self, pass: &str) -> (u16, Value) {
            let headers = [&self.says[..], &[("authorization", pass)]].concat();
            let answer = send(self.router, "GET", "/v1/state", &headers, None);
            (answer.status, answer.body["error"].clone())
        }
    }

    const IN: (u16, Value) = (200, Value::Null);

    fn told(error: &str) -> (u16, Value) {
        (401, json!(error))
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
        let (pass, _) = paired.paired();
        let shown = ("authorization", pass.as_bytes());
        assert_eq!(
            [
                paired.handshake(&[shown, own, ("connection", b"upgrade")]),
                paired.handshake(&[shown, ("connection", b"upgrade")]),
            ],
            [101, 101],
            "a paired device's upgrade is switched by its pass, which no page elsewhere can send"
        );
        let answered = not_upgrades.map(|connection| {
            [
                open.handshake(&[evil, ("connection", connection)]),
                paired.handshake(&[shown, ("connection", connection)]),
            ]
        });
        assert_eq!(
            answered,
            [[404, 404]; 4],
            "answers to Connection: upgradex, x-upgrade, upgrade; and upgrade, é"
        );
    }

    /// The gate sits outside the caller guard, so a store failing as it reads a pass's device
    /// closes an upgrade's connection itself.
    #[test]
    fn closes_the_connection_of_an_upgrade_when_the_store_fails_reading_its_device() {
        let daemon = over_a_store(true);
        let (pass, _) = daemon.paired();
        rusqlite::Connection::open(&daemon.path)
            .unwrap()
            .execute_batch("ALTER TABLE devices RENAME TO devices_gone")
            .unwrap();
        let seen = |answer: Answer| (answer.status, answer.connection);
        let shown = ("authorization", pass.as_str());
        assert_eq!(
            [
                seen(daemon.get(
                    "/v1/events",
                    &[shown, ("upgrade", "websocket"), ("connection", "upgrade")]
                )),
                seen(daemon.get("/v1/events", &[shown])),
            ],
            [(500, Some("close".to_owned())), (500, None)]
        );
    }

    fn unpaired() -> Value {
        json!({"error": "unpaired", "message": "pair this browser: run `bazhen devices pair`"})
    }

    #[test]
    fn trades_a_code_once_for_a_device_whose_pass_the_gate_then_lets_by() {
        let daemon = over_a_store(true);
        let (code, browser) = (daemon.code(), Browser::new());
        let first = daemon.here().pair(&browser, &code);
        let again = daemon.here().pair(&Browser::new(), &code);
        let given = daemon.here().pass(&browser);
        let pass = format!("Bearer {}", given.body["pass"].as_str().unwrap());
        assert_eq!(
            (
                first.status,
                &first.body["name"],
                first.body["deviceId"]
                    .as_str()
                    .map(|id| id.starts_with("dev_")),
                (again.status, again.body),
                &given.body["expiresInMs"],
                daemon.get("/v1/state", &[("authorization", &pass)]).status,
                daemon.get("/v1/state", &[]).body,
            ),
            (
                200,
                &json!("Phone"),
                Some(true),
                (
                    401,
                    json!({"error": "pairing_failed", "message": "That code was used already. Run `bazhen devices pair` again for a new one."})
                ),
                &json!(600_000),
                200,
                unpaired(),
            )
        );
    }

    #[test]
    fn logs_why_a_browser_was_not_paired_once_a_minute_and_never_what_it_sent() {
        let said = crate::shells::tests::Said::default();
        let _logging = said.logging();
        let daemon = over_a_store(true);
        let page = daemon.here();
        for _ in 0..3 {
            page.pair(&Browser::new(), "SECRE-TCODE");
        }
        let code = daemon.code();
        page.pair(&Browser::new(), "SECRE-TCODE");
        page.post("/v1/pairing", &[], Some(json!({"code": code})));
        page.post(
            "/v1/pairing",
            &[("dpop", "SECRETPROOF")],
            Some(json!({"code": code})),
        );
        page.post("/v1/pairing", &[], Some(json!({"code": 987_654})));
        let why = [
            "no code is waiting here, so its code may be another computer's",
            "its code isn't the one given here",
            "its page is of an older build, which pairs without a key",
            "the proof can't be read",
            "its request isn't one the pairing form sends",
        ];
        assert_eq!(
            (
                why.map(|why| said.times(&format!("didn't pair a browser: {why}"))),
                said.times("didn't pair a browser: "),
                said.times("gave out a pairing code"),
            ),
            ([1; 5], 5, 1),
            "{}",
            said.text()
        );
        for sent in ["SECRE", "TCODE", "SECRETPROOF", "987654", code.as_str()] {
            assert_eq!(said.times(sent), 0, "{sent}: {}", said.text());
        }
    }

    /// A browser paired by the build before has a cookie that lets nothing in any more.
    #[test]
    fn has_a_browser_forget_its_old_cookies_as_it_pairs() {
        let daemon = over_a_store(true);
        let paired = daemon.pair(&daemon.code(), OWN);
        let forgets = |name: &str, path: &str| {
            paired.cookies.iter().any(|cookie| {
                cookie.starts_with(&format!("{name}=;"))
                    && cookie.contains(path)
                    && cookie.contains("; Max-Age=0;")
            })
        };
        assert!(forgets("bazhen_device", "; Path=/v1;"), "{paired:?}");
        assert!(
            forgets("__Host-bazhen_device", "; Secure; Path=/;"),
            "{paired:?}"
        );
    }

    /// The views are the human's, so a paired device reads them, and an unpaired browser doesn't.
    #[test]
    fn lets_a_paired_device_read_the_human_s_views_and_no_unpaired_browser() {
        let daemon = over_a_store(true);
        let (pass, _) = daemon.paired();
        let read = |headers: &[(&str, &str)]| {
            let answer = daemon.get("/v1/views/needs_you", headers);
            (answer.status, answer.body.get("body").is_some())
        };
        assert_eq!(
            [read(&[("authorization", pass.as_str())]), read(&[])],
            [(200, true), (401, false)]
        );
    }

    /// Nobody is seen to hold the socket of a caller through a forwarder, as a browser's through
    /// `ssh -L` is: it is let in by the pass of a device paired from elsewhere alone.
    #[test]
    fn lets_a_caller_through_a_forwarder_in_only_by_a_device_paired_from_elsewhere() {
        let daemon = over_a_store(false);
        let (through, _) = daemon.elsewhere().paired(&Browser::new(), &daemon.code());
        let (on_the_host, _) = daemon.paired();
        assert_eq!(daemon.elsewhere().state(&through), IN);
        assert_eq!(daemon.elsewhere().state(""), told("unpaired"));
        let answer = send(
            &daemon.forwarder,
            "GET",
            "/v1/state",
            &[("host", HOST), ("authorization", &on_the_host)],
            None,
        );
        assert_eq!(
            (answer.status, answer.body),
            (
                401,
                json!({"error": "unpaired", "message": UNPAIRED_FROM_HERE})
            )
        );
    }

    /// sshd's own process holds the socket of what an `ssh -L` forwards. Where it can be read, a
    /// browser there pairs as one nobody is seen to hold the socket of: as a device from elsewhere.
    /// A browser on this computer needs no code.
    #[test]
    fn asks_a_browser_through_sshd_to_pair_and_lets_it_in_as_a_device_from_elsewhere() {
        let daemon = over_a_store(false);
        let router = |name| {
            let shared = Shared {
                peers: crate::peer::held_by(name),
                ..daemon.shared.clone()
            };
            let gate = Gate {
                allow: guard::allowlists(7900, &[], &[]),
                pairing_required: false,
            };
            crate::testing::from_port_1000(http_router(shared, gate))
        };
        let (sshd, firefox) = (router("sshd-session"), router("firefox"));
        let page = Page::at(&sshd, HOST, OWN);
        assert_eq!(
            [page.state(""), Page::at(&firefox, HOST, OWN).state("")],
            [told("unpaired"), IN]
        );
        let upgrade = [
            ("host", HOST),
            ("origin", OWN),
            ("connection", "upgrade"),
            ("upgrade", "websocket"),
        ];
        assert_eq!(send(&sshd, "GET", "/v1/views", &upgrade, None).status, 401);
        let (pass, _) = page.paired(&Browser::new(), &daemon.code());
        assert_eq!(
            [page.state(&pass), daemon.elsewhere().state(&pass)],
            [IN, IN]
        );
        let (on_the_host, _) = daemon.paired();
        let shown = [("host", HOST), ("authorization", on_the_host.as_str())];
        let answer = send(&sshd, "GET", "/v1/state", &shown, None);
        assert_eq!(
            (answer.status, &answer.body["message"]),
            (401, &json!(UNPAIRED_FROM_HERE))
        );
    }

    /// Where whoever is looked at is told to try again, one that shows the pass of a device paired
    /// from elsewhere is answered: nobody looked. One paired here is looked at.
    #[test]
    fn looks_at_no_process_where_a_device_paired_from_elsewhere_shows_its_pass() {
        let daemon = over_a_store(false);
        let (through, _) = daemon.elsewhere().paired(&Browser::new(), &daemon.code());
        let (on_the_host, _) = daemon.paired();
        let changing = Page::at(&daemon.changing, HOST, OWN);
        assert_eq!(changing.state(&through), IN);
        let again = (503, json!("unavailable"));
        assert_eq!(changing.state(&on_the_host), again);
        assert_eq!(changing.state(""), again);
    }

    /// A key kept on this computer can be read there, so its pass counts only where no proxy says
    /// it sent the request on, whatever address it names.
    #[test]
    fn lets_a_device_paired_here_in_only_where_no_proxy_sent_its_request_on() {
        let daemon = over_a_store(false);
        let (here, _) = daemon.paired();
        let through = |header: &'static str| {
            let page = daemon.here().saying((header, "127.0.0.1"));
            (page.state(&here), page.state(""))
        };
        assert_eq!(daemon.here().state(&here), IN);
        for header in guard::FORWARDING {
            let unpaired = (told("unpaired"), told("unpaired"));
            assert_eq!(through(header), unpaired, "{header}");
        }
    }

    /// A pass shown that doesn't stand is refused, though its caller would be let in with none.
    #[test]
    fn refuses_a_pass_that_doesnt_stand_and_never_takes_it_for_none() {
        let daemon = over_a_store(false);
        let says = |headers: &[(&str, &str)]| {
            let answer = daemon.get("/v1/state", headers);
            (answer.status, answer.body["error"].clone())
        };
        assert_eq!(says(&[]), IN);
        // A scheme that isn't ours, as a proxy's own sign-in leaves, is no pass.
        assert_eq!(says(&[("authorization", "Basic dTpw")]), IN);
        for shown in [
            ("authorization", "Bearer made-up"),
            ("authorization", "bearer "),
            ("sec-websocket-protocol", "bazhen, bazhen.pass.made-up"),
        ] {
            assert_eq!(says(&[shown]), told("pass_expired"), "{shown:?}");
        }
        // Two lines of it are neither.
        let (pass, _) = daemon.paired();
        let twice = [("authorization", pass.as_str()), ("authorization", &pass)];
        assert_eq!(says(&twice), told("pass_expired"));
    }

    #[test]
    fn ends_a_pass_with_the_daemon_that_gave_it() {
        let daemon = over_a_store(false);
        let (pass, _) = daemon.elsewhere().paired(&Browser::new(), &daemon.code());
        daemon.shared.pairing.passes.forget();
        assert_eq!(daemon.elsewhere().state(&pass), told("pass_expired"));
    }

    /// A pass counts at the address its page has: neither at another the daemon answers at, nor
    /// for a page of another, nor behind a proxy that names a host the pass isn't for.
    #[test]
    fn counts_a_pass_only_at_the_address_it_was_given_for() {
        let outside = "https://bazhen.example.com";
        let daemon = admitting(true, &[outside.to_owned()]);
        let page = Page::at(&daemon.forwarder, "bazhen.example.com", outside);
        let (pass, _) = page.paired(&Browser::new(), &daemon.code());
        assert_eq!(page.state(&pass), IN);
        // A proxy that names the daemon's own host instead.
        let rewritten = Page::at(&daemon.forwarder, HOST, outside);
        assert_eq!(rewritten.state(&pass), IN);
        assert_eq!(daemon.elsewhere().state(&pass), told("pass_expired"));

        let (own, _) = daemon.elsewhere().paired(&Browser::new(), &daemon.code());
        assert_eq!(page.state(&own), told("pass_expired"));
        let no_origin = [("host", "bazhen.example.com"), ("authorization", &own)];
        let read = send(&daemon.forwarder, "GET", "/v1/state", &no_origin, None);
        assert_eq!(read.status, 401);
    }

    /// A tunnel may end at any port of the browser's computer.
    #[test]
    fn serves_a_page_at_another_local_port_once_it_has_paired_there() {
        let daemon = over_a_store(false);
        let (host, origin) = ("127.0.0.1:17955", "http://127.0.0.1:17955");
        let page = Page::at(&daemon.forwarder, host, origin);
        assert_eq!(page.state(""), told("unpaired"));
        let (pass, _) = page.paired(&Browser::new(), &daemon.code());
        assert_eq!(page.state(&pass), IN);
        assert_eq!(daemon.elsewhere().state(&pass), told("pass_expired"));
        // A page of another port, which asks through the browser.
        let other = Page::at(&daemon.forwarder, host, "http://127.0.0.1:5173");
        let refused = (403, json!("origin_not_allowed"));
        assert_eq!(other.state(&pass), refused);
        let asked = other.post("/v1/pass/challenge", &[], None);
        assert_eq!((asked.status, asked.nonce), (403, None));
    }

    /// Why each proof is refused a pass: it was used, is for another request, isn't alone, or none
    /// is there.
    #[test]
    fn gives_a_pass_for_one_fresh_proof_of_that_very_request() {
        let daemon = over_a_store(false);
        let (page, browser) = (daemon.elsewhere(), Browser::new());
        page.paired(&browser, &daemon.code());
        let ask = |proofs: &[&str]| {
            let headers: Vec<_> = proofs.iter().map(|proof| ("dpop", *proof)).collect();
            let answer = page.post("/v1/pass", &headers, None);
            (answer.status, answer.body["error"].clone())
        };
        let good = page.proof(&browser, "/v1/pass");
        assert_eq!(ask(&[&good]), IN);
        assert_eq!(ask(&[&good]), told("pass_expired"), "sent again");
        let invalid = (400, json!("invalid_request"));
        let fresh = || page.proof(&browser, "/v1/pass");
        assert_eq!(ask(&[]), invalid, "none");
        assert_eq!(ask(&[&fresh(), &fresh()]), invalid, "two");
        assert_eq!(ask(&[&page.proof(&browser, "/v1/pairing")]), invalid);
        let theirs = Page::at(&daemon.forwarder, HOST, "http://localhost:7900");
        assert_eq!(ask(&[&theirs.proof(&browser, "/v1/pass")]), invalid);
        let made_up = browser.proof(&format!("{OWN}/v1/pass"), "nonce").unwrap();
        assert_eq!(ask(&[&made_up]), told("pass_expired"), "a nonce not ours");
    }

    #[test]
    fn gives_a_pass_only_to_a_key_still_paired_and_where_it_was_paired() {
        let daemon = over_a_store(false);
        let page = daemon.elsewhere();
        let given = |page: &Page<'_>, browser: &Browser| {
            let answer = page.pass(browser);
            (answer.status, answer.body["error"].clone())
        };
        let [revoked, lapsed, elsewhere] = [0; 3].map(|_| Browser::new());
        let (pass, id) = page.paired(&revoked, &daemon.code());
        let (old, long_ago) = page.paired(&lapsed, &daemon.code());
        page.paired(&elsewhere, &daemon.code());
        assert_eq!(given(&page, &Browser::new()), told("unpaired"), "unknown");
        assert_eq!((given(&page, &revoked), given(&page, &lapsed)), (IN, IN));
        send(
            &daemon.socket,
            "POST",
            &format!("/v1/devices/{id}/revoke"),
            &[],
            None,
        );
        lapse(&daemon, &long_ago);
        assert_eq!(given(&page, &revoked), told("unpaired"));
        assert_eq!(given(&page, &lapsed), told("unpaired"));
        assert_eq!(
            [page.state(&pass), page.state(&old)],
            [told("unpaired"), told("unpaired")]
        );
        let other = Page::at(&daemon.forwarder, HOST, "http://localhost:7900");
        assert_eq!(given(&other, &elsewhere), told("unpaired"));
    }

    /// The code is tried last, so whatever else a pairing is refused for leaves it good.
    #[test]
    fn keeps_a_code_good_through_every_pairing_refused_for_something_else() {
        let daemon = over_a_store(false);
        let (code, browser) = (daemon.code(), Browser::new());
        let page = daemon.elsewhere();
        let asked = || Some(json!({"code": code, "name": "Phone"}));
        let answered = |answer: Answer| (answer.status, answer.body["message"].clone());
        let changing = Page::at(&daemon.changing, HOST, OWN);
        assert_eq!(changing.pair(&browser, &code).status, 503);
        assert_eq!(
            answered(page.post("/v1/pairing", &[], asked())),
            (422, json!("Bazhen was updated: reload this page"))
        );
        let wrong = page.proof(&browser, "/v1/pass");
        let refused = page.post("/v1/pairing", &[("dpop", &wrong)], asked());
        assert_eq!(refused.status, 400);
        let from_here = page.saying(("x-forwarded-for", "127.0.0.1, ::1"));
        assert_eq!(
            answered(from_here.pair(&browser, &code)),
            (
                403,
                json!(
                    "On Bazhen's computer open http://127.0.0.1:7900. From another, forward to \
                     that port instead."
                )
            )
        );
        let from_another = daemon.elsewhere().saying(("x-forwarded-for", "192.0.2.7"));
        assert_eq!(from_another.pair(&browser, &code).status, 200);
    }

    /// Which devices count only here: those a caller seen on this computer paired, with no proxy
    /// between.
    #[test]
    fn marks_as_paired_here_only_what_a_caller_seen_here_paired_with_no_proxy_between() {
        let daemon = over_a_store(false);
        let here = |page: Page<'_>| {
            let browser = Browser::new();
            page.pair(&browser, &daemon.code());
            let store = daemon.shared.store.reader().unwrap();
            let device = store.reads().device_by_key(&browser.public_key());
            device.unwrap().unwrap().here
        };
        assert_eq!(
            [
                here(daemon.here()),
                here(daemon.elsewhere()),
                here(daemon.here().saying(("x-forwarded-for", "192.0.2.7"))),
                here(daemon.here().saying(("via", "1.1 proxy"))),
            ],
            [true, false, false, false]
        );
    }

    #[test]
    fn says_why_nothing_pairs_where_the_processor_cant_check_a_proof_and_serves_the_rest() {
        let mut daemon = over_a_store(false);
        daemon.shared.pairing.can_check = false;
        let gate = Gate {
            allow: guard::allowlists(7900, &[], &[]),
            pairing_required: false,
        };
        let http = crate::testing::connected(http_router(daemon.shared.clone(), gate));
        let page = Page::at(&http, HOST, OWN);
        let proof = Browser::new()
            .proof(&format!("{OWN}/v1/pass"), "n")
            .unwrap();
        let asked = Some(json!({"code": "c"}));
        for answer in [
            page.post("/v1/pass/challenge", &[], None),
            page.post("/v1/pass", &[("dpop", &proof)], None),
            page.post("/v1/pairing", &[("dpop", &proof)], asked),
        ] {
            assert_eq!(
                (answer.status, &answer.body["message"]),
                (422, &json!(TOO_OLD.2))
            );
        }
        assert_eq!(page.state(""), IN);
        // The desktop app shows no proof.
        let desktop = send(
            &socket_router(daemon.shared.clone()),
            "POST",
            "/v1/pass/desktop",
            &[],
            None,
        );
        assert_eq!(desktop.status, 200);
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
                (401, None, unpaired()),
                (401, Some("close".to_owned()), json!("")),
            ]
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
        let (page, browser) = (daemon.here(), Browser::new());
        let ask = |body: Value| {
            let proof = page.proof(&browser, "/v1/pairing");
            let answer = page.post("/v1/pairing", &[("dpop", &proof)], Some(body));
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
                    json!({"error": "pairing_failed", "message": "No code is waiting at this Bazhen. Yours may be from another computer: run `bazhen devices pair` on the one this page comes from, and enter the code it prints."})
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
    fn needs_an_origin_to_pair_and_to_get_a_pass() {
        let daemon = over_a_store(true);
        for path in ["/v1/pairing", "/v1/pass"] {
            let asked = Some(json!({"code": daemon.code()}));
            let answer = send(&daemon.http, "POST", path, &[("host", HOST)], asked);
            assert_eq!(
                (answer.status, answer.body),
                (403, json!({"error": "origin_not_allowed", "message": ""})),
                "{path}"
            );
        }
    }

    #[test]
    fn dismisses_a_notice_for_a_paired_device_as_for_the_owner_a_pairing_opening_none() {
        let daemon = over_a_store(true);
        let (pass, device) = daemon.paired();
        let state = || send(&daemon.socket, "GET", "/v1/state", &[], None).body;
        assert_eq!(state()["notices"], json!([]));
        let theirs = daemon.notice("notify");
        let ours = daemon.notice("approve");
        let seen = daemon.get("/v1/state", &[("authorization", &pass)]);
        assert_eq!(seen.body["notices"][0]["actions"], json!(["dismiss"]));
        let by_device = send(
            &daemon.http,
            "POST",
            &format!("/v1/notices/{theirs}/dismiss"),
            &[("host", HOST), ("origin", OWN), ("authorization", &pass)],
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
        let (pass, _) = daemon.paired();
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
            &[("host", HOST), ("origin", OWN), ("authorization", &pass)],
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
        let (pass, _) = daemon.paired();
        let on = || {
            let store = daemon.shared.store.reader().unwrap();
            store.reads().approver_on().unwrap()
        };
        let switched = |router, on: Value, pass: Option<&str>| {
            let mut headers = vec![("host", HOST), ("origin", OWN)];
            headers.extend(pass.map(|pass| ("authorization", pass)));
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
        let unread = switched(&daemon.http, json!("yes"), Some(&pass));
        assert_eq!((unread.0, on()), (400, false));
        let done = (200, json!({}));
        assert_eq!(
            (switched(&daemon.http, json!(true), Some(&pass)), on()),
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
        let (pass, _) = daemon.paired();
        let tried = |router, pass: Option<&str>| {
            let mut headers = vec![("host", HOST), ("origin", OWN)];
            headers.extend(pass.map(|pass| ("authorization", pass)));
            let answer = send(router, "POST", "/v1/approver/try", &headers, None);
            (answer.status, answer.body["error"].clone())
        };
        assert_eq!(
            [
                tried(&daemon.socket, None),
                tried(&daemon.http, None),
                // This daemon has no approver, which only one let through is told.
                tried(&daemon.http, Some(&pass)),
            ],
            [
                (404, Value::Null),
                (403, json!("forbidden")),
                (503, json!("unavailable")),
            ]
        );
    }

    #[test]
    fn revokes_a_device_so_its_pass_no_longer_counts_and_lists_it_no_more() {
        let daemon = over_a_store(true);
        let (pass, device) = daemon.paired();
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
                daemon.get("/v1/state", &[("authorization", &pass)]).body,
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
    fn gives_the_desktop_app_a_pass_over_the_socket_alone_and_never_lists_or_revokes_it() {
        let daemon = over_a_store(true);
        let ask = |router, headers: &[_]| send(router, "POST", "/v1/pass/desktop", headers, None);
        let stranger = ask(&daemon.http, &[("host", HOST), ("origin", OWN)]);
        let (phone, phone_id) = daemon.paired();
        let over_http = ask(
            &daemon.http,
            &[("host", HOST), ("origin", OWN), ("authorization", &phone)],
        );
        assert_eq!((stranger.status, over_http.status), (401, 404));
        let shown = || {
            let given = ask(&daemon.socket, &[]);
            format!("Bearer {}", given.body["pass"].as_str().unwrap())
        };
        let (first, second) = (shown(), shown());
        // Its window's page may have any of the daemon's own addresses, and only here.
        let localhost = Page::at(&daemon.http, HOST, "http://localhost:7900");
        assert_eq!(
            [
                daemon.here().state(&first),
                localhost.state(&second),
                daemon.elsewhere().state(&second),
            ],
            [IN, IN, told("unpaired")]
        );
        let (listed, itself) = daemon.listed(&second);
        let itself = itself.as_str().unwrap();
        assert_eq!(listed, [phone_id]);
        assert!(bazhen_store::is_desktop(itself));
        assert_eq!(daemon.revoke(&phone, itself).status, 404);
        assert_eq!(daemon.here().state(&second), IN);
    }

    /// The `Authorization` header the desktop app of another computer sends, and its device's id.
    fn computer(daemon: &Daemon) -> (String, String) {
        let made = daemon
            .shared
            .store
            .run(|store| store.computer_device("h", "PC"));
        let made = crate::testing::runtime().block_on(made);
        let Ok(Ok(bazhen_store::Computer::Device(device))) = made else {
            panic!("no device was made");
        };
        let given = give(&daemon.shared, device.clone(), None).unwrap();
        (format!("Bearer {}", given.pass), device.to_string())
    }

    /// Its ssh forward makes it a caller nobody is seen to be, at whatever port it has there.
    #[test]
    fn lets_another_computers_desktop_app_in_through_a_forwarder_until_it_is_revoked() {
        let daemon = over_a_store(true);
        let (pass, device) = computer(&daemon);
        let localhost = Page::at(&daemon.forwarder, HOST, "http://localhost:7900");
        let (listed, itself) = daemon.listed(&pass);
        assert_eq!((listed, itself), (vec![device.clone()], json!(device)));
        assert_eq!(
            [daemon.elsewhere().state(&pass), localhost.state(&pass)],
            [IN, IN]
        );
        let (phone, _) = daemon.paired();
        assert_eq!(daemon.revoke(&phone, &device).status, 200);
        assert_eq!(daemon.elsewhere().state(&pass), told("unpaired"));
    }

    #[test]
    fn ends_another_computers_streams_as_it_is_revoked_and_never_as_lapsed() {
        let daemon = over_a_store(true);
        let (pass, device) = computer(&daemon);
        let listening = listen(&daemon, true);
        let mut open = listening.watch(&daemon, &pass);
        lapse(&daemon, &device);
        listening.runtime.block_on(close_lapsed(&daemon.shared));
        let unused = closed_with(&mut open, QUIET);
        let revoked = daemon.revoke(&pass, &device);
        assert_eq!(
            (unused, revoked.status, closed_with(&mut open, HEARD)),
            (None, 200, Some(1008))
        );
    }

    /// A tunnel, or an app at another port, reaches health too, so it says which daemon this is
    /// and what the person calls it only to one let in.
    #[test]
    fn tells_which_daemon_it_is_and_its_computers_name_only_to_a_caller_let_in() {
        let daemon = over_a_store(false);
        daemon.shared.live.replace(crate::in_force::InForce {
            computer_name: Some("Kitchen".to_owned()),
            ..crate::in_force::InForce::default()
        });
        let id = daemon.shared.store.host().unwrap().to_string();
        let (pass, _) = computer(&daemon);
        let asked = |headers: &[(&str, &str)]| {
            let mut says = vec![("host", HOST), ("origin", OWN)];
            says.extend_from_slice(headers);
            send(&daemon.forwarder, "GET", "/v1/health", &says, None)
        };
        let named = |answer: &Answer| {
            let body = answer.body.to_string();
            (answer.status, body.contains(&id), body.contains("Kitchen"))
        };
        let proxied = asked(&[("x-forwarded-for", "192.0.2.1")]);
        assert_eq!(
            [
                named(&asked(&[("authorization", &pass)])),
                named(&asked(&[("authorization", "Bearer wrong")])),
                named(&proxied),
            ],
            [(200, true, true), (401, false, false), (401, false, false)]
        );
        let unshown = asked(&[]);
        assert!(unshown.status >= 400, "{unshown:?}");
        assert_eq!(named(&unshown), (unshown.status, false, false));
    }

    /// The app gets its pass by itself, so it must not end the code a person is typing in on their phone.
    #[test]
    fn leaves_a_live_code_good_when_the_desktop_app_gets_a_pass() {
        let daemon = over_a_store(true);
        let code = daemon.code();
        let desktop = send(&daemon.socket, "POST", "/v1/pass/desktop", &[], None);
        assert_eq!((desktop.status, daemon.pair(&code, OWN).status), (200, 200));
    }

    /// A copy of the store put at its path, as one restored from before a device was revoked,
    /// holds the device unrevoked: its pass is still refused, as the gate reads no file but the
    /// store's. Health reads none of the store's rows past the gate, so only the gate refuses it.
    #[test]
    fn refuses_a_revoked_devices_pass_once_an_older_copy_of_the_store_is_put_at_its_path() {
        let daemon = over_a_store(true);
        let (pass, device) = daemon.paired();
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
        let shown = [("authorization", pass.as_str())];
        assert_eq!(
            (
                revoked.status,
                daemon.get("/v1/health", &shown).status,
                daemon.get("/v1/state", &shown).status
            ),
            (200, 500, 500)
        );
    }

    #[test]
    fn takes_the_right_code_after_many_wrong_ones() {
        let daemon = over_a_store(true);
        let code = daemon.code();
        for _ in 0..30 {
            assert_eq!(daemon.pair("WRONGWRONG", OWN).status, 401);
        }
        assert_eq!(daemon.pair(&code, OWN).status, 200);
    }

    #[test]
    fn records_a_devices_use_hourly_and_ends_one_unused_for_30_days() {
        let daemon = over_a_store(true);
        let (pass, device) = daemon.paired();
        let seen = |ago: jiff::SignedDuration| {
            let db = rusqlite::Connection::open(&daemon.path).unwrap();
            let at = format!("{:.3}", jiff::Timestamp::now() - ago);
            db.execute(
                "UPDATE devices SET last_seen_at = ? WHERE id = ?",
                [&at, &device],
            )
            .unwrap();
            let status = daemon.here().state(&pass);
            let last = "SELECT last_seen_at FROM devices WHERE id = ?";
            let now: String = db.query_row(last, [&device], |row| row.get(0)).unwrap();
            (status, now != at)
        };
        let minutes = jiff::SignedDuration::from_mins;
        let day = 24 * 60;
        assert_eq!(seen(minutes(59)), (IN, false));
        assert_eq!(seen(minutes(61)), (IN, true));
        assert_eq!(seen(minutes(30 * day - 1)), (IN, true));
        assert_eq!(seen(minutes(30 * day)), (told("unpaired"), false));
    }

    /// Lets `device` lapse: last seen long ago.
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
        /// The event stream a page that shows `pass` opens, as a page can: by its subprotocols.
        fn watch(&self, daemon: &Daemon, pass: &str) -> Client {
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
            // As a page forwarded to this port sends them: a pass counts at its page's address alone.
            for (name, value) in [("host", HOST), ("origin", OWN)] {
                request.headers_mut().insert(name, value.parse().unwrap());
            }
            let pass = pass.trim_start_matches("Bearer ");
            request.headers_mut().insert(
                "sec-websocket-protocol",
                format!("bazhen, bazhen.pass.{pass}").parse().unwrap(),
            );
            let tcp = std::net::TcpStream::connect(self.address).unwrap();
            let (socket, answered) = tungstenite::client(request, tcp).unwrap();
            assert_eq!(answered.headers()["sec-websocket-protocol"], "bazhen");
            socket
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
        let (pass, device) = daemon.paired();
        let (other, _) = daemon.paired();
        let listening = listen(&daemon, true);
        let mut revoked = listening.watch(&daemon, &pass);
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
        let (pass, device) = daemon.paired();
        let (other, kept) = daemon.paired();
        let listening = listen(&daemon, true);
        let mut own = listening.watch(&daemon, &pass);
        let mut others = listening.watch(&daemon, &other);
        let open = closed_with(&mut own, QUIET);
        let revoked = daemon.revoke(&pass, &device);
        assert_eq!((open, revoked.status, revoked.body), (None, 200, json!({})));
        assert_eq!(
            (
                daemon.get("/v1/state", &[("authorization", &pass)]).body,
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
        let (pass, device) = daemon.paired();
        let (theirs, other) = daemon.paired();
        lapse(&daemon, &other);
        // One past its time is listed still.
        let both = (vec![device.clone(), other.clone()], json!(device));
        assert_eq!(daemon.listed(&pass), both);
        assert_eq!(daemon.revoke(&pass, &other).status, 200);
        assert_eq!(
            (
                daemon.listed(&pass),
                daemon.get("/v1/state", &[("authorization", &theirs)]).body
            ),
            ((vec![device.clone()], json!(device)), unpaired())
        );
    }

    #[test]
    fn a_browser_never_paired_neither_lists_nor_removes_a_device() {
        let daemon = over_a_store(false);
        let (pass, device) = daemon.paired();
        let listed = daemon.get("/v1/devices", &[]);
        let revoked = daemon.revoke("", &device);
        assert_eq!(
            [
                (listed.status, &listed.body["error"]),
                (revoked.status, &revoked.body["error"])
            ],
            [(403, &json!("forbidden")), (403, &json!("forbidden"))]
        );
        assert_eq!(daemon.listed(&pass), (vec![device.clone()], json!(device)));
    }

    #[test]
    fn a_paired_device_gets_no_pairing_code() {
        let daemon = over_a_store(true);
        let (pass, _) = daemon.paired();
        let asked = send(
            &daemon.http,
            "POST",
            "/v1/pairing/codes",
            &[("host", HOST), ("origin", OWN), ("authorization", &pass)],
            None,
        );
        assert_eq!((asked.status, &asked.body["code"]), (404, &Value::Null));
    }

    #[test]
    fn ends_a_lapsed_devices_streams_and_keeps_the_desktop_apps() {
        let daemon = over_a_store(true);
        let (phone, device) = daemon.paired();
        let given = send(&daemon.socket, "POST", "/v1/pass/desktop", &[], None);
        let desktop = format!("Bearer {}", given.body["pass"].as_str().unwrap());
        let listening = listen(&daemon, true);
        let mut lapsing = listening.watch(&daemon, &phone);
        let mut kept = listening.watch(&daemon, &desktop);
        listening.runtime.block_on(close_lapsed(&daemon.shared));
        let fresh = closed_with(&mut lapsing, QUIET);
        lapse(&daemon, &device);
        listening.runtime.block_on(close_lapsed(&daemon.shared));
        assert_eq!(
            (
                fresh,
                closed_with(&mut lapsing, HEARD),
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
        let hold = daemon.shared.pairing.holds.hold(&device, &streams);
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
        let hold = daemon.shared.pairing.holds.hold(&device, &streams);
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
