//! Who calls: the human, an agent, or one refused, from what a request presents and whose process made
//! it. What a caller may do is for the routes to say.

use axum::http::HeaderMap;
use bazhen_answers::header;
use bazhen_protocol::agents::HarnessId;
use bazhen_protocol::ids::AgentId;
use bazhen_store::LiveTerminal;
use bazhen_store::writer::Writer;
use rustix::process::Pid;

use crate::peer::{self, PeerRead, PeerSocket, Peers, Reading, Via};

/// Who called, as the guard found it: an agent, or the human as none. A shipped build makes one only
/// where it is told who calls: in [`called`] on the socket, and in [`Passes`](crate::passes::Passes)
/// for a good pass or ticket. Only the daemon, `bazhen-agents` and `bazhen-away` take this crate
/// (`CRATE_DEPS` in `standards/crates.toml`). The last two make none, and none of them hands on what
/// makes one (`NAMED_BY_ONE` there), so a layer has one only from a request that was let through.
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
pub struct CallerProcess(Pid);

impl CallerProcess {
    /// The process that called, where the guard read one.
    pub fn of(process: Option<axum::Extension<Self>>) -> Option<Pid> {
        process.map(|axum::Extension(Self(pid))| pid)
    }
}

/// Who a socket caller is: the human, an agent, or refused, `retry` when it wasn't read in time
/// or runs where a respawn isn't recorded yet, so the same call may yet be answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Identity {
    Human,
    Agent(AgentId),
    Refused { reason: String, retry: bool },
}

/// Why a caller whose process wasn't read in time is refused.
pub const LATE_REASON: &str = "Bazhen is too busy to answer right now; try again in a moment";

/// Why a caller is refused where what was read of it changed meanwhile. A person reads it in the
/// app, so it says nothing of processes.
pub const RACED_REASON: &str =
    "Bazhen couldn't tell whether you or one of your agents is asking; try again in a moment";

fn refused(reason: impl Into<String>) -> Identity {
    Identity::Refused {
        reason: reason.into(),
        retry: false,
    }
}

/// What the store says of an agent's credentials.
trait Credentials {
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
pub struct Presented {
    pub token: Option<String>,
    pub said: Option<String>,
    pub thread: Option<String>,
    pub thread_agent: Option<String>,
}

/// What a request presents, by its headers. An empty agent id is none: a Codex thread sets
/// `BAZHEN_AGENT_ID` empty over the app-server's own environment, which has no way to unset it.
pub fn presented_by(headers: &HeaderMap) -> Presented {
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
fn identify(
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
        Identity::Human => refused(format!(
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

/// What the guard learns of a request on the socket.
#[derive(Debug)]
pub struct Called {
    /// Who called, and how its process is the agent it reads as, or why the store couldn't say.
    pub who: Result<(Identity, Option<String>), String>,
    /// What the routes are told of it; none for a caller refused.
    pub caller: Option<Caller>,
    /// Its process, where it called over the socket.
    pub process: Option<CallerProcess>,
    /// The warns about this caller.
    pub warned: peer::Warned,
}

/// Who called over `socket`, by its process and what it `presented`.
pub async fn called(
    store: &Writer,
    peers: &Peers,
    socket: Option<PeerSocket>,
    presented: Presented,
) -> Called {
    let read = match &socket {
        Some(socket) => Some(peers.read(socket).await),
        None => None,
    };
    let named = socket.as_ref().and_then(PeerSocket::named);
    let warned = peers.warned().about(read.as_ref(), named);
    let process = match &read {
        Some(PeerRead::Read(peer)) => Some(CallerProcess(peer.pid)),
        _ => None,
    };
    let who = identified_how(store, peers, read, presented, &warned)
        .await
        .map(|found| (found.identity, found.how));
    let caller = match &who {
        Ok((Identity::Human, _)) => Some(Caller(None)),
        Ok((Identity::Agent(agent), _)) => Some(Caller(Some(agent.clone()))),
        Ok((Identity::Refused { .. }, _)) | Err(_) => None,
    };
    Called {
        who,
        caller,
        process,
        warned,
    }
}

/// Who called, by `read` of its socket's peer where there is one, or why the store couldn't say.
///
/// # Errors
///
/// Why neither of the store's connections could read its rows.
pub async fn identified(
    store: &Writer,
    peers: &Peers,
    read: Option<PeerRead>,
    presented: Presented,
) -> Result<Identity, String> {
    Ok(identified_for_hook(store, peers, read, presented).await?.0)
}

struct Found {
    identity: Identity,
    how: Option<String>,
    respawning: Option<AgentId>,
}

/// As [`identified`], also naming the terminal's agent only when its pending respawn
/// prevented identification. The caller is still refused until identified afresh.
///
/// # Errors
///
/// The store's, as for [`identified`].
pub async fn identified_for_hook(
    store: &Writer,
    peers: &Peers,
    read: Option<PeerRead>,
    presented: Presented,
) -> Result<(Identity, Option<AgentId>), String> {
    let warned = peers.warned().about(read.as_ref(), None);
    let found = identified_how(store, peers, read, presented, &warned).await?;
    Ok((found.identity, found.respawning))
}

/// [`identified`], with how the caller's process is the agent it reads as, where it is one's. The
/// store's rows are read through a reader of its own, and where that can't open or read them, or
/// reads a file at the store's path that isn't the writer's, through the writer's connection,
/// which reads the store's own rows: never without them. Either way the
/// caller's process is read off the runtime and off the writer. Where neither connection can read
/// the rows, the caller is no one, and the error says why each failed.
async fn identified_how(
    store: &Writer,
    peers: &Peers,
    read: Option<PeerRead>,
    presented: Presented,
    warned: &peer::Warned,
) -> Result<Found, String> {
    let probes = peers.probes();
    let fresh = {
        let (store, warned, read, presented) = (
            store.clone(),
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
    let mut held = match store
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
) -> rusqlite::Result<Found> {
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
    let respawning = match reading {
        Some(Reading::Respawning(agent)) => Some(agent),
        _ => None,
    };
    Ok(Found {
        identity,
        how,
        respawning,
    })
}

/// The caller as a route reads it: an agent, or the human as none.
pub fn caller_of(axum::Extension(Caller(caller)): axum::Extension<Caller>) -> Option<AgentId> {
    caller
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use crate::testing::{by_ancestry, probes, reading_of, terminals};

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
        Reading::Agent(agent, by_ancestry(150))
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
            bazhen_store::writer::start(bazhen_store::Store::open(&path).unwrap(), &path).unwrap();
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
        let terminals = terminals(&[(100, tokened())], &[], &[]);
        let probes = probes(&|_| Ok(false), &|| Ok(vec![600, 700, 690, 680, 900, 1]));
        let reading = reading_of(&orphan, &terminals, probes);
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
        let terminals = terminals(&[(100, tokened())], &[300], &[10]);
        let probes = probes(&|_| Ok(false), &|| Ok(vec![600, 900, 1]));
        let reading = reading_of(&in_shell, &terminals, probes);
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
        let terminals = terminals(&[(100, tokened())], &[], &[]);
        let reading = reading_of(&orphan, &terminals, peer::UNPROBED);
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
}
