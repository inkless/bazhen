//! Who is at the other end of a connection to the daemon's socket, read in-process by
//! `bazhen_peer::of`, and whose process that is among the terminals the daemon runs.

use std::collections::{HashMap, HashSet};
use std::os::fd::{AsFd as _, BorrowedFd, OwnedFd};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use bazhen_peer::{Connector, Peer, Refused};
use bazhen_protocol::ids::AgentId;
use bazhen_store::LiveTerminal;
use rustix::process::Pid;
use serde_json::Value;
use tokio::sync::Semaphore;

use bazhen_config::config::js;

/// How long one reading may take: the peer is waiting on its own reply meanwhile.
pub const READ: Duration = Duration::from_secs(2);

/// The most readings at once; more wait their turn.
pub(crate) const MAX_READING: usize = 8;

/// Why a caller is told to try again where the kernel names a socket's last user, and its
/// connection waited in the backlog while the daemon was at its connection cap.
pub(crate) const BACKLOGGED: &str = "the connection waited in the backlog while the daemon was at \
     its connection cap, so the process that connected can't be told from one it handed it to";

/// A connection to the daemon's socket, as every request on it carries it: a dup of its descriptor
/// or why there is none, and the epoch microsecond it was accepted by, which its peer's process
/// must have started by.
#[derive(Debug, Clone)]
pub struct PeerSocket {
    end: End,
    accepted: u64,
    /// The process the kernel named as a Unix socket's peer as it was accepted, for the log alone:
    /// it is named even where the peer can't be read.
    named: Option<Pid>,
}

/// When a Unix socket's connection was accepted, in epoch microseconds, and, where the kernel's
/// name for its peer can be a process other than the one that connected
/// (`bazhen_peer::PINS_CONNECTOR`), the process it named then.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Accepted {
    pub(crate) at: u64,
    pub(crate) connector: Option<Connector>,
}

#[derive(Debug, Clone)]
enum End {
    Unix(Arc<OwnedFd>, Option<Connector>),
    Unreadable(String),
    /// Not read for what may not hold if the caller connects again, as a connector pinned too
    /// late on a busy host, or a connection that waited at the cap: told to try again.
    Retry(String),
}

/// Now, as the epoch microsecond a connection accepted now was accepted by.
fn accepted_now() -> u64 {
    let ns = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_nanos());
    u64::try_from(ns.div_ceil(1000)).unwrap_or(u64::MAX)
}

impl PeerSocket {
    /// The process the kernel named at accept, for the log alone: never who the caller is.
    pub fn named(&self) -> Option<Pid> {
        self.named
    }

    /// `socket`, accepted now, before any request on it is read: where the kernel's name for its
    /// peer can be another process than the one that connected, the one it names now is pinned,
    /// and each request read as that one, or refused when it can't be read now.
    pub fn accepted_now(socket: BorrowedFd<'_>) -> Self {
        Self::accepted_at(socket, accepted_now())
    }

    /// `socket`, accepted at `accepted` (epoch microseconds), as `accepted_now`.
    fn accepted_at(socket: BorrowedFd<'_>, accepted: u64) -> Self {
        let connector = if bazhen_peer::PINS_CONNECTOR {
            bazhen_peer::connector(socket, accepted).map(Some)
        } else {
            Ok(None)
        };
        Self {
            end: match (socket.try_clone_to_owned(), connector) {
                (Ok(fd), Ok(connector)) => End::Unix(Arc::new(fd), connector),
                (Err(err), _) => End::Unreadable(Refused::Unreadable(err).to_string()),
                (_, Err(refused)) if refused.is_race() => End::Retry(refused.to_string()),
                (_, Err(refused)) => End::Unreadable(refused.to_string()),
            },
            accepted,
            named: bazhen_pid::peer_pid(socket).ok(),
        }
    }

    /// `socket`, accepted now from the listener's backlog after it may have waited there as long
    /// as the daemon was at its connection cap: a process it was handed to meanwhile may have
    /// touched it, so where the kernel names the socket's last user its connector can't be
    /// pinned, and every request on it is told to try again, on a connection of its own.
    pub(crate) fn backlogged_now(socket: BorrowedFd<'_>) -> Self {
        if !bazhen_peer::PINS_CONNECTOR {
            return Self::accepted_now(socket);
        }
        Self {
            end: End::Retry(BACKLOGGED.to_owned()),
            accepted: accepted_now(),
            named: bazhen_pid::peer_pid(socket).ok(),
        }
    }
}

/// A reading of a connection's peer: who it is; nobody, and why; or late, when the reading was still
/// running at its deadline, which says nothing of the caller but that it wasn't read in time; or to
/// be tried again, when what was read of the caller changed meanwhile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PeerRead {
    Read(Peer),
    Unread(String),
    Late,
    Retry(String),
}

type ReadFn = dyn Fn(BorrowedFd<'_>, Accepted) -> Result<Peer, Refused> + Send + Sync;

/// Reads peers, at most `MAX_READING` at once, each on a blocking thread that holds its turn until
/// it ends: one given up on still counts, so a slow `/proc` can't take every thread. A read is late
/// when it waits its deadline for a turn, which TypeScript didn't bound, or then reads past its
/// deadline. One given up on keeps its own copy of the connection's fd until it ends, so the peer
/// sees the close no sooner.
#[derive(Clone)]
pub struct Peers {
    turns: Arc<Semaphore>,
    deadline: Duration,
    read: Arc<ReadFn>,
    warned: Warned,
    probes: Probes<'static>,
}

/// Whether a Codex app-server runs in the session the pid given leads, or why that can't be said.
pub(crate) type Served = dyn Fn(i32) -> Result<bool, String> + Send + Sync;

/// This daemon's own line, its pid first and then each ancestor, or why it can't be read.
pub(crate) type DaemonLine = dyn Fn() -> Result<Vec<i32>, String> + Send + Sync;

/// What `reading_of` reads beyond the caller's own line, each only when the reading turns on it.
#[derive(Clone, Copy)]
pub struct Probes<'a> {
    pub(crate) served: &'a Served,
    pub(crate) daemon_line: &'a DaemonLine,
}

impl std::fmt::Debug for Probes<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Probes").finish_non_exhaustive()
    }
}

/// The probes that read this host.
const PROBES: Probes<'static> = Probes {
    served: &served_now,
    daemon_line: &daemon_line_now,
};

/// No session holds a Codex app-server, and the daemon's line holds no process of a caller's.
#[cfg(any(test, feature = "testing"))]
pub const UNPROBED: Probes<'static> = Probes {
    served: &|_| Ok(false),
    daemon_line: &|| Ok(Vec::new()),
};

/// `Served`, as `bazhen_peer::codex_server_in` reads the session.
fn served_now(leader: i32) -> Result<bool, String> {
    let Some(leader) = rustix::process::Pid::from_raw(leader) else {
        return Ok(false);
    };
    bazhen_peer::codex_server_in(leader).map_err(|refused| refused.to_string())
}

/// `DaemonLine`, as `bazhen_peer::of_pid` reads a caller's line, pinned across its walks.
fn daemon_line_now() -> Result<Vec<i32>, String> {
    let own = rustix::process::getpid();
    let read = bazhen_peer::of_pid(own, accepted_now()).map_err(|refused| refused.to_string())?;
    Ok(std::iter::once(own)
        .chain(read.ancestors)
        .map(Pid::as_raw_pid)
        .collect())
}

impl std::fmt::Debug for Peers {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Peers")
            .field("deadline", &self.deadline)
            .finish_non_exhaustive()
    }
}

impl Default for Peers {
    fn default() -> Self {
        Self::read_by(READ, |socket, accepted: Accepted| {
            bazhen_peer::of(socket, accepted.at, accepted.connector)
        })
    }
}

