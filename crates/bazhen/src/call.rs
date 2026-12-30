//! A call to the daemon: one request over its socket, as the caller this process's environment
//! names, and its answer read as the message the call expects.

use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

use bazhen_client::{Caller, Error, Method, exchange};
use bazhen_protocol::daemon::HealthStatus;
use bazhen_protocol::id::protocol_id;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use tungstenite::WebSocket;
use tungstenite::handshake::HandshakeError;
use tungstenite::handshake::client::Request;

use crate::fmt::printable;
use crate::reply::{LIMITS, Unread, decode};

/// How long a call may take: a daemon that holds one this long is wedged, and not answering.
pub(crate) const CALL: Duration = Duration::from_secs(5);
/// How long a call that starts a harness may take: the daemon answers once the harness is set
/// up, and a cold Codex app-server starts, and picks up the threads bound to it, first.
pub const START: Duration = Duration::from_secs(60);
/// How long a close may take for each terminal it ends: seven seconds where its program won't exit,
/// and three for what an agent left running in its harness's server.
const CLOSE_EACH: Duration = Duration::from_secs(10);
/// How long a daemon that is up takes to answer its health.
const PROBE: Duration = Duration::from_secs(2);
/// How much longer than the daemon may hold a wait the call is given to come back.
pub(crate) const WAIT_MARGIN: Duration = Duration::from_secs(5);

/// What a reply this build can't read means, when the daemon gave it as a success.
pub(crate) const ANOTHER_BUILD: &str =
    "the daemon runs another build of Bazhen: restart it with `bazhen restart`";

/// Said to an agent whose tools are another build's than the daemon: Bazhen was updated since the
/// agent started, so the agent is what has to start again.
const TOOLS_OF_ANOTHER_BUILD: &str = "this agent's tools are of another build of Bazhen than the \
     daemon: start the agent again; Bazhen itself needs no restart";

/// All a probe reads of `/v1/health`, so a daemon of another build still answers it.
#[derive(Deserialize)]
struct Answering {
    status: HealthStatus,
}

/// Why a call came to nothing.
#[derive(Debug)]
pub(crate) enum Failed {
    /// Nothing answers on the socket, or the daemon stopped answering.
    NotRunning,
    /// The daemon answered, but not with what the call expects.
    Refused(String),
    /// The daemon hasn't the route, so it is of another build, as this says.
    NoRoute(String),
    /// The daemon refused the call, with this status and body.
    Rejected(Rejection),
    /// The environment holds a value no request can carry.
    Unsendable(String),
}

/// A call the daemon refused: the path, and the status and body it answered with.
pub(crate) struct Rejection {
    pub(crate) path: String,
    pub(crate) status: u16,
    pub(crate) body: String,
}

impl Rejection {
    /// What the daemon said, in its words alone, where its body says it.
    pub(crate) fn said(&self) -> Option<String> {
        let refusal = serde_json::from_str::<Refusal>(&self.body).ok()?;
        Some(printable(&refusal.message))
    }
}

/// A refusal's body may quote what was sent: it shows only how long it is.
impl std::fmt::Debug for Rejection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Rejection")
            .field("path", &self.path)
            .field("status", &self.status)
            .field("body", &self.body.len())
            .finish()
    }
}

impl Rejection {
    /// Whether the daemon refused the call as `busy`: a close that would end what runs.
    pub(crate) fn busy(&self) -> bool {
        self.status == 409 && self.is("busy")
    }

    /// Whether it did as a launcher's computer isn't connected.
    pub(crate) fn not_connected(&self) -> bool {
        self.is("not_connected")
    }

    fn is(&self, error: &str) -> bool {
        bazhen_json::from_slice(self.body.as_bytes())
            .is_ok_and(|b| b.get("error").and_then(serde_json::Value::as_str) == Some(error))
    }
}

