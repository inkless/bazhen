//! The daemon's socket, answering each route with a canned reply and recording every request. A
//! request whose body the daemon would refuse is answered 400, as the daemon answers it; a route
//! it wasn't given answers the plain-text 404 a route the daemon doesn't have gets.

use std::collections::{HashMap, VecDeque};
use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::Shutdown;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use bazhen::bazhen_protocol::{
    agents, daemon, events, mail, notices, programs, shells, tasks, waits, wire,
};
use rustix::event::{PollFd, PollFlags, poll};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{Res, fixtures};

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

#[derive(Debug, Clone)]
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

/// How a route answers a request.
enum Answer {
    Now(Reply),
    /// Never, as a wedged daemon doesn't answer; the connection stays open until the daemon stops.
    Hang,
    /// After a while, as a long poll does.
    After(Duration, Reply),
    /// Never: the connection is shut unanswered, as a call the CLI gave up on ends.
    Cut,
}

fn too_busy() -> Res<Reply> {
    let said = json!({ "error": "unavailable", "message": "Bazhen is too busy" });
    Ok(json_reply(503, typed::<daemon::ErrorResponse>(said)?))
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

type Route = Arc<dyn Fn(&Received) -> Answer + Send + Sync>;

/// What one `/v1/events` stream the CLI opens is sent, once it is open.
pub(crate) type Serve = Box<dyn FnOnce(&EventStream) -> Res<()> + Send>;

/// How the daemon answers the CLI's `/v1/events` streams.
#[derive(Default)]
enum Events {
    /// As a route it hasn't: 404.
    #[default]
    Absent,
    /// The nth stream gets the nth; one past them is left open, sent nothing.
    Serve(VecDeque<Serve>),
    /// Each stream is refused with this.
    Refuse(Reply),
    /// Each stream gets these frames in the same write as its 101, then is left open.
    WithTheAnswer(Vec<String>),
}

/// How far the daemon got with a call.
#[derive(Debug, Clone, Copy)]
enum Dealt {
    Owed,
    Answered(u16),
    Cut,
    /// Kept open unanswered, as a route that hangs does.
    Held,
}

/// Each call the daemons of one scene received, in order, and how far each got: shared by a
/// daemon and the one that comes back after it, so a run's account holds both.
#[derive(Debug, Clone, Default)]
pub(crate) struct Calls(Arc<Mutex<Vec<(String, Dealt)>>>);

impl Calls {
    fn all(&self) -> MutexGuard<'_, Vec<(String, Dealt)>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Records a call to `route`, its reply owed, and returns its place.
    fn open(&self, route: String) -> usize {
        let mut all = self.all();
        all.push((route, Dealt::Owed));
        all.len() - 1
    }

    fn dealt(&self, n: usize, how: Dealt) {
        if let Some((_, dealt)) = self.all().get_mut(n) {
            *dealt = how;
        }
    }

    pub(crate) fn len(&self) -> usize {
        self.all().len()
    }

    /// Each call from the `from`th on, on one line, saying whether its reply is owed still: a
    /// test's error prints escaped, so lines of their own would run together.
    pub(crate) fn since(&self, from: usize) -> String {
        let all = self.all();
        let calls = all.get(from..).unwrap_or_default();
        if calls.is_empty() {
            return "since the run started the daemon got no call".to_owned();
        }
        let each: Vec<String> = calls
            .iter()
            .map(|(route, dealt)| {
                let how = match dealt {
                    Dealt::Owed => "no reply yet".to_owned(),
                    Dealt::Answered(status) => format!("answered {status}"),
                    Dealt::Cut => "cut unanswered".to_owned(),
                    Dealt::Held => "no reply yet, held open as the route hangs".to_owned(),
                };
                format!("{route} ({how})")
            })
            .collect();
        format!("since the run started the daemon got: {}", each.join("; "))
    }
}

#[derive(Default)]
struct Shared {
    received: Vec<Received>,
    calls: Calls,
    routes: HashMap<String, Route>,
    events: Events,
    /// What the next stream is refused with, once, whatever `events` says.
    busy: Option<Reply>,
    /// Each `/v1/events` stream the CLI opened, in order.
    opened: Vec<EventStream>,
    /// Every connection accepted, shut when the daemon stops, so a call in progress then ends
    /// unanswered as it does when a daemon goes away.
    accepted: Vec<UnixStream>,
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
        Self::recording(socket, &Calls::default(), |_| Ok(()))
    }

    /// A daemon on `socket` answering as `set` says from its first call, each call it receives
    /// recorded in `calls`: `set` runs before it binds, so nothing reaches it half set up.
    pub(crate) fn recording(
        socket: &Path,
        calls: &Calls,
        set: impl FnOnce(&Self) -> Res<()>,
    ) -> Res<Self> {
        let shared = Shared {
            calls: calls.clone(),
            ..Shared::default()
        };
        let mut daemon = Self {
            socket: socket.to_owned(),
            shared: Arc::new(Mutex::new(shared)),
            wake: None,
            accepting: None,
        };
        set(&daemon)?;
        let listener = UnixListener::bind(socket)?;
        let (wake, woken) = UnixStream::pair()?;
        let serving = Arc::clone(&daemon.shared);
        daemon.wake = Some(wake);
        daemon.accepting = Some(thread::spawn(move || accept(&listener, &woken, &serving)));
        Ok(daemon)
    }

    fn route(&self, route: &str, reply: impl Fn(&Received) -> Answer + Send + Sync + 'static) {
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
        self.route(route, move |_| Answer::Now(json_reply(200, body.clone())));
        Ok(self)
    }

    /// Takes the CLI's calls to be agent `agent`'s, or the human's as none, as `/v1/caller` says.
    pub(crate) fn takes(&self, agent: Option<&str>) -> Res<&Self> {
        self.answer::<agents::CallerResponse>("GET /v1/caller", json!({ "agentId": agent }))
    }

    /// Takes the CLI's calls to be `agent`'s, an agent launched in `cwd`, as `/v1/caller` and the
    /// state say.
    pub(crate) fn takes_agent_in(&self, agent: &str, cwd: &Path) -> Res<&Self> {
        let launched = fixtures::agent(agent, "me", json!({ "cwd": cwd.display().to_string() }));
        self.takes(Some(agent))?.answer::<agents::StateSnapshot>(
            "GET /v1/state",
            fixtures::snapshot(json!({ "agents": [launched] })),
        )
    }

    /// Refuses `route` as the daemon refuses a command: a status, and an error the protocol names.
    pub(crate) fn fail(&self, route: &str, status: u16, error: Value) -> Res<&Self> {
        let body =
            typed::<daemon::ErrorResponse>(error).map_err(|e| format!("{route}'s refusal: {e}"))?;
        self.route(route, move |_| {
            Answer::Now(json_reply(status, body.clone()))
        });
        Ok(self)
    }

    /// Answers `route` with a body no type checks, as a daemon this CLI can't read might.
    pub(crate) fn raw(&self, route: &str, status: u16, body: &str) -> &Self {
        let body = body.to_owned();
        self.route(route, move |_| {
            Answer::Now(json_reply(status, body.clone()))
        });
        self
    }

    /// Answers `route` with `values` in turn, each refused here unless it is a `T`; the last is
    /// kept once they run out.
    pub(crate) fn answer_each<T: DeserializeOwned + Serialize>(
        &self,
        route: &str,
        values: Vec<Value>,
    ) -> Res<&Self> {
        let bodies = values
            .into_iter()
            .map(typed::<T>)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("{route}'s answer: {e}"))?;
        let last = bodies.len().checked_sub(1).ok_or("no answers")?;
        let asked = AtomicUsize::new(0);
        self.route(route, move |_| {
            let n = asked.fetch_add(1, Ordering::SeqCst).min(last);
            Answer::Now(json_reply(200, bodies.get(n).cloned().unwrap_or_default()))
        });
        Ok(self)
    }

    /// Answers `route` with `value`, a `T`, once the `timeoutMs` the request gave has passed, as
    /// a long poll that saw nothing happen does.
    pub(crate) fn answer_at_its_timeout<T: DeserializeOwned + Serialize>(
        &self,
        route: &str,
        value: Value,
    ) -> Res<&Self> {
        let body = typed::<T>(value).map_err(|e| format!("{route}'s answer: {e}"))?;
        self.route(route, move |r| {
            let ms = r
                .body
                .as_ref()
                .and_then(|b| b.get("timeoutMs"))
                .and_then(Value::as_u64);
            Answer::After(
                Duration::from_millis(ms.unwrap_or(0)),
                json_reply(200, body.clone()),
            )
        });
        Ok(self)
    }

    /// Leaves the first `hung` calls to `route` unanswered, then answers with `value`, a `T`.
    pub(crate) fn answer_after_hanging<T: DeserializeOwned + Serialize>(
        &self,
        route: &str,
        hung: usize,
        value: Value,
    ) -> Res<&Self> {
        let body = typed::<T>(value).map_err(|e| format!("{route}'s answer: {e}"))?;
        let asked = AtomicUsize::new(0);
        self.route(route, move |_| {
            if asked.fetch_add(1, Ordering::SeqCst) < hung {
                Answer::Hang
            } else {
                Answer::Now(json_reply(200, body.clone()))
            }
        });
        Ok(self)
    }

    /// Answers `route` with `value`, a `T`, `delay` after each call, as the daemon answers a
    /// launch once the harness is set up.
    pub(crate) fn answer_late<T: DeserializeOwned + Serialize>(
        &self,
        route: &str,
        delay: Duration,
        value: Value,
    ) -> Res<&Self> {
        let body = typed::<T>(value).map_err(|e| format!("{route}'s answer: {e}"))?;
        self.route(route, move |_| {
            Answer::After(delay, json_reply(200, body.clone()))
        });
        Ok(self)
    }

    /// Cuts the first call to `route` short unanswered, then answers with `value`, a `T`.
    pub(crate) fn answer_after_cutting<T: DeserializeOwned + Serialize>(
        &self,
        route: &str,
        value: Value,
    ) -> Res<&Self> {
        let body = typed::<T>(value).map_err(|e| format!("{route}'s answer: {e}"))?;
        self.cutting_first(route, json_reply(200, body));
        Ok(self)
    }

    /// Cuts the first call to `route` short unanswered, then refuses it as `fail` does.
    pub(crate) fn fail_after_cutting(&self, route: &str, status: u16, error: Value) -> Res<&Self> {
        let body =
            typed::<daemon::ErrorResponse>(error).map_err(|e| format!("{route}'s refusal: {e}"))?;
        self.cutting_first(route, json_reply(status, body));
        Ok(self)
    }

    fn cutting_first(&self, route: &str, reply: Reply) {
        let asked = AtomicUsize::new(0);
        self.route(route, move |_| {
            if asked.fetch_add(1, Ordering::SeqCst) == 0 {
                Answer::Cut
            } else {
                Answer::Now(reply.clone())
            }
        });
    }

    /// Answers `route` with `value`, a `T`, but the calls `busy` names, counted from 0, with a 503,
    /// as a daemon that has too much to do does.
    pub(crate) fn answer_unless_busy<T: DeserializeOwned + Serialize>(
        &self,
        route: &str,
        busy: impl Fn(usize) -> bool + Send + Sync + 'static,
        value: Value,
    ) -> Res<&Self> {
        let body = typed::<T>(value).map_err(|e| format!("{route}'s answer: {e}"))?;
        let refused = too_busy()?;
        let asked = AtomicUsize::new(0);
        self.route(route, move |_| {
            Answer::Now(if busy(asked.fetch_add(1, Ordering::SeqCst)) {
                refused.clone()
            } else {
                json_reply(200, body.clone())
            })
        });
        Ok(self)
    }

    /// Refuses the next stream alone with a 503, before those `events` serves.
    pub(crate) fn busy_at_the_next_stream(&self) -> Res<&Self> {
        lock(&self.shared).busy = Some(too_busy()?);
        Ok(self)
    }

    /// Cuts every call to `route` short unanswered, as a daemon that went away mid-call does.
    pub(crate) fn cut(&self, route: &str) -> &Self {
        self.route(route, |_| Answer::Cut);
        self
    }

    /// Never answers `route`, as a wedged daemon doesn't.
    pub(crate) fn hang(&self, route: &str) -> &Self {
        self.route(route, |_| Answer::Hang);
        self
    }

    /// Serves `/v1/events`: the CLI's nth stream is sent what `serves[n]` sends.
    pub(crate) fn events(&self, serves: Vec<Serve>) -> &Self {
        lock(&self.shared).events = Events::Serve(serves.into());
        self
    }

    /// Refuses every `/v1/events` stream, as the daemon refuses an upgrade.
    pub(crate) fn refuse_events(&self, status: u16, error: Value) -> Res<&Self> {
        let body = typed::<daemon::ErrorResponse>(error).map_err(|e| format!("a refusal: {e}"))?;
        lock(&self.shared).events = Events::Refuse(json_reply(status, body));
        Ok(self)
    }

    /// Answers the CLI's `/v1/events` streams with `texts` as frames in the same write as the 101,
    /// then leaves them open. The texts go as they are, unchecked.
    pub(crate) fn events_with_the_answer(&self, texts: Vec<String>) -> &Self {
        lock(&self.shared).events = Events::WithTheAnswer(texts);
        self
    }

    /// Each `/v1/events` stream the CLI opened, in order.
    pub(crate) fn opened(&self) -> Vec<EventStream> {
        lock(&self.shared).opened.clone()
    }

    /// Waits until `done` holds of the daemon, for at most 10 s.
    pub(crate) fn until(&self, what: &str, done: impl Fn(&Self) -> bool) -> Res<()> {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !done(self) {
            if Instant::now() >= deadline {
                return Err(format!("the daemon never saw {what}: {:?}", self.routes()).into());
            }
            thread::sleep(Duration::from_millis(5));
        }
        Ok(())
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
        let mut shared = lock(&self.shared);
        for accepted in shared.accepted.drain(..) {
            let _ = accepted.shutdown(Shutdown::Both);
        }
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
        if let Ok(kept) = stream.try_clone() {
            lock(shared).accepted.push(kept);
        }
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
    // A connection closed before its request line is a look at whether anything listens, as
    // the CLI takes when a call goes unanswered; it calls nothing.
    if reader.read_line(&mut line)? == 0 {
        return Ok(());
    }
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
        let received = Received {
            method,
            path,
            headers,
            body: None,
        };
        let call = receive(shared, received.clone());
        return upgrade(stream, &received, shared, &call);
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
        let call = receive(
            shared,
            Received {
                method,
                path,
                headers,
                body: Some(Value::String(text)),
            },
        );
        let refusal = json!({ "error": "invalid_request", "message": "not JSON" });
        return call.answer(stream, json_reply(400, refusal.to_string()));
    };
    let received = Received {
        method,
        path,
        headers,
        body,
    };
    let call = receive(shared, received.clone());
    if let Err(message) = check(&received) {
        let refusal = json!({ "error": "invalid_request", "message": message });
        return call.answer(stream, json_reply(400, refusal.to_string()));
    }
    let route = lock(shared).routes.get(&received.route()).cloned();
    match route.map_or_else(|| Answer::Now(not_found()), |answer| answer(&received)) {
        Answer::Now(reply) => call.answer(stream, reply),
        // The copy kept in `accepted` holds it open until the daemon stops.
        Answer::Hang => {
            call.dealt(Dealt::Held);
            Ok(())
        }
        Answer::After(delay, reply) => {
            thread::sleep(delay);
            call.answer(stream, reply)
        }
        Answer::Cut => {
            stream.shutdown(Shutdown::Both)?;
            call.dealt(Dealt::Cut);
            Ok(())
        }
    }
}