impl Peers {
    /// Peers read by `read`, for a test to say who calls.
    #[cfg(feature = "testing")]
    pub fn with(
        deadline: Duration,
        read: impl Fn(BorrowedFd<'_>, Accepted) -> Result<Peer, Refused> + Send + Sync + 'static,
    ) -> Self {
        Self::read_by(deadline, read)
    }

    fn read_by(
        deadline: Duration,
        read: impl Fn(BorrowedFd<'_>, Accepted) -> Result<Peer, Refused> + Send + Sync + 'static,
    ) -> Self {
        Self {
            turns: Arc::new(Semaphore::new(MAX_READING)),
            deadline,
            read: Arc::new(read),
            warned: Warned::default(),
            probes: PROBES,
        }
    }

    /// The warns about the callers these read, which they share with every copy of them.
    pub fn warned(&self) -> Warned {
        self.warned.clone()
    }

    /// What reads beyond a caller's own line.
    pub fn probes(&self) -> Probes<'static> {
        self.probes
    }

    /// These, reading beyond a caller's own line with `probes`.
    #[cfg(any(test, feature = "testing"))]
    #[must_use]
    pub fn with_probes(self, probes: Probes<'static>) -> Self {
        Self { probes, ..self }
    }

    /// Who is at the other end of `socket`. The deadline runs from the reading's turn.
    pub async fn read(&self, socket: &PeerSocket) -> PeerRead {
        let (fd, connector) = match &socket.end {
            End::Unreadable(why) => return PeerRead::Unread(why.clone()),
            End::Retry(why) => return PeerRead::Retry(why.clone()),
            End::Unix(fd, connector) => (Arc::clone(fd), *connector),
        };
        let turns = Arc::clone(&self.turns);
        let Ok(Ok(turn)) = tokio::time::timeout(self.deadline, turns.acquire_owned()).await else {
            return PeerRead::Late;
        };
        let read = Arc::clone(&self.read);
        let accepted = Accepted {
            at: socket.accepted,
            connector,
        };
        let reading = tokio::task::spawn_blocking(move || {
            let _turn = turn;
            read(fd.as_fd(), accepted)
        });
        match tokio::time::timeout(self.deadline, reading).await {
            Err(_) => PeerRead::Late,
            Ok(Err(_)) => PeerRead::Unread("the reader panicked".to_owned()),
            Ok(Ok(Err(refused))) => unread(&refused),
            Ok(Ok(Ok(peer))) => PeerRead::Read(peer),
        }
    }
}

/// What a caller refused for `why` reads as.
fn unread(why: &Refused) -> PeerRead {
    if why.is_race() {
        PeerRead::Retry(why.to_string())
    } else {
        PeerRead::Unread(why.to_string())
    }
}

/// The processes the daemon's terminals run, as their locators record them.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct TerminalPids {
    /// Each live agent terminal's root process: its holder's child.
    pub(crate) agents: HashMap<i32, AgentId>,
    /// Each live shell terminal's root process.
    pub(crate) shells: HashSet<i32>,
    /// The processes that run terminals: holders.
    pub(crate) runtimes: HashSet<i32>,
    /// The holders of agent terminals being respawned, each with its agent: the new process may
    /// run under one before the store records it.
    pub(crate) respawning: HashMap<i32, AgentId>,
}

/// The pids `terminals` record, as the TypeScript store read them.
pub fn terminal_pids(terminals: &[LiveTerminal]) -> TerminalPids {
    let mut pids = TerminalPids::default();
    for terminal in terminals {
        let (root, runtime) = pids_of(&terminal.locator);
        let agent = (terminal.kind != "shell")
            .then(|| terminal.agent_id.as_deref().and_then(AgentId::parse))
            .flatten();
        if let Some(runtime) = runtime {
            pids.runtimes.insert(runtime);
            if let Some(agent) = agent.clone().filter(|_| terminal.respawning) {
                pids.respawning.insert(runtime, agent);
            }
        }
        let Some(root) = root else { continue };
        if terminal.kind == "shell" {
            pids.shells.insert(root);
        } else if let Some(agent) = agent {
            pids.agents.insert(root, agent);
        }
    }
    pids
}

/// A locator's root process, its holder's child, and the holder that runs it, each where it
/// records one.
fn pids_of(locator: &str) -> (Option<i32>, Option<i32>) {
    let at = match bazhen_json::from_slice(locator.as_bytes()) {
        Ok(Value::Object(at)) => at,
        _ => serde_json::Map::new(),
    };
    let pid = |key: &str| at.get(key).and_then(pid_of);
    (pid("childPid"), pid("holderPid"))
}

/// The root process a terminal's locator records, as `terminal_pids` reads it.
pub fn root_of(locator: &str) -> Option<i32> {
    pids_of(locator).0
}

/// A pid a locator records, when JavaScript's `Number` of it is one: an integer past 1. One past
/// any pid's range is none, as no process can have it.
fn pid_of(value: &Value) -> Option<i32> {
    let n = js_number_of(value, false);
    // A whole number prints as its digits, which read as an integer; a fraction prints its point.
    (n > 1.0 && n <= f64::from(i32::MAX))
        .then(|| format!("{n}").parse().ok())
        .flatten()
}

/// JavaScript's `Number(value)`, of a JSON value: an array is its one element's, as its text is.
fn js_number_of(value: &Value, in_array: bool) -> f64 {
    match value {
        Value::Null => 0.0,
        Value::Bool(b) if !in_array => f64::from(u8::from(*b)),
        Value::Bool(_) | Value::Object(_) => f64::NAN,
        Value::Number(n) => n.as_f64().unwrap_or(f64::NAN),
        Value::String(s) => js::number(s),
        Value::Array(items) => match items.as_slice() {
            [] => 0.0,
            [item] => js_number_of(item, true),
            _ => f64::NAN,
        },
    }
}

/// How a Codex tool call is known: by the app-server among the caller and its ancestors, or only by
/// the `CODEX_THREAD_ID` in its own environment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Via {
    Server,
    Environment,
}

/// What a socket peer's process says of the caller. `Withheld` is outside every agent's terminal
/// with its environment unread, so only the thread the call presents can say it is Codex's.
/// `Late` wasn't read by its deadline; `Raced` couldn't be told for sure, as what was read changed
/// meanwhile. `Respawning` is under the holder of the agent's terminal, which is being respawned,
/// in no process the store records yet: it names whom to wait for, never who the caller is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reading {
    Agent(AgentId, How),
    Codex(Via),
    Outside,
    Withheld,
    Refused(String),
    Late,
    Raced,
    Respawning(AgentId),
}

/// How a caller reads as an agent's: the process read, and whether the agent's root process is it or an ancestor, or leads its session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct How {
    pub(crate) pid: i32,
    pub(crate) by: By,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum By {
    Ancestry,
    Session,
}

impl How {
    /// Why `agent` is the caller, for a refusal to name the cause, such as a browser first started
    /// from an agent's terminal.
    pub fn of(&self, agent: &AgentId) -> String {
        let (pid, agent) = (self.pid, agent.as_str());
        match self.by {
            By::Ancestry => {
                format!("the caller, pid {pid}, was started from {agent}'s terminal")
            }
            By::Session => {
                format!("the caller, pid {pid}, is in {agent}'s terminal's session")
            }
        }
    }
}

impl Reading {
    /// Whether the process says nothing but that it runs as the human, outside every agent's
    /// terminal.
    fn is_the_humans(&self) -> bool {
        matches!(self, Self::Outside | Self::Withheld)
    }
}