impl Rejection {
    /// What the daemon said of a close it recorded but couldn't finish yet, which stands; none for
    /// any other refusal, after which nothing was done.
    pub(crate) fn closing(&self) -> Option<String> {
        let body = bazhen_json::from_slice(self.body.as_bytes()).ok()?;
        body.get("closing")?.as_str().and_then(|_| self.said())
    }
}

impl std::fmt::Display for Rejection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: HTTP {}: {}", self.path, self.status, self.body)
    }
}

/// How long a close of `terminals`, which the daemon ends one by one, may take.
pub(crate) fn closes_within(terminals: usize) -> Duration {
    let each = u32::try_from(terminals).unwrap_or(u32::MAX);
    CLOSE_EACH.saturating_mul(each).saturating_add(CALL)
}

/// Why a WebSocket didn't open.
#[derive(Debug)]
pub(crate) enum NotOpened {
    /// Nothing answers on the socket, or the daemon stopped answering.
    Unanswered,
    /// The environment holds a value no request can carry.
    Unsendable(String),
    /// The daemon refused it, saying this, where it said anything.
    Refused { status: u16, said: Option<String> },
}

/// The daemon at a socket, called as this process's environment names the caller.
#[derive(Debug, Clone)]
pub(crate) struct Daemon {
    socket: PathBuf,
    caller: Caller,
    /// What a daemon of another build than this one's is said to need.
    pub(crate) another_build: &'static str,
}

impl Daemon {
    /// The WebSocket at `path`, its handshake bounded by `within`; a refusal says `refused` and
    /// its status when it gives no reason.
    pub(crate) fn upgrade(
        &self,
        path: &str,
        refused: &str,
        within: Duration,
    ) -> Result<WebSocket<UnixStream>, Failed> {
        upgrade(&self.socket, &self.caller, path, refused, within)
    }

    /// The same, a refusal as the daemon gave it.
    pub(crate) fn open(
        &self,
        path: &str,
        within: Duration,
    ) -> Result<WebSocket<UnixStream>, NotOpened> {
        open(&self.socket, &self.caller, path, within)
    }

    /// Whether an agent may be reading what is printed.
    pub(crate) fn may_be_for_an_agent(&self) -> bool {
        self.caller.may_be_agent()
    }

    pub(crate) fn at(socket: impl Into<PathBuf>) -> Self {
        Self {
            socket: socket.into(),
            caller: Caller::from_env(),
            another_build: ANOTHER_BUILD,
        }
    }

    /// The daemon at `socket`, called by an agent's tools as `caller`, whatever the environment
    /// says.
    pub(crate) fn as_caller(socket: impl Into<PathBuf>, caller: Caller) -> Self {
        Self {
            socket: socket.into(),
            caller,
            another_build: TOOLS_OF_ANOTHER_BUILD,
        }
    }

    pub(crate) fn socket(&self) -> String {
        self.socket.display().to_string()
    }

    pub(crate) fn get<T: DeserializeOwned>(
        &self,
        path: &str,
        within: Duration,
    ) -> Result<T, Failed> {
        self.call(Method::Get, path, &[], within)
    }

    pub(crate) fn post<T: DeserializeOwned>(
        &self,
        path: &str,
        body: &impl Serialize,
        within: Duration,
    ) -> Result<T, Failed> {
        let body = serde_json::to_vec(body).map_err(|e| Failed::Unsendable(e.to_string()))?;
        self.call(Method::Post, path, &body, within)
    }

    /// A POST with no body, as the commands that take no input are.
    pub(crate) fn post_empty<T: DeserializeOwned>(
        &self,
        path: &str,
        within: Duration,
    ) -> Result<T, Failed> {
        self.call(Method::Post, path, &[], within)
    }

    /// A POST with no body whose answer may be lost: `None` when the request reached the daemon
    /// but its connection broke or its answer was cut short, as a daemon that is stopping may.
    pub(crate) fn post_empty_or_dropped<T: DeserializeOwned>(
        &self,
        path: &str,
        within: Duration,
    ) -> Result<Option<T>, Failed> {
        match self.ask(Method::Post, path, &[], within) {
            Ok(response) => read(&response, path, self.another_build).map(Some),
            Err(Error::Broken(_) | Error::Truncated) => Ok(None),
            Err(e) => Err(unreached(&e)),
        }
    }

