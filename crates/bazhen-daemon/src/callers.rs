//! Who called on the socket: the human, an agent, or refused, from what the request presents and
//! whose process made it; and the guard that holds each route to its callers.

use axum::extract::{OriginalUri, Request, State};
use axum::http::{HeaderMap, Method, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use bazhen_protocol::agents::HarnessId;
use bazhen_protocol::daemon::ErrorCode;
use bazhen_protocol::ids::AgentId;
use bazhen_store::LiveTerminal;
use rustix::process::Pid;

use crate::paired::{SeenHere, Settled, UNPAIRED, UNPAIRED_FROM_HERE, Viewer};
use crate::peer::{self, PeerRead, PeerSocket, Reading, Via};
use crate::routes::{
    Shared, closed_if_refusing, fail, header, refuse_upgrade, retry_soon, upgrading,
};
use crate::writer::Writer;

/// Who called, as the guard found it: an agent, or the human as none. Only the daemon makes one,
/// so a layer has one only from a request the guard let through.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Caller(pub(crate) Option<AgentId>);

impl Caller {
    /// The agent that called, or none for the human.
    #[must_use]
    pub const fn agent(&self) -> Option<&AgentId> {
        self.0.as_ref()
    }
}

/// The process that called over the socket, as the guard read it.
#[derive(Debug, Clone, Copy)]
pub(crate) struct CallerProcess(Pid);

impl CallerProcess {
    /// The process that called, where the guard read one.
    pub(crate) fn of(process: Option<axum::Extension<Self>>) -> Option<Pid> {
        process.map(|axum::Extension(Self(pid))| pid)
    }
}

/// Who a socket caller is: the human, an agent, or refused, `retry` when it wasn't read in time
/// or runs where a respawn isn't recorded yet, so the same call may yet be answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Identity {
    Human,
    Agent(AgentId),
    /// A TCP caller nobody was seen to be, as one through `ssh -L` or a proxy, presenting no agent's
    /// credential. It may pair, and no more.
    Unheld,
    Refused {
        reason: String,
        retry: bool,
    },
}

/// Why a caller whose process wasn't read in time is refused.
pub(crate) const LATE_REASON: &str =
    "Bazhen is too busy to answer right now; try again in a moment";

/// Why a caller is refused where what was read of it changed meanwhile. A person reads it in the
/// app, so it says nothing of processes.
pub(crate) const RACED_REASON: &str =
    "Bazhen couldn't tell whether you or one of your agents is asking; try again in a moment";

fn refused(reason: impl Into<String>) -> Identity {
    Identity::Refused {
        reason: reason.into(),
        retry: false,
    }
}

/// What the store says of an agent's credentials.
pub(crate) trait Credentials {
    fn agent_of(&mut self, token: &str) -> rusqlite::Result<Option<AgentId>>;
    fn untokened(&mut self, agent_id: &str) -> rusqlite::Result<bool>;
    fn codex_agent(&mut self, thread: &str) -> rusqlite::Result<Option<AgentId>>;
}

/// The store's rows a caller is identified by: its credentials, and the live terminals its
/// process is matched against.
trait Rows: Credentials {
    fn live_terminals(&mut self) -> rusqlite::Result<Vec<LiveTerminal>>;
}

/// The store's rows, read through a reader connection of its own, opened only once one is asked,
/// and only one that reads the store itself ([`Writer::reader`]).
struct Stored<'a> {
    store: &'a Writer,
    reader: Option<bazhen_store::Reader>,
    /// Why no reader was used: none opened, or the one that did doesn't read the store itself.
    unopened: Option<String>,
}

impl<'a> Stored<'a> {
    fn new(store: &'a Writer) -> Self {
        Self {
            store,
            reader: None,
            unopened: None,
        }
    }

    fn reads(&mut self) -> rusqlite::Result<bazhen_store::Reads<'_>> {
        let opened = if let Some(opened) = self.reader.take() {
            opened
        } else {
            self.store.reader().map_err(|err| {
                self.unopened = Some(err.to_string());
                rusqlite::Error::InvalidQuery
            })?
        };
        Ok(self.reader.insert(opened).reads())
    }
}

impl Rows for Stored<'_> {
    fn live_terminals(&mut self) -> rusqlite::Result<Vec<LiveTerminal>> {
        self.reads()?.live_terminals()
    }
}

/// The rows a caller is identified by, read up front through the writer's own connection, opened
/// at start: it reads the same rows where a new one can't be opened, as when the store's files
/// were removed from under the daemon, since it holds them open. Only the rows are read there,
/// each credential by the key the caller presents, so nothing of the caller's process is probed
/// on the writer, whose one thread every write waits on.
struct Held {
    presented: Presented,
    terminals: Option<Vec<LiveTerminal>>,
    token: Option<AgentId>,
    untokened: bool,
    on_thread: Option<AgentId>,
}

impl Held {
    /// The rows `presented` names, and with `peered` the live terminals, from `reads`.
    fn read(
        reads: bazhen_store::Reads<'_>,
        presented: Presented,
        peered: bool,
    ) -> rusqlite::Result<Self> {
        let token = match &presented.token {
            Some(token) => crate::tokens::agent_of(reads, token)?,
            None => None,
        };
        let untokened = match &presented.said {
            Some(said) => reads.agent_untokened(said)?,
            None => false,
        };
        let on_thread = match &presented.thread {
            Some(thread) => reads
                .served_on(HarnessId::Codex, thread)?
                .as_deref()
                .and_then(AgentId::parse),
            None => None,
        };
        let terminals = if peered {
            Some(reads.live_terminals()?)
        } else {
            None
        };
        Ok(Self {
            presented,
            terminals,
            token,
            untokened,
            on_thread,
        })
    }

    /// `found` where `key` is the one the caller presented, which alone was read.
    fn by<T: Clone>(presented: Option<&String>, key: &str, found: &T) -> rusqlite::Result<T> {
        if presented.is_some_and(|presented| presented == key) {
            Ok(found.clone())
        } else {
            Err(rusqlite::Error::InvalidParameterName(format!(
                "{key}, which the caller didn't present, so it wasn't read"
            )))
        }
    }
}

impl Credentials for Held {
    fn agent_of(&mut self, token: &str) -> rusqlite::Result<Option<AgentId>> {
        Self::by(self.presented.token.as_ref(), token, &self.token)
    }

    fn untokened(&mut self, agent_id: &str) -> rusqlite::Result<bool> {
        Self::by(self.presented.said.as_ref(), agent_id, &self.untokened)
    }

    fn codex_agent(&mut self, thread: &str) -> rusqlite::Result<Option<AgentId>> {
        Self::by(self.presented.thread.as_ref(), thread, &self.on_thread)
    }
}

impl Rows for Held {
    fn live_terminals(&mut self) -> rusqlite::Result<Vec<LiveTerminal>> {
        self.terminals.take().ok_or_else(|| {
            rusqlite::Error::InvalidParameterName(
                "the live terminals, read only for a caller on a socket".to_owned(),
            )
        })
    }
}

impl Credentials for Stored<'_> {
    fn agent_of(&mut self, token: &str) -> rusqlite::Result<Option<AgentId>> {
        crate::tokens::agent_of(self.reads()?, token)
    }

    fn untokened(&mut self, agent_id: &str) -> rusqlite::Result<bool> {
        self.reads()?.agent_untokened(agent_id)
    }

    fn codex_agent(&mut self, thread: &str) -> rusqlite::Result<Option<AgentId>> {
        Ok(self
            .reads()?
            .served_on(HarnessId::Codex, thread)?
            .as_deref()
            .and_then(AgentId::parse))
    }
}

/// What a caller presents: an agent token, an agent id, the Codex thread it runs in, and the agent
/// that thread must be, which Bazhen's MCP server names beside its thread.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Presented {
    pub(crate) token: Option<String>,
    pub(crate) said: Option<String>,
    pub(crate) thread: Option<String>,
    pub(crate) thread_agent: Option<String>,
}

/// What a request presents, by its headers. An empty agent id is none: a Codex thread sets
/// `BAZHEN_AGENT_ID` empty over the app-server's own environment, which has no way to unset it.
pub(crate) fn presented_by(headers: &HeaderMap) -> Presented {
    Presented {
        token: header(headers, "bazhen-agent-token"),
        said: header(headers, "bazhen-agent-id").filter(|said| !said.is_empty()),
        thread: header(headers, "bazhen-codex-thread"),
        thread_agent: header(headers, "bazhen-thread-agent"),
    }
}