/// Whose process `peer` is: an agent's, when the agent's root process is it or an ancestor, or
/// leads its session; a Codex tool call, under an app-server nearer than any agent's root;
/// nobody's, from a shell's terminal or outside every one. A process under a runtime in no
/// terminal is refused rather than taken for the human.
///
/// A caller in an agent's session whose root isn't on its line was orphaned, and handed up to a
/// subreaper or init, so the line no longer says where it was started from: its session does.
/// Every process on the line is still one the caller descends from, and a session is joined only
/// by being forked into it. So an app-server on the line in that session was started under the
/// agent's root, nearer the caller, and it is a tool call; one in another session is above the
/// whole terminal, as a developer's Codex is above a `capped` that adopted the orphan, and it is
/// the agent's. Another agent's root on the line leads a session of its own, so it too is above
/// the session's root: that names two agents, and is refused rather than taken for either.
///
/// The session alone names the agent only where no Codex app-server runs in it, as `served` says.
/// One app-server serves every thread on its Codex home, from the session of whichever terminal
/// started it, so an orphan there may be any thread's tool call: it is refused. The session is
/// matched by its leader's pid, as the line is by its processes' pids. A process that leaves the
/// session, with `setsid`, is no longer read by it, and reads by its line and environment alone.
///
/// An app-server reaches each tool call through the process it starts for that call, its child on
/// the line. Where that child is on the daemon's own line too, it is the tool call that runs the
/// daemon, as when a developer's Codex runs `make` over `capped`, and the caller came from Bazhen's
/// own processes, as an orphan does that left its agent's session with `setsid` and was adopted by
/// the subreaper. It is no thread's tool call, so it is refused rather than taken for the thread it
/// names, or read as though no app-server were there, which would make an unmarked one the
/// human's. A process can't put an ancestor on its line, and every process on the daemon's line
/// has lived since before the daemon started, so a pid on both lines is one process. A daemon line
/// that can't be read refuses too. An orphan handed to init has no app-server on its line, and is
/// read by its environment alone, as before.
///
/// No tool call starts a holder or a terminal's root: the daemon starts a holder and orphans it,
/// and the holder starts the root. One of them between the caller and the app-server puts the
/// caller in Bazhen's terminal, under a server that runs Bazhen or adopted part of it, as one that
/// is a child subreaper does when the `capped` it ran the daemon over exits. That caller is
/// refused too, whatever made its line, and before the daemon's line is read. A lost terminal's
/// holder and root count as well: what ran it isn't proved gone, and a holder whose socket has
/// gone may still run. The pid of one that has gone may be another process's by now, so a tool
/// call can be refused for it, rarely; missing a holder that still runs would take its terminal's
/// process for a tool call. An agent's root there needs no check: the caller is read by it, or
/// refused, before it is taken for a tool call. Nor does the daemon: a line that holds it holds
/// the daemon's own line above it.
///
/// A respawn's holder starts the new process before it answers, and the store records the
/// process only once it has, so the process can call in between from under a recorded holder
/// and no recorded root. A caller under the holder of a terminal being respawned is told to
/// wait for it, as `Respawning`, rather than refused: once the new process is recorded it reads
/// as the agent, or is refused, by the rules above. It is never read as the agent before then,
/// since anything else under that holder looks the same.
pub(crate) fn reading_of(peer: &Peer, terminals: &TerminalPids, probes: Probes<'_>) -> Reading {
    let line: Vec<i32> = std::iter::once(peer.pid)
        .chain(peer.ancestors.iter().copied())
        .map(rustix::process::Pid::as_raw_pid)
        .collect();
    let agent_at = line
        .iter()
        .position(|pid| terminals.agents.contains_key(pid));
    let agent = agent_at
        .and_then(|at| line.get(at))
        .and_then(|pid| terminals.agents.get(pid));
    let marked_only = peer.codex_server == Some(peer.pid);
    let server_at = peer
        .codex_server
        .filter(|_| !marked_only)
        .and_then(|server| line.iter().position(|pid| *pid == server.as_raw_pid()));
    let session = peer.session.map(rustix::process::Pid::as_raw_pid);
    if let Some(orphaned_from) = session
        .filter(|session| !line.contains(session))
        .and_then(|session| terminals.agents.get(&session))
    {
        if let Some(above) = agent {
            return Reading::Refused(format!(
                "the caller is in agent {}'s terminal's session, yet runs under agent {}'s \
                 terminal",
                orphaned_from.as_str(),
                above.as_str()
            ));
        }
        if let Some(server_at) = server_at.filter(|_| peer.codex_server_session == peer.session) {
            return tool_call(&line, server_at, terminals, probes.daemon_line);
        }
        let leader = session.unwrap_or_default();
        return match (probes.served)(leader) {
            Ok(false) => {
                let pid = peer.pid.as_raw_pid();
                let by = By::Session;
                Reading::Agent(orphaned_from.clone(), How { pid, by })
            }
            Ok(true) => Reading::Refused(format!(
                "the caller is in agent {}'s terminal's session, where an app-server runs that \
                 any thread's tool call may have been started by",
                orphaned_from.as_str()
            )),
            Err(why) => Reading::Refused(format!(
                "the caller is in agent {}'s terminal's session, which can't be read for an \
                 app-server: {why}",
                orphaned_from.as_str()
            )),
        };
    }
    if let Some(server_at) = server_at
        && agent_at.is_none_or(|agent_at| server_at < agent_at)
    {
        return tool_call(&line, server_at, terminals, probes.daemon_line);
    }
    if let Some(agent) = agent {
        let pid = peer.pid.as_raw_pid();
        let by = By::Ancestry;
        return Reading::Agent(agent.clone(), How { pid, by });
    }
    if marked_only {
        return Reading::Codex(Via::Environment);
    }
    let outside = if peer.environment_withheld {
        Reading::Withheld
    } else {
        Reading::Outside
    };
    if line.iter().any(|pid| terminals.shells.contains(pid)) {
        return outside;
    }
    if let Some(runtime) = line.iter().find(|pid| terminals.runtimes.contains(pid)) {
        if let Some(agent) = terminals.respawning.get(runtime) {
            return Reading::Respawning(agent.clone());
        }
        return Reading::Refused(
            "the caller runs under Bazhen's runtime, in no terminal".to_owned(),
        );
    }
    outside
}

/// A tool call of the app-server at `server_at` on `line`, unless a holder or a shell's root is
/// below it there, or the server's child on the line is on the daemon's own line, as `reading_of`
/// says.
fn tool_call(
    line: &[i32],
    server_at: usize,
    terminals: &TerminalPids,
    daemon_line: &DaemonLine,
) -> Reading {
    if line
        .get(..server_at)
        .unwrap_or_default()
        .iter()
        .any(|pid| terminals.runtimes.contains(pid) || terminals.shells.contains(pid))
    {
        return Reading::Refused(
            "the caller runs in Bazhen's terminal, which no app-server above it started as a \
             tool call"
                .to_owned(),
        );
    }
    let Some(started) = server_at.checked_sub(1).and_then(|at| line.get(at)) else {
        return Reading::Codex(Via::Server);
    };
    match daemon_line() {
        Ok(daemon) if daemon.contains(started) => Reading::Refused(
            "the caller runs under the tool call that runs Bazhen's daemon, which is no \
             thread's"
                .to_owned(),
        ),
        Ok(_) => Reading::Codex(Via::Server),
        Err(why) => Reading::Refused(format!(
            "the caller runs under an app-server, and the daemon's own line, which says \
             whether that server runs the daemon, can't be read: {why}"
        )),
    }
}

/// How long a kind of warn is withheld after one is logged, however many callers it would say it of.
const WARN_EVERY: Duration = Duration::from_secs(60);

/// What a warn says of a caller. The set is closed, and each stands for every caller refused or
/// told to retry for the same reason, whatever pid or error its text names.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Kind {
    Late,
    Unread,
    Retry,
    /// A process that was read, yet can't be placed as anyone's.
    Unplaced,
    /// What the caller presented isn't its own.
    Credentials,
    /// An agent on what isn't open to agents.
    Closed,
    /// A browser that asked to be paired and wasn't, for this reason.
    NotPaired(&'static str),
    /// A caller identified through the writer's connection, as no reader could open the store.
    Unopened,
}

/// The warns about callers, each kind logged at once the first time and then at most once in
/// `every`, with how many it withheld since. A caller can be refused on every request it makes, and
/// the log would grow by a line each. Nothing flushes a count when callers stop, so the last of a
/// burst can go unsaid until its kind comes again.
#[derive(Clone)]
pub struct Warned {
    every: Duration,
    now: Arc<dyn Fn() -> Instant + Send + Sync>,
    kinds: Arc<Mutex<HashMap<Kind, Slot>>>,
    /// The pid of the caller warned about, where a request's own copy knows them.
    caller: Option<String>,
}

impl std::fmt::Debug for Warned {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Warned").finish_non_exhaustive()
    }
}

struct Slot {
    logged: Instant,
    withheld: u64,
}

impl Default for Warned {
    fn default() -> Self {
        Self::new(WARN_EVERY, Instant::now)
    }
}

impl Warned {
    fn new(every: Duration, now: impl Fn() -> Instant + Send + Sync + 'static) -> Self {
        Self {
            every,
            now: Arc::new(now),
            kinds: Arc::default(),
            caller: None,
        }
    }

    /// These, each warn naming the caller's process: the one `read` found, else `named`.
    #[must_use]
    pub fn about(&self, read: Option<&PeerRead>, named: Option<Pid>) -> Self {
        let pid = match read {
            Some(PeerRead::Read(peer)) => Some(peer.pid),
            _ => named,
        };
        Self {
            caller: pid.map(|pid| format!(" (the caller: pid {})", pid.as_raw_pid())),
            ..self.clone()
        }
    }

    /// How many of `kind` were withheld since the last logged, if this one is to be logged, and
    /// `None` if it is withheld too.
    fn due(&self, kind: Kind) -> Option<u64> {
        let now = (self.now)();
        let mut kinds = self.kinds.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(slot) = kinds.get_mut(&kind) else {
            kinds.insert(
                kind,
                Slot {
                    logged: now,
                    withheld: 0,
                },
            );
            return Some(0);
        };
        if now.saturating_duration_since(slot.logged) >= self.every {
            slot.logged = now;
            return Some(std::mem::take(&mut slot.withheld));
        }
        slot.withheld = slot.withheld.saturating_add(1);
        None
    }

