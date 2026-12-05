//! The daemon's socket, answering each route with a canned reply and recording every request. A
//! request whose body the daemon would refuse is answered 400, as the daemon answers it; a route
//! it wasn't given answers the plain-text 404 a route the daemon doesn't have gets.

use std::collections::HashMap;
use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};

use bazhen::bazhen_protocol::{agents, daemon, mail, notices, shells, tasks, waits, wire};
use rustix::event::{PollFd, PollFlags, poll};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use super::Res;

/// A request the fake daemon received.
#[derive(Debug, Clone)]
pub(crate) struct Received {
    pub(crate) method: String,
    /// The path as the request line gives it, query and all.
    pub(crate) path: String,
    /// Each header, its name in lower case.
    pub(crate) headers: Vec<(String, String)>,
    /// The JSON body; the text itself when it isn't JSON; none when empty.
    pub(crate) body: Option<Value>,
}

impl Received {
    /// The value of header `name`, in lower case.
    pub(crate) fn header(&self, name: &str) -> Option<String> {
        self.headers
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.clone())
    }

    fn route(&self) -> String {
        format!("{} {}", self.method, self.path)
    }
}

#[derive(Debug)]
struct Reply {
    status: u16,
    kind: &'static str,
    body: String,
}

fn json_reply(status: u16, body: String) -> Reply {
    Reply {
        status,
        kind: "application/json",
        body,
    }
}

fn not_found() -> Reply {
    Reply {
        status: 404,
        kind: "text/plain",
        body: "404 Not Found".into(),
    }
}

/// `value` as a `T` writes it: refused unless it is one, and in the daemon's own field order.
fn typed<T: DeserializeOwned + Serialize>(value: Value) -> Result<String, String> {
    let typed: T = serde_json::from_value(value).map_err(|e| e.to_string())?;
    serde_json::to_string(&typed).map_err(|e| e.to_string())
}

type Route = Arc<dyn Fn(&Received) -> Reply + Send + Sync>;

#[derive(Default)]
struct Shared {
    received: Vec<Received>,
    routes: HashMap<String, Route>,
}

fn lock(shared: &Mutex<Shared>) -> MutexGuard<'_, Shared> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Debug)]
pub(crate) struct FakeDaemon {
    socket: PathBuf,
    shared: Arc<Mutex<Shared>>,
    /// Written to, or dropped, to end the accept loop.
    wake: Option<UnixStream>,
    accepting: Option<JoinHandle<()>>,
}

impl std::fmt::Debug for Shared {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Shared")
            .field("received", &self.received)
            .field("routes", &self.routes.keys().collect::<Vec<_>>())
            .finish_non_exhaustive()
    }
}

impl FakeDaemon {
    pub(crate) fn listen(socket: &Path) -> Res<Self> {
        let listener = UnixListener::bind(socket)?;
        let (wake, woken) = UnixStream::pair()?;
        let shared = Arc::new(Mutex::new(Shared::default()));
        let serving = Arc::clone(&shared);
        let accepting = thread::spawn(move || accept(&listener, &woken, &serving));
        Ok(Self {
            socket: socket.to_owned(),
            shared,
            wake: Some(wake),
            accepting: Some(accepting),
        })
    }

    fn route(&self, route: &str, reply: impl Fn(&Received) -> Reply + Send + Sync + 'static) {
        lock(&self.shared)
            .routes
            .insert(route.to_owned(), Arc::new(reply));
    }

    /// Answers `route` ("GET /v1/state") with `value`, refused here unless it is a `T`.
    pub(crate) fn answer<T: DeserializeOwned + Serialize>(
        &self,
        route: &str,
        value: Value,
    ) -> Res<&Self> {
        let body = typed::<T>(value).map_err(|e| format!("{route}'s answer: {e}"))?;
        self.route(route, move |_| json_reply(200, body.clone()));
        Ok(self)
    }

    /// Takes the CLI's calls to be agent `agent`'s, or the human's as none, as `/v1/caller` says.
    pub(crate) fn takes(&self, agent: Option<&str>) -> Res<&Self> {
        self.answer::<agents::CallerResponse>("GET /v1/caller", json!({ "agentId": agent }))
    }