/// Who a caller is, by [`identify_by`], held to the agent its Codex thread must be where it names
/// one: a call of Bazhen's MCP server is refused unless its thread is the agent that server serves,
/// so a server whose thread has passed to another agent, or whose process has left the app-server,
/// can't act as anyone else.
///
/// # Errors
///
/// The store's, reading a credential.
pub(crate) fn identify(
    credentials: &mut impl Credentials,
    presented: &Presented,
    reading: Option<&Reading>,
) -> rusqlite::Result<Identity> {
    let identity = identify_by(credentials, presented, reading)?;
    let Some(must_be) = &presented.thread_agent else {
        return Ok(identity);
    };
    let thread = presented.thread.as_deref().unwrap_or_default();
    Ok(match identity {
        Identity::Agent(agent) if agent.as_str() == must_be => Identity::Agent(agent),
        refusal @ Identity::Refused { .. } => refusal,
        Identity::Agent(agent) => refused(format!(
            "Codex thread {thread} is agent {}'s, not agent {must_be}'s",
            agent.as_str()
        )),
        Identity::Human | Identity::Unheld => refused(format!(
            "Codex thread {thread} is no agent's, not agent {must_be}'s"
        )),
    })
}

/// Who a caller is (foundation-design §9.1), from what it presents and, with `reading`, whose
/// process made the call. A token names its agent, and an id beside it must be that agent's; an id
/// alone counts only for an agent from before agents had tokens; a caller presenting neither is
/// the human. A Codex tool call is the live agent bound to the thread it names, else refused; a
/// call that names a thread and no agent, from no Codex command, is refused, never the human's.
///
/// # Errors
///
/// The store's, reading a credential.
fn identify_by(
    credentials: &mut impl Credentials,
    presented: &Presented,
    reading: Option<&Reading>,
) -> rusqlite::Result<Identity> {
    match reading {
        Some(Reading::Refused(reason)) => return Ok(refused(reason.clone())),
        Some(Reading::Late) => {
            return Ok(Identity::Refused {
                reason: LATE_REASON.to_owned(),
                retry: true,
            });
        }
        Some(Reading::Raced) => {
            return Ok(Identity::Refused {
                reason: RACED_REASON.to_owned(),
                retry: true,
            });
        }
        Some(Reading::Respawning(agent)) => {
            return Ok(Identity::Refused {
                reason: format!(
                    "the caller runs under agent {agent}'s terminal, whose new process isn't \
                     recorded yet; try again"
                ),
                retry: true,
            });
        }
        Some(Reading::Codex(via)) => return as_codex(credentials, presented, *via),
        Some(Reading::Agent(agent, _)) => return as_peer(credentials, presented, agent),
        Some(Reading::Withheld) if presented.thread.is_some() => {
            return as_codex(credentials, presented, Via::Environment);
        }
        Some(Reading::Unheld) => {
            let presents =
                presented.token.is_some() || presented.said.is_some() || presented.thread.is_some();
            return Ok(if presents {
                refused(
                    "a caller nobody on this computer was seen to be can't present an agent's \
                     credentials",
                )
            } else {
                Identity::Unheld
            });
        }
        Some(Reading::Withheld | Reading::Outside) | None => {}
    }
    if let Some(token) = &presented.token {
        let Some(agent) = credentials.agent_of(token)? else {
            return Ok(refused("the agent token is no live agent's"));
        };
        if let Some(said) = presented
            .said
            .as_ref()
            .filter(|said| *said != agent.as_str())
        {
            return Ok(refused(format!("the agent token is not agent {said}'s")));
        }
        return Ok(Identity::Agent(agent));
    }
    let Some(said) = &presented.said else {
        let outside = matches!(reading, Some(Reading::Outside) | None);
        return Ok(if outside && presented.thread.is_some() {
            refused(
                "a call naming a Codex thread runs under no Codex app-server and no thread marks \
                 it, so it is no command of that thread's",
            )
        } else {
            Identity::Human
        });
    };
    let Some(agent) = AgentId::parse(said) else {
        return Ok(refused(format!("not an agent id: {said}")));
    };
    if !credentials.untokened(said)? {
        return Ok(refused(format!(
            "agent {said} must present its agent token"
        )));
    }
    Ok(Identity::Agent(agent))
}