    fn warn(&self, kind: Kind, message: &str) {
        let caller = self.caller.as_deref().unwrap_or_default();
        match self.due(kind) {
            None => {}
            Some(0) => tracing::warn!("{message}{caller}"),
            Some(withheld) => {
                tracing::warn!(
                    "{message}{caller} ({withheld} more like it since the last one logged)"
                );
            }
        }
    }

    /// Says a caller was refused for `why`, what it presented not being its own.
    pub fn credentials(&self, why: &str) {
        self.warn(Kind::Credentials, &format!("refused a caller: {why}"));
    }

    /// Says an agent was refused what isn't open to it, for `why`.
    pub fn closed(&self, why: &str) {
        self.warn(Kind::Closed, &format!("refused a caller: {why}"));
    }

    /// Says a browser that asked to be paired wasn't, for `why`, which holds nothing it sent.
    pub fn not_paired(&self, why: &'static str) {
        self.warn(
            Kind::NotPaired(why),
            &format!("didn't pair a browser: {why}"),
        );
    }

    /// `reading`, said where it refuses.
    fn placed(&self, reading: Reading) -> Reading {
        if let Reading::Refused(why) = &reading {
            self.warn(Kind::Unplaced, &format!("refused a caller: {why}"));
        }
        reading
    }

    /// Says a caller was identified through the writer's connection, as no reader could open the
    /// store, for `why`: every call would, until the daemon is restarted.
    pub fn store_unopened(&self, why: &str) {
        self.warn(
            Kind::Unopened,
            &format!(
                "a caller was identified through the store's writing connection, as a new one \
                 can't be used: {why}; if this persists, restart the daemon to open the store \
                 again"
            ),
        );
    }
}

/// The reading the guard takes: a peer that can't be read for sure is refused, never the human's,
/// one not read in time is late, and one that changed meanwhile raced. Each is logged with why,
/// since the caller may not say.
///
/// # Errors
///
/// `terminals`'.
pub fn reading<E>(
    read: PeerRead,
    warned: &Warned,
    probes: Probes<'_>,
    terminals: impl FnOnce() -> Result<TerminalPids, E>,
) -> Result<Reading, E> {
    Ok(match read {
        PeerRead::Late => {
            warned.warn(
                Kind::Late,
                "a caller's process wasn't read in time; it was told to try again",
            );
            Reading::Late
        }
        PeerRead::Unread(why) => {
            let why = format!("the caller's process can't be read for sure: {why}");
            warned.warn(Kind::Unread, &format!("refused a caller: {why}"));
            Reading::Refused(why)
        }
        PeerRead::Retry(why) => {
            warned.warn(
                Kind::Retry,
                &format!("a caller couldn't be told for sure; it was told to try again: {why}"),
            );
            Reading::Raced
        }
        PeerRead::Read(peer) => {
            let read = reading_of(&peer, &terminals()?, probes);
            warned.placed(if read.is_the_humans() && peer.is_sshd() {
                Reading::Refused(FORWARDED_SOCKET.to_owned())
            } else {
                read
            })
        }
    })
}