    /// Refuses `route` as the daemon refuses a command: a status, and an error the protocol names.
    pub(crate) fn fail(&self, route: &str, status: u16, error: Value) -> Res<&Self> {
        let body =
            typed::<daemon::ErrorResponse>(error).map_err(|e| format!("{route}'s refusal: {e}"))?;
        self.route(route, move |_| json_reply(status, body.clone()));
        Ok(self)
    }

    /// Answers `route` with a body no type checks, as a daemon this CLI can't read might.
    pub(crate) fn raw(&self, route: &str, status: u16, body: &str) -> &Self {
        let body = body.to_owned();
        self.route(route, move |_| json_reply(status, body.clone()));
        self
    }

    /// Every request, in the order it came.
    pub(crate) fn received(&self) -> Vec<Received> {
        lock(&self.shared).received.clone()
    }

    /// The requests to `route` ("POST /v1/tasks"), in the order they came.
    pub(crate) fn calls(&self, route: &str) -> Vec<Received> {
        lock(&self.shared)
            .received
            .iter()
            .filter(|r| r.route() == route)
            .cloned()
            .collect()
    }

    /// The body of the `n`th request to `route`.
    pub(crate) fn body(&self, route: &str, n: usize) -> Res<Value> {
        let calls = self.calls(route);
        let call = calls
            .get(n)
            .ok_or_else(|| format!("{route} was called {} time(s), not {}", calls.len(), n + 1))?;
        Ok(call.body.clone().unwrap_or(Value::Null))
    }

    /// The routes the CLI called, in order.
    pub(crate) fn routes(&self) -> Vec<String> {
        lock(&self.shared)
            .received
            .iter()
            .map(Received::route)
            .collect()
    }

    /// Stops answering, as a stopped daemon does: the socket goes before the connections drop, so
    /// a client that sees one drop and looks for the daemon finds no socket, not one that is there
    /// and answers nothing.
    pub(crate) fn stop(&mut self) {
        let Some(accepting) = self.accepting.take() else {
            return;
        };
        let _ = std::fs::remove_file(&self.socket);
        drop(self.wake.take());
        let _ = accepting.join();
    }
}

impl Drop for FakeDaemon {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Serves each connection on a thread of its own until `woken` is written to or closed.
fn accept(listener: &UnixListener, woken: &UnixStream, shared: &Arc<Mutex<Shared>>) {
    loop {
        let mut fds = [
            PollFd::new(listener, PollFlags::IN),
            PollFd::new(woken, PollFlags::IN),
        ];
        match poll(&mut fds, None) {
            Ok(_) => {}
            Err(rustix::io::Errno::INTR) => continue,
            Err(_) => return,
        }
        let [_, wake] = &fds;
        if !wake.revents().is_empty() {
            return;
        }
        let stream = match listener.accept() {
            Ok((stream, _)) => stream,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return,
        };
        let shared = Arc::clone(shared);
        thread::spawn(move || {
            let _ = serve(stream, &shared);
        });
    }
}

/// Reads one request, the only one a CLI sends on a connection, and answers it.
fn serve(stream: UnixStream, shared: &Mutex<Shared>) -> Res<()> {
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut line = String::new();
    reader.read_line(&mut line)?;
    let mut parts = line.trim_end().splitn(3, ' ');
    let method = parts.next().unwrap_or_default().to_owned();
    let path = parts.next().unwrap_or_default().to_owned();
    let mut headers = Vec::new();
    loop {
        line.clear();
        if reader.read_line(&mut line)? == 0 || line == "\r\n" {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            headers.push((name.trim().to_ascii_lowercase(), value.trim().to_owned()));
        }
    }
    let header = |name: &str| {
        headers
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.clone())
    };
    if header("upgrade").is_some() {
        lock(shared).received.push(Received {
            method: "GET".into(),
            path,
            headers,
            body: None,
        });
        return write(stream, not_found());
    }
    let length = header("content-length").map_or(Ok(0), |l| l.parse::<usize>())?;
    let mut bytes = vec![0; length];
    reader.read_exact(&mut bytes)?;
    let text = String::from_utf8_lossy(&bytes).into_owned();
    let parsed = if text.is_empty() {
        Ok(None)
    } else {
        wire::from_slice::<Value>(&bytes).map(Some)
    };
    let Ok(body) = parsed else {
        lock(shared).received.push(Received {
            method,
            path,
            headers,
            body: Some(Value::String(text)),
        });
        let refusal = json!({ "error": "invalid_request", "message": "not JSON" });
        return write(stream, json_reply(400, refusal.to_string()));
    };
    let received = Received {
        method,
        path,
        headers,
        body,
    };
    lock(shared).received.push(received.clone());
    if let Err(message) = check(&received) {
        let refusal = json!({ "error": "invalid_request", "message": message });
        return write(stream, json_reply(400, refusal.to_string()));
    }
    let route = lock(shared).routes.get(&received.route()).cloned();
    write(
        stream,
        route.map_or_else(not_found, |answer| answer(&received)),
    )
}