/// A Codex thread id as the app-server makes them; anything else names no thread.
fn is_codex_thread(thread: &str) -> bool {
    (1..=64).contains(&thread.len())
        && thread
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

/// A Codex tool call is the live agent bound to the thread it names. Under the server, what else
/// it presents is the server's environment, not the thread's agent's, so it isn't held against
/// the call; a caller marked by its own environment only must present nothing of another agent's.
fn as_codex(
    credentials: &mut impl Credentials,
    presented: &Presented,
    via: Via,
) -> rusqlite::Result<Identity> {
    let Some(thread) = &presented.thread else {
        return Ok(refused("a Codex tool call names no thread"));
    };
    if !is_codex_thread(thread) {
        return Ok(refused("a Codex tool call names no Codex thread"));
    }
    let Some(agent) = credentials.codex_agent(thread)? else {
        return Ok(refused(format!("Codex thread {thread} is no live agent's")));
    };
    match via {
        Via::Server => Ok(Identity::Agent(agent)),
        Via::Environment => as_peer(credentials, presented, &agent),
    }
}

/// A caller whose own process is `agent`'s is that agent, whatever it leaves out; a token or an id
/// it does present must be that agent's own.
fn as_peer(
    credentials: &mut impl Credentials,
    presented: &Presented,
    agent: &AgentId,
) -> rusqlite::Result<Identity> {
    if let Some(token) = &presented.token
        && credentials.agent_of(token)?.as_ref() != Some(agent)
    {
        return Ok(refused(format!(
            "the agent token is not agent {}'s, whose process calls",
            agent.as_str()
        )));
    }
    if let Some(said) = presented
        .said
        .as_ref()
        .filter(|said| *said != agent.as_str())
    {
        return Ok(refused(format!(
            "agent {}'s process names agent {said}",
            agent.as_str()
        )));
    }
    Ok(Identity::Agent(agent.clone()))
}

/// The socket routes an agent may use, each by its method. Every other route and method is the
/// human's, whether or not it is listed below: one nobody classified refuses agents.
pub(crate) const AGENT_OPEN: &[(&str, &str)] = &[
    ("GET", "/v1/health"),
    ("GET", "/v1/state"),
    ("GET", "/v1/caller"),
    ("GET", "/v1/daemon/doctor"),
    ("GET", "/v1/launchers"),
    ("GET", "/v1/harnesses/:harness/models"),
    ("GET", "/v1/harnesses/:harness/sessions"),
    // One a layer opens to agents alone, which the route checks.
    ("GET", "/v1/views/:name"),
    // Of an agent's terminal alone, never a shell's, which the route checks.
    ("GET", "/v1/terminals/:id/screen"),
    ("GET", "/v1/agents/:id/changes"),
    // Agents edit the file too. What the human confirms, they still confirm.
    ("POST", "/v1/config/apply"),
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
    ("/v1/pairing", "pair a browser"),
    ("/v1/devices", "list paired devices"),
    ("/v1/keys", "read the human's key bindings"),
    ("/v1/devices/:id/revoke", "revoke a device"),
    ("/v1/attention/:id/answer", "answer an attention item"),
    ("/v1/attention/:id/reply", "reply to an attention item"),
    ("/v1/attention/:id/dismiss", "dismiss an attention item"),
    ("/v1/attention/:id/resend", "resend an attention item"),
    ("/v1/notices/:id/dismiss", "dismiss a notice"),
    ("/v1/programs/:name/offer", "read the human's programs"),
    ("/v1/programs/:name/confirm", "confirm a program"),
    ("/v1/programs/:name/stop", "stop a program"),
    ("/v1/programs/:name/try", "run a program"),
    ("/v1/config/reload", "press Reload in Settings"),
    ("/v1/approver/try", "try the automatic approver"),
    (
        "/v1/needs/:id/reopen",
        "open again what the human dismissed",
    ),
    ("/v1/agents/default-name", "preview an agent's default name"),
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

/// Who called, and how its process is the agent it reads as, or why the store couldn't say.
/// Beside it, the warns about this caller, and its process where it called over the socket.
async fn who(
    shared: &Shared,
    socket: Option<PeerSocket>,
    presented: Presented,
) -> (
    Result<(Identity, Option<String>), String>,
    peer::Warned,
    Option<CallerProcess>,
) {
    let read = match &socket {
        Some(socket) => Some(shared.peers.read(socket).await),
        None => None,
    };
    let named = socket.as_ref().and_then(PeerSocket::named);
    let warned = shared.peers.warned().about(read.as_ref(), named);
    let process = match &read {
        Some(PeerRead::Read(peer)) => Some(CallerProcess(peer.pid)),
        _ => None,
    };
    (
        identified_how(shared, read, presented, &warned).await,
        warned,
        process,
    )
}

/// Who called, by `read` of its socket's peer where there is one, or why the store couldn't say.
pub(crate) async fn identified(
    shared: &Shared,
    read: Option<PeerRead>,
    presented: Presented,
) -> Result<Identity, String> {
    let warned = shared.peers.warned().about(read.as_ref(), None);
    Ok(identified_how(shared, read, presented, &warned).await?.0)
}

/// `identified`, with how the caller's process is the agent it reads as, where it is one's. The
/// store's rows are read through a reader of its own, and where that can't open or read them, or
/// reads a file at the store's path that isn't the writer's, through the writer's connection,
/// which reads the store's own rows: never without them. Either way the
/// caller's process is read off the runtime and off the writer. Where neither connection can read
/// the rows, the caller is no one, and the error says why each failed.
async fn identified_how(
    shared: &Shared,
    read: Option<PeerRead>,
    presented: Presented,
    warned: &peer::Warned,
) -> Result<(Identity, Option<String>), String> {
    let probes = shared.peers.probes();
    let fresh = {
        let (store, warned, read, presented) = (
            shared.store.clone(),
            warned.clone(),
            read.clone(),
            presented.clone(),
        );
        tokio::task::spawn_blocking(move || {
            let mut stored = Stored::new(&store);
            // Rows read from a file that isn't the writer's, or reads older than the store, aren't
            // the store's: a new store made at its path knows none of the live terminals, so
            // every agent would read as the human. The writer's connection reads the store's own.
            // Checked as the reader opens, so none are taken from such a file, nor its callers'
            // processes read against it, and the file again after the reads, so one swapped in
            // during them is refused too.
            let found = identify_from(&mut stored, read, &presented, &warned, probes);
            if let Some(unopened) = stored.unopened.take() {
                return Err(unopened);
            }
            let found = found.map_err(|err| err.to_string())?;
            if stored.reader.is_some() {
                store.holds_its_path()?;
            }
            Ok::<_, String>(found)
        })
        .await
        .map_err(|err| crate::joined::said(&err))?
    };
    let unopened = match fresh {
        Ok(found) => return Ok(found),
        Err(err) => err,
    };
    let (keys, peered) = (presented.clone(), read.is_some());
    let mut held = match shared
        .store
        .run(move |store| Held::read(store.reads(), keys, peered))
        .await
    {
        Ok(Ok(held)) => held,
        Ok(Err(err)) => {
            return Err(format!(
                "{unopened}, nor can the writer's connection read it: {err}"
            ));
        }
        Err(closed) => return Err(format!("{unopened}, and {closed}")),
    };
    let warned_again = warned.clone();
    let found = tokio::task::spawn_blocking(move || {
        identify_from(&mut held, read, &presented, &warned_again, probes)
    })
    .await
    .map_err(|err| {
        format!(
            "{unopened}, and placing the caller {}",
            crate::joined::ended(&err)
        )
    })?
    .map_err(|err| format!("{unopened}, and the writer's rows don't place the caller: {err}"))?;
    warned.store_unopened(&unopened);
    Ok(found)
}

/// Who called, by `read` and what it `presented`, from the rows `stored` reads.
fn identify_from(
    stored: &mut impl Rows,
    read: Option<PeerRead>,
    presented: &Presented,
    warned: &peer::Warned,
    probes: peer::Probes<'_>,
) -> rusqlite::Result<(Identity, Option<String>)> {
    let reading = read
        .map(|read| {
            peer::reading(read, warned, probes, || {
                Ok::<_, rusqlite::Error>(peer::terminal_pids(&stored.live_terminals()?))
            })
        })
        .transpose()?;
    let how = match &reading {
        Some(Reading::Agent(agent, how)) => Some(how.of(agent)),
        _ => None,
    };
    let identity = identify(stored, presented, reading.as_ref())?;
    // A reading that refuses has been said, with why, as it was taken.
    if let Identity::Refused {
        reason,
        retry: false,
    } = &identity
        && !matches!(reading, Some(Reading::Refused(_)))
    {
        warned.credentials(reason);
    }
    Ok((identity, how))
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

/// `unpaired`, to a caller nobody was seen to be, for `why`, and said.
fn unpaired(warned: &peer::Warned, why: &str, upgrade: bool) -> Response {
    warned.unpaired(why);
    if upgrade {
        refuse_upgrade(StatusCode::UNAUTHORIZED)
    } else {
        fail(StatusCode::UNAUTHORIZED, ErrorCode::Unpaired, why)
    }
}

/// `guard` for the loopback HTTP listener, whose every connection carries its two addresses
/// (`accept::Connected`): a request under `/v1`, or an upgrade, that carries none can't be
/// identified, so it is refused rather than taken for the human's. One the pairing gate settled is
/// the human's by its proof: nobody looks at what process sent it.
pub(crate) async fn http_guard(
    State(shared): State<Shared>,
    mut request: Request,
    next: Next,
) -> Response {
    if request.extensions().get::<Settled>().is_some() {
        request.extensions_mut().insert(Caller(None));
        return next.run(request).await;
    }
    if request.extensions().get::<PeerSocket>().is_none() {
        let why = "the caller's connection can't be read";
        shared.peers.warned().unconnected(why);
        return closed_if_refusing(upgrading(request.headers()), forbidden(why));
    }
    guard(State(shared), request, next).await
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
    let (found, warned, process) = who(&shared, socket, presented_by(request.headers())).await;
    let (who, how) = match found {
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
        Identity::Human => {
            request.extensions_mut().insert(SeenHere);
            (Some(None), None)
        }
        Identity::Agent(agent) => (Some(Some(agent)), None),
        Identity::Unheld if request.method() == Method::POST && path == "/v1/pairing" => {
            (Some(None), None)
        }
        Identity::Unheld => return unseen(&warned, &request, upgrade),
    };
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
    request.extensions_mut().insert(Caller(caller));
    if let Some(process) = process {
        request.extensions_mut().insert(process);
    }
    next.run(request).await
}

/// Refuses `request`, whose caller nobody on this computer was seen to be. A device that got as far
/// as this is one paired here, whose pass counts only from here.
fn unseen(warned: &peer::Warned, request: &Request, upgrade: bool) -> Response {
    let paired_here = matches!(
        request.extensions().get::<Viewer>(),
        Some(Viewer::Device { .. })
    );
    let why = if paired_here {
        UNPAIRED_FROM_HERE
    } else {
        UNPAIRED
    };
    unpaired(warned, why, upgrade)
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
    let Some(Caller(Some(_))) = request.extensions().get::<Caller>() else {
        return next.run(request).await;
    };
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

/// The caller as the route reads it: the human where no guard named one.
pub(crate) fn caller_of(caller: Option<axum::Extension<Caller>>) -> Option<AgentId> {
    caller.and_then(|axum::Extension(Caller(caller))| caller)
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
pub(crate) async fn caller(caller: Option<axum::Extension<Caller>>) -> Response {
    axum::Json(bazhen_protocol::agents::CallerResponse {
        agent_id: caller_of(caller),
    })
    .into_response()
}

#[cfg(test)]
mod tests {
    use std::collections::{HashMap, HashSet};

    use super::*;

    const TOKEN: &str = "ttttttttttttttttttttttttttttttttttttttttttt";
    const STALE: &str = "uuuuuuuuuuuuuuuuuuuuuuuuuuuuuuuuuuuuuuuuuuu";
    /// Codex thread `tokened` is bound to.
    const THREAD: &str = "01a1e0f0-593e-7ae1-9d31-769db26227fc";
    /// Codex thread `coder` is bound to.
    const CODER_THREAD: &str = "01a1e0f0-0000-7ae1-9d31-769db26227fc";

    fn agent(n: char) -> AgentId {
        AgentId::parse(&format!("agent_0190a1b2c3d47abc8def0123456789a{n}")).unwrap()
    }

    fn tokened() -> AgentId {
        agent('1')
    }

    fn other() -> AgentId {
        agent('2')
    }

    fn coder() -> AgentId {
        agent('3')
    }

    /// `tokened` was given TOKEN and is bound to THREAD; `other` runs from before agents had
    /// tokens; `coder` is bound to `CODER_THREAD`. Without threads, no thread names an agent.
    struct Fake {
        threads: HashMap<&'static str, AgentId>,
    }

    fn credentials() -> Fake {
        Fake {
            threads: HashMap::from([(THREAD, tokened()), (CODER_THREAD, coder())]),
        }
    }

    impl Credentials for Fake {
        fn agent_of(&mut self, token: &str) -> rusqlite::Result<Option<AgentId>> {
            Ok((token == TOKEN).then(tokened))
        }

        fn untokened(&mut self, agent_id: &str) -> rusqlite::Result<bool> {
            Ok(agent_id == other().as_str())
        }

        fn codex_agent(&mut self, thread: &str) -> rusqlite::Result<Option<AgentId>> {
            Ok(self.threads.get(thread).cloned())
        }
    }

    fn presents(token: Option<&str>, said: Option<&str>, thread: Option<&str>) -> Presented {
        Presented {
            token: token.map(str::to_owned),
            said: said.map(str::to_owned),
            thread: thread.map(str::to_owned),
            thread_agent: None,
        }
    }

    fn id(presented: &Presented, reading: Option<&Reading>) -> Identity {
        identify(&mut credentials(), presented, reading).unwrap()
    }

    fn who(token: Option<&str>, said: Option<&str>) -> Identity {
        id(&presents(token, said, None), None)
    }

    fn is_refused(identity: &Identity) -> bool {
        matches!(identity, Identity::Refused { retry: false, .. })
    }

    fn refusal(reason: &str) -> Identity {
        refused(reason)
    }

    const SERVER: Reading = Reading::Codex(Via::Server);
    const MARKED_ONLY: Reading = Reading::Codex(Via::Environment);

    fn under(agent: AgentId) -> Reading {
        let how = peer::How {
            pid: 150,
            by: peer::By::Ancestry,
        };
        Reading::Agent(agent, how)
    }

    /// A thread id a live Codex agent is bound to by a Claude session ref.
    const CLAUDE_BOUND_THREAD: &str = "01a1e0f0-1111-7ae1-9d31-769db26227fc";
    /// A Codex thread two live Codex agents are bound to.
    const SHARED_THREAD: &str = "01a1e0f0-2222-7ae1-9d31-769db26227fc";

    /// The guard's answer for a Codex tool call from the server on each of `threads`, over a real
    /// store holding a live Codex agent on `THREAD` by a Codex thread ref, one on
    /// `CLAUDE_BOUND_THREAD` by a Claude session ref, and two on `SHARED_THREAD`.
    fn stored_answers(threads: [&str; 3]) -> [Identity; 3] {
        let dir = crate::testing::TempDir::new("guard");
        let path = dir.path().join("bazhen.db");
        drop(bazhen_store::Store::open(&path).unwrap());
        let agent_row = |n: char, kind: &str, thread: &str| {
            format!(
                "('{}', 'env_local', 'codex', 'p', '/', 'running',
                  '{{\"kind\":\"{kind}\",\"id\":\"{thread}\"}}', 1, 1)",
                agent(n).as_str()
            )
        };
        let rows = [
            agent_row('1', "codex-thread", THREAD),
            agent_row('2', "claude-session", CLAUDE_BOUND_THREAD),
            agent_row('3', "codex-thread", SHARED_THREAD),
            agent_row('4', "codex-thread", SHARED_THREAD),
        ]
        .join(",");
        rusqlite::Connection::open(&path)
            .unwrap()
            .execute_batch(&format!(
                "INSERT INTO events (host_id, ts, type, entity_type, entity_id, actor, payload)
                   SELECT id, '2026-11-20T00:00:00.000Z', 'x', 'x', 'x', 'system', '{{}}' FROM host;
                 INSERT INTO environments (id, kind, created_event_id) VALUES ('env_local', 'local', 1);
                 INSERT INTO agent_sessions (id, environment_id, harness, project, cwd, state,
                   external_ref, created_event_id, updated_event_id) VALUES {rows};"
            ))
            .unwrap();
        let (writer, thread) =
            crate::writer::start(bazhen_store::Store::open(&path).unwrap(), &path).unwrap();
        let mut stored = Stored::new(&writer);
        let answers = threads.map(|thread| {
            identify(
                &mut stored,
                &presents(None, None, Some(thread)),
                Some(&SERVER),
            )
            .unwrap()
        });
        drop(stored);
        thread.finish();
        answers
    }

    #[test]
    fn refuses_a_codex_call_on_a_thread_a_claude_session_ref_or_two_live_agents_hold_in_the_store()
    {
        let answers = stored_answers([THREAD, CLAUDE_BOUND_THREAD, SHARED_THREAD]);
        assert_eq!(answers[0], Identity::Agent(agent('1')));
        assert!(is_refused(&answers[1]), "{:?}", answers[1]);
        assert!(is_refused(&answers[2]), "{:?}", answers[2]);
    }

    #[test]
    fn takes_a_caller_with_an_agents_token_as_that_agent_naming_it_or_not() {
        assert_eq!(
            [
                who(Some(TOKEN), None),
                who(Some(TOKEN), Some(tokened().as_str()))
            ],
            [Identity::Agent(tokened()), Identity::Agent(tokened())]
        );
    }

    #[test]
    fn refuses_an_agents_token_beside_another_agents_id_or_one_no_live_agents() {
        let other = other();
        assert_eq!(
            [
                who(Some(TOKEN), Some(other.as_str())),
                who(Some(STALE), None),
                who(Some(STALE), Some(other.as_str())),
                who(Some(""), None),
            ],
            [
                refusal(&format!(
                    "the agent token is not agent {}'s",
                    other.as_str()
                )),
                refusal("the agent token is no live agent's"),
                refusal("the agent token is no live agent's"),
                refusal("the agent token is no live agent's"),
            ]
        );
    }

    #[test]
    fn takes_an_id_alone_only_for_an_agent_started_before_agents_had_tokens() {
        let (tokened, unknown) = (tokened(), agent('9'));
        assert_eq!(
            [
                who(None, Some(tokened.as_str())),
                who(None, Some(other().as_str())),
                who(None, Some(unknown.as_str())),
                who(None, Some("%3")),
                who(None, Some("dev-27")),
                who(None, None),
            ],
            [
                refusal(&format!(
                    "agent {} must present its agent token",
                    tokened.as_str()
                )),
                Identity::Agent(other()),
                refusal(&format!(
                    "agent {} must present its agent token",
                    unknown.as_str()
                )),
                refusal("not an agent id: %3"),
                refusal("not an agent id: dev-27"),
                Identity::Human,
            ]
        );
    }

    #[test]
    fn refuses_a_caller_read_late_or_as_it_changed_whatever_it_presents_as_one_to_retry() {
        let [late, raced] = [LATE_REASON, RACED_REASON].map(|reason| Identity::Refused {
            reason: reason.to_owned(),
            retry: true,
        });
        for presented in [
            presents(None, None, None),
            presents(Some(TOKEN), None, None),
            presents(None, Some(other().as_str()), None),
        ] {
            assert_eq!(id(&presented, Some(&Reading::Late)), late);
            assert_eq!(id(&presented, Some(&Reading::Raced)), raced);
        }
    }

    #[test]
    fn takes_a_caller_under_an_agents_process_as_that_agent_with_its_own_token_or_id_or_nothing() {
        let peer = |token, said: Option<&str>, of: AgentId| {
            id(&presents(token, said, None), Some(&under(of)))
        };
        let (tokened, other) = (tokened(), other());
        assert_eq!(
            [
                peer(None, None, tokened.clone()),
                peer(Some(TOKEN), None, tokened.clone()),
                peer(None, Some(tokened.as_str()), tokened.clone()),
                peer(Some(TOKEN), None, other.clone()),
                peer(None, Some(tokened.as_str()), other.clone()),
            ],
            [
                Identity::Agent(tokened.clone()),
                Identity::Agent(tokened.clone()),
                Identity::Agent(tokened.clone()),
                refusal(&format!(
                    "the agent token is not agent {}'s, whose process calls",
                    other.as_str()
                )),
                refusal(&format!(
                    "agent {}'s process names agent {}",
                    other.as_str(),
                    tokened.as_str()
                )),
            ]
        );
    }

    #[test]
    fn refuses_a_codex_tool_call_whatever_it_presents_and_never_takes_it_for_the_human() {
        let unbound = "01a1e0f0-0000-7000-8000-0";
        let tokened = tokened();
        let cases = [
            presents(None, None, None),
            presents(Some(TOKEN), None, None),
            presents(Some(TOKEN), Some(tokened.as_str()), None),
            presents(None, Some(other().as_str()), None),
            presents(Some(TOKEN), None, Some(unbound)),
            presents(None, None, Some("not a thread")),
            presents(None, None, Some("")),
        ];
        let mut unthreaded = Fake {
            threads: HashMap::new(),
        };
        for reading in [SERVER, MARKED_ONLY] {
            for presented in &cases {
                let identity = id(presented, Some(&reading));
                assert!(is_refused(&identity), "{presented:?}: {identity:?}");
            }
            let bound = presents(None, None, Some(THREAD));
            let identity = identify(&mut unthreaded, &bound, Some(&reading)).unwrap();
            assert_eq!(
                identity,
                refusal(&format!("Codex thread {THREAD} is no live agent's"))
            );
        }
        assert_eq!(
            [
                id(&cases[0], Some(&SERVER)),
                id(&cases[5], Some(&SERVER)),
                id(&cases[6], Some(&SERVER)),
            ],
            [
                refusal("a Codex tool call names no thread"),
                refusal("a Codex tool call names no Codex thread"),
                refusal("a Codex tool call names no Codex thread"),
            ]
        );
    }

    #[test]
    fn takes_a_codex_tool_call_as_the_live_agent_bound_to_the_thread_it_names_and_only_it() {
        let named = presents(None, None, Some(THREAD));
        let tokened = tokened();
        assert_eq!(
            [
                id(&named, Some(&SERVER)),
                id(&named, Some(&MARKED_ONLY)),
                id(
                    &presents(Some(TOKEN), Some(tokened.as_str()), Some(THREAD)),
                    Some(&SERVER)
                ),
                id(&named, Some(&under(other()))),
            ],
            [
                Identity::Agent(tokened.clone()),
                Identity::Agent(tokened.clone()),
                Identity::Agent(tokened),
                Identity::Agent(other()),
            ]
        );
    }

    const NO_COMMAND: &str = "a call naming a Codex thread runs under no Codex app-server and no thread marks it, so it is no command of that thread's";

    #[test]
    fn never_takes_a_call_that_names_a_codex_thread_for_the_human() {
        let unbound = "01a1e0f0-0000-7000-8000-0";
        let mut cases = vec![
            presents(None, None, Some(THREAD)),
            presents(None, None, Some(unbound)),
            presents(None, None, Some("")),
        ];
        cases.push(Presented {
            thread_agent: Some(tokened().as_str().to_owned()),
            ..cases[0].clone()
        });
        let mut refusals = Vec::new();
        for presented in &cases {
            for reading in [Some(&Reading::Outside), None] {
                refusals.push(id(presented, reading));
            }
        }
        assert_eq!(refusals, vec![refusal(NO_COMMAND); cases.len() * 2]);
        // A call that names no thread is still the human's.
        assert_eq!(
            [
                id(&Presented::default(), Some(&Reading::Outside)),
                id(&Presented::default(), None),
            ],
            [Identity::Human, Identity::Human]
        );
    }

    #[test]
    fn takes_a_servers_call_only_as_the_agent_its_thread_must_be() {
        let tokened = tokened();
        let must_be = |agent: &AgentId, thread: Option<&str>| Presented {
            thread_agent: Some(agent.as_str().to_owned()),
            ..presents(None, None, thread)
        };
        assert_eq!(
            [
                id(&must_be(&tokened, Some(THREAD)), Some(&SERVER)),
                id(&must_be(&tokened, Some(THREAD)), Some(&MARKED_ONLY)),
                id(&must_be(&coder(), Some(THREAD)), Some(&SERVER)),
                id(&must_be(&tokened, Some(THREAD)), Some(&under(other()))),
                id(&must_be(&tokened, None), Some(&SERVER)),
            ],
            [
                Identity::Agent(tokened.clone()),
                Identity::Agent(tokened.clone()),
                refusal(&format!(
                    "Codex thread {THREAD} is agent {}'s, not agent {}'s",
                    tokened.as_str(),
                    coder().as_str()
                )),
                refusal(&format!(
                    "Codex thread {THREAD} is agent {}'s, not agent {}'s",
                    other().as_str(),
                    tokened.as_str()
                )),
                refusal("a Codex tool call names no thread"),
            ]
        );
        // A thread no live agent holds now, as one whose agent has closed, is refused as ever.
        let mut unthreaded = Fake {
            threads: HashMap::new(),
        };
        let identity = identify(
            &mut unthreaded,
            &must_be(&tokened, Some(THREAD)),
            Some(&SERVER),
        )
        .unwrap();
        assert_eq!(
            identity,
            refusal(&format!("Codex thread {THREAD} is no live agent's"))
        );
    }

    #[test]
    fn takes_a_call_under_the_app_server_as_its_threads_agent_whatever_the_servers_environment_gave_it()
     {
        let tokened = tokened();
        for presented in [
            presents(Some(TOKEN), Some(tokened.as_str()), Some(CODER_THREAD)),
            presents(Some(TOKEN), None, Some(CODER_THREAD)),
            presents(None, Some(other().as_str()), Some(CODER_THREAD)),
            presents(Some(STALE), Some(tokened.as_str()), Some(CODER_THREAD)),
        ] {
            assert_eq!(id(&presented, Some(&SERVER)), Identity::Agent(coder()));
        }
    }

    /// An orphan out of `tokened`'s pane, pid 100, that left its session with `setsid` and was
    /// adopted by a subreaper, pid 700, which a developer's Codex app-server, pid 900, runs through
    /// the tool call, pid 680, that runs the daemon: it is no thread's tool call, and is refused
    /// whatever Codex thread it names, with `tokened`'s token or without.
    #[test]
    fn refuses_an_orphan_that_reaches_an_app_server_through_the_daemons_tool_call_any_thread() {
        let pid = |raw| rustix::process::Pid::from_raw(raw).unwrap();
        let orphan = bazhen_peer::Peer {
            pid: pid(150),
            name: String::new(),
            session: Some(pid(150)),
            codex_server: Some(pid(900)),
            codex_server_session: Some(pid(900)),
            environment_withheld: false,
            ancestors: [700, 690, 680, 900, 1].map(pid).to_vec(),
            names: vec![String::new(); 5],
        };
        let terminals = peer::TerminalPids {
            agents: HashMap::from([(100, tokened())]),
            ..peer::TerminalPids::default()
        };
        let probes = peer::Probes {
            daemon_line: &|| Ok(vec![600, 700, 690, 680, 900, 1]),
            ..peer::UNPROBED
        };
        let reading = peer::reading_of(&orphan, &terminals, probes);
        assert_eq!(
            [
                presents(None, None, Some(CODER_THREAD)),
                presents(Some(TOKEN), None, Some(CODER_THREAD)),
            ]
            .map(|presented| is_refused(&id(&presented, Some(&reading)))),
            [true, true]
        );
    }

    /// A process in a shell's terminal, root 300, whose holder, pid 10, a developer's Codex
    /// app-server, pid 900, adopted when the `capped` it ran the daemon over exited: it runs in
    /// Bazhen's terminal, no thread's tool call, and is refused whatever Codex thread it names,
    /// with `tokened`'s token or without.
    #[test]
    fn refuses_a_terminals_process_whose_holder_an_app_server_adopted_any_thread() {
        let pid = |raw| rustix::process::Pid::from_raw(raw).unwrap();
        let in_shell = bazhen_peer::Peer {
            pid: pid(350),
            name: String::new(),
            session: Some(pid(350)),
            codex_server: Some(pid(900)),
            codex_server_session: Some(pid(900)),
            environment_withheld: false,
            ancestors: [300, 10, 900, 1].map(pid).to_vec(),
            names: vec![String::new(); 4],
        };
        let terminals = peer::TerminalPids {
            agents: HashMap::from([(100, tokened())]),
            shells: HashSet::from([300]),
            runtimes: HashSet::from([10]),
            respawning: HashMap::new(),
        };
        let probes = peer::Probes {
            daemon_line: &|| Ok(vec![600, 900, 1]),
            ..peer::UNPROBED
        };
        let reading = peer::reading_of(&in_shell, &terminals, probes);
        assert_eq!(
            [
                presents(None, None, Some(CODER_THREAD)),
                presents(Some(TOKEN), None, Some(CODER_THREAD)),
            ]
            .map(|presented| is_refused(&id(&presented, Some(&reading)))),
            [true, true]
        );
    }

    /// An orphan out of `tokened`'s pane, pid 100, in its session, handed to a subreaper, pid
    /// 700, beneath a Codex app-server, pid 900, in a session of its own above the whole terminal:
    /// it is `tokened`, whatever Codex thread it names, and never the thread's agent.
    #[test]
    fn takes_an_orphan_under_an_app_server_above_its_terminal_for_its_sessions_agent_not_a_thread()
    {
        let pid = |raw| rustix::process::Pid::from_raw(raw).unwrap();
        let orphan = bazhen_peer::Peer {
            pid: pid(150),
            name: String::new(),
            session: Some(pid(100)),
            codex_server: Some(pid(900)),
            codex_server_session: Some(pid(900)),
            environment_withheld: false,
            ancestors: [700, 690, 900, 1].map(pid).to_vec(),
            names: vec![String::new(); 4],
        };
        let terminals = peer::TerminalPids {
            agents: HashMap::from([(100, tokened())]),
            ..peer::TerminalPids::default()
        };
        let reading = peer::reading_of(&orphan, &terminals, peer::UNPROBED);
        assert_eq!(
            [
                presents(None, None, Some(CODER_THREAD)),
                presents(None, None, None),
                presents(Some(TOKEN), None, Some(CODER_THREAD)),
            ]
            .map(|presented| id(&presented, Some(&reading))),
            [
                Identity::Agent(tokened()),
                Identity::Agent(tokened()),
                Identity::Agent(tokened())
            ]
        );
    }

    #[test]
    fn says_who_presents_one_agents_token_on_another_agents_thread_by_where_it_runs() {
        let own = presents(Some(TOKEN), None, Some(CODER_THREAD));
        let id_only = presents(None, Some(tokened().as_str()), Some(CODER_THREAD));
        let stale = presents(Some(STALE), None, Some(CODER_THREAD));
        assert_eq!(id(&own, Some(&SERVER)), Identity::Agent(coder()));
        for presented in [&own, &id_only, &stale] {
            assert!(
                is_refused(&id(presented, Some(&MARKED_ONLY))),
                "{presented:?}"
            );
        }
        assert_eq!(
            id(&own, Some(&under(tokened()))),
            Identity::Agent(tokened())
        );
        assert!(is_refused(&id(&own, Some(&under(other())))));
        assert_eq!(
            id(&own, Some(&Reading::Outside)),
            Identity::Agent(tokened())
        );
        assert_eq!(id(&own, None), Identity::Agent(tokened()));
    }

    #[test]
    fn takes_a_caller_whose_environment_was_withheld_by_the_thread_it_presents_or_else_by_the_rest()
    {
        let withheld = Some(&Reading::Withheld);
        assert_eq!(
            id(&presents(None, None, Some(THREAD)), withheld),
            Identity::Agent(tokened())
        );
        for presented in [
            presents(None, None, Some("01a1e0f0-0000-7000-8000-0")),
            presents(None, None, Some("not a thread")),
            presents(Some(TOKEN), None, Some(CODER_THREAD)),
            presents(None, Some(tokened().as_str()), None),
        ] {
            assert!(is_refused(&id(&presented, withheld)), "{presented:?}");
        }
        assert_eq!(
            [
                id(&presents(None, None, None), withheld),
                id(&presents(Some(TOKEN), None, None), withheld),
                id(&presents(None, Some(other().as_str()), None), withheld),
            ],
            [
                Identity::Human,
                Identity::Agent(tokened()),
                Identity::Agent(other())
            ]
        );
    }

    #[test]
    fn refuses_a_caller_whose_process_the_reading_refused_whatever_it_presents() {
        assert_eq!(
            id(
                &presents(Some(TOKEN), None, None),
                Some(&Reading::Refused("no terminal".to_owned()))
            ),
            refusal("no terminal")
        );
    }

    #[test]
    fn reads_the_token_the_agent_id_and_the_codex_thread_from_their_headers_and_an_empty_id_as_none()
     {
        let headers = |pairs: &[(&'static str, &str)]| {
            let mut headers = HeaderMap::new();
            for (name, value) in pairs {
                headers.append(*name, value.parse().unwrap());
            }
            headers
        };
        let tokened = tokened();
        assert_eq!(
            presented_by(&headers(&[
                ("bazhen-agent-token", TOKEN),
                ("bazhen-agent-id", tokened.as_str()),
                ("bazhen-codex-thread", THREAD),
                ("bazhen-thread-agent", tokened.as_str()),
            ])),
            Presented {
                thread_agent: Some(tokened.as_str().to_owned()),
                ..presents(Some(TOKEN), Some(tokened.as_str()), Some(THREAD))
            }
        );
        let empty = presented_by(&headers(&[("bazhen-agent-id", "")]));
        assert_eq!(
            [id(&empty, None), id(&empty, Some(&under(tokened.clone()))),],
            [Identity::Human, Identity::Agent(tokened)]
        );
        assert_eq!(empty, Presented::default());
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

    /// A store whose agent 1 runs on `TOKEN`, bound to `THREAD`, in one terminal, and whose
    /// agent 3 runs from before agents had tokens: the rows `Held` reads, and the directory it
    /// lives in.
    fn held_store() -> (crate::testing::TempDir, bazhen_store::Store) {
        let dir = crate::testing::TempDir::new("held");
        let path = dir.path().join("bazhen.db");
        drop(bazhen_store::Store::open(&path).unwrap());
        rusqlite::Connection::open(&path)
            .unwrap()
            .execute_batch(&format!(
                "INSERT INTO events (host_id, ts, type, entity_type, entity_id, actor, payload)
                   SELECT id, '2026-11-20T00:00:00.000Z', 'x', 'x', 'x', 'system', '{{}}' FROM host;
                 INSERT INTO environments (id, kind, created_event_id) VALUES ('env_local', 'local', 1);
                 INSERT INTO agent_sessions (id, environment_id, harness, project, cwd, state,
                   token_hash, external_ref, created_event_id, updated_event_id) VALUES
                   ('{one}', 'env_local', 'codex', 'p', '/', 'running', '{token}',
                    '{{\"kind\":\"codex-thread\",\"id\":\"{THREAD}\"}}', 1, 1);
                 INSERT INTO agent_sessions (id, environment_id, harness, project, cwd, state,
                   untokened, created_event_id, updated_event_id) VALUES
                   ('{three}', 'env_local', 'claude-code', 'p', '/', 'running', 1, 1, 1);
                 INSERT INTO terminals (id, host_id, state, generation, locator, kind,
                   agent_session_id, created_event_id, updated_event_id)
                   SELECT 'term_1', id, 'running', 0, '{{\"childPid\":\"100\",\"holderPid\":\"10\"}}',
                     'agent', '{one}', 1, 1 FROM host;",
                one = tokened().as_str(),
                three = agent('3').as_str(),
                token = crate::tokens::hash_of(TOKEN),
            ))
            .unwrap();
        let store = bazhen_store::Store::open(&path).unwrap();
        (dir, store)
    }

    /// The rows read through the writer's connection are only those the caller presented the
    /// keys of: each answers as the store does, and a key it didn't present fails rather than
    /// reading as no agent's.
    #[test]
    fn held_answers_only_the_keys_the_caller_presented_and_fails_any_other() {
        let (_dir, store) = held_store();
        let presented = Presented {
            token: Some(TOKEN.to_owned()),
            said: Some(agent('3').as_str().to_owned()),
            thread: Some(THREAD.to_owned()),
            thread_agent: None,
        };
        let mut held = Held::read(store.reads(), presented, false).unwrap();
        let other = "an-agent-not-presented";
        assert_eq!(
            (
                held.agent_of(TOKEN).ok(),
                held.untokened(agent('3').as_str()).ok(),
                held.codex_agent(THREAD).ok(),
                held.agent_of(STALE).is_err(),
                held.untokened(other).is_err(),
                held.codex_agent(other).is_err(),
            ),
            (
                Some(Some(tokened())),
                Some(true),
                Some(Some(tokened())),
                true,
                true,
                true
            )
        );
        let mut presenting_nothing =
            Held::read(store.reads(), Presented::default(), false).unwrap();
        assert_eq!(
            (
                presenting_nothing.agent_of(TOKEN).is_err(),
                presenting_nothing.untokened(tokened().as_str()).is_err(),
                presenting_nothing.codex_agent(THREAD).is_err(),
            ),
            (true, true, true),
            "a caller presenting nothing"
        );
    }

    /// The live terminals read through the writer's connection are read for a caller on a socket
    /// and given once: asked again, or for a caller on none, they fail rather than read as none.
    #[test]
    fn held_gives_the_live_terminals_once_and_only_for_a_caller_on_a_socket() {
        let (_dir, store) = held_store();
        let mut peered = Held::read(store.reads(), Presented::default(), true).unwrap();
        let mut unpeered = Held::read(store.reads(), Presented::default(), false).unwrap();
        assert_eq!(
            (
                peered
                    .live_terminals()
                    .ok()
                    .map(|terminals| terminals.len()),
                peered.live_terminals().is_err(),
                unpeered.live_terminals().is_err(),
            ),
            (Some(1), true, true)
        );
    }

    mod guarded {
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
        use crate::callers::{Stored, identify_from};
        use crate::passes::Passes;
        use crate::peer::{PeerRead, PeerSocket, Peers, READ, UNPROBED, Warned};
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

        const UPGRADE: (&str, &str) = ("upgrade", "websocket");
        const CONNECTION: (&str, &str) = ("connection", "upgrade");

        /// The store failing as an upgrade's caller is read refuses it with no more than that, as
        /// it may be any caller's, and logs why, as a caller whose process can't be read is.
        #[test]
        fn refuses_an_upgrade_whose_caller_the_store_cant_read_and_logs_why() {
            let (dir, store, thread) = daemon();
            rusqlite::Connection::open(dir.path().join("bazhen.db"))
                .unwrap()
                .execute_batch("ALTER TABLE terminals RENAME TO terminals_gone")
                .unwrap();
            let said = crate::shells::tests::Said::default();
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
            const PANICKING: crate::peer::Probes<'static> = crate::peer::Probes {
                served: &|_| panic!("a probe of the caller's process panicked"),
                daemon_line: &|| Ok(Vec::new()),
            };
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
            let said = crate::shells::tests::Said::default();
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
            let said = crate::shells::tests::Said::default();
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
            let said = crate::shells::tests::Said::default();
            let _logging = said.logging();
            let presented = super::presents(Some("wr0ng-token"), None, None);
            let read = PeerRead::Read(peer(5000, &[1], None));
            let warned = Warned::default().about(Some(&read), None);
            let (identity, _) = identify_from(
                &mut Stored::new(&store),
                Some(read),
                &presented,
                &warned,
                UNPROBED,
            )
            .unwrap();
            assert!(super::is_refused(&identity), "{identity:?}");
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
        const ORIGIN: (&str, &str) = ("origin", "http://127.0.0.1:7900");

        /// The loopback listener's routes over `store`, its callers read by `peers`.
        fn http(store: &Writer, peers: Peers, pairing_required: bool) -> Router {
            http_with(store, peers, pairing_required, Passes::default())
        }

        fn http_with(
            store: &Writer,
            peers: Peers,
            pairing_required: bool,
            passes: Passes,
        ) -> Router {
            let mut shared = Shared::new("f".repeat(64).as_str(), Stop::default(), store.clone());
            shared.peers = peers;
            shared.pairing.passes = passes;
            let gate = crate::routes::Gate {
                allow: crate::guard::allowlists(7900, &[], &[]),
                pairing_required,
            };
            http_router(shared, gate)
        }

        /// Every agent, by its process, its token or the Codex thread it names, is refused the
        /// views, on the socket's upgrade and on a read of each view the daemon serves, on the
        /// socket and over HTTP; the human is let through, and reads each with its args.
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

        #[test]
        fn refuses_each_view_to_every_way_an_agent_is_identified() {
            use crate::testing::stub_harness::{StubHarness, pull};
            let f = crate::agents::tests::stubbed(&StubHarness::new(pull()));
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
            let asked =
                |(caller, presents): &(Peer, Vec<(&str, &str)>), http_too, read: Option<&str>| {
                    let mut headers = presents.clone();
                    if read.is_none() {
                        headers.extend([UPGRADE, CONNECTION]);
                    }
                    let router = if http_too {
                        headers.push(HOST);
                        let gate = crate::routes::Gate {
                            allow: crate::guard::allowlists(7900, &[], &[]),
                            pairing_required: false,
                        };
                        http_router(shared(caller), gate)
                    } else {
                        socket_router(shared(caller))
                    };
                    ask(
                        router,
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
            for http_too in [false, true] {
                for read in &asks {
                    for caller in &agents {
                        agents_asked.push(asked(caller, http_too, *read));
                    }
                    human_asked.push((*read, asked(&human, http_too, *read)));
                }
            }
            // A test's request can't be upgraded: past the guard, the socket's route answers 404.
            let human_expected: Vec<_> = [false, true]
                .into_iter()
                .flat_map(|_| {
                    asks.iter()
                        .map(|read| (*read, if read.is_some() { 200 } else { 404 }))
                })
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
            let gate = crate::routes::Gate {
                allow: crate::guard::allowlists(7900, &[], &[]),
                pairing_required: false,
            };
            let http = http_router_with(shared.clone(), gate, layered.both.clone());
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
                    forbidden("/v1/notes"),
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
            let both = || {
                Router::new()
                    .route("/agents/{id}/{what}", axum::routing::get(made))
                    .route("/tasks/archive", axum::routing::get(made))
            };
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
            let gate = crate::routes::Gate {
                allow: crate::guard::allowlists(7900, &[], &[]),
                pairing_required: false,
            };
            let http = http_router_with(shared.clone(), gate, both());
            let socket = socket_router_with(shared, layered);
            let other = format!("/v1/agents/{}/messages", agent('2').as_str());
            let forbidden =
                |path: &str| refused("forbidden", &format!("an agent can't use GET {path}"));
            assert_eq!(
                [
                    ask(socket.clone(), "GET", &other, &[], None, true),
                    ask(http.clone(), "GET", &other, &[HOST], None, true),
                    ask(socket.clone(), "GET", "/v1/tasks/archive", &[], None, true),
                    ask(socket, "GET", "/v1/agents/a1/notes", &[], None, true),
                    ask(http, "GET", "/v1/agents/a1/notes", &[HOST], None, true),
                ],
                [
                    forbidden(&other),
                    forbidden(&other),
                    forbidden("/v1/tasks/archive"),
                    (201, json!("")),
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
            let mut shared = Shared::new("f".repeat(64).as_str(), Stop::default(), store.clone())
                .with_agent_open(open);
            let as_agent = |mut request: axum::extract::Request, next: Next| async move {
                let caller = super::super::Caller(Some(agent('1')));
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
            shared.peers = reading(Ok(peer(150, &[100, 10, 1], None)));
            let gate = crate::routes::Gate {
                allow: crate::guard::allowlists(7900, &[], &[]),
                pairing_required: false,
            };
            let http = http_router(shared, gate);
            let forbidden =
                |path: &str| refused("forbidden", &format!("an agent can't use GET {path}"));
            assert_eq!(
                [
                    ask(unmatched, "GET", "/v1/x", &[], None, false),
                    ask(nested, "GET", "/v1/notes/n1", &[], None, false),
                    ask(http, "GET", "/v1/daemon/doctor", &[HOST], None, true),
                ],
                [
                    forbidden("/v1/x"),
                    forbidden("/v1/notes/n1"),
                    (404, json!("404 Not Found")),
                ]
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
            let gate = || crate::routes::Gate {
                allow: crate::guard::allowlists(7900, &[], &[]),
                pairing_required: false,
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
            let answers = |peers: fn() -> Option<Peers>, path: &str| {
                [
                    ask(socket_router(shared(peers())), "GET", path, &[], None, true),
                    ask(
                        http_router(shared(peers()), gate()),
                        "GET",
                        path,
                        &[HOST],
                        None,
                        true,
                    ),
                ]
            };
            assert_eq!(answers(agent_peer, "/v1/keys"), [refusal.clone(), refusal]);
            // Control: the human, on the same routers, is given the text.
            let human = || Some(reading(Ok(peer(150, &[1], None))));
            for (status, body) in answers(human, "/v1/keys") {
                assert_eq!(status, 200, "{body}");
                assert_eq!(
                    body["terminal"],
                    json!([{ "chord": "ctrl+a", "text": "s3cret" }])
                );
            }
            thread.finish();
        }

        /// Passes of which one is `phone`'s, and the `Authorization` header that shows it.
        fn a_pass_of(phone: &bazhen_protocol::ids::DeviceId) -> (Passes, String) {
            let passes = Passes::default();
            let held = crate::passes::Held {
                device: phone.clone(),
                origin: Some(ORIGIN.1.to_owned()),
            };
            let pass = passes.give(held, 0).unwrap();
            (passes, format!("Bearer {pass}"))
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
        fn lets_an_agent_read_what_changed_where_any_agent_works_on_both_listeners() {
            let (_dir, store, thread) = daemon();
            let agent_peer = || reading(Ok(peer(150, &[100, 10, 1], None)));
            let path = "/v1/agents/agent_none/changes";
            let socket = router(&store, Some(agent_peer()));
            let http = http(&store, agent_peer(), false);
            let answers = [
                ask(socket, "GET", path, &[], None, true).0,
                ask(http, "GET", path, &[HOST], None, true).0,
            ];
            assert!(!answers.contains(&403), "{answers:?}");
            thread.finish();
        }

        #[test]
        fn lets_an_agent_read_the_launchers_models_and_past_conversations_on_both_listeners() {
            let (_dir, store, thread) = daemon();
            let agent_peer = || reading(Ok(peer(150, &[100, 10, 1], None)));
            let paths = [
                "/v1/launchers",
                "/v1/harnesses/codex/models",
                "/v1/harnesses/codex/sessions?cwd=/work",
            ];
            let refused: Vec<_> = paths
                .into_iter()
                .flat_map(|path| {
                    let socket = router(&store, Some(agent_peer()));
                    let http = http(&store, agent_peer(), false);
                    [
                        ask(socket, "GET", path, &[], None, true),
                        ask(http, "GET", path, &[HOST], None, true),
                    ]
                })
                .filter(|(status, _)| *status == 403)
                .collect();
            assert_eq!(refused, []);
            thread.finish();
        }

        #[test]
        fn lets_an_agent_turn_the_approver_off_but_never_on_though_it_holds_a_device_s_pass() {
            let (_dir, store, thread) = daemon();
            let device = bazhen_store::NewDevice {
                name: "Phone".to_owned(),
                public_key: crate::testing::a_key(),
                origin: ORIGIN.1.to_owned(),
                here: true,
            };
            let paired = store.run(move |store| {
                let phone = store.pair_device(&device).unwrap().device_id;
                store.switch_approver(Some(&phone)).unwrap();
                phone
            });
            let runtime = crate::testing::try_runtime().unwrap();
            let (passes, pass) = a_pass_of(&runtime.block_on(paired).unwrap());
            let on = || {
                let reader = store.reader().unwrap();
                reader.reads().approver_on().unwrap()
            };
            let switch = |to: bool| {
                let agent = reading(Ok(peer(150, &[100, 10, 1], None)));
                let headers = [HOST, ORIGIN, ("authorization", pass.as_str())];
                let body = Some(json!({ "on": to }));
                let router = http_with(&store, agent, true, passes.clone());
                ask(router, "POST", "/v1/approver", &headers, body, true)
            };
            assert_eq!((switch(false), on()), ((200, json!({})), false));
            let refusal = refused("forbidden", "an agent can't turn on the automatic approver");
            assert_eq!((switch(true), on()), (refusal, false));
            thread.finish();
        }

        #[test]
        fn an_agent_neither_lists_nor_removes_devices_though_it_holds_a_device_s_pass() {
            let (_dir, store, thread) = daemon();
            let device = bazhen_store::NewDevice {
                name: "Phone".to_owned(),
                public_key: crate::testing::a_key(),
                origin: ORIGIN.1.to_owned(),
                here: true,
            };
            let runtime = crate::testing::try_runtime().unwrap();
            let paired = runtime.block_on(store.run(move |store| store.pair_device(&device)));
            let phone = paired.unwrap().unwrap().device_id;
            let (passes, pass) = a_pass_of(&phone);
            let revoke = format!("/v1/devices/{}/revoke", phone.as_str());
            let asks = |method, path: &str| {
                let agent = reading(Ok(peer(150, &[100, 10, 1], None)));
                let headers = [HOST, ORIGIN, ("authorization", pass.as_str())];
                ask(
                    http_with(&store, agent, true, passes.clone()),
                    method,
                    path,
                    &headers,
                    None,
                    true,
                )
            };
            let started = format!(
                "the caller, pid 150, was started from {}'s terminal",
                agent('1').as_str()
            );
            let refusal = |what| refused("forbidden", &format!("an agent can't {what}: {started}"));
            assert_eq!(
                [asks("GET", "/v1/devices"), asks("POST", &revoke)],
                [refusal("list paired devices"), refusal("revoke a device")]
            );
            let left = store.reader().unwrap().reads().devices().unwrap();
            assert_eq!(left.len(), 1);
            thread.finish();
        }

        #[test]
        fn refuses_an_agent_over_http_what_the_socket_refuses_it_naming_how_it_is_the_agent() {
            let (_dir, store, thread) = daemon();
            let ask_as = |peer: Peer, method, path: &str, headers: &[(&str, &str)]| {
                let headers = [&[HOST], headers].concat();
                let router = http(&store, reading(Ok(peer)), false);
                ask(router, method, path, &headers, None, true)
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
            // A process under no terminal is the human, and an agent's token names its agent, as
            // on the socket.
            let outside = |headers: &[(&str, &str)]| {
                let peers = reading(Ok(peer(5000, &[1], None)));
                let headers = [&[HOST], headers].concat();
                ask(
                    http(&store, peers, false),
                    "GET",
                    "/v1/caller",
                    &headers,
                    None,
                    true,
                )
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

        /// Where no table lists the connection, as on macOS, a caller is read by the processes
        /// holding the socket from its address to the daemon's, beside the daemon's own end of
        /// it, which reads the other way: an agent's is refused what the socket refuses it, and
        /// the human's is let through, a socket of another pair making no difference.
        #[test]
        fn reads_an_http_caller_by_its_pair_where_no_table_lists_it_and_refuses_an_agent() {
            use bazhen_peer::tcp::{Open, TcpSocket};
            let (_dir, store, thread) = daemon();
            let at = |port| std::net::SocketAddr::from(([127, 0, 0, 1], port));
            let tcp = |id, local, remote| {
                Open::Tcp(TcpSocket {
                    id,
                    local: at(local),
                    remote: at(remote),
                    state: 4,
                })
            };
            let ask_held_by = |caller: i32, other: i32, method, path: &str| {
                let peers = crate::peer::by_pair(vec![
                    (1, Some(vec![tcp(60, 7900, 40000), tcp(61, 7900, 40001)])),
                    (caller, Some(vec![tcp(40, 40000, 7900)])),
                    (other, Some(vec![tcp(41, 40001, 7900)])),
                ]);
                let socket = PeerSocket::tcp(Ok(at(40000)), Ok(at(7900)), Ok(Some(60)));
                let (status, body) = ask_on(
                    http(&store, peers, false),
                    method,
                    path,
                    &[HOST],
                    None,
                    Some(socket),
                );
                (status, body["agentId"].clone(), body["error"].clone())
            };
            let one = agent('1');
            assert_eq!(
                [
                    ask_held_by(900, 5000, "GET", "/v1/caller"),
                    ask_held_by(900, 5000, "POST", "/v1/shells"),
                    ask_held_by(5000, 900, "GET", "/v1/caller"),
                ],
                [
                    (200, json!(one.as_str()), Value::Null),
                    (403, Value::Null, json!("forbidden")),
                    (200, Value::Null, Value::Null),
                ]
            );
            thread.finish();
        }

        #[test]
        fn refuses_an_http_caller_it_cant_identify_and_tells_one_that_raced_to_try_again() {
            let (_dir, store, thread) = daemon();
            let unread = "the caller's process can't be read for sure: \
                          the caller's ancestors go past 256 processes";
            let late_reason = "Bazhen is too busy to answer right now; try again in a moment";
            let raced_reason = "Bazhen couldn't tell whether you or one of your agents is asking; \
                                try again in a moment";
            let raced = || Peers::with(READ, |_, _| Err(Refused::HolderChanged));
            let at = |port| Ok(std::net::SocketAddr::from(([127, 0, 0, 1], port)));
            let unpinned = PeerSocket::tcp(at(40000), at(7900), Ok(None));
            let ask_on = |peers, path, headers: &[(&str, &str)], socket| {
                let headers = [&[HOST], headers].concat();
                ask_on(
                    http(&store, peers, false),
                    "GET",
                    path,
                    &headers,
                    None,
                    socket,
                )
            };
            let unix = || {
                let (ours, _theirs) = UnixStream::pair().unwrap();
                Some(PeerSocket::accepted_now(ours.as_fd()))
            };
            assert_eq!(
                [
                    ask_on(reading(Err("endless")), "/v1/health", &[], unix()),
                    ask_on(Peers::default(), "/v1/health", &[], None),
                    ask_on(Peers::default(), "/v1/events", &[UPGRADE, CONNECTION], None),
                    ask_on(
                        crate::peer::by_pair(vec![]),
                        "/v1/caller",
                        &[],
                        Some(unpinned)
                    ),
                    ask_on(raced(), "/v1/caller", &[], unix()),
                    ask(
                        late(|peers| http(&store, peers, false)),
                        "GET",
                        "/v1/state",
                        &[HOST],
                        None,
                        true
                    ),
                ],
                [
                    refused("forbidden", unread),
                    refused("forbidden", "the caller's connection can't be read"),
                    refused("forbidden", "the caller's connection can't be read"),
                    refused(
                        "forbidden",
                        "the caller's process can't be read for sure: a process on the caller's \
                         line can't be read: the daemon's end of the connection wasn't read as \
                         it was accepted"
                    ),
                    refused("unavailable", raced_reason),
                    refused("unavailable", late_reason),
                ]
            );
            thread.finish();
        }

        /// A wrong host, an origin the daemon doesn't admit and a browser yet to pair are each
        /// answered before the caller's process is looked for.
        #[test]
        fn answers_over_http_what_the_host_origin_and_pairing_refuse_before_reading_the_caller() {
            let (_dir, store, thread) = daemon();
            let reads = Arc::new(std::sync::atomic::AtomicUsize::new(0));
            let counted = || {
                let reads = Arc::clone(&reads);
                Peers::with(READ, move |_, _| {
                    reads.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    Ok(peer(5000, &[1], None))
                })
            };
            let ask = |pairing_required, method, headers: &[(&str, &str)]| {
                let router = http(&store, counted(), pairing_required);
                ask(router, method, "/v1/tasks", headers, None, true).0
            };
            let evil = [HOST, ("origin", "https://evil.example")];
            assert_eq!(
                [
                    ask(false, "GET", &[("host", "evil.example")]),
                    ask(false, "POST", &evil),
                    ask(true, "GET", &[HOST]),
                    ask(true, "GET", &[HOST, UPGRADE, CONNECTION]),
                ],
                [421, 403, 401, 401]
            );
            assert_eq!(reads.load(std::sync::atomic::Ordering::SeqCst), 0);
            assert_eq!(ask(false, "GET", &[HOST, UPGRADE, CONNECTION]), 404);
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