/// A call the daemon received: its place among the scene's calls.
struct Call {
    calls: Calls,
    n: usize,
}

impl Call {
    fn dealt(&self, how: Dealt) {
        self.calls.dealt(self.n, how);
    }

    /// Writes `reply` as `write` does, and records the call answered.
    fn answer(&self, stream: UnixStream, reply: Reply) -> Res<()> {
        let status = reply.status;
        write(stream, reply)?;
        self.dealt(Dealt::Answered(status));
        Ok(())
    }
}

/// Records `received` as a call the daemon got, its reply owed.
fn receive(shared: &Mutex<Shared>, received: Received) -> Call {
    let mut shared = lock(shared);
    let n = shared.calls.open(received.route());
    shared.received.push(received);
    Call {
        calls: shared.calls.clone(),
        n,
    }
}

/// Writes `reply` in one write, as the daemon does: the CLI reads a refused upgrade's body only as
/// far as its read of the head went, and a body in a write of its own can come after that.
fn write(mut stream: UnixStream, reply: Reply) -> Res<()> {
    let Reply { status, kind, body } = reply;
    let text = format!(
        "HTTP/1.1 {status} {}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\n\
         Connection: close\r\n\r\n{body}",
        reason(status),
        body.len()
    );
    stream.write_all(text.as_bytes())?;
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

/// The projects' requests as the work layer reads them, which this crate can't build; the
/// black-box suite sends the CLI's to the daemon itself.
mod projects {
    use serde::{Deserialize, Serialize};

    #[derive(Serialize, Deserialize)]
    #[serde(rename_all = "camelCase", deny_unknown_fields)]
    pub(super) struct Create {
        idempotency_key: String,
        name: String,
        folder: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        worktrees: Option<bool>,
    }

    #[derive(Serialize, Deserialize)]
    #[serde(rename_all = "camelCase", deny_unknown_fields)]
    pub(super) struct ChangeFolder {
        idempotency_key: String,
        folder: String,
    }

    #[derive(Serialize, Deserialize)]
    #[serde(rename_all = "camelCase", deny_unknown_fields)]
    pub(super) struct ChoosePrefix {
        idempotency_key: String,
        prefix: String,
    }

    #[derive(Serialize, Deserialize)]
    #[serde(rename_all = "camelCase", deny_unknown_fields)]
    pub(super) struct SetWorktrees {
        idempotency_key: String,
        worktrees: bool,
    }

    #[derive(Serialize, Deserialize)]
    #[serde(rename_all = "camelCase", deny_unknown_fields)]
    pub(super) struct Forget {
        idempotency_key: String,
    }
}

/// What sets the folder of an agent's own notes, as the work layer reads it.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SetNotesFolder {
    idempotency_key: String,
    folder: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Answering {
    idempotency_key: String,
    body: String,
}

/// A question passed on, as the work layer reads it.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Passing {
    idempotency_key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    agent_id: Option<String>,
}

