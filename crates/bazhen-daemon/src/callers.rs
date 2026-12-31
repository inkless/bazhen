//! The guard that holds each route to its callers: who called is `bazhen_access::identity`'s to tell.

use axum::extract::{OriginalUri, Request, State};
use axum::http::StatusCode;
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
pub(crate) use bazhen_access::identity::{
    Called, Caller, CallerProcess, Identity, called, caller_of, presented_by,
};
use bazhen_protocol::daemon::ErrorCode;
use bazhen_protocol::ids::AgentId;

use crate::peer::{self, PeerSocket};
use crate::routes::{Shared, closed_if_refusing, fail, retry_soon, upgrading};

/// The socket routes an agent may use, each by its method. Every other route and method is the
/// human's, whether or not it is listed below: one nobody classified refuses agents.
pub(crate) const AGENT_OPEN: &[(&str, &str)] = &[
    ("GET", "/v1/health"),
    ("GET", "/v1/state"),
    ("GET", "/v1/caller"),
    ("GET", "/v1/daemon/doctor"),
    // The names of the agents there, which it may write to.
    ("GET", "/v1/computers"),
    ("GET", "/v1/launchers"),
    // For one whose mode is auto alone, which the route checks.
    ("GET", "/v1/launchers/:name/sessions"),
    ("GET", "/v1/harnesses/:harness/models"),
    ("GET", "/v1/harnesses/:harness/sessions"),
    // One a layer opens to agents alone, which the route checks.
    ("GET", "/v1/views/:name"),
    // Of an agent's terminal alone, never a shell's, which the route checks.
    ("GET", "/v1/terminals/:id/screen"),
    ("GET", "/v1/agents/:id/changes"),
    // Agents edit the file too. What the human confirms, they still confirm.
    ("POST", "/v1/config/apply"),
    // Whoever may stop it may start it again as it was: eleven variables by name, no other.
    ("GET", "/v1/daemon/started"),
    ("POST", "/v1/daemon/stop"),
    ("POST", "/v1/daemon/env"),
    ("POST", "/v1/agents"),
    ("POST", "/v1/agents/:id/messages"),
    ("POST", "/v1/agents/:id/rename"),
    ("POST", "/v1/agents/:id/pin"),
    ("POST", "/v1/agents/:id/close"),
    ("POST", "/v1/agents/:id/respawn"),
    ("POST", "/v1/agents/:id/restart"),
    ("POST", "/v1/agents/:id/relaunch"),
    ("POST", "/v1/agents/:id/signal"),
    ("GET", "/v1/worktrees"),
    ("GET", "/v1/worktrees/root"),
    // Never by force: the route refuses an agent that.
    ("POST", "/v1/worktrees/:name/remove"),
    ("POST", "/v1/messages/wait"),
    ("POST", "/v1/waits"),
    ("POST", "/v1/shells/:id/report"),
    ("POST", "/v1/shells/:id/prompt"),
    ("POST", "/v1/shells/:id/decline"),
    // Off alone: the route refuses an agent that would turn it on.
    ("POST", "/v1/approver"),
];

/// The human's routes, on any method, each with what an agent is told it can't do.
pub(crate) const HUMANS_ONLY: &[(&str, &str)] = &[
    ("/v1/pairing/codes", "pair a device"),
    ("/v1/pass/desktop", "use the desktop app's pass"),
    (
        "/v1/pass/computer",
        "get another computer's desktop app a pass",
    ),
    ("/v1/computers/line", "speak for another computer"),
    ("/v1/computer/name", "name this computer"),
    (
        "/v1/computers/:id/connect",
        "turn messages with another computer on",
    ),
    (
        "/v1/computers/:id/change",
        "change how another computer is reached",
    ),
    (
        "/v1/computers/:id/disconnect",
        "turn messages with another computer off",
    ),
    ("/v1/computers/:id/retry", "try another computer again"),
    ("/v1/pairing", "pair a browser"),
    ("/v1/devices", "list paired devices"),
    ("/v1/keys", "read the human's key bindings"),
    ("/v1/devices/:id/revoke", "revoke a device"),
    ("/v1/attention/:id/answer", "answer an attention item"),
    ("/v1/attention/:id/reply", "reply to an attention item"),
    ("/v1/attention/:id/dismiss", "dismiss an attention item"),
    ("/v1/attention/:id/resend", "resend an attention item"),
    ("/v1/notices/:id/dismiss", "dismiss a notice"),
    ("/v1/plugins/:name/offer", "read the human's plugins"),
    ("/v1/plugins/:name/confirm", "confirm a plugin"),
    ("/v1/plugins/:name/stop", "stop a plugin"),
    ("/v1/config/reload", "press Reload in Settings"),
    ("/v1/daemon/env/ask", "press Look again"),
    ("/v1/approver/try", "try the automatic approver"),
    (
        "/v1/needs/:id/reopen",
        "open again what the human dismissed",
    ),
    ("/v1/agents/default-name", "preview an agent's default name"),
    (
        "/v1/launchers/:name/models",
        "read a form's models of another computer",
    ),
    (
        "/v1/launchers/:name/connect",
        "connect another computer, as that may start it",
    ),
    (
        "/v1/agents/:id/told",
        "read the text an agent was given at its launch",
    ),
    (
        "/v1/observed-messages/:id",
        "read what agents send each other",
    ),
    ("/v1/shells", "open a shell"),
    ("/v1/theme", "change the theme"),
    ("/v1/theme/colours", "change the colors"),
    ("/v1/theme/look", "change what terminals look like"),
    ("/v1/shells/:id/close", "close a shell"),
    ("/v1/shells/:id/restart", "restart a shell"),
    ("/v1/shells/:id/rename", "rename a shell"),
    ("/v1/shells/:id/unlink", "unlink a shell"),
    ("/v1/files/*", "read the human's files"),
];

/// Routes the guard doesn't identify a caller for: the hooks identify their agent themselves.
pub(crate) const SELF_IDENTIFIED: &[&str] = &["/v1/hooks", "/v1/hooks/ack"];

/// Whether `path` is one `pattern` names, as Hono matches it: each `:name` one segment, not empty,
/// and a last `*` whatever rest the path has, an empty one or none at all included, so a route
/// it names is named whatever a handler below it would take.
pub(crate) fn matches(pattern: &str, path: &str) -> bool {
    let mut path = path.split('/');
    let mut pattern = pattern.split('/').peekable();
    loop {
        match (pattern.next(), path.next()) {
            (None, None) => return true,
            (Some("*"), _) if pattern.peek().is_none() => return true,
            (Some(p), Some(s)) if p.starts_with(':') && !s.is_empty() => {}
            (Some(p), Some(s)) if p == s => {}
            _ => return false,
        }
    }
}

/// `forbidden`, to an agent on what isn't open to agents, and said.
fn closed_to_agents(warned: &peer::Warned, message: &str) -> Response {
    warned.closed(message);
    forbidden(message)
}

fn forbidden(message: &str) -> Response {
    fail(StatusCode::FORBIDDEN, ErrorCode::Forbidden, message)
}

/// What every caller is told while the store can't be read through any connection.
const UNPLACED: &str =
    "the store can't be read, so the caller can't be told apart from an agent; restart the daemon";

/// The answer to every caller while the store can't be read through any connection: with no
/// terminal's processes to match it against, nobody can be told from an agent, the human
/// included. Trying again won't help until the daemon is restarted, so it carries no retry-after.
/// Why goes to the log alone, as the caller may be an agent, and it names the store's files.
fn unplaced(why: &str) -> Response {
    tracing::error!("bazhen: refused a caller: the store can't be read: {why}");
    fail(
        StatusCode::SERVICE_UNAVAILABLE,
        ErrorCode::Unavailable,
        UNPLACED,
    )
}

/// Identifies every request under `/v1`, and every upgrade, before any route sees it
/// (foundation-design §9.1): a credential that doesn't hold refuses every route, an agent is
/// refused every path but those of the shapes in `AGENT_OPEN` and those the layers open to agents,
/// and held to those routes by `opened_routes_only`, and only the human may open a stream. Each
/// route reads who called from its `Caller`. A caller not read in time, or that couldn't be told for
/// sure as what was read of it changed, is told to try again.
pub(crate) async fn guard(State(shared): State<Shared>, request: Request, next: Next) -> Response {
    let upgrade = upgrading(request.headers());
    closed_if_refusing(upgrade, decide(shared, request, next, upgrade).await)
}

async fn decide(shared: Shared, mut request: Request, next: Next, upgrade: bool) -> Response {
    // Under a nest, the URI is what the nest left of it; the original is the whole path.
    let path = request
        .extensions()
        .get::<OriginalUri>()
        .map_or_else(|| request.uri().path(), |original| original.path())
        .to_owned();
    let under_v1 = path == "/v1" || path.starts_with("/v1/");
    if !upgrade && (!under_v1 || SELF_IDENTIFIED.contains(&path.as_str())) {
        return next.run(request).await;
    }
    let socket = request.extensions().get::<PeerSocket>().cloned();
    let Called {
        who,
        caller: named,
        process,
        warned,
    } = called(
        &shared.store,
        &shared.peers,
        socket,
        presented_by(request.headers()),
    )
    .await;
    let (who, how) = match who {
        Ok(who) => who,
        Err(err) if upgrade => {
            tracing::warn!(
                "refused a caller: the caller's process can't be read for sure: the store failed: \
                 {err}"
            );
            return forbidden("the caller's process can't be read for sure");
        }
        Err(err) => return unplaced(&err),
    };
    let (caller, refusal) = match who {
        Identity::Refused {
            reason,
            retry: true,
        } => return retry_soon(&reason),
        Identity::Refused { reason, .. } => (None, Some(reason)),
        Identity::Human => (Some(None), None),
        Identity::Agent(agent) => (Some(Some(agent)), None),
    };
    if let Some(named) = named {
        request.extensions_mut().insert(named);
    } else if refusal.is_none() {
        // Never: whoever isn't refused is named.
        return forbidden("who called can't be told");
    }
    // An agent's refusal says how its process is the agent's, where its reading says.
    let because = |why: Option<&String>| why.map_or_else(String::new, |why| format!(": {why}"));
    if upgrade {
        return match (caller, refusal) {
            (Some(None), _) => next.run(request).await,
            (_, Some(refusal)) => forbidden(&refusal),
            _ => closed_to_agents(
                &warned,
                &format!("an agent can't open a stream{}", because(how.as_ref())),
            ),
        };
    }
    if caller != Some(None)
        && let Some((_, what)) = HUMANS_ONLY
            .iter()
            .find(|(pattern, _)| matches(pattern, &path))
    {
        let why = because(refusal.as_ref().or(how.as_ref()));
        let message = format!("an agent can't {what}{why}");
        // What refused the caller itself has been said.
        return if refusal.is_some() {
            forbidden(&message)
        } else {
            closed_to_agents(&warned, &message)
        };
    }
    if let Some(refusal) = refusal {
        return forbidden(&refusal);
    }
    let method = request.method().as_str().to_owned();
    let open = AGENT_OPEN
        .iter()
        .copied()
        .chain(
            shared
                .agent_open
                .iter()
                .map(|(m, p)| (m.as_str(), p.as_str())),
        )
        .any(|(m, pattern)| m == method && matches(pattern, &path));
    let caller = caller.unwrap_or(None);
    if caller.is_some() && !open {
        let why = because(how.as_ref());
        return closed_to_agents(&warned, &format!("an agent can't use {method} {path}{why}"));
    }
    if caller.is_some() {
        request.extensions_mut().insert(warned);
    }
    if let Some(process) = process {
        request.extensions_mut().insert(process);
    }
    next.run(request).await
}