fn write(mut stream: UnixStream, reply: Reply) -> Res<()> {
    let Reply { status, kind, body } = reply;
    write!(
        stream,
        "HTTP/1.1 {status} {}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\n\
         Connection: close\r\n\r\n{body}",
        reason(status),
        body.len()
    )?;
    Ok(())
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        409 => "Conflict",
        410 => "Gone",
        422 => "Unprocessable Entity",
        500 => "Internal Server Error",
        502 => "Bad Gateway",
        503 => "Service Unavailable",
        _ => "Status",
    }
}

type Check = fn(&Value) -> Result<(), String>;

fn is<T: DeserializeOwned>(value: &Value) -> Result<(), String> {
    T::deserialize(value).map(drop).map_err(|e| e.to_string())
}

/// Each command's request body, by the type the daemon reads it as; `*` is one path segment. A
/// route not listed takes none.
const REQUESTS: &[(&str, Check)] = &[
    ("POST /v1/tasks", is::<tasks::CreateTaskRequest>),
    ("POST /v1/tasks/delegate", is::<tasks::DelegateTaskRequest>),
    ("POST /v1/tasks/*/assign", is::<tasks::AssignTaskRequest>),
    (
        "POST /v1/tasks/*/unassign",
        is::<tasks::UnassignTaskRequest>,
    ),
    ("POST /v1/tasks/*/finish", is::<tasks::FinishTaskRequest>),
    ("POST /v1/tasks/*/notes", is::<tasks::AddTaskNoteRequest>),
    (
        "POST /v1/tasks/*/messages",
        is::<tasks::BroadcastMessageRequest>,
    ),
    ("POST /v1/agents/*/messages", is::<mail::SendMessageRequest>),
    ("POST /v1/agents/*/rename", is::<agents::RenameAgentRequest>),
    ("POST /v1/agents", is::<agents::LaunchAgentRequest>),
    ("POST /v1/agents/*/close", is::<agents::CloseAgentRequest>),
    (
        "POST /v1/agents/*/respawn",
        is::<agents::RespawnAgentRequest>,
    ),
    (
        "POST /v1/agents/*/relaunch",
        is::<agents::RelaunchAgentRequest>,
    ),
    ("POST /v1/agents/*/signal", is::<agents::SignalAgentRequest>),
    ("POST /v1/shells", is::<shells::OpenShellRequest>),
    ("POST /v1/shells/*/close", is::<shells::CloseShellRequest>),
    ("POST /v1/escalations", is::<tasks::EscalateRequest>),
    ("POST /v1/messages/wait", is::<mail::WaitMessagesRequest>),
    ("POST /v1/waits", is::<waits::WaitRequest>),
    ("POST /v1/daemon/env", is::<daemon::EnvRefreshRequest>),
    (
        "POST /v1/notices/*/dismiss",
        is::<notices::DismissNoticeRequest>,
    ),
];

fn fits(pattern: &str, route: &str) -> bool {
    let (mut want, mut got) = (pattern.split('/'), route.split('/'));
    loop {
        match (want.next(), got.next()) {
            (None, None) => return true,
            (Some("*"), Some(segment)) if !segment.is_empty() => {}
            (Some(w), Some(g)) if w == g => {}
            _ => return false,
        }
    }
}

/// Whether the daemon would read `received`'s body: the type its route takes, or none.
fn check(received: &Received) -> Result<(), String> {
    let route = received.route();
    let taken = REQUESTS.iter().find(|(pattern, _)| fits(pattern, &route));
    match (taken, &received.body) {
        (Some((_, is)), Some(body)) => is(body),
        (Some(_), None) => Err("no body".into()),
        (None, None) => Ok(()),
        (None, Some(_)) => Err("this route takes no body".into()),
    }
}