    fn call<T: DeserializeOwned>(
        &self,
        method: Method,
        path: &str,
        body: &[u8],
        within: Duration,
    ) -> Result<T, Failed> {
        let response = self
            .ask(method, path, body, within)
            .map_err(|e| unreached(&e))?;
        read(&response, path, self.another_build)
    }

    fn ask(
        &self,
        method: Method,
        path: &str,
        body: &[u8],
        within: Duration,
    ) -> Result<Vec<u8>, Error> {
        exchange(
            &self.socket,
            method,
            path,
            body,
            &self.caller,
            LIMITS,
            within,
        )
    }

    /// Whether the daemon is of this build's protocol. One that isn't may drop a field it doesn't
    /// know from a request, and do the rest.
    pub(crate) fn is_this_build(&self) -> Result<bool, Failed> {
        let health: Built = self.get("/v1/health", CALL)?;
        Ok(health.protocol_id == protocol_id())
    }

    /// The version of the Bazhen that answers, whichever it is.
    pub(crate) fn version(&self) -> Result<String, Failed> {
        self.get::<Versioned>("/v1/health", CALL)
            .map(|says| says.app_version)
    }

    /// Whether a daemon answers on the socket at all. Only its status is read, so `stop` still
    /// stops a daemon of another build.
    pub(crate) fn answers(&self) -> Result<bool, Failed> {
        self.answers_within(PROBE)
    }

    /// Whether a daemon answers on the socket within `within`, or `PROBE` if that is sooner.
    pub(crate) fn answers_within(&self, within: Duration) -> Result<bool, Failed> {
        match self.get::<Answering>("/v1/health", within.min(PROBE)) {
            Ok(Answering {
                status: HealthStatus::Ok,
            }) => Ok(true),
            Err(Failed::NotRunning) => Ok(false),
            Err(e) => Err(e),
        }
    }
}

/// All a check of the daemon's build reads of `/v1/health`, so one of another build answers it.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Built {
    protocol_id: String,
}

/// The same for the daemon's version.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Versioned {
    app_version: String,
}

/// Why an exchange that never brought an answer failed.
fn unreached(e: &Error) -> Failed {
    match e {
        Error::Header { name } => Failed::Unsendable(format!(
            "{} holds a character outside printable ASCII",
            env_name(name)
        )),
        Error::Unreachable { .. } | Error::Broken(_) | Error::Truncated => Failed::NotRunning,
    }
}

/// The answer to a call to `path`, read as the message the call expects; one of another build is
/// said to be so in `another_build`'s words.
fn read<T: DeserializeOwned>(
    response: &[u8],
    path: &str,
    another_build: &str,
) -> Result<T, Failed> {
    decode(response, LIMITS).map_err(|e| match e {
        Unread::Garbled => Failed::NotRunning,
        // A refusal is read by its caller; a success this build can't read, or a route the
        // daemon doesn't have, came from another.
        Unread::Refused { status, body } if status < 300 => {
            Failed::Refused(format!("{path}: HTTP {status}: {body}\n{another_build}"))
        }
        Unread::Refused { status, body } if no_such_route(status, &body) => {
            Failed::NoRoute(format!("{path}: HTTP {status}: {body}\n{another_build}"))
        }
        Unread::Refused { status, body } => Failed::Rejected(Rejection {
            path: path.to_owned(),
            status,
            body,
        }),
    })
}

/// Whether a refusal is the daemon's answer to a route it doesn't have. It refuses a request on a
/// route it has with a JSON error, as a 404 for an unknown task; a route it lacks gets a 404 in
/// plain text.
fn no_such_route(status: u16, body: &str) -> bool {
    status == 404 && serde_json::from_str::<serde::de::IgnoredAny>(body).is_err()
}