/// Holds an agent the guard let through, by its path's shape, to the routes opened to agents: the
/// core's in `AGENT_OPEN` and those the layers open. Layered on the routes, so it reads the route
/// that serves the request, never the path alone: a pattern a layer opens can't reach a core
/// route, or another layer's, that a path of its shape lands on.
pub(crate) async fn opened_routes_only(
    State(shared): State<Shared>,
    request: Request,
    next: Next,
) -> Response {
    #[cfg(test)]
    if let Some(reached) = request.extensions().get::<tests::Reached>() {
        return reached.note(&request);
    }
    let caller = request.extensions().get::<Caller>();
    if caller.and_then(Caller::agent).is_none() {
        return next.run(request).await;
    }
    let method = request.method().as_str();
    let open = request
        .extensions()
        .get::<axum::extract::MatchedPath>()
        .is_some_and(|route| {
            AGENT_OPEN
                .iter()
                .copied()
                .chain(
                    shared
                        .agent_open
                        .iter()
                        .map(|(m, p)| (m.as_str(), p.as_str())),
                )
                .any(|(m, pattern)| m == method && same_route(pattern, route.as_str()))
        });
    if open {
        return next.run(request).await;
    }
    let path = request
        .extensions()
        .get::<OriginalUri>()
        .map_or_else(|| request.uri().path(), |original| original.path());
    let message = format!("an agent can't use {method} {path}");
    let warned = request.extensions().get::<peer::Warned>();
    closed_to_agents(warned.unwrap_or(&shared.peers.warned()), &message)
}

/// Whether `pattern`, as the guard matches one, names the route axum matched as `route`: the same
/// segments, a parameter where the route has one.
fn same_route(pattern: &str, route: &str) -> bool {
    let (mut pattern, mut route) = (pattern.split('/'), route.split('/'));
    loop {
        match (pattern.next(), route.next()) {
            (None, None) => return true,
            (Some(p), Some(r))
                if p.starts_with(':') && r.starts_with('{') && !r.starts_with("{*") => {}
            (Some(p), Some(r)) if p == r && !p.starts_with(':') && !r.starts_with('{') => {}
            _ => return false,
        }
    }
}

/// `shell` as `caller` may see it: the line a restart would type back goes only to the human's own
/// clients. An agent, which a prompt can steer, is never shown what the human typed.
pub(crate) fn shell_for(caller: Option<&AgentId>, shell: &mut bazhen_protocol::shells::Shell) {
    if caller.is_some() {
        shell.last_command = None;
    }
}

/// `item` as `caller` may see it: an approval's detail goes only to the human's own clients, as a
/// command or a path may hold a secret and a prompt can steer an agent. The summary still shows an
/// agent up to 120 characters of the command, or the name of the file: the detail keeps from it the
/// working directory, what else the tool is called with, and the command past those 120.
pub(crate) fn attention_for(caller: Option<&AgentId>, item: &mut bazhen_protocol::mail::Attention) {
    if caller.is_some() {
        item.detail = None;
    }
}