/// Why sshd itself is refused on the socket, which has no way to pair whoever it forwards for.
const FORWARDED_SOCKET: &str = "sshd itself calls: Bazhen's socket takes no forward. Forward a \
     port to the daemon's web port instead (bazhen docs remote)";

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixStream;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use rustix::process::Pid;

    use super::*;
    use crate::testing::{Gate, Opens, paused, runtime};

    const AGENT: &str = "agent_0190a1b2c3d47abc8def0123456789ab";
    const OTHER: &str = "agent_0190a1b2c3d47abc8def0123456789ac";

    /// `AGENT`'s terminal runs pid 100 and `OTHER`'s 200, a shell's 300, under a holder of pid 10.
    fn terminals() -> TerminalPids {
        TerminalPids {
            agents: HashMap::from([(100, id(AGENT)), (200, id(OTHER))]),
            shells: HashSet::from([300]),
            runtimes: HashSet::from([10]),
            respawning: HashMap::new(),
        }
    }

    fn id(text: &str) -> AgentId {
        AgentId::parse(text).unwrap()
    }

    fn pid(raw: i32) -> Pid {
        Pid::from_raw(raw).unwrap()
    }

    /// A peer with no Codex mark and its environment read; a session of 0 is none.
    fn chain(at: i32, session: i32, ancestors: &[i32]) -> Peer {
        Peer {
            pid: pid(at),
            name: String::new(),
            session: Pid::from_raw(session),
            codex_server: None,
            codex_server_session: None,
            environment_withheld: false,
            ancestors: ancestors.iter().copied().map(pid).collect(),
            names: vec![String::new(); ancestors.len()],
        }
    }

    /// `peer`, its process named `name`.
    fn named(name: &str, peer: Peer) -> Peer {
        Peer {
            name: name.to_owned(),
            ..peer
        }
    }

    /// `line` under the Codex app-server `server`, which leads a session of its own.
    fn via(server: i32, line: Peer) -> Peer {
        Peer {
            codex_server: Some(pid(server)),
            codex_server_session: Some(pid(server)),
            ..line
        }
    }

    /// `line` with its app-server in session `session`; 0 is one led from outside the namespace.
    fn server_in(session: i32, line: Peer) -> Peer {
        Peer {
            codex_server_session: Pid::from_raw(session),
            ..line
        }
    }

    fn withheld(line: Peer) -> Peer {
        Peer {
            environment_withheld: true,
            ..line
        }
    }

    fn of(peers: &[Peer]) -> Vec<Reading> {
        peers
            .iter()
            .map(|p| reading_of(p, &terminals(), UNPROBED))
            .collect()
    }

    const SERVER: Reading = Reading::Codex(Via::Server);
    const ENVIRONMENT: Reading = Reading::Codex(Via::Environment);

    /// Agent `AGENT`'s caller, read at `pid`.
    fn agent(pid: i32, by: By) -> Reading {
        Reading::Agent(id(AGENT), How { pid, by })
    }

    #[test]
    fn names_the_agent_whose_pane_process_is_the_caller_or_its_nearest_such_ancestor() {
        assert_eq!(
            of(&[
                chain(100, 100, &[10, 1]),
                chain(150, 150, &[140, 100, 10, 1]),
                chain(250, 250, &[200, 100, 10, 1]),
            ]),
            [
                agent(100, By::Ancestry),
                agent(150, By::Ancestry),
                Reading::Agent(
                    id(OTHER),
                    How {
                        pid: 250,
                        by: By::Ancestry
                    }
                )
            ]
        );
    }

    #[test]
    fn names_the_agent_whose_pane_leads_the_session_of_a_caller_orphaned_away_from_it() {
        assert_eq!(of(&[chain(150, 100, &[1])]), [agent(150, By::Session)]);
    }

    #[test]
    fn names_nobody_for_a_caller_in_a_shells_terminal_or_outside_every_terminal() {
        assert_eq!(
            of(&[
                chain(350, 300, &[300, 10, 1]),
                chain(950, 900, &[900, 1]),
                chain(950, 0, &[1])
            ]),
            [Reading::Outside, Reading::Outside, Reading::Outside]
        );
    }

    #[test]
    fn reads_a_caller_under_a_codex_app_server_as_a_codex_tool_call_never_as_outside() {
        assert_eq!(
            of(&[
                via(900, chain(950, 950, &[900, 1])),
                via(900, chain(900, 900, &[1])),
                via(900, chain(950, 950, &[900, 300, 10, 1])),
                via(900, chain(950, 950, &[900, 15, 10, 1])),
                server_in(100, via(900, chain(950, 100, &[900, 1]))),
            ]),
            [SERVER, ENVIRONMENT, SERVER, SERVER, SERVER]
        );
    }

    #[test]
    fn reads_whichever_is_nearer_the_caller_a_codex_app_server_or_an_agents_process() {
        assert_eq!(
            of(&[
                via(900, chain(950, 950, &[900, 100, 10, 1])),
                via(900, chain(150, 150, &[100, 10, 900, 1])),
            ]),
            [SERVER, agent(150, By::Ancestry)]
        );
    }

    #[test]
    fn names_the_agent_whose_terminal_a_caller_marked_only_by_its_environment_runs_in() {
        assert_eq!(
            of(&[
                via(150, chain(150, 150, &[100, 10, 1])),
                via(150, chain(150, 100, &[1])),
                via(950, chain(950, 950, &[1])),
                via(350, chain(350, 300, &[300, 10, 1])),
            ]),
            [
                agent(150, By::Ancestry),
                agent(150, By::Session),
                ENVIRONMENT,
                ENVIRONMENT
            ]
        );
    }

    /// Callers orphaned out of their terminals, or under a holder orphaned out of the daemon, each
    /// read the same whether the orphan was handed to init or to a live subreaper that isn't init,
    /// pid 700, under its own ancestors 690 and 680.
    #[test]
    fn reads_a_caller_handed_to_a_subreaper_as_one_handed_to_init() {
        let callers = |subreaper: &[i32]| {
            let up = |below: &[i32]| [below, subreaper, &[1]].concat();
            [
                chain(150, 100, &up(&[])),
                via(950, chain(950, 950, &up(&[]))),
                chain(950, 0, &up(&[])),
                withheld(chain(950, 950, &up(&[]))),
                chain(15, 15, &up(&[10])),
            ]
        };
        let refused =
            Reading::Refused("the caller runs under Bazhen's runtime, in no terminal".to_owned());
        let read = [
            agent(150, By::Session),
            ENVIRONMENT,
            Reading::Outside,
            Reading::Withheld,
            refused,
        ];
        assert_eq!(
            [of(&callers(&[])), of(&callers(&[700, 690, 680]))],
            [read.clone(), read]
        );
    }

    /// A run's orphan, outside its pane's session, handed to a subreaper, pid 700, that runs under
    /// make and a shell inside a terminal: `AGENT`'s pane, pid 100, or a shell's, pid 300. Handed
    /// to init it read as outside every terminal; now its line reaches the terminal the run is in,
    /// and it reads as a process started from it, as every process of that run that isn't an
    /// orphan already does.
    #[test]
    fn reads_an_orphan_whose_subreaper_runs_in_a_terminal_as_started_from_that_terminal() {
        let orphan = |up: &[i32]| chain(950, 950, &[&[700, 690, 680], up, &[10, 1]].concat());
        assert_eq!(
            [
                of(&[chain(950, 950, &[1]), chain(950, 950, &[1])]),
                of(&[orphan(&[100]), orphan(&[300])])
            ],
            [
                vec![Reading::Outside, Reading::Outside],
                vec![agent(950, By::Ancestry), Reading::Outside]
            ]
        );
    }

    /// An orphan out of `AGENT`'s pane, pid 100, still in its session, handed to a subreaper, pid
    /// 700, under make and a shell beneath a Codex app-server, pid 900, that runs above the whole
    /// terminal. The app-server isn't in the pane's session, so it didn't start the orphan, which
    /// is the agent's, whatever the app-server's session is. One in the pane's session, as a
    /// managed app-server the pane's TUI started and that outlived it, did, and it is a tool call.
    #[test]
    fn reads_an_orphan_under_an_app_server_outside_its_session_as_the_sessions_agent() {
        let orphan = || chain(150, 100, &[700, 690, 680, 900, 1]);
        assert_eq!(
            of(&[
                via(900, orphan()),
                server_in(0, via(900, orphan())),
                server_in(300, via(900, orphan())),
                withheld(via(900, orphan())),
                server_in(100, via(900, orphan())),
            ]),
            [
                agent(150, By::Session),
                agent(150, By::Session),
                agent(150, By::Session),
                agent(150, By::Session),
                SERVER
            ]
        );
    }

    /// The shared app-server of `AGENT`'s pane, pid 100, runs in its session, so an orphan there
    /// under a developer's Codex, pid 900, may be another thread's tool call, as may one handed to
    /// init: refused, as is a session that can't be read. An app-server on the line in the session
    /// still reads as the server, and a caller with its root on its line as the agent.
    #[test]
    fn refuses_an_orphan_of_a_session_an_app_server_runs_in() {
        let orphan = || chain(150, 100, &[700, 690, 680, 900, 1]);
        let read = |served: &Served, peers: &[Peer]| -> Vec<Reading> {
            let probes = Probes { served, ..UNPROBED };
            peers
                .iter()
                .map(|p| reading_of(p, &terminals(), probes))
                .collect()
        };
        let runs = |leader: i32| Ok(leader == 100);
        let refused = Reading::Refused(format!(
            "the caller is in agent {AGENT}'s terminal's session, where an app-server runs that \
             any thread's tool call may have been started by"
        ));
        assert_eq!(
            read(
                &runs,
                &[
                    via(900, orphan()),
                    chain(150, 100, &[1]),
                    server_in(100, via(900, orphan())),
                    chain(150, 150, &[100, 10, 1]),
                ]
            ),
            [refused.clone(), refused, SERVER, agent(150, By::Ancestry)]
        );
        assert_eq!(
            read(&|_| Err("unlisted".to_owned()), &[via(900, orphan())]),
            [Reading::Refused(format!(
                "the caller is in agent {AGENT}'s terminal's session, which can't be read for an \
                 app-server: unlisted"
            ))]
        );
    }

    /// A developer's Codex app-server, pid 900, runs `make`, pid 690, from its tool call, pid 680,
    /// over a `capped`, pid 700, that runs the daemon, pid 600. An orphan that left `AGENT`'s
    /// session with `setsid` and was adopted by the subreaper reaches the server only through the
    /// tool call that runs the daemon: refused, in a session of its own or of an app-server's, and
    /// where the daemon's line can't be read. Another tool call of the server, pid 800, is one.
    #[test]
    fn refuses_a_caller_that_reaches_its_app_server_through_the_tool_call_that_runs_the_daemon() {
        let daemon: &DaemonLine = &|| Ok(vec![600, 700, 690, 680, 900, 1]);
        let unread: &DaemonLine = &|| Err("unlisted".to_owned());
        let read = |daemon_line: &DaemonLine, peer: Peer| {
            let probes = Probes {
                daemon_line,
                ..UNPROBED
            };
            reading_of(&peer, &terminals(), probes)
        };
        let orphan = |session| via(900, chain(150, session, &[700, 690, 680, 900, 1]));
        let launched = Reading::Refused(
            "the caller runs under the tool call that runs Bazhen's daemon, which is no \
             thread's"
                .to_owned(),
        );
        assert_eq!(
            [
                read(daemon, orphan(150)),
                read(daemon, server_in(100, orphan(100))),
                read(unread, orphan(150)),
                read(daemon, via(900, chain(850, 800, &[800, 900, 1]))),
            ],
            [
                launched.clone(),
                launched,
                Reading::Refused(
                    "the caller runs under an app-server, and the daemon's own line, which \
                     says whether that server runs the daemon, can't be read: unlisted"
                        .to_owned()
                ),
                SERVER
            ]
        );
    }

    /// A developer's Codex app-server, pid 900, is a child subreaper that ran the daemon, pid 600,
    /// over a `capped` that has since exited, so the server has adopted the daemon and its holder,
    /// pid 10. A caller with the holder or a shell's root, pid 300, between it and the server runs
    /// in Bazhen's terminal and is no tool call of the server: refused, whether in a session of its
    /// own or in `AGENT`'s with the server, and before the daemon's line is read. Another tool call
    /// of the server, pid 800, is one.
    #[test]
    fn refuses_a_caller_with_a_holder_or_a_shells_root_between_it_and_its_app_server() {
        let daemon: &DaemonLine = &|| Ok(vec![600, 900, 1]);
        let unread: &DaemonLine = &|| Err("unlisted".to_owned());
        let read = |daemon_line: &DaemonLine, peer: Peer| {
            let probes = Probes {
                daemon_line,
                ..UNPROBED
            };
            reading_of(&peer, &terminals(), probes)
        };
        let in_terminal = Reading::Refused(
            "the caller runs in Bazhen's terminal, which no app-server above it started as a \
             tool call"
                .to_owned(),
        );
        assert_eq!(
            [
                read(daemon, via(900, chain(350, 350, &[300, 10, 900, 1]))),
                read(daemon, via(900, chain(50, 50, &[10, 900, 1]))),
                read(daemon, via(900, chain(350, 350, &[300, 900, 1]))),
                read(
                    daemon,
                    server_in(100, via(900, chain(150, 100, &[10, 900, 1])))
                ),
                read(unread, via(900, chain(350, 350, &[300, 10, 900, 1]))),
                read(daemon, via(900, chain(850, 800, &[800, 900, 1]))),
            ],
            [
                in_terminal.clone(),
                in_terminal.clone(),
                in_terminal.clone(),
                in_terminal.clone(),
                in_terminal,
                SERVER
            ]
        );
    }

    /// The daemon's line is read only for a caller that would otherwise be a tool call: never for
    /// one with no app-server on its line, marked only, or nearer an agent's root.
    #[test]
    fn reads_the_daemons_line_only_for_a_caller_it_would_take_for_a_tool_call() {
        static READS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let probes = Probes {
            daemon_line: &|| {
                READS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                Ok(Vec::new())
            },
            ..UNPROBED
        };
        let readings = [
            chain(150, 150, &[100, 10, 1]),
            chain(150, 100, &[1]),
            chain(950, 950, &[1]),
            via(950, chain(950, 950, &[1])),
            via(900, chain(150, 150, &[100, 10, 900, 1])),
        ]
        .map(|peer| reading_of(&peer, &terminals(), probes));
        assert_eq!(
            (readings, READS.load(std::sync::atomic::Ordering::Relaxed)),
            (
                [
                    agent(150, By::Ancestry),
                    agent(150, By::Session),
                    Reading::Outside,
                    ENVIRONMENT,
                    agent(150, By::Ancestry)
                ],
                0
            )
        );
    }

    #[test]
    fn reads_the_daemons_own_line_from_its_own_pid_up() {
        let line = daemon_line_now().unwrap();
        assert_eq!(
            line[..2],
            [
                rustix::process::getpid().as_raw_pid(),
                rustix::process::getppid().unwrap().as_raw_pid()
            ]
        );
    }

    /// An orphan in `OTHER`'s session, its root pid 200, handed to a subreaper that runs in
    /// `AGENT`'s pane, pid 100, with or without an app-server above it: it names two agents.
    #[test]
    fn refuses_an_orphan_of_one_agents_session_that_runs_under_another_agents_terminal() {
        let orphan = || chain(250, 200, &[700, 690, 680, 100, 10, 1]);
        let refused = Reading::Refused(format!(
            "the caller is in agent {OTHER}'s terminal's session, yet runs under agent {AGENT}'s \
             terminal"
        ));
        assert_eq!(
            of(&[orphan(), via(680, orphan())]),
            [refused.clone(), refused]
        );
    }

    #[test]
    fn refuses_a_caller_the_runtime_runs_in_no_terminal() {
        assert_eq!(
            of(&[chain(15, 15, &[10, 1])]),
            [Reading::Refused(
                "the caller runs under Bazhen's runtime, in no terminal".to_owned()
            )]
        );
    }

    #[test]
    fn tells_a_caller_under_a_terminal_being_respawned_to_wait_and_refuses_one_under_any_other() {
        let pids = TerminalPids {
            runtimes: HashSet::from([10, 20]),
            respawning: HashMap::from([(20, id(OTHER))]),
            ..terminals()
        };
        let read = |peer: Peer| reading_of(&peer, &pids, UNPROBED);
        let refused =
            Reading::Refused("the caller runs under Bazhen's runtime, in no terminal".to_owned());
        assert_eq!(
            [
                read(chain(25, 25, &[20, 1])),
                read(chain(26, 25, &[25, 20, 1])),
                read(withheld(chain(26, 25, &[25, 20, 1]))),
                read(chain(15, 15, &[10, 1])),
            ],
            [
                Reading::Respawning(id(OTHER)),
                Reading::Respawning(id(OTHER)),
                Reading::Respawning(id(OTHER)),
                refused,
            ]
        );
    }

    #[test]
    fn reads_a_recorded_root_or_a_shell_under_a_terminal_being_respawned_as_it_would_any_other() {
        let pids = TerminalPids {
            respawning: HashMap::from([(10, id(AGENT))]),
            ..terminals()
        };
        let read = |peer: Peer| reading_of(&peer, &pids, UNPROBED);
        assert_eq!(
            [
                read(chain(150, 150, &[100, 10, 1])),
                read(chain(250, 200, &[200, 10, 1])),
                read(chain(350, 300, &[300, 10, 1])),
                read(via(900, chain(950, 950, &[900, 1]))),
            ],
            [
                agent(150, By::Ancestry),
                Reading::Agent(
                    id(OTHER),
                    How {
                        pid: 250,
                        by: By::Ancestry
                    }
                ),
                Reading::Outside,
                SERVER,
            ]
        );
    }

    #[test]
    fn reads_a_caller_whose_environment_was_withheld_as_withheld_only_outside_every_agents_terminal()
     {
        let refused =
            Reading::Refused("the caller runs under Bazhen's runtime, in no terminal".to_owned());
        assert_eq!(
            of(&[
                withheld(chain(950, 950, &[900, 1])),
                withheld(chain(350, 300, &[300, 10, 1])),
                withheld(chain(150, 150, &[100, 10, 1])),
                withheld(chain(150, 100, &[1])),
                withheld(via(900, chain(950, 950, &[900, 1]))),
                withheld(chain(15, 15, &[10, 1])),
            ]),
            [
                Reading::Withheld,
                Reading::Withheld,
                agent(150, By::Ancestry),
                agent(150, By::Session),
                SERVER,
                refused
            ]
        );
    }

    fn live(kind: &str, agent_id: Option<&str>, locator: &str) -> LiveTerminal {
        LiveTerminal {
            kind: kind.to_owned(),
            agent_id: agent_id.map(str::to_owned),
            locator: locator.to_owned(),
            respawning: false,
        }
    }

    #[test]
    fn names_each_terminals_root_and_runtime_as_its_locator_records_them() {
        let pids = terminal_pids(&[
            live(
                "agent",
                Some(AGENT),
                r#"{"childPid":"100","holderPid":"10"}"#,
            ),
            live(
                "agent",
                Some(OTHER),
                r#"{"holderPid":"700","childPid":"701"}"#,
            ),
            live("shell", None, r#"{"childPid":300,"holderPid":"702"}"#),
        ]);
        assert_eq!(
            pids,
            TerminalPids {
                agents: HashMap::from([(100, id(AGENT)), (701, id(OTHER))]),
                shells: HashSet::from([300]),
                runtimes: HashSet::from([10, 700, 702]),
                respawning: HashMap::new(),
            }
        );
    }

    #[test]
    fn names_the_holder_of_each_agent_terminal_being_respawned_and_no_other() {
        let respawning = |kind: &str, agent: Option<&str>, locator: &str| LiveTerminal {
            respawning: true,
            ..live(kind, agent, locator)
        };
        let pids = terminal_pids(&[
            respawning(
                "agent",
                Some(AGENT),
                r#"{"childPid":"100","holderPid":"10"}"#,
            ),
            respawning("agent", Some(OTHER), r#"{"childPid":"201"}"#),
            respawning("agent", Some("agent_x"), r#"{"holderPid":"30"}"#),
            respawning(
                "shell",
                Some(AGENT),
                r#"{"childPid":"300","holderPid":"40"}"#,
            ),
            live(
                "agent",
                Some(OTHER),
                r#"{"childPid":"200","holderPid":"20"}"#,
            ),
        ]);
        assert_eq!(
            (pids.respawning, pids.agents),
            (
                HashMap::from([(10, id(AGENT))]),
                HashMap::from([(100, id(AGENT)), (201, id(OTHER)), (200, id(OTHER))])
            )
        );
    }

    #[test]
    fn takes_a_pid_as_javascripts_number_does_and_only_an_integer_past_1() {
        let root = |value: &str| {
            let pids = terminal_pids(&[live("shell", None, &format!(r#"{{"childPid":{value}}}"#))]);
            pids.shells.into_iter().next()
        };
        for (value, expected) in [
            ("42", Some(42)),
            (r#""42""#, Some(42)),
            (r#"" 42 ""#, Some(42)),
            (r#""0x2a""#, Some(42)),
            (r#""4.2e1""#, Some(42)),
            ("[42]", Some(42)),
            (r#"["42"]"#, Some(42)),
            ("[[42]]", Some(42)),
            ("42.0", Some(42)),
            ("1", None),
            ("0", None),
            ("-42", None),
            ("42.5", None),
            ("true", None),
            ("[true]", None),
            ("null", None),
            ("[]", None),
            ("[42, 43]", None),
            (r#"{"pid":42}"#, None),
            (r#""42abc""#, None),
            (r#""""#, None),
            ("2147483648", None),
        ] {
            assert_eq!(root(value), expected, "{value}");
        }
    }

    #[test]
    fn skips_a_terminal_whose_root_or_agent_isnt_one() {
        let pids = terminal_pids(&[
            live(
                "agent",
                Some("agent_x"),
                r#"{"childPid":"100","holderPid":"10"}"#,
            ),
            live("agent", None, r#"{"childPid":"101"}"#),
            live("agent", Some(AGENT), r#"{"holderPid":"11"}"#),
            live(
                "agent",
                Some(AGENT),
                r#"{"panePid":"102","serverPid":"12"}"#,
            ),
            live("agent", Some(AGENT), "[100]"),
            live("agent", Some(AGENT), "not json"),
            live("shell", None, r#""100""#),
        ]);
        assert_eq!(
            pids,
            TerminalPids {
                runtimes: HashSet::from([10, 11]),
                ..TerminalPids::default()
            }
        );
    }

    #[test]
    fn refuses_a_peer_it_cant_read_for_sure_never_taking_it_for_the_human_and_says_why() {
        let said = crate::testing::Said::default();
        let _logging = said.logging();
        let read = |read| {
            reading(read, &Warned::default(), UNPROBED, || {
                Ok::<_, ()>(terminals())
            })
            .unwrap()
        };
        assert_eq!(
            [
                read(PeerRead::Unread("why".into())),
                read(PeerRead::Late),
                read(PeerRead::Read(chain(100, 100, &[1]))),
            ],
            [
                Reading::Refused("the caller's process can't be read for sure: why".into()),
                Reading::Late,
                agent(100, By::Ancestry),
            ]
        );
        assert_eq!(
            [
                said.times("refused a caller: the caller's process can't be read for sure: why"),
                said.times("a caller's process wasn't read in time; it was told to try again"),
            ],
            [1, 1]
        );
        assert_eq!(
            reading(
                PeerRead::Read(chain(100, 100, &[1])),
                &Warned::default(),
                UNPROBED,
                || Err("store")
            ),
            Err("store")
        );
    }

    /// A limiter on a clock that moves only as the test says, in seconds.
    fn warned_by(clock: &Arc<std::sync::atomic::AtomicU64>) -> Warned {
        let start = Instant::now();
        let clock = Arc::clone(clock);
        Warned::new(WARN_EVERY, move || {
            start + Duration::from_secs(clock.load(std::sync::atomic::Ordering::Relaxed))
        })
    }

    #[test]
    fn logs_the_first_refusal_of_a_reason_and_not_one_line_for_every_caller_after_it() {
        let said = crate::testing::Said::default();
        let _logging = said.logging();
        let warned = warned_by(&Arc::default());
        for _ in 0..200 {
            let refused = reading(PeerRead::Unread("why".into()), &warned, UNPROBED, || {
                Ok::<_, ()>(terminals())
            });
            assert_eq!(
                refused,
                Ok(Reading::Refused(
                    "the caller's process can't be read for sure: why".into()
                ))
            );
        }
        assert_eq!(
            said.times("refused a caller: the caller's process can't be read for sure: why"),
            1
        );
        assert_eq!(said.times("more like it"), 0);
    }

    #[test]
    fn names_the_caller_s_process_in_each_refusal_it_logs_where_one_is_known() {
        let said = crate::testing::Said::default();
        let _logging = said.logging();
        let in_no_terminal = chain(15, 15, &[10, 1]);
        for (read, named) in [
            (PeerRead::Unread("why".into()), Some(4242)),
            (PeerRead::Read(in_no_terminal), Some(4242)),
            (PeerRead::Unread("why".into()), None),
        ] {
            let warned = Warned::default().about(Some(&read), named.and_then(Pid::from_raw));
            reading(read, &warned, UNPROBED, || Ok::<_, ()>(terminals())).unwrap();
        }
        let lines: Vec<String> = said
            .text()
            .lines()
            .map(|line| line.split_once("refused a caller: ").unwrap().1.to_owned())
            .collect();
        let unplaced = "the caller runs under Bazhen's runtime, in no terminal";
        assert_eq!(
            lines,
            [
                "the caller's process can't be read for sure: why (the caller: pid 4242)"
                    .to_owned(),
                format!("{unplaced} (the caller: pid 15)"),
                "the caller's process can't be read for sure: why".to_owned(),
            ]
        );
    }

    #[test]
    fn logs_the_first_of_each_reason_whatever_was_logged_of_the_others() {
        let said = crate::testing::Said::default();
        let _logging = said.logging();
        let warned = warned_by(&Arc::default());
        let reads = [
            PeerRead::Late,
            PeerRead::Unread("why".into()),
            PeerRead::Retry("it moved".into()),
            PeerRead::Read(chain(15, 15, &[10, 1])),
        ];
        for _ in 0..3 {
            for read in reads.clone() {
                reading(read, &warned, UNPROBED, || Ok::<_, ()>(terminals())).unwrap();
            }
        }
        assert_eq!(said.text().lines().count(), 4);
        for line in [
            "a caller's process wasn't read in time; it was told to try again",
            "refused a caller: the caller's process can't be read for sure: why",
            "a caller couldn't be told for sure; it was told to try again: it moved",
            "refused a caller: the caller runs under Bazhen's runtime, in no terminal",
        ] {
            assert_eq!(said.times(line), 1, "{line}");
        }
    }

    #[test]
    fn logs_a_reason_again_after_the_interval_with_how_many_it_withheld_and_counts_afresh() {
        let said = crate::testing::Said::default();
        let _logging = said.logging();
        let clock = Arc::new(std::sync::atomic::AtomicU64::new(0));
        let warned = warned_by(&clock);
        let late = |at: u64| {
            clock.store(at, std::sync::atomic::Ordering::Relaxed);
            reading(PeerRead::Late, &warned, UNPROBED, || {
                Ok::<_, ()>(terminals())
            })
            .unwrap()
        };
        let every = WARN_EVERY.as_secs();
        for at in [0, 1, 2, every - 1] {
            assert_eq!(late(at), Reading::Late);
        }
        assert_eq!(said.times("it was told to try again"), 1);
        late(every);
        assert_eq!(said.times("it was told to try again"), 2);
        assert_eq!(said.times("(3 more like it since the last one logged)"), 1);
        late(every + 1);
        late(2 * every);
        assert_eq!(said.times("it was told to try again"), 3);
        assert_eq!(said.times("(1 more like it since the last one logged)"), 1);
    }

    fn socket() -> (PeerSocket, UnixStream) {
        let (ours, theirs) = UnixStream::pair().unwrap();
        (PeerSocket::accepted_now(ours.as_fd()), theirs)
    }

    #[test]
    fn reads_a_reading_still_running_at_its_deadline_as_late_and_one_done_by_then_as_read() {
        let gate = Arc::new(Gate::default());
        let waiting = Arc::clone(&gate);
        let reader = Peers::with(READ, move |_, _| {
            waiting.wait();
            Err(Refused::Endless)
        });
        let (peer, _theirs) = socket();
        let runtime = paused();
        let _opens = Opens(Arc::clone(&gate));
        runtime.block_on(async {
            let tasks = tokio_util::task::TaskTracker::new();
            let read = tasks.spawn({
                let reader = reader.clone();
                let peer = peer.clone();
                async move { reader.read(&peer).await }
            });
            gate.started_by(1).await;
            tokio::time::advance(READ.saturating_sub(Duration::from_millis(1))).await;
            tokio::task::yield_now().await;
            assert!(!read.is_finished());
            tokio::time::advance(Duration::from_millis(1)).await;
            assert_eq!(read.await.unwrap(), PeerRead::Late);
            gate.open();
            assert_eq!(
                reader.read(&peer).await,
                PeerRead::Unread(Refused::Endless.to_string())
            );
        });
    }

    #[test]
    fn gives_a_read_that_waited_for_its_turn_its_whole_deadline_to_read() {
        let first = Arc::new(Gate::default());
        let ninth = Arc::new(Gate::default());
        let (holding, reading) = (Arc::clone(&first), Arc::clone(&ninth));
        let calls = Arc::new(AtomicUsize::new(0));
        let reader = Peers::with(READ, move |_, _| {
            if calls.fetch_add(1, Ordering::SeqCst) < MAX_READING {
                holding.wait();
            } else {
                reading.wait();
            }
            Err(Refused::Endless)
        });
        let (peer, _theirs) = socket();
        let runtime = paused();
        let _opens = (Opens(Arc::clone(&first)), Opens(Arc::clone(&ninth)));
        runtime.block_on(async {
            let tasks = tokio_util::task::TaskTracker::new();
            let read = |reader: &Peers| {
                let reader = reader.clone();
                let peer = peer.clone();
                tasks.spawn(async move { reader.read(&peer).await })
            };
            let held: Vec<_> = (0..MAX_READING).map(|_| read(&reader)).collect();
            first.started_by(MAX_READING).await;
            let waiting = read(&reader);
            settle().await;
            tokio::time::advance(Duration::from_millis(1500)).await;
            first.open();
            ninth.started_by(1).await;
            for held in held {
                assert_eq!(
                    held.await.unwrap(),
                    PeerRead::Unread(Refused::Endless.to_string())
                );
            }
            // Past two seconds from the request, but one into the read: it reads in time.
            tokio::time::advance(Duration::from_secs(1)).await;
            settle().await;
            assert!(!waiting.is_finished());
            ninth.open();
            assert_eq!(
                waiting.await.unwrap(),
                PeerRead::Unread(Refused::Endless.to_string())
            );
        });
    }

    /// Lets every task the runtime has woken run.
    async fn settle() {
        for _ in 0..10 {
            tokio::task::yield_now().await;
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn reads_no_more_than_eight_at_once_and_answers_late_one_still_waiting_for_a_turn_at_its_deadline()
     {
        let gate = Arc::new(Gate::default());
        let waiting = Arc::clone(&gate);
        let reader = Peers::with(Duration::from_millis(10), move |_, _| {
            waiting.wait();
            Err(Refused::Endless)
        });
        let (peer, _theirs) = socket();
        let runtime = runtime();
        let _opens = Opens(Arc::clone(&gate));
        runtime.block_on(async {
            let tasks = tokio_util::task::TaskTracker::new();
            let reads: Vec<_> = (0..=MAX_READING)
                .map(|_| {
                    let reader = reader.clone();
                    let peer = peer.clone();
                    tasks.spawn(async move { reader.read(&peer).await })
                })
                .collect();
            gate.started_by(MAX_READING).await;
            // The eight given up on still hold their turns; the ninth never had one.
            for read in reads {
                let read = tokio::time::timeout(Duration::from_secs(5), read).await;
                assert_eq!(read.map(Result::unwrap), Ok(PeerRead::Late));
            }
            assert_eq!(gate.started.load(Ordering::SeqCst), MAX_READING);
            assert_eq!(reader.read(&peer).await, PeerRead::Late);
            gate.open();
            let by = std::time::Instant::now() + Duration::from_secs(10);
            let mut read = reader.read(&peer).await;
            while read == PeerRead::Late && std::time::Instant::now() < by {
                tokio::time::sleep(Duration::from_millis(1)).await;
                read = reader.read(&peer).await;
            }
            assert_eq!(read, PeerRead::Unread(Refused::Endless.to_string()));
        });
    }

    /// A name costs the human's rights alone: an agent's process by any name is that agent's, and a
    /// caller refused for another reason is refused for it.
    #[test]
    fn reads_every_caller_but_the_humans_the_same_when_its_process_is_named_sshd() {
        let lines = || {
            [
                chain(150, 150, &[100, 10, 1]),
                chain(150, 100, &[1]),
                via(900, chain(950, 950, &[900, 1])),
                chain(15, 15, &[10, 1]),
            ]
        };
        let read = |peer: Peer| {
            reading(PeerRead::Read(peer), &Warned::default(), UNPROBED, || {
                Ok::<_, ()>(terminals())
            })
            .unwrap()
        };
        for (plain, sshd) in lines()
            .into_iter()
            .zip(lines().map(|line| named("sshd", line)))
        {
            let expected = reading_of(&plain, &terminals(), UNPROBED);
            assert_eq!(read(sshd), expected);
        }
    }

    /// The socket pairs nobody, so what sshd forwards to it is refused, and told which way to go. A
    /// command run over ssh, as `bazhen remote app` is, calls by itself and is the human's.
    #[test]
    fn refuses_sshd_itself_on_the_socket_and_takes_a_command_under_it_for_the_humans() {
        let read = |peer: Peer| {
            reading(PeerRead::Read(peer), &Warned::default(), UNPROBED, || {
                Ok::<_, ()>(terminals())
            })
            .unwrap()
        };
        let command = Peer {
            names: vec!["sshd-session".to_owned(), "sshd".to_owned(), String::new()],
            ..named("bazhen", chain(950, 950, &[940, 930, 1]))
        };
        assert_eq!(
            [
                read(named("sshd-session", chain(940, 940, &[930, 1]))),
                read(named("sshd", withheld(chain(940, 940, &[930, 1])))),
                read(command),
            ],
            [
                Reading::Refused(FORWARDED_SOCKET.to_owned()),
                Reading::Refused(FORWARDED_SOCKET.to_owned()),
                Reading::Outside,
            ]
        );
    }

    #[test]
    fn says_why_it_read_nobody_when_a_reading_refuses_or_panics_or_the_socket_wasnt_kept() {
        let (peer, _theirs) = socket();
        let refusing = Peers::with(READ, |_, _| Err(Refused::Foreign { uid: 7 }));
        let panicking = Peers::with(READ, |_, _| panic!("lost"));
        let unkept = PeerSocket {
            end: End::Unreadable("no descriptor".to_owned()),
            accepted: 0,
            named: None,
        };
        runtime().block_on(async {
            assert_eq!(
                [
                    refusing.read(&peer).await,
                    panicking.read(&peer).await,
                    refusing.read(&unkept).await,
                ],
                [
                    PeerRead::Unread("the caller runs as uid 7, another user".into()),
                    PeerRead::Unread("the reader panicked".into()),
                    PeerRead::Unread("no descriptor".into()),
                ]
            );
        });
    }

    #[test]
    fn reads_this_process_at_the_other_end_of_its_own_socket_pair() {
        let (peer, _theirs) = socket();
        let read = runtime().block_on(Peers::default().read(&peer));
        let PeerRead::Read(read) = read else {
            panic!("{read:?}");
        };
        assert_eq!(
            [read.pid, read.ancestors[0]],
            [
                rustix::process::getpid(),
                rustix::process::getppid().unwrap()
            ]
        );
    }

    /// The process the connection was accepted from, not one it was handed to after: on macOS the
    /// kernel names the child once it writes to its end, and the child ran before the connection
    /// was accepted, so only the connector pinned at accept tells them apart.
    #[test]
    fn reads_a_call_as_the_process_it_was_accepted_from_though_its_end_was_handed_on() {
        let (ours, theirs) = UnixStream::pair().unwrap();
        let mut child = std::process::Command::new("sh")
            .args(["-c", "read _; printf x; read _"])
            .stdin(std::process::Stdio::piped())
            .stdout(OwnedFd::from(theirs))
            .spawn()
            .unwrap();
        let mut stdin = child.stdin.take().unwrap();
        let peer = PeerSocket::accepted_now(ours.as_fd());
        std::io::Write::write_all(&mut stdin, b"\n").unwrap();
        std::io::Read::read_exact(&mut (&ours), &mut [0u8]).unwrap();
        let read = runtime().block_on(Peers::default().read(&peer));
        drop(stdin);
        child.wait().unwrap();
        let PeerRead::Read(read) = read else {
            panic!("{read:?}");
        };
        assert_eq!(read.pid, rustix::process::getpid());
    }

    /// A connection whose peer started after it was accepted may be read for sure if made again,
    /// as a pin read late on a busy host may: told to try again, wherever the connector is pinned
    /// and wherever it isn't.
    #[test]
    fn tells_a_caller_whose_reading_raced_at_the_accept_to_try_again() {
        let (ours, _theirs) = UnixStream::pair().unwrap();
        let before_this_process = 0;
        let peer = PeerSocket::accepted_at(ours.as_fd(), before_this_process);
        let read = runtime().block_on(Peers::default().read(&peer));
        assert!(matches!(read, PeerRead::Retry(_)), "{read:?}");
    }

    #[test]
    fn reads_a_locator_s_pids_past_a_key_named_like_serde_json_raw_value() {
        let token = serde_json::to_string("$serde_json::private::RawValue").unwrap();
        let beside = format!(r#"{{{token}:"[","childPid":42,"holderPid":43}}"#);
        assert_eq!(pids_of(&beside), (Some(42), Some(43)), "{beside}");
        let wrapped = format!(r#"{{{token}:"{{\"childPid\":42,\"holderPid\":43}}"}}"#);
        assert_eq!(pids_of(&wrapped), (None, None), "{wrapped}");
    }
}