/// The variable a request header comes from.
fn env_name(header: &str) -> &'static str {
    if header == "Bazhen-Device-Id" {
        "BAZHEN_DEVICE_ID"
    } else {
        "BAZHEN_AGENT_ID"
    }
}

/// A refusal's body, as far as the person needs it.
#[derive(Deserialize)]
struct Refusal {
    message: String,
}

/// The WebSocket at `path` through the daemon at `socket`, as `caller`, its reads and writes
/// bounded by `within`. A refusal says what the daemon said, else `refused` and its status.
pub(crate) fn upgrade(
    socket: &Path,
    caller: &Caller,
    path: &str,
    refused: &str,
    within: Duration,
) -> Result<WebSocket<UnixStream>, Failed> {
    open(socket, caller, path, within).map_err(|e| match e {
        NotOpened::Unanswered => Failed::NotRunning,
        NotOpened::Unsendable(why) => Failed::Unsendable(why),
        NotOpened::Refused { status: 404, .. } => Failed::Refused(ANOTHER_BUILD.to_owned()),
        NotOpened::Refused { status, said } => Failed::Refused(said.unwrap_or_else(|| {
            let status = tungstenite::http::StatusCode::from_u16(status)
                .map_or_else(|_| status.to_string(), |status| status.to_string());
            format!("{refused}: HTTP {status}")
        })),
    })
}

/// [`upgrade`], a refusal as the daemon gave it.
fn open(
    socket: &Path,
    caller: &Caller,
    path: &str,
    within: Duration,
) -> Result<WebSocket<UnixStream>, NotOpened> {
    let stream = UnixStream::connect(socket).map_err(|_| NotOpened::Unanswered)?;
    stream
        .set_read_timeout(Some(within))
        .and_then(|()| stream.set_write_timeout(Some(within)))
        .map_err(|_| NotOpened::Unanswered)?;
    let mut request = Request::builder()
        .uri(format!("ws://localhost{path}"))
        .header("Host", "localhost")
        .header("Connection", "Upgrade")
        .header("Upgrade", "websocket")
        .header("Sec-WebSocket-Version", "13")
        .header(
            "Sec-WebSocket-Key",
            tungstenite::handshake::client::generate_key(),
        );
    let said = caller
        .headers()
        .map_err(|e| NotOpened::Unsendable(e.to_string()))?;
    for (name, value) in said {
        request = request.header(name, value);
    }
    let request = request
        .body(())
        .map_err(|e| NotOpened::Unsendable(e.to_string()))?;
    match tungstenite::client::client(request, stream) {
        Ok((ws, _)) => Ok(ws),
        Err(HandshakeError::Failure(tungstenite::Error::Http(response))) => {
            let body = response.body().as_deref().unwrap_or_default();
            let said = serde_json::from_slice::<Refusal>(body).map(|r| r.message);
            Err(NotOpened::Refused {
                status: response.status().as_u16(),
                said: said.ok(),
            })
        }
        Err(_) => Err(NotOpened::Unanswered),
    }
}

#[cfg(test)]
mod tests {
    use super::Rejection;
    use crate::redaction::hides_the_secret;

    fn rejected(body: &str) -> Rejection {
        Rejection {
            path: "/v1/agents/a/close".to_owned(),
            status: 409,
            body: body.to_owned(),
        }
    }

    #[test]
    fn only_a_conflict_whose_error_is_busy_is_busy() {
        assert!(rejected(r#"{"error":"busy","message":"m"}"#).busy());
        assert!(!rejected(r#"{"error":"conflict"}"#).busy());
        let wrapped = r#"{"$serde_json::private::RawValue":"{\"error\":\"busy\"}"}"#;
        assert!(!rejected(wrapped).busy(), "{wrapped}");
    }

    #[test]
    fn a_refusal_shows_how_long_its_body_is_but_never_the_body() {
        let refusal = rejected(r#"{"error":"export TOKEN=s3cret"}"#);
        hides_the_secret(&refusal, &["body: 31", "status: 409"]);
    }
}