/// A task to open again, as the work layer reads it.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Reopen {
    idempotency_key: String,
    #[serde(default)]
    note: Option<String>,
}

/// An open task to start on a new agent, as the work layer reads it.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Starting {
    idempotency_key: String,
    harness: agents::HarnessId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    preset: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    cwd: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    started_from: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    launcher: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    launcher_digest: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    effort: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    worktree: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    worktree_of: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    worktree_from: Option<String>,
}

/// What a task waits for and whether it is put off, as the work layer reads it.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Setting {
    idempotency_key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    waits_on: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    put_off: Option<bool>,
}

/// A link on a task and what is said of it, as the work layer reads it.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Linking {
    idempotency_key: String,
    address: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    labels: Option<Vec<tasks::LinkLabel>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    remove: Option<bool>,
}

/// Each command's request body, by the type the daemon reads it as; `*` is one path segment. A
/// route not listed takes none.
const REQUESTS: &[(&str, Check)] = &[
    ("POST /v1/tasks", is::<tasks::CreateTaskRequest>),
    (
        "POST /v1/launchers/*/connect",
        is::<agents::ConnectLauncherRequest>,
    ),
    ("POST /v1/tasks/*/start", is::<Starting>),
    ("POST /v1/tasks/*/finish", is::<tasks::FinishTaskRequest>),
    ("POST /v1/tasks/*/reopen", is::<Reopen>),
    ("POST /v1/tasks/*/set", is::<Setting>),
    ("POST /v1/tasks/*/link", is::<Linking>),
    ("POST /v1/tasks/*/notes", is::<tasks::AddTaskNoteRequest>),
    ("POST /v1/agents/*/messages", is::<mail::SendMessageRequest>),
    ("POST /v1/agents/*/rename", is::<agents::RenameAgentRequest>),
    ("POST /v1/agents/*/notes-folder", is::<SetNotesFolder>),
    ("POST /v1/agents", is::<agents::LaunchAgentRequest>),
    (
        "POST /v1/presets/*/agents",
        is::<agents::LaunchAgentRequest>,
    ),
    ("POST /v1/agents/*/close", is::<agents::CloseAgentRequest>),
    (
        "POST /v1/agents/*/respawn",
        is::<agents::RespawnAgentRequest>,
    ),
    (
        "POST /v1/agents/*/restart",
        is::<agents::RestartAgentRequest>,
    ),
    (
        "POST /v1/agents/*/relaunch",
        is::<agents::RelaunchAgentRequest>,
    ),
    ("POST /v1/agents/*/signal", is::<agents::SignalAgentRequest>),
    ("POST /v1/shells", is::<shells::OpenShellRequest>),
    ("POST /v1/shells/*/close", is::<shells::CloseShellRequest>),
    ("POST /v1/projects", is::<projects::Create>),
    ("POST /v1/projects/*/folder", is::<projects::ChangeFolder>),
    ("POST /v1/projects/*/prefix", is::<projects::ChoosePrefix>),
    (
        "POST /v1/projects/*/worktrees",
        is::<projects::SetWorktrees>,
    ),
    ("POST /v1/projects/*/forget", is::<projects::Forget>),
    ("POST /v1/escalations", is::<tasks::EscalateRequest>),
    (
        "POST /v1/escalations/*/withdraw",
        is::<mail::DismissAttentionRequest>,
    ),
    ("POST /v1/escalations/*/answer", is::<Answering>),
    ("POST /v1/escalations/*/pass", is::<Passing>),
    ("POST /v1/messages/wait", is::<mail::WaitMessagesRequest>),
    ("POST /v1/waits", is::<waits::WaitRequest>),
    ("POST /v1/daemon/env", is::<daemon::EnvRefreshRequest>),
    ("POST /v1/approver", is::<programs::SwitchApproverRequest>),
    (
        "POST /v1/worktrees/*/remove",
        is::<bazhen::bazhen_protocol::worktrees::RemoveWorktreeRequest>,
    ),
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

/// Opens a `/v1/events` stream as the daemon's `Events` say, or refuses it.
fn upgrade(
    mut stream: UnixStream,
    received: &Received,
    shared: &Mutex<Shared>,
    call: &Call,
) -> Res<()> {
    let (first, serve) = {
        let mut shared = lock(shared);
        if let Some(reply) = shared.busy.take() {
            drop(shared);
            return call.answer(stream, reply);
        }
        match &mut shared.events {
            Events::Absent => (None, None),
            Events::Refuse(reply) => {
                let reply = Reply {
                    status: reply.status,
                    kind: reply.kind,
                    body: reply.body.clone(),
                };
                drop(shared);
                return call.answer(stream, reply);
            }
            Events::WithTheAnswer(texts) => (Some(texts.clone()), None),
            Events::Serve(serves) => (Some(Vec::new()), serves.pop_front()),
        }
    };
    let Some(first) = first else {
        return call.answer(stream, not_found());
    };
    let key = received
        .header("sec-websocket-key")
        .ok_or("an upgrade with no Sec-WebSocket-Key")?;
    let accept = tungstenite::handshake::derive_accept_key(key.as_bytes());
    let mut bytes = format!(
        "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\
         Sec-WebSocket-Accept: {accept}\r\n\r\n"
    )
    .into_bytes();
    for text in &first {
        bytes.extend(text_frame(text)?);
    }
    stream.write_all(&bytes)?;
    call.dealt(Dealt::Answered(101));
    let opened = EventStream {
        stream: Arc::new(stream.try_clone()?),
    };
    lock(shared).opened.push(opened.clone());
    serve.map_or(Ok(()), |serve| serve(&opened))
}

/// `text` as a server's WebSocket text frame: unmasked, and short enough for a 16-bit length.
fn text_frame(text: &str) -> Res<Vec<u8>> {
    let data = text.as_bytes();
    let mut frame = match u8::try_from(data.len()) {
        Ok(len) if len < 126 => vec![0x81, len],
        _ => {
            let [hi, lo] = u16::try_from(data.len())?.to_be_bytes();
            vec![0x81, 126, hi, lo]
        }
    };
    frame.extend_from_slice(data);
    Ok(frame)
}

/// One `/v1/events` stream the CLI opened: what the fake daemon sends on it.
#[derive(Debug, Clone)]
pub(crate) struct EventStream {
    stream: Arc<UnixStream>,
}

impl EventStream {
    /// Sends `frame`, refused here unless it is an event frame.
    pub(crate) fn send(&self, frame: Value) -> Res<()> {
        let text = typed::<events::EventFrame>(frame)?;
        (&*self.stream).write_all(&text_frame(&text)?)?;
        Ok(())
    }

    /// Sends `text` as a frame, unchecked.
    pub(crate) fn text(&self, text: &str) -> Res<()> {
        (&*self.stream).write_all(&text_frame(text)?)?;
        Ok(())
    }

    /// Ends the stream, saying `code`.
    pub(crate) fn ends_with(&self, code: u16) -> Res<()> {
        let [hi, lo] = code.to_be_bytes();
        (&*self.stream).write_all(&[0x88, 2, hi, lo])?;
        Ok(())
    }

    /// The next text frame the CLI sends, short enough for a 16-bit length, as every client's is
    /// masked; whatever else it sends is skipped.
    pub(crate) fn hears(&self) -> Res<String> {
        self.stream
            .set_read_timeout(Some(Duration::from_secs(10)))?;
        let mut from = &*self.stream;
        loop {
            let mut head = [0; 2];
            from.read_exact(&mut head)?;
            let [kind, len] = head;
            let mut len = usize::from(len & 0x7f);
            if len == 126 {
                let mut long = [0; 2];
                from.read_exact(&mut long)?;
                len = usize::from(u16::from_be_bytes(long));
            }
            let mut mask = [0; 4];
            from.read_exact(&mut mask)?;
            let mut data = vec![0; len];
            from.read_exact(&mut data)?;
            for (byte, mask) in data.iter_mut().zip(mask.iter().cycle()) {
                *byte ^= mask;
            }
            if kind & 0x0f == 1 {
                return Ok(String::from_utf8(data)?);
            }
        }
    }

    /// Ends the stream, as the daemon does after a reset: a close frame, then no more.
    pub(crate) fn end(&self) -> Res<()> {
        (&*self.stream).write_all(&[0x88, 0])?;
        self.stream.shutdown(Shutdown::Write)?;
        Ok(())
    }
}