/// `GET /v1/caller`: who the daemon takes the request for.
pub(crate) async fn caller(caller: axum::Extension<Caller>) -> Response {
    axum::Json(bazhen_protocol::agents::CallerResponse {
        agent_id: caller_of(caller),
    })
    .into_response()
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use bazhen_access::testing::caller;

    use super::*;

    const TOKEN: &str = "ttttttttttttttttttttttttttttttttttttttttttt";
    /// Codex thread the agent on `TOKEN` is bound to.
    const THREAD: &str = "01a1e0f0-593e-7ae1-9d31-769db26227fc";

    fn agent(n: char) -> AgentId {
        AgentId::parse(&format!("agent_0190a1b2c3d47abc8def0123456789a{n}")).unwrap()
    }

    /// The routes a test's requests came to, each with whether one came without its `Caller`. A
    /// request that carries this goes no further than `opened_routes_only`, the innermost layer on
    /// every route, so what it notes is what the route's handler would have got.
    #[derive(Debug, Clone, Default)]
    pub(super) struct Reached(std::sync::Arc<std::sync::Mutex<BTreeMap<String, bool>>>);

    impl Reached {
        pub(super) fn note(&self, request: &Request) -> Response {
            let route = request.extensions().get::<axum::extract::MatchedPath>();
            let route = route.unwrap().as_str().to_owned();
            let untold = request.extensions().get::<Caller>().is_none();
            *self.0.lock().unwrap().entry(route).or_default() |= untold;
            StatusCode::IM_USED.into_response()
        }
    }

    /// A route that reads who called answers for a caller it is given, and fails without one.
    #[test]
    fn fails_a_request_that_reaches_a_route_with_no_caller() {
        use tower::ServiceExt as _;
        let router = axum::Router::new().route("/caller", axum::routing::get(super::caller));
        let asked = |by: Option<Caller>| {
            let mut request = Request::builder().uri("/caller");
            if let Some(by) = by {
                request = request.extension(by);
            }
            let request = request.body(axum::body::Body::empty()).unwrap();
            let answer = crate::testing::runtime().block_on(router.clone().oneshot(request));
            answer.unwrap().status().as_u16()
        };
        let by = [Some(caller(None)), Some(caller(Some(agent('1')))), None];
        assert_eq!(by.map(asked), [200, 200, 500]);
    }

    #[test]
    fn matches_a_route_as_hono_does_each_parameter_one_segment_and_not_empty() {
        for (pattern, path, expected) in [
            ("/v1/devices/:id/revoke", "/v1/devices/d1/revoke", true),
            ("/v1/devices/:id/revoke", "/v1/devices//revoke", false),
            ("/v1/devices/:id/revoke", "/v1/devices/d1/d2/revoke", false),
            ("/v1/devices", "/v1/devices", true),
            ("/v1/devices", "/v1/devices/", false),
            ("/v1/devices", "/v1/devices/d1", false),
            ("/v1/agents", "/v1/agents/a1", false),
        ] {
            assert_eq!(matches(pattern, path), expected, "{pattern} {path}");
        }
    }

    #[test]
    fn matches_a_trailing_star_to_any_rest_of_the_path_empty_included_but_no_other_route() {
        let pattern = "/v1/files/*";
        assert_eq!(
            [
                "/v1/files/a",
                "/v1/files/a/b/c.md",
                "/v1/files",
                "/v1/files/",
                "/v1/files/a//b",
                "/v1/files/a/",
                "/v1/filesx/a",
                "/v1/views/a",
                "/v1",
            ]
            .map(|path| matches(pattern, path)),
            [true, true, true, true, true, true, false, false, false]
        );
        // Only a last segment is one: elsewhere a star is the name it spells.
        assert_eq!(
            [
                matches("/v1/*/files", "/v1/a/files"),
                matches("/v1/*/files", "/v1/*/files"),
            ],
            [false, true]
        );
    }

    mod guarded {
        use crate::testing::Made as _;
        use std::os::fd::AsFd as _;
        use std::os::unix::net::UnixStream;
        use std::sync::Arc;
        use std::time::Duration;

        use axum::Router;
        use axum::body::Body;
        use bazhen_peer::{Peer, Refused};
        use rustix::process::Pid;
        use serde_json::{Value, json};
        use tower::ServiceExt as _;

        use super::{HUMANS_ONLY, THREAD, TOKEN, agent};
        use crate::peer::{PeerSocket, Peers, READ, UNPROBED};
        use crate::routes::{
            Shared, Stop, http_router, http_router_with, socket_router, socket_router_with,
        };
        use crate::testing::{Gate, Opens, TempDir, runtime};
        use crate::writer::{self, Thread, Writer};

        const CLOSING_TOKEN: &str = "ccccccccccccccccccccccccccccccccccccccccccc";
        /// The environment `daemon`'s agents run in.
        const ENVIRONMENT: &str = "env_0190a1b2c3d47abc8def0123456789e1";

        /// A store where agent 1 runs on `TOKEN`, bound to `THREAD`, its child pid 100 under a
        /// holder of pid 10, and agent 2 is closing on `CLOSING_TOKEN`.
        fn daemon() -> (TempDir, Writer, Thread) {
            let (dir, path) = stocked();
            let (store, thread) =
                writer::start(bazhen_store::Store::open(&path).unwrap(), &path).unwrap();
            (dir, store, thread)
        }

        /// The store `daemon` serves, not yet opened, and its path.
        fn stocked() -> (TempDir, std::path::PathBuf) {
            let dir = TempDir::new("guarded");
            let path = dir.path().join("bazhen.db");
            drop(bazhen_store::Store::open(&path).unwrap());
            rusqlite::Connection::open(&path)
                .unwrap()
                .execute_batch(&stock())
                .unwrap();
            (dir, path)
        }

        /// What `daemon`'s store holds beside what a store opens with.
        fn stock() -> String {
            format!(
                    "INSERT INTO events (host_id, ts, type, entity_type, entity_id, actor, payload)
                       SELECT id, '2026-11-20T00:00:00.000Z', 'x', 'x', 'x', 'system', '{{}}' FROM host;
                     INSERT INTO environments (id, kind, created_event_id) VALUES ('{ENVIRONMENT}', 'local', 1);
                     INSERT INTO agent_sessions (id, environment_id, harness, project, cwd, state,
                       token_hash, external_ref, created_event_id, updated_event_id) VALUES
                       ('{one}', '{ENVIRONMENT}', 'codex', 'p', '/', 'running', '{token}',
                        '{{\"environmentId\":\"{ENVIRONMENT}\",\"kind\":\"codex-thread\",\"id\":\"{THREAD}\"}}', 1, 1),
                       ('{two}', '{ENVIRONMENT}', 'claude-code', 'p', '/', 'closing', '{closing}', NULL, 1, 1);
                     INSERT INTO agent_sessions (id, environment_id, harness, project, cwd, state,
                       untokened, created_event_id, updated_event_id) VALUES
                       ('{untokened}', '{ENVIRONMENT}', 'claude-code', 'p', '/', 'running', 1, 1, 1);
                     INSERT INTO terminals (id, host_id, state, generation, locator, kind,
                       agent_session_id, created_event_id, updated_event_id)
                       SELECT 'term_1', id, 'running', 0, '{{\"childPid\":\"100\",\"holderPid\":\"10\"}}',
                         'agent', '{one}', 1, 1 FROM host;",
                    one = agent('1').as_str(),
                    two = agent('2').as_str(),
                    untokened = agent('4').as_str(),
                    token = crate::tokens::hash_of(TOKEN),
                    closing = crate::tokens::hash_of(CLOSING_TOKEN),
                )
        }

        fn pid(raw: i32) -> Pid {
            Pid::from_raw(raw).unwrap()
        }

        /// A peer at `at`, its session its own, under `ancestors`.
        fn peer(at: i32, ancestors: &[i32], codex_server: Option<i32>) -> Peer {
            Peer {
                pid: pid(at),
                name: String::new(),
                session: Some(pid(at)),
                codex_server: codex_server.map(pid),
                codex_server_session: None,
                environment_withheld: false,
                ancestors: ancestors.iter().copied().map(pid).collect(),
                names: vec![String::new(); ancestors.len()],
            }
        }

        /// Readers that read `read`, and nothing of this host beyond it: a line made up here
        /// shares no process with the test's own.
        fn reading(read: Result<Peer, &'static str>) -> Peers {
            Peers::with(READ, move |_, _| match &read {
                Ok(peer) => Ok(peer.clone()),
                Err(_) => Err(Refused::Endless),
            })
            .with_probes(UNPROBED)
        }

        /// Holds the blocking peer read until the route has answered, however long its task
        /// waits for another turn after the deadline. Were the deadline not kept, the read gives
        /// up after five seconds and reads as `Endless`, refused rather than late.
        fn late(router: impl FnOnce(Peers) -> Router) -> Router {
            let gate = Arc::new(Gate::default());
            let waiting = Arc::clone(&gate);
            let peers = Peers::with(Duration::ZERO, move |_, _| {
                waiting.wait_for(Duration::from_secs(5));
                Err(Refused::Endless)
            });
            let opens = Arc::new(Opens(gate));
            router(peers).layer(axum::middleware::map_response(
                move |response: axum::response::Response| {
                    opens.0.open();
                    std::future::ready(response)
                },
            ))
        }

        fn router(store: &Writer, peers: Option<Peers>) -> Router {
            let mut shared = Shared::new("f".repeat(64).as_str(), Stop::default(), store.clone());
            if let Some(peers) = peers {
                shared.peers = peers;
            }
            socket_router(shared)
        }

        /// What `router` answers; with `peered`, the request is on a socket whose peer is read.
        fn ask(
            router: Router,
            method: &str,
            path: &str,
            headers: &[(&str, &str)],
            body: Option<Value>,
            peered: bool,
        ) -> (u16, Value) {
            let (ours, _theirs) = UnixStream::pair().unwrap();
            let socket = peered.then(|| PeerSocket::accepted_now(ours.as_fd()));
            ask_on(router, method, path, headers, body, socket)
        }

        /// What `router` answers a request on `socket`, or on none.
        fn ask_on(
            router: Router,
            method: &str,
            path: &str,
            headers: &[(&str, &str)],
            body: Option<Value>,
            socket: Option<PeerSocket>,
        ) -> (u16, Value) {
            let mut builder = axum::http::Request::builder().method(method).uri(path);
            for (name, value) in headers {
                builder = builder.header(*name, *value);
            }
            let mut request = builder
                .body(body.map_or_else(Body::empty, |body| Body::from(body.to_string())))
                .unwrap();
            if let Some(socket) = socket {
                request.extensions_mut().insert(socket);
            }
            runtime().block_on(async {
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

        fn refused(error: &str, message: &str) -> (u16, Value) {
            let status = if error == "unavailable" { 503 } else { 403 };
            (status, json!({ "error": error, "message": message }))
        }

        /// What anyone with no pass is told on the web port.
        fn to_pair() -> (u16, Value) {
            let message = crate::paired::UNPAIRED;
            (401, json!({ "error": "unpaired", "message": message }))
        }

        const UPGRADE: (&str, &str) = ("upgrade", "websocket");
        const CONNECTION: (&str, &str) = ("connection", "upgrade");

        /// Every route either listener serves, a layer's too, is told who called, whoever that is
        /// and whether or not the request is an upgrade, but for the five named here: three ask for
        /// a proof in the request itself, and the hooks' two read who called for themselves.
        #[test]
        fn tells_every_route_but_five_who_called() {
            let (_dir, store, thread) = daemon();
            let layers = || {
                crate::layer::Routes::default()
                    .both("/a-layer-s", axum::routing::any(|| async { "its answer" }))
            };
            let by = |peer: Peer| {
                let mut shared =
                    Shared::new("f".repeat(64).as_str(), Stop::default(), store.clone());
                shared.peers = reading(Ok(peer));
                shared
            };
            let human = by(peer(5000, &[1], None));
            let under_agent = by(peer(5000, &[100, 10, 1], None));
            let ticket = human.pairing.passes.ticket("x", 0).unwrap();
            let ticket = format!("?ticket={ticket}");
            let http = |shared: Shared| {
                let allow = crate::guard::allowlists(7900, &[], &[]);
                http_router_with(&shared, allow, layers().both)
            };
            let unpaired = http(human.clone());
            let stale = ("bazhen-agent-token", "no-live-agents");
            let asked = [
                (socket_router_with(human.clone(), layers()), None, ""),
                (socket_router_with(human.clone(), layers()), Some(stale), ""),
                (socket_router_with(under_agent, layers()), None, ""),
                (unpaired.clone(), None, ""),
                (unpaired, None, ticket.as_str()),
                (crate::testing::let_in(human, http), None, ""),
            ];
            let mut routes = crate::routes::core_paths();
            routes.push("/v1/a-layer-s".to_owned());
            routes.sort();

            let reached = super::Reached::default();
            let (ours, _theirs) = UnixStream::pair().unwrap();
            let runtime = runtime();
            for route in &routes {
                let parts = route.split('/');
                let path: Vec<&str> = parts
                    .map(|part| if part.starts_with('{') { "x" } else { part })
                    .collect();
                let path = path.join("/");
                for (router, shown, query) in &asked {
                    for (method, upgrade) in [
                        ("GET", false),
                        ("POST", false),
                        ("GET", true),
                        ("POST", true),
                    ] {
                        let mut request = axum::http::Request::builder()
                            .method(method)
                            .uri(format!("{path}{query}"))
                            .header("host", "127.0.0.1:7900")
                            .header("origin", "http://127.0.0.1:7900")
                            .extension(PeerSocket::accepted_now(ours.as_fd()))
                            .extension(reached.clone());
                        let upgrades = [UPGRADE, CONNECTION].into_iter().filter(|_| upgrade);
                        for (name, value) in upgrades.chain(*shown) {
                            request = request.header(name, value);
                        }
                        let request = request.body(Body::empty()).unwrap();
                        runtime.block_on(router.clone().oneshot(request)).unwrap();
                    }
                }
            }
            let reached = reached.0.lock().unwrap();
            assert_eq!(
                reached.keys().collect::<Vec<_>>(),
                routes.iter().collect::<Vec<_>>()
            );
            let untold = reached.iter().filter(|&(_, &untold)| untold);
            assert_eq!(
                untold.map(|(route, _)| route).collect::<Vec<_>>(),
                [
                    "/v1/hooks",
                    "/v1/hooks/ack",
                    "/v1/pairing",
                    "/v1/pass",
                    "/v1/pass/challenge"
                ]
            );
            thread.finish();
        }

        /// The store failing as an upgrade's caller is read refuses it with no more than that, as
        /// it may be any caller's, and logs why, as a caller whose process can't be read is.
        #[test]
        fn refuses_an_upgrade_whose_caller_the_store_cant_read_and_logs_why() {
            let (dir, store, thread) = daemon();
            rusqlite::Connection::open(dir.path().join("bazhen.db"))
                .unwrap()
                .execute_batch("ALTER TABLE terminals RENAME TO terminals_gone")
                .unwrap();
            let said = crate::testing::Said::default();
            let _logging = said.logging();
            let peers = reading(Ok(peer(5000, &[1], None)));
            assert_eq!(
                (
                    ask(
                        router(&store, Some(peers)),
                        "GET",
                        "/v1/events",
                        &[UPGRADE, CONNECTION],
                        None,
                        true
                    ),
                    said.times(
                        "refused a caller: the caller's process can't be read for sure: the \
                         store failed: no such table: terminals"
                    ),
                ),
                (
                    refused("forbidden", "the caller's process can't be read for sure"),
                    1
                )
            );
            thread.finish();
        }

        /// The answers `store` gives an agent 1's process and the human's, each asking for
        /// the human's key bindings and who it is, and a caller presenting agent 1's token, then a stale one.
        fn placed(store: &Writer) -> Vec<(u16, Value)> {
            let agents = || Some(reading(Ok(peer(5000, &[100, 10, 1], None))));
            let humans = || Some(reading(Ok(peer(5000, &[1], None))));
            let stale = (
                "bazhen-agent-token",
                "uuuuuuuuuuuuuuuuuuuuuuuuuuuuuuuuuuuuuuuuuuu",
            );
            vec![
                ask(router(store, agents()), "GET", "/v1/keys", &[], None, true),
                ask(
                    router(store, agents()),
                    "GET",
                    "/v1/caller",
                    &[],
                    None,
                    true,
                ),
                ask(
                    router(store, humans()),
                    "GET",
                    "/v1/caller",
                    &[],
                    None,
                    true,
                ),
                ask(
                    router(store, humans()),
                    "GET",
                    "/v1/health",
                    &[],
                    None,
                    true,
                ),
                ask(router(store, humans()), "GET", "/v1/keys", &[], None, true),
                ask(
                    router(store, None),
                    "GET",
                    "/v1/caller",
                    &[("bazhen-agent-token", TOKEN)],
                    None,
                    false,
                ),
                ask(
                    router(store, None),
                    "GET",
                    "/v1/caller",
                    &[stale],
                    None,
                    false,
                ),
            ]
        }

        /// Once the store's files are removed from under the daemon, no reader can open them, and
        /// each caller is placed as it was before through the writer's connection, which holds
        /// them open: an agent is still refused what is the human's, and the human is answered it.
        #[test]
        fn places_each_caller_as_before_once_the_stores_files_are_removed_and_gives_only_the_human_theirs()
         {
            let (dir, store, thread) = daemon();
            let before = placed(&store);
            std::fs::remove_dir_all(dir.path()).unwrap();
            let one = agent('1');
            let health = |answer: &(u16, Value)| (answer.0, answer.1["store"].is_object());
            let after = placed(&store);
            assert_eq!(
                (
                    store.unreadable().is_some(),
                    health(&before[3]),
                    health(&after[3]),
                    after
                        .iter()
                        .enumerate()
                        .filter(|(at, _)| *at != 3)
                        .map(|(_, answer)| answer.clone())
                        .collect::<Vec<_>>(),
                ),
                (
                    true,
                    (200, false),
                    (200, true),
                    vec![
                        refused(
                            "forbidden",
                            &format!(
                                "an agent can't read the human's key bindings: the caller, pid 5000, was \
                                 started from {}'s terminal",
                                one.as_str()
                            )
                        ),
                        (200, json!({ "agentId": one.as_str() })),
                        (200, json!({ "agentId": null })),
                        (200, json!({ "app": [], "problems": [], "terminal": [] })),
                        (200, json!({ "agentId": one.as_str() })),
                        refused("forbidden", "the agent token is no live agent's"),
                    ]
                ),
                "health, then the rest, before the removal: {before:#?}"
            );
            thread.finish();
        }

        /// Placing a caller through the writer's connection reads only the rows there: a probe of
        /// the caller's process that panics, as one of a process a caller controls might, fails
        /// that caller alone, and the writer goes on serving everyone after it.
        #[test]
        fn a_probe_that_panics_placing_a_caller_through_the_writers_connection_leaves_the_writer_serving()
         {
            const PANICKING: crate::peer::Probes<'static> = bazhen_access::testing::probes(
                &|_| panic!("a probe of the caller's process panicked"),
                &|| Ok(Vec::new()),
            );
            let (dir, store, thread) = daemon();
            std::fs::remove_dir_all(dir.path()).unwrap();
            // In agent 1's terminal's session, yet not under it: whether an app-server runs there
            // is probed.
            let orphan = Peer {
                session: Some(pid(100)),
                ..peer(5000, &[1], None)
            };
            let probed = ask(
                router(&store, Some(reading(Ok(orphan)).with_probes(PANICKING))),
                "GET",
                "/v1/caller",
                &[],
                None,
                true,
            );
            let humans = || Some(reading(Ok(peer(5000, &[1], None))));
            let after = ask(
                router(&store, humans()),
                "GET",
                "/v1/caller",
                &[],
                None,
                true,
            );
            assert_eq!((probed.0, after), (503, (200, json!({ "agentId": null }))));
            thread.finish();
        }

        /// Health tells the human's clients why the store can't be opened, as `SQLite` says it,
        /// naming the store's files, and an agent only that it can't.
        #[test]
        fn tells_an_agent_in_health_only_that_the_store_cant_be_opened() {
            let (dir, store, thread) = daemon();
            std::fs::remove_dir_all(dir.path()).unwrap();
            let unreadable = |line: &[i32]| {
                let peers = Some(reading(Ok(peer(5000, line, None))));
                let (status, body) =
                    ask(router(&store, peers), "GET", "/v1/health", &[], None, true);
                (
                    status,
                    body["store"]["unreadable"]
                        .as_str()
                        .unwrap_or_default()
                        .to_owned(),
                )
            };
            let path = dir.path().join("bazhen.db");
            assert_eq!(
                (unreadable(&[100, 10, 1]), unreadable(&[1])),
                (
                    (200, crate::routes::UNREADABLE.to_owned()),
                    (
                        200,
                        format!("unable to open database file: {}", path.display())
                    )
                )
            );
            thread.finish();
        }

        /// The answers `placed` gives but health's.
        fn but_health(answers: &[(u16, Value)]) -> Vec<(u16, Value)> {
            answers
                .iter()
                .enumerate()
                .filter(|(at, _)| *at != 3)
                .map(|(_, answer)| answer.clone())
                .collect()
        }

        /// Whether `store` says, in health, that the file at its path isn't its own.
        fn says_replaced(store: &Writer, answers: &[(u16, Value)]) -> (bool, bool) {
            (
                store
                    .unreadable()
                    .is_some_and(|why| why.contains("isn't the one the daemon opened")),
                answers[3].1["store"].is_object(),
            )
        }

        /// A new store made at the store's path, as a second daemon or a reinstall makes one,
        /// opens and reads without error, and knows no live terminal: each caller is still placed
        /// as before, from the store the writer opened, so an agent is still refused what
        /// is the human's, and health says the file at the path isn't the store. Until then each was placed
        /// through a reader of its own, not the writer's connection.
        #[test]
        fn places_each_caller_as_before_once_a_new_store_is_made_at_its_path() {
            const FELL_BACK: &str = "identified through the store's writing connection";
            let (dir, store, thread) = daemon();
            let said = crate::testing::Said::default();
            let _logging = said.logging();
            let before = placed(&store);
            let fell_back_before = said.times(FELL_BACK);
            std::fs::remove_dir_all(dir.path()).unwrap();
            std::fs::create_dir_all(dir.path()).unwrap();
            drop(bazhen_store::Store::open(&dir.path().join("bazhen.db")).unwrap());
            let after = placed(&store);
            assert_eq!(
                (
                    fell_back_before,
                    said.times(FELL_BACK) > 0,
                    says_replaced(&store, &after),
                    but_health(&after)
                ),
                (0, true, (true, true), but_health(&before)),
                "before: {before:#?}"
            );
            thread.finish();
        }

        /// A copy of the store put at its path, as one restored from before agent 1's terminal was
        /// recorded, is the same store by its rows, yet not the file the writer opened: each
        /// caller is still placed from the writer's rows, which know the terminal.
        #[test]
        fn places_each_caller_as_before_once_an_older_copy_of_the_store_is_put_at_its_path() {
            let (dir, store, thread) = daemon();
            let before = placed(&store);
            let path = dir.path().join("bazhen.db");
            let elsewhere = TempDir::new("guarded-copy");
            let copy = elsewhere.path().join("copy.db");
            rusqlite::Connection::open(&path)
                .unwrap()
                .execute("VACUUM INTO ?1", [copy.to_str().unwrap()])
                .unwrap();
            rusqlite::Connection::open(&copy)
                .unwrap()
                .execute_batch("DELETE FROM terminals")
                .unwrap();
            std::fs::remove_dir_all(dir.path()).unwrap();
            std::fs::create_dir_all(dir.path()).unwrap();
            std::fs::copy(&copy, &path).unwrap();
            let after = placed(&store);
            assert_eq!(
                (says_replaced(&store, &after), but_health(&after)),
                ((true, true), but_health(&before)),
                "before: {before:#?}"
            );
            thread.finish();
        }

        /// Commits an event through `store`'s writer, which says the store committed it.
        fn commit_one(store: &Writer) {
            let created = bazhen_store::NewEvent::DevicePaired {
                device: bazhen_protocol::ids::DeviceId::mint(1, [3; 16]),
                payload: bazhen_protocol::events::DevicePaired {
                    name: "phone".to_owned(),
                },
            };
            runtime()
                .block_on(store.run(move |store| store.write(|w| w.append(&created))))
                .unwrap()
                .unwrap();
        }

        /// A file put at the store's path as the daemon starts, after its store opened and before
        /// the writer read which file is at the path, is taken for the writer's own, yet holds
        /// less than the store has committed, as an older copy of it does: each caller is placed
        /// from the writer's rows, and health says the file reads older than the store.
        #[test]
        fn places_each_caller_as_before_from_a_file_at_its_path_older_than_the_store() {
            let (dir, path) = stocked();
            let older = dir.path().join("older.db");
            rusqlite::Connection::open(&path)
                .unwrap()
                .execute("VACUUM INTO ?1", [older.to_str().unwrap()])
                .unwrap();
            rusqlite::Connection::open(&older)
                .unwrap()
                .execute_batch("DELETE FROM terminals")
                .unwrap();
            let (store, thread) =
                writer::start(bazhen_store::Store::open(&path).unwrap(), &older).unwrap();
            // What the same store answers, served as the daemon serves it.
            let (_whole_dir, whole, whole_thread) = daemon();
            let before = placed(&whole);
            whole_thread.finish();
            commit_one(&store);
            let after = placed(&store);
            assert_eq!(
                (
                    store
                        .unreadable()
                        .is_some_and(|why| why.contains("reads older than the store")),
                    but_health(&after)
                ),
                (true, but_health(&before)),
                "before: {before:#?}"
            );
            thread.finish();
        }

        /// The store's write-ahead log and its index removed under a running daemon, as a cleaner
        /// taking them for junk might, leave the file at its path the writer's, holding only what
        /// was checkpointed into it. The daemon's own readers share the writer's index of the log,
        /// so a reader opened since fails rather than reading the file alone: an agent whose
        /// terminal was recorded after is still refused what is the human's, placed from the
        /// writer's rows, and health says the store can't be read. It pins that fallback; a file
        /// reading older than the store is pinned by
        /// `places_each_caller_as_before_from_a_file_at_its_path_older_than_the_store`.
        #[test]
        fn refuses_an_agent_the_humans_routes_once_the_stores_write_ahead_log_is_removed() {
            let (dir, store, thread) = daemon();
            let three = agent('3');
            // Agent 3 and its terminal, recorded once the store had opened, so in its log alone;
            // then an event through the writer, which says the store committed it.
            rusqlite::Connection::open(dir.path().join("bazhen.db"))
                .unwrap()
                .execute_batch(&format!(
                    "INSERT INTO agent_sessions (id, environment_id, harness, project, cwd, state,
                       created_event_id, updated_event_id) VALUES
                       ('{three}', '{ENVIRONMENT}', 'claude-code', 'p', '/', 'running', 1, 1);
                     INSERT INTO terminals (id, host_id, state, generation, locator, kind,
                       agent_session_id, created_event_id, updated_event_id)
                       SELECT 'term_3', id, 'running', 0,
                         '{{\"childPid\":\"300\",\"holderPid\":\"30\"}}', 'agent', '{three}', 1, 1
                       FROM host;",
                    three = three.as_str(),
                ))
                .unwrap();
            commit_one(&store);
            let asks = || {
                let agents = Some(reading(Ok(peer(5000, &[300, 30, 1], None))));
                ask(router(&store, agents), "GET", "/v1/keys", &[], None, true)
            };
            let before = asks();
            for file in ["bazhen.db-wal", "bazhen.db-shm"] {
                std::fs::remove_file(dir.path().join(file)).unwrap();
            }
            let after = asks();
            let agents = refused(
                "forbidden",
                &format!(
                    "an agent can't read the human's key bindings: the caller, pid 5000, was started from {}'s \
                     terminal",
                    three.as_str()
                ),
            );
            assert_eq!(
                (before, after, store.unreadable().is_some()),
                (agents.clone(), agents, true)
            );
            thread.finish();
        }

        /// A store neither a reader nor the writer's connection can read places nobody: every
        /// caller is told so, the human included, and none is let through as the
        /// human, whether the writer has closed or reads the store and fails.
        #[test]
        fn places_nobody_while_no_connection_can_read_the_store_the_human_included() {
            let (dir, failing, thread) = daemon();
            rusqlite::Connection::open(dir.path().join("bazhen.db"))
                .unwrap()
                .execute_batch(
                    "ALTER TABLE terminals RENAME TO terminals_gone;
                     ALTER TABLE agent_sessions RENAME TO agent_sessions_gone;",
                )
                .unwrap();
            let unplaced = |store: &Writer| -> Vec<(u16, String, bool)> {
                placed(store)
                    .into_iter()
                    .map(|(status, body)| {
                        let error = body["error"].as_str().unwrap_or_default().to_owned();
                        (status, error, body["message"] == crate::callers::UNPLACED)
                    })
                    .collect()
            };
            let none = vec![(503, "unavailable".to_owned(), true); 7];
            assert_eq!(
                (unplaced(&Writer::closed()), unplaced(&failing)),
                (none.clone(), none)
            );
            thread.finish();
        }

        #[test]
        fn refuses_a_token_that_is_no_live_agents_on_every_route_stop_and_streams_included() {
            let (_dir, store, thread) = daemon();
            let stale = [(
                "bazhen-agent-token",
                "uuuuuuuuuuuuuuuuuuuuuuuuuuuuuuuuuuuuuuuuuuu",
            )];
            let reason = "the agent token is no live agent's";
            for (method, path) in [
                ("GET", "/v1/health"),
                ("GET", "/v1/state"),
                ("GET", "/v1/caller"),
                ("POST", "/v1/tasks"),
                ("POST", "/v1/daemon/stop"),
                ("GET", "/v1/nowhere"),
                ("GET", "/v1"),
            ] {
                assert_eq!(
                    ask(router(&store, None), method, path, &stale, None, false),
                    refused("forbidden", reason),
                    "{method} {path}"
                );
            }
            assert_eq!(
                ask(router(&store, None), "GET", "/v1/keys", &stale, None, false),
                refused(
                    "forbidden",
                    &format!("an agent can't read the human's key bindings: {reason}")
                )
            );
            assert_eq!(
                ask(
                    router(&store, None),
                    "GET",
                    "/v1/events",
                    &[stale[0], UPGRADE, CONNECTION],
                    None,
                    false
                ),
                refused("forbidden", reason)
            );
            thread.finish();
        }

        #[test]
        fn lets_an_agent_stop_the_daemon_and_reach_the_refresh_of_its_environment() {
            let (_dir, store, thread) = daemon();
            let ask = |path| {
                let agents = Some(reading(Ok(peer(5000, &[100, 10, 1], None))));
                ask(router(&store, agents), "POST", path, &[], None, true)
            };
            assert_eq!(
                (ask("/v1/daemon/stop"), ask("/v1/daemon/env")),
                (
                    (200, json!({})),
                    // Past the guard: the refresh itself wants an environment.
                    (
                        400,
                        json!({ "error": "invalid_request", "message": "expected { env }" })
                    )
                )
            );
            thread.finish();
        }

        #[test]
        fn lets_an_agent_with_its_token_use_only_the_agents_routes_each_by_its_method() {
            let (_dir, store, thread) = daemon();
            let one = agent('1');
            let asking = [("bazhen-agent-token", TOKEN)];
            let ask = |method, path, headers: &[(&str, &str)]| {
                ask(router(&store, None), method, path, headers, None, false)
            };
            assert_eq!(
                ask("GET", "/v1/caller", &asking),
                (200, json!({ "agentId": one.as_str() }))
            );
            assert_eq!(ask("GET", "/v1/health", &asking).0, 200);
            // Past the guard: this daemon can't describe the seeded environment yet.
            assert_ne!(ask("GET", "/v1/state", &asking).0, 403);
            assert_eq!(
                [
                    ask("GET", "/v1/keys", &asking),
                    ask("GET", "/v1/nowhere", &asking),
                    ask("POST", "/v1/health", &asking),
                    ask("HEAD", "/v1/health", &asking),
                    ask("GET", "/v1/events", &[asking[0], UPGRADE, CONNECTION]),
                ],
                [
                    refused("forbidden", "an agent can't read the human's key bindings"),
                    refused("forbidden", "an agent can't use GET /v1/nowhere"),
                    refused("forbidden", "an agent can't use POST /v1/health"),
                    (403, json!("")),
                    refused("forbidden", "an agent can't open a stream"),
                ]
            );
            assert_eq!(
                ask("GET", "/v1/caller", &[]),
                (200, json!({ "agentId": null }))
            );
            thread.finish();
        }

        #[test]
        fn refuses_an_agent_any_agents_messages_its_own_too_and_serves_them_to_the_human() {
            let (_dir, store, thread) = daemon();
            let one = agent('1');
            let asking = [("bazhen-agent-token", TOKEN)];
            let path = format!("/v1/agents/{one}/messages");
            let ask = |headers: &[(&str, &str)]| {
                ask(router(&store, None), "GET", &path, headers, None, false)
            };
            assert_eq!(
                (ask(&asking), ask(&[]).0),
                (
                    refused("forbidden", &format!("an agent can't use GET {path}")),
                    200
                ),
                "an agent refused even its own mail, which may hold what the human typed"
            );
            thread.finish();
        }

        #[test]
        fn takes_a_caller_under_an_agents_pane_as_that_agent_though_it_presents_nothing() {
            let (_dir, store, thread) = daemon();
            let under = |peer| {
                ask(
                    router(&store, Some(reading(Ok(peer)))),
                    "GET",
                    "/v1/caller",
                    &[],
                    None,
                    true,
                )
            };
            assert_eq!(
                [
                    under(peer(150, &[100, 10, 1], None)),
                    under(peer(950, &[900, 1], Some(900))),
                ],
                [
                    (200, json!({ "agentId": agent('1').as_str() })),
                    refused("forbidden", "a Codex tool call names no thread"),
                ]
            );
            assert_eq!(
                ask(
                    router(&store, Some(reading(Ok(peer(950, &[900, 1], Some(900)))))),
                    "GET",
                    "/v1/caller",
                    &[("bazhen-codex-thread", THREAD)],
                    None,
                    true
                ),
                (200, json!({ "agentId": agent('1').as_str() }))
            );
            assert_eq!(
                ask(
                    router(&store, Some(reading(Ok(peer(150, &[100, 10, 1], None))))),
                    "GET",
                    "/v1/events",
                    &[UPGRADE, CONNECTION],
                    None,
                    true
                ),
                refused(
                    "forbidden",
                    &format!(
                        "an agent can't open a stream: the caller, pid 150, was started from \
                         {}'s terminal",
                        agent('1').as_str()
                    )
                )
            );
            thread.finish();
        }

        /// A shell lost while its holder, pid 30, may still run, the holder adopted by a Codex
        /// app-server, pid 900: a process in the shell, root 300, naming agent 1's thread runs in
        /// Bazhen's terminal and is refused, not taken for the thread's agent.
        #[test]
        fn refuses_a_caller_naming_a_thread_under_a_lost_shells_holder_an_app_server_adopted() {
            let (dir, store, thread) = daemon();
            rusqlite::Connection::open(dir.path().join("bazhen.db"))
                .unwrap()
                .execute_batch(
                    "INSERT INTO terminals (id, host_id, state, generation, locator, kind,
                       created_event_id, updated_event_id)
                       SELECT 'term_2', id, 'lost', 0, '{\"childPid\":300,\"holderPid\":30}',
                         'shell', 1, 1 FROM host;",
                )
                .unwrap();
            let in_shell = peer(350, &[300, 30, 900, 1], Some(900));
            assert_eq!(
                ask(
                    router(&store, Some(reading(Ok(in_shell)))),
                    "GET",
                    "/v1/caller",
                    &[("bazhen-codex-thread", THREAD)],
                    None,
                    true
                ),
                refused(
                    "forbidden",
                    "the caller runs in Bazhen's terminal, which no app-server above it started \
                     as a tool call"
                )
            );
            thread.finish();
        }

        #[test]
        fn refuses_a_caller_under_the_runtime_in_no_terminal_but_on_the_routes_that_identify_their_own()
         {
            let (_dir, store, thread) = daemon();
            let unseated = || Some(reading(Ok(peer(15, &[10, 1], None))));
            let reason = "the caller runs under Bazhen's runtime, in no terminal";
            assert_eq!(
                [
                    ask(
                        router(&store, unseated()),
                        "GET",
                        "/v1/state",
                        &[],
                        None,
                        true
                    ),
                    ask(
                        router(&store, unseated()),
                        "GET",
                        "/v1/keys",
                        &[],
                        None,
                        true
                    ),
                ],
                [
                    refused("forbidden", reason),
                    refused(
                        "forbidden",
                        &format!("an agent can't read the human's key bindings: {reason}")
                    ),
                ]
            );
            // Each refuses the caller itself, and answers so its hook goes on as it would.
            for path in ["/v1/hooks", "/v1/hooks/ack"] {
                assert_eq!(
                    ask(router(&store, unseated()), "POST", path, &[], None, true).0,
                    200,
                    "{path}"
                );
            }
            thread.finish();
        }

        #[test]
        fn logs_an_agent_refused_a_route_with_why_and_its_pid() {
            let (_dir, store, thread) = daemon();
            let said = crate::testing::Said::default();
            let _logging = said.logging();
            let agents = || Some(reading(Ok(peer(5000, &[100, 10, 1], None))));
            for (method, path) in [("GET", "/v1/keys"), ("GET", "/v1/unknown")] {
                let (status, body) = ask(router(&store, agents()), method, path, &[], None, true);
                assert_eq!(status, 403, "{path}");
                let reason = body["message"].as_str().unwrap();
                let line = format!("refused a caller: {reason} (the caller: pid 5000)");
                assert_eq!(said.times(&line), 1, "{line}\nin:\n{}", said.text());
            }
            thread.finish();
        }

        #[test]
        fn logs_a_caller_refused_for_its_credentials_naming_no_token() {
            let (_dir, store, thread) = daemon();
            let said = crate::testing::Said::default();
            let _logging = said.logging();
            let peers = reading(Ok(peer(5000, &[1], None)));
            let (status, _) = ask(
                router(&store, Some(peers)),
                "GET",
                "/v1/keys",
                &[("bazhen-agent-token", "wr0ng-token")],
                None,
                true,
            );
            assert_eq!(status, 403);
            let logged = said.text();
            assert_eq!(
                (
                    said.times(
                        "refused a caller: the agent token is no live agent's \
                         (the caller: pid 5000)"
                    ),
                    logged.contains("wr0ng-token")
                ),
                (1, false),
                "{logged}"
            );
            thread.finish();
        }

        #[test]
        fn refuses_a_caller_whose_process_cant_be_read_for_sure_and_tells_a_late_one_to_try_again()
        {
            let (_dir, store, thread) = daemon();
            let unread = "the caller's process can't be read for sure: \
                          the caller's ancestors go past 256 processes";
            let late_reason = "Bazhen is too busy to answer right now; try again in a moment";
            assert_eq!(
                [
                    ask(
                        router(&store, Some(reading(Err("endless")))),
                        "GET",
                        "/v1/health",
                        &[],
                        None,
                        true
                    ),
                    ask(
                        router(&store, Some(reading(Err("endless")))),
                        "GET",
                        "/v1/events",
                        &[UPGRADE, CONNECTION],
                        None,
                        true
                    ),
                    ask(
                        late(|peers| router(&store, Some(peers))),
                        "GET",
                        "/v1/state",
                        &[],
                        None,
                        true
                    ),
                    ask(
                        late(|peers| router(&store, Some(peers))),
                        "POST",
                        "/v1/daemon/stop",
                        &[],
                        None,
                        true
                    ),
                    ask(
                        late(|peers| router(&store, Some(peers))),
                        "GET",
                        "/v1/events",
                        &[UPGRADE, CONNECTION],
                        None,
                        true
                    ),
                ],
                [
                    refused("forbidden", unread),
                    refused("forbidden", unread),
                    refused("unavailable", late_reason),
                    refused("unavailable", late_reason),
                    refused("unavailable", late_reason),
                ]
            );
            thread.finish();
        }

        const HOST: (&str, &str) = ("host", "127.0.0.1:7900");

        /// A GET of each view `views` serves, with `args` after the name of each they name.
        fn gets_of(views: &crate::views::Views, args: &[(&str, String)]) -> Vec<String> {
            views
                .names()
                .into_iter()
                .map(|name| {
                    let args = args.iter().find(|(view, _)| *view == name);
                    format!(
                        "/v1/views/{name}{}",
                        args.map_or("", |(_, args)| args.as_str())
                    )
                })
                .collect()
        }

        /// `store` stocked, and an open shell beside the agents: its id.
        fn stock_with_a_shell(store: &crate::writer::Writer) -> &'static str {
            let shell = "term_01900000000070008000000000000001";
            let stocked = format!(
                "{}
                 INSERT INTO terminals (id, host_id, environment_id, state, generation, runtime,
                   locator, kind, cwd, created_event_id, updated_event_id)
                   SELECT '{shell}', id, '{ENVIRONMENT}', 'running', 0, 'tmux', '{{}}', 'shell',
                     '/', 1, 1 FROM host;",
                stock()
            );
            runtime()
                .block_on(store.run(move |s| s.write(|w| w.connection().execute_batch(&stocked))))
                .unwrap()
                .unwrap();
            shell
        }

        /// Every agent, by its process, its token or the Codex thread it names, is refused the
        /// views, on the socket's upgrade and on a read of each view the daemon serves; the human
        /// is let through, and reads each with its args.
        #[test]
        fn refuses_each_view_to_every_way_an_agent_is_identified() {
            use crate::testing::stub_harness::{StubHarness, pull};
            let f = crate::testing::agents::stubbed(&StubHarness::new(pull()));
            let store = f.store.clone();
            let shell = stock_with_a_shell(&store);
            let shared = |caller: &Peer| {
                let mut shared =
                    Shared::new("f".repeat(64).as_str(), Stop::default(), store.clone())
                        .with_agents(Arc::clone(&f.agents));
                shared.peers = reading(Ok(caller.clone()));
                shared
            };
            let one = agent('1');
            let args = [
                ("agent", format!("?id={}", one.as_str())),
                ("agent_names", format!("?ids=%5B%22{}%22%5D", one.as_str())),
                ("shell", format!("?id={shell}")),
            ];
            let human = (peer(500, &[1], None), vec![]);
            let reads = gets_of(&shared(&human.0).views, &args);
            let under_server = || peer(950, &[900, 1], Some(900));
            let untokened = agent('4');
            let withheld = Peer {
                environment_withheld: true,
                ..peer(600, &[1], None)
            };
            let agents = [
                (peer(150, &[100, 10, 1], None), vec![]),
                (peer(500, &[1], None), vec![("bazhen-agent-token", TOKEN)]),
                (
                    peer(500, &[1], None),
                    vec![("bazhen-agent-id", untokened.as_str())],
                ),
                (withheld, vec![("bazhen-codex-thread", THREAD)]),
                (under_server(), vec![("bazhen-codex-thread", THREAD)]),
                (
                    under_server(),
                    vec![
                        ("bazhen-codex-thread", THREAD),
                        ("bazhen-thread-agent", one.as_str()),
                    ],
                ),
            ];
            let asked = |(caller, presents): &(Peer, Vec<(&str, &str)>), read: Option<&str>| {
                let mut headers = presents.clone();
                if read.is_none() {
                    headers.extend([UPGRADE, CONNECTION]);
                }
                ask(
                    socket_router(shared(caller)),
                    "GET",
                    read.unwrap_or("/v1/views"),
                    &headers,
                    None,
                    true,
                )
                .0
            };
            let asks: Vec<Option<&str>> = reads
                .iter()
                .map(|read| Some(read.as_str()))
                .chain([None])
                .collect();
            let mut agents_asked = Vec::new();
            let mut human_asked = Vec::new();
            for read in &asks {
                for caller in &agents {
                    agents_asked.push(asked(caller, *read));
                }
                human_asked.push((*read, asked(&human, *read)));
            }
            // A test's request can't be upgraded: past the guard, the socket's route answers 404.
            let human_expected: Vec<_> = asks
                .iter()
                .map(|read| (*read, if read.is_some() { 200 } else { 404 }))
                .collect();
            assert_eq!(
                (
                    reads.is_empty(),
                    agents_asked.iter().filter(|status| **status != 403).count(),
                    human_asked
                ),
                (false, 0, human_expected),
                "{agents_asked:?}"
            );
        }

        #[test]
        fn refuses_an_agent_a_layer_s_routes_on_the_socket_and_over_http() {
            let (_dir, store, thread) = daemon();
            let made = || async { axum::http::StatusCode::CREATED };
            let layered = crate::layer::Routes::default()
                .both("/notes", axum::routing::post(made))
                .socket_only("/notes/socket", axum::routing::post(made));
            let mut shared = Shared::new("f".repeat(64).as_str(), Stop::default(), store.clone());
            shared.peers = reading(Ok(peer(150, &[100, 10, 1], None)));
            let allow = crate::guard::allowlists(7900, &[], &[]);
            let http = http_router_with(&shared, allow, layered.both.clone());
            let socket = socket_router_with(shared, layered);
            let started = format!(
                "the caller, pid 150, was started from {}'s terminal",
                agent('1').as_str()
            );
            let forbidden = |path: &str| {
                refused(
                    "forbidden",
                    &format!("an agent can't use POST {path}: {started}"),
                )
            };
            assert_eq!(
                [
                    ask(socket.clone(), "POST", "/v1/notes", &[], None, true),
                    ask(socket, "POST", "/v1/notes/socket", &[], None, true),
                    ask(http, "POST", "/v1/notes", &[HOST], None, true),
                ],
                [
                    forbidden("/v1/notes"),
                    forbidden("/v1/notes/socket"),
                    to_pair(),
                ]
            );
            thread.finish();
        }

        #[test]
        fn lets_an_agent_call_a_layer_s_route_only_on_the_method_and_path_the_layer_opens() {
            let (_dir, store, thread) = daemon();
            let made = || async { axum::http::StatusCode::CREATED };
            let layered = crate::layer::Routes::default()
                .both("/notes/{id}", axum::routing::post(made).get(made));
            let open = std::sync::Arc::from([("POST".to_owned(), "/v1/notes/:id".to_owned())]);
            let mut shared = Shared::new("f".repeat(64).as_str(), Stop::default(), store.clone())
                .with_agent_open(open);
            shared.peers = reading(Ok(peer(150, &[100, 10, 1], None)));
            let socket = socket_router_with(shared, layered);
            let forbidden = |method: &str, path: &str| {
                refused(
                    "forbidden",
                    &format!(
                        "an agent can't use {method} {path}: the caller, pid 150, was started \
                         from {}'s terminal",
                        agent('1').as_str()
                    ),
                )
            };
            assert_eq!(
                [
                    ask(socket.clone(), "POST", "/v1/notes/n1", &[], None, true),
                    ask(socket.clone(), "GET", "/v1/notes/n1", &[], None, true),
                    ask(socket, "POST", "/v1/notes/n1/x", &[], None, true),
                ],
                [
                    (201, json!("")),
                    forbidden("GET", "/v1/notes/n1"),
                    forbidden("POST", "/v1/notes/n1/x"),
                ]
            );
            thread.finish();
        }

        #[test]
        fn lets_an_agent_through_only_to_the_route_opened_to_it_never_one_its_path_s_shape_lands_on()
         {
            let (_dir, store, thread) = daemon();
            let made = || async { axum::http::StatusCode::CREATED };
            let layered = crate::layer::Routes::default()
                .both("/agents/{id}/{what}", axum::routing::get(made))
                .both("/tasks/archive", axum::routing::get(made));
            let open = std::sync::Arc::from([
                ("GET".to_owned(), "/v1/agents/:id/:what".to_owned()),
                ("GET".to_owned(), "/v1/tasks/:id".to_owned()),
            ]);
            let mut shared = Shared::new("f".repeat(64).as_str(), Stop::default(), store.clone())
                .with_agent_open(open);
            shared.peers = reading(Ok(peer(150, &[100, 10, 1], None)));
            let socket = socket_router_with(shared, layered);
            let other = format!("/v1/agents/{}/messages", agent('2').as_str());
            let forbidden =
                |path: &str| refused("forbidden", &format!("an agent can't use GET {path}"));
            assert_eq!(
                [
                    ask(socket.clone(), "GET", &other, &[], None, true),
                    ask(socket.clone(), "GET", "/v1/tasks/archive", &[], None, true),
                    ask(socket, "GET", "/v1/agents/a1/notes", &[], None, true),
                ],
                [
                    forbidden(&other),
                    forbidden("/v1/tasks/archive"),
                    (201, json!("")),
                ]
            );
            thread.finish();
        }

        #[test]
        fn refuses_an_agent_where_no_route_matched_and_on_a_route_matched_under_v1_its_pattern_lacks()
         {
            use axum::middleware::Next;
            let (_dir, store, thread) = daemon();
            let made = || async { axum::http::StatusCode::CREATED };
            let open = Arc::from([
                ("GET".to_owned(), "/v1/x".to_owned()),
                ("GET".to_owned(), "/notes/:id".to_owned()),
            ]);
            let shared = Shared::new("f".repeat(64).as_str(), Stop::default(), store.clone())
                .with_agent_open(open);
            let as_agent = |mut request: axum::extract::Request, next: Next| async move {
                let caller = super::caller(Some(agent('1')));
                request.extensions_mut().insert(caller);
                next.run(request).await
            };
            let opened_only = || {
                axum::middleware::from_fn_with_state(
                    shared.clone(),
                    super::super::opened_routes_only,
                )
            };
            let unmatched = Router::new()
                .fallback(made)
                .layer(opened_only())
                .layer(axum::middleware::from_fn(as_agent));
            let nested = Router::new()
                .nest(
                    "/v1",
                    Router::new()
                        .route("/notes/{id}", axum::routing::get(made))
                        .route_layer(opened_only()),
                )
                .layer(axum::middleware::from_fn(as_agent));
            let forbidden =
                |path: &str| refused("forbidden", &format!("an agent can't use GET {path}"));
            assert_eq!(
                [
                    ask(unmatched, "GET", "/v1/x", &[], None, false),
                    ask(nested, "GET", "/v1/notes/n1", &[], None, false),
                ],
                [forbidden("/v1/x"), forbidden("/v1/notes/n1"),]
            );
            thread.finish();
        }

        #[test]
        fn names_a_route_by_its_whole_pattern_a_parameter_where_it_has_one() {
            assert_eq!(
                [
                    super::super::same_route("/v1/x/:id", "/v1/x/{id}"),
                    super::super::same_route("/x/:id", "/v1/x/{id}"),
                    super::super::same_route("/v1/x/:id", "/x/{id}"),
                    super::super::same_route("/v1/x/:id", "/v1/x/{*rest}"),
                    super::super::same_route("/v1/x/:id", "/v1/x/y"),
                    super::super::same_route("/v1/x/y", "/v1/x/{id}"),
                    super::super::same_route("/v1/x", "/v1/x/{id}"),
                ],
                [true, false, false, false, false, false, false]
            );
        }

        /// A terminal's text in `[keys]` is the human's writing: an agent is refused the bindings'
        /// route, on the socket and over HTTP.
        #[test]
        fn an_agent_gets_none_of_the_human_s_key_bindings() {
            let (_dir, store, thread) = daemon();
            let live = crate::in_force::Live::new(crate::in_force::InForce {
                keys: Arc::new(bazhen_protocol::keys::KeysResponse {
                    terminal: vec![bazhen_protocol::keys::TerminalKey {
                        chord: "ctrl+a".to_owned(),
                        text: Some("s3cret".to_owned()),
                    }],
                    ..Default::default()
                }),
                ..Default::default()
            });
            let shared = |peers: Option<Peers>| {
                let mut shared =
                    Shared::new("f".repeat(64).as_str(), Stop::default(), store.clone())
                        .with_keys(crate::keys::Keys::new(live.clone(), None));
                if let Some(peers) = peers {
                    shared.peers = peers;
                }
                shared
            };
            let agent_peer = || Some(reading(Ok(peer(150, &[100, 10, 1], None))));
            let started = format!(
                "the caller, pid 150, was started from {}'s terminal",
                agent('1').as_str()
            );
            let refusal = refused(
                "forbidden",
                &format!("an agent can't read the human's key bindings: {started}"),
            );
            let on_the_socket = |peers| {
                let router = socket_router(shared(peers));
                ask(router, "GET", "/v1/keys", &[], None, true)
            };
            let http = |shared| http_router(&shared, crate::guard::allowlists(7900, &[], &[]));
            let over_http = |router| ask(router, "GET", "/v1/keys", &[HOST], None, true);
            assert_eq!(
                [on_the_socket(agent_peer()), over_http(http(shared(None)))],
                [refusal, to_pair()]
            );
            // Control: the human, on the socket and from a paired browser, is given the text.
            let human = Some(reading(Ok(peer(150, &[1], None))));
            let browser = crate::testing::let_in(shared(None), http);
            for (status, body) in [on_the_socket(human), over_http(browser)] {
                assert_eq!(status, 200, "{body}");
                assert_eq!(
                    body["terminal"],
                    json!([{ "chord": "ctrl+a", "text": "s3cret" }])
                );
            }
            thread.finish();
        }

        /// An agent runs as the same person, so it reaches the socket as the desktop app does.
        #[test]
        fn refuses_an_agent_the_desktop_apps_pass_by_its_process_and_by_its_token() {
            let (_dir, store, thread) = daemon();
            let pair = |peer: Option<Peer>, headers: &[(&str, &str)]| {
                let peered = peer.is_some();
                let router = router(&store, peer.map(|peer| reading(Ok(peer))));
                ask(router, "POST", "/v1/pass/desktop", headers, None, peered)
            };
            let desktop =
                bazhen_protocol::ids::DeviceId::parse("dev_00000000000070008000000000000000")
                    .unwrap();
            let paired = || {
                let reader = store.reader().unwrap();
                reader.reads().device(&desktop).unwrap().is_some()
            };
            let started = format!(
                "an agent can't use the desktop app's pass: the caller, pid 150, was started from \
                 {}'s terminal",
                agent('1').as_str()
            );
            assert_eq!(
                [
                    pair(Some(peer(150, &[100, 10, 1], None)), &[]),
                    pair(None, &[("bazhen-agent-token", TOKEN)]),
                ],
                [
                    refused("forbidden", &started),
                    refused("forbidden", "an agent can't use the desktop app's pass"),
                ]
            );
            assert!(!paired());
            assert_eq!((pair(None, &[]).0, paired()), (200, true));
            thread.finish();
        }

        #[test]
        fn refuses_an_agent_another_computers_pass_by_its_process_and_by_its_token() {
            let (_dir, store, thread) = daemon();
            let ask_for_one = |peer: Option<Peer>, headers: &[(&str, &str)]| {
                let peered = peer.is_some();
                let router = router(&store, peer.map(|peer| reading(Ok(peer))));
                ask(router, "GET", "/v1/pass/computer", headers, None, peered)
            };
            let what = "an agent can't get another computer's desktop app a pass";
            let started = format!(
                "{what}: the caller, pid 150, was started from {}'s terminal",
                agent('1').as_str()
            );
            assert_eq!(
                [
                    ask_for_one(Some(peer(150, &[100, 10, 1], None)), &[]),
                    ask_for_one(None, &[("bazhen-agent-token", TOKEN)]),
                ],
                [refused("forbidden", &started), refused("forbidden", what)]
            );
            // The human's gets as far as the route, which this request, no upgrade, isn't for.
            assert_eq!(ask_for_one(None, &[]).0, 404);
            thread.finish();
        }

        #[test]
        fn lets_an_agent_read_what_changed_where_any_agent_works() {
            let (_dir, store, thread) = daemon();
            let agent = reading(Ok(peer(150, &[100, 10, 1], None)));
            let path = "/v1/agents/agent_none/changes";
            let answer = ask(router(&store, Some(agent)), "GET", path, &[], None, true);
            assert_ne!(answer.0, 403, "{answer:?}");
            thread.finish();
        }

        #[test]
        fn lets_an_agent_read_who_is_open_on_other_computers() {
            let (_dir, store, thread) = daemon();
            let agent = reading(Ok(peer(150, &[100, 10, 1], None)));
            let path = "/v1/computers";
            let answer = ask(router(&store, Some(agent)), "GET", path, &[], None, true);
            assert_eq!(answer, (200, json!({ "computers": [] })));
            thread.finish();
        }

        #[test]
        fn lets_an_agent_read_the_launchers_models_and_past_conversations() {
            let (_dir, store, thread) = daemon();
            let agent_peer = || reading(Ok(peer(150, &[100, 10, 1], None)));
            let paths = [
                "/v1/launchers",
                "/v1/harnesses/codex/models",
                "/v1/harnesses/codex/sessions?cwd=/work",
            ];
            let refused: Vec<_> = paths
                .into_iter()
                .map(|path| {
                    let socket = router(&store, Some(agent_peer()));
                    ask(socket, "GET", path, &[], None, true)
                })
                .filter(|(status, _)| *status == 403)
                .collect();
            assert_eq!(refused, []);
            thread.finish();
        }

        #[test]
        fn lets_an_agent_turn_the_approver_off_but_never_on() {
            let (_dir, store, thread) = daemon();
            let device = bazhen_store::NewDevice {
                name: "Phone".to_owned(),
                public_key: crate::testing::a_key(),
                origin: "http://localhost:7900".to_owned(),
            };
            let turned_on = store.run(move |store| {
                let phone = store.pair_device(&device).unwrap().device_id;
                store.switch_approver(Some(&phone)).unwrap();
            });
            runtime().block_on(turned_on).unwrap();
            let on = || {
                let reader = store.reader().unwrap();
                reader.reads().approver_on().unwrap()
            };
            let switch = |to: bool| {
                let agent = reading(Ok(peer(150, &[100, 10, 1], None)));
                let body = Some(json!({ "on": to }));
                let router = router(&store, Some(agent));
                ask(router, "POST", "/v1/approver", &[], body, true)
            };
            let refusal = refused("forbidden", "an agent can't turn on the automatic approver");
            assert_eq!((switch(true), on()), (refusal.clone(), true));
            assert_eq!((switch(false), on()), ((200, json!({})), false));
            assert_eq!((switch(true), on()), (refusal, false));
            thread.finish();
        }

        #[test]
        fn refuses_an_agent_each_of_the_humans_routes_naming_how_it_is_the_agent() {
            let (_dir, store, thread) = daemon();
            let ask_as = |peer: Peer, method, path: &str, headers: &[(&str, &str)]| {
                let router = router(&store, Some(reading(Ok(peer))));
                ask(router, method, path, headers, None, true)
            };
            let as_agent = |method, path: &str, headers: &[(&str, &str)]| {
                ask_as(peer(150, &[100, 10, 1], None), method, path, headers)
            };
            let one = agent('1');
            let started = format!(
                "the caller, pid 150, was started from {}'s terminal",
                one.as_str()
            );
            for (pattern, what) in HUMANS_ONLY {
                let path = pattern.replace(":id", "x").replace('*', "a/b");
                assert_eq!(
                    as_agent("POST", &path, &[]),
                    refused("forbidden", &format!("an agent can't {what}: {started}")),
                    "{path}"
                );
            }
            let orphaned = Peer {
                session: Some(pid(100)),
                ..peer(150, &[1], None)
            };
            assert_eq!(
                [
                    as_agent("GET", "/v1/events", &[UPGRADE, CONNECTION]),
                    as_agent("GET", "/v1/terminals/x/stream", &[UPGRADE, CONNECTION]),
                    as_agent("GET", "/v1/nowhere", &[]),
                    as_agent("GET", "/v1/", &[]),
                    ask_as(orphaned, "POST", "/v1/shells", &[]),
                    as_agent("GET", "/v1/caller", &[]),
                ],
                [
                    refused(
                        "forbidden",
                        &format!("an agent can't open a stream: {started}")
                    ),
                    refused(
                        "forbidden",
                        &format!("an agent can't open a stream: {started}")
                    ),
                    refused(
                        "forbidden",
                        &format!("an agent can't use GET /v1/nowhere: {started}")
                    ),
                    refused(
                        "forbidden",
                        &format!("an agent can't use GET /v1/: {started}")
                    ),
                    refused(
                        "forbidden",
                        &format!(
                            "an agent can't open a shell: the caller, pid 150, is in {}'s \
                             terminal's session",
                            one.as_str()
                        )
                    ),
                    (200, json!({ "agentId": one.as_str() })),
                ]
            );
            // A process under no terminal is the human, and an agent's token names its agent.
            let outside = |headers: &[(&str, &str)]| {
                ask_as(peer(5000, &[1], None), "GET", "/v1/caller", headers)
            };
            assert_eq!(
                [outside(&[]), outside(&[("bazhen-agent-token", TOKEN)])],
                [
                    (200, json!({ "agentId": null })),
                    (200, json!({ "agentId": agent('1').as_str() })),
                ]
            );
            thread.finish();
        }

        /// Nothing on the web port looks at processes: not to refuse a caller, nor to let one in.
        #[test]
        fn never_looks_at_the_process_of_a_caller_on_the_web_port() {
            let (_dir, store, thread) = daemon();
            let reads = Arc::new(std::sync::atomic::AtomicUsize::new(0));
            let shared = || {
                let reads = Arc::clone(&reads);
                let mut shared =
                    Shared::new("f".repeat(64).as_str(), Stop::default(), store.clone());
                shared.peers = Peers::with(READ, move |_, _| {
                    reads.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    Ok(peer(150, &[100, 10, 1], None))
                });
                shared
            };
            let http = |shared| http_router(&shared, crate::guard::allowlists(7900, &[], &[]));
            let ask = |router, method, headers: &[(&str, &str)]| {
                ask(router, method, "/v1/health", headers, None, true).0
            };
            let stranger = |method, headers: &[_]| ask(http(shared()), method, headers);
            let evil = [HOST, ("origin", "https://evil.example")];
            assert_eq!(
                [
                    stranger("GET", &[("host", "evil.example")]),
                    stranger("POST", &evil),
                    stranger("GET", &[HOST]),
                    stranger("GET", &[HOST, UPGRADE, CONNECTION]),
                    ask(crate::testing::let_in(shared(), http), "GET", &[HOST]),
                ],
                [421, 403, 401, 401, 200]
            );
            assert_eq!(reads.load(std::sync::atomic::Ordering::SeqCst), 0);
            // Control: on the socket the same caller is read.
            assert_eq!(ask(socket_router(shared()), "GET", &[]), 200);
            assert_eq!(reads.load(std::sync::atomic::Ordering::SeqCst), 1);
            thread.finish();
        }
    }

    #[test]
    fn shows_what_an_approval_asks_to_do_to_the_human_only_and_never_in_debug() {
        use bazhen_protocol::mail::{
            ApprovalDetail, ApprovalFiles, ApprovalInput, Attention, AttentionKind, AttentionState,
        };
        let detail = ApprovalDetail {
            tool: "Bash".to_owned(),
            command: Some("curl -H 'token: s3cret' x".to_owned()),
            path: Some("/home/me/.secret".to_owned()),
            cwd: Some("/home/me/w".to_owned()),
            files: Some(ApprovalFiles {
                names: vec!["/home/me/.s3cret".to_owned()],
                total: Some(1),
            }),
            input: vec![ApprovalInput {
                name: "s3cret".to_owned(),
                text: "s3cret".to_owned(),
                cut: false,
                loosens: false,
            }],
            says: Some("Uses s3cret".to_owned()),
            titled: false,
            cut: Vec::new(),
        };
        let item = Attention {
            id: bazhen_protocol::ids::AttentionId::parse("attn_0190a1b2c3d47abc8def0123456789ab")
                .unwrap(),
            agent_id: agent('1'),
            state: AttentionState::Open,
            close_reason: None,
            summary: "Bash".to_owned(),
            kind: AttentionKind::Approval,
            task_id: None,
            message_id: None,
            opened_at: "2026-12-13T00:00:00.000Z".to_owned(),
            actions: Vec::new(),
            detail: Some(detail.clone()),
        };
        let seen = |caller: Option<&AgentId>| {
            let mut item = item.clone();
            attention_for(caller, &mut item);
            item.detail
        };
        assert_eq!([seen(None), seen(Some(&agent('2')))], [Some(detail), None]);
        let shown = format!("{item:?}");
        for secret in ["s3cret", ".secret", "/home/me/w"] {
            assert!(!shown.contains(secret), "{shown}");
        }
        assert!(shown.contains("Bash"), "{shown}");
    }
}
