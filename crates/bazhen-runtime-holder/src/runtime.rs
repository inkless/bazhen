//! The daemon's holder runtime: each terminal in a `bazhen-holder` of its own, found again by its
//! socket whatever happened to the daemon in between. Each verb asks on a connection of its own,
//! made for it and hung up after, each request bounded; what a holder says unasked reaches `events`
//! through the watch (`watch.rs`), on a connection of its own.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::ffi::OsStr;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use bazhen_holder_proto::body::{
    Argv, ArgvShape, Count, Env, ErrorCode, ExitStatus, Generation, HelloReply, HistoryLines,
    NonEmpty, Palette, PasteRequest, Pid, ProcessSpec, Screen, Signal, Size, SpawnSpec, Stats,
    Theme, Versions,
};
use bazhen_holder_proto::{PROTOCOL_VERSION, negotiate};
use bazhen_host_guard::holder::{
    HolderProcess, START_SKEW_S, StartError, StartHolderOptions, holder_build_of,
    holder_socket_refusal,
};
use bazhen_host_guard::scope::{
    CapsRefused, Containment, ScopeLaunch, TerminalCaps, terminal_scope,
};
use bazhen_pid::listener::Listener;
use bazhen_protocol::ids::TerminalId;
use futures_util::StreamExt as _;
use futures_util::future::join_all;
use tokio::sync::{OnceCell, broadcast};
use tokio::task::JoinSet;

use crate::client::{
    Answer, ClientOptions, ConnectError, HolderClient, HolderEvent, HolderEvents, HolderRefusal,
    RequestError, connect,
};
use crate::host::{Host, Named, System, Unnamed};
use crate::locator::{HolderLocator, HolderRef, os_pid};
use crate::sockets::{DeadSocket, HolderRoot};
use crate::stream::{
    Attached, ControlGuard, Controls, DRAIN, Notice, Opening, StreamError, WRITER_RETRY,
};
use crate::tags::{TerminalTags, decode_tags, encode_tags, unlinked};
#[cfg(target_os = "macos")]
use crate::watch::Naming;
use crate::watch::{Running, RuntimeEvent, Watches};

/// How a task that ended without an answer is told. A panic's message can hold whatever the task
/// held, so a join error is never formatted: it is told by kind alone. Kept in step with
/// `bazhen-daemon`'s `joined::ended`, which the daemon's own sites use.
fn how_it_ended(err: &tokio::task::JoinError) -> &'static str {
    if err.is_panic() {
        "panicked"
    } else {
        "was cancelled"
    }
}

/// How long a holder has to answer `hello`, past which it counts as one that can't be read.
pub const HELLO: Duration = Duration::from_secs(2);
/// How long a holder has to answer a request once past `hello`.
pub const REQUEST: Duration = Duration::from_secs(10);
/// How long a found holder has to answer the request that proves its mark its own, past which it
/// is left unmarked; a listing waits on it, so it is no longer than this, nor than a request.
const MARK_ANSWER: Duration = Duration::from_secs(1);
/// Why a holder is left when no listening socket the kernel lists is bound at its socket's file.
/// The holder took or refused a connection a moment before, so something listened there: it has
/// closed since, or it is unseen, as on a filesystem whose `stat` names the file otherwise than the
/// kernel's socket table does (a btrfs subvolume, overlayfs without xino), or in another network
/// namespace.
const UNLISTED: &str = "its socket file's device and inode match no listening socket in the \
     kernel's sock_diag dump: it stopped listening since, or its filesystem or network namespace \
     hides it from the dump";
/// Why a holder is left when the kernel shows no holder recorded or started for it holding the
/// socket that listens at its file.
const UNHELD: &str = "no holder recorded or started for it holds the socket listening at its file";
/// The most foreground reads `foregrounds` has in flight at once.
const FOREGROUND_ASKS: usize = 8;
const DEFAULT_COLORTERM: &str = "truecolor";

#[derive(Clone)]
pub struct RuntimeOptions {
    pub root: HolderRoot,
    /// The `bazhen-holder` every new terminal's holder runs. `None` when none is installed: the
    /// holders already running are still found and served, and only a new terminal is refused.
    pub binary: Option<PathBuf>,
    /// Why there is no binary, which a refused new terminal says.
    pub unavailable: Option<String>,
    /// Where holder builds are installed, each in a directory named by its build.
    pub install_dir: Option<PathBuf>,
    /// The environment every new terminal starts from, already filtered.
    pub env: BTreeMap<String, String>,
    /// The one new shells start from in its place, which run their login files themselves.
    pub shell_env: BTreeMap<String, String>,
    /// The caps of each terminal's scope. `None` starts every holder where the daemon runs, and
    /// probes nothing.
    pub caps: Option<TerminalCaps>,
    pub hello: Duration,
    pub request: Duration,
    /// How long a holder that has stopped reading gets to take a stream's input.
    pub drain: Duration,
    /// How long to wait before each time a stream's control connection asks again for a writer
    /// slot another connection holds.
    pub writer_retry: Vec<Duration>,
}

/// Its environment by name alone: a value may be a secret of the user's.
impl std::fmt::Debug for RuntimeOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RuntimeOptions")
            .field("root", &self.root)
            .field("binary", &self.binary)
            .field("unavailable", &self.unavailable)
            .field("install_dir", &self.install_dir)
            .field("env", &self.env.keys().collect::<Vec<_>>())
            .field("shell_env", &self.shell_env.keys().collect::<Vec<_>>())
            .field("caps", &self.caps)
            .field("hello", &self.hello)
            .field("request", &self.request)
            .field("drain", &self.drain)
            .field("writer_retry", &self.writer_retry)
            .finish()
    }
}

impl RuntimeOptions {
    /// Holders under `root`, none startable, none contained.
    pub fn new(root: HolderRoot) -> Self {
        Self {
            root,
            binary: None,
            unavailable: None,
            install_dir: None,
            env: BTreeMap::new(),
            shell_env: BTreeMap::new(),
            caps: None,
            hello: HELLO,
            request: REQUEST,
            drain: DRAIN,
            writer_retry: WRITER_RETRY.to_vec(),
        }
    }
}

/// What a terminal runs, as a create or a respawn gives it.
#[derive(Clone, PartialEq, Eq)]
pub struct ProcessLaunch {
    pub argv: Vec<String>,
    pub cwd: String,
    /// The terminal's own variables, over the runtime's.
    pub env: BTreeMap<String, String>,
    pub generation: Generation,
    pub theme: Option<Theme>,
    /// The colours of `theme` themselves, which a holder before 1.9 ignores.
    pub palette: Option<Palette>,
}

/// Its variables by name alone, since a value may be a secret such as a shell's report token, and
/// its argv by [`ArgvShape`].
impl std::fmt::Debug for ProcessLaunch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProcessLaunch")
            .field("argv", &ArgvShape(&self.argv))
            .field("cwd", &self.cwd)
            .field("env", &self.env.keys().collect::<Vec<_>>())
            .field("generation", &self.generation)
            .field("theme", &self.theme)
            .field("palette", &self.palette)
            .finish()
    }
}

/// A new terminal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalSpec {
    pub terminal_id: TerminalId,
    pub tags: TerminalTags,
    pub size: Size,
    pub history_lines: HistoryLines,
    pub process: ProcessLaunch,
}

/// A terminal a holder answers for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InventoryEntry {
    pub terminal: HolderRef,
    pub tags: TerminalTags,
    pub exit: Option<ExitStatus>,
}

/// What `listing` finds: each terminal a holder answers for, each whose holder's socket is there
/// but couldn't be read, and each whose holder answers in no protocol this build speaks.
///
/// On macOS it also names each terminal whose socket refused the connection. macOS refuses
/// one to a listener whose accept queue is full, as a hung holder's fills with the connections
/// made to it, just as it refuses one to a file nothing listens at, as a holder that was killed
/// leaves. So `refused` is neither unreadable nor gone: a sweep of ended terminals looks at one
/// whose recorded holder still runs. Elsewhere a full queue reads as unreadable, and `refused` is
/// empty.
#[derive(Debug, Clone)]
pub struct Listing {
    pub entries: Vec<InventoryEntry>,
    pub unreadable: Vec<TerminalId>,
    pub unservable: Vec<TerminalId>,
    pub refused: Vec<TerminalId>,
}

/// What `end_unanswering` came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unanswering {
    /// The holder was sent SIGKILL.
    Ended(HolderProcess),
    /// A holder answers: it isn't hung, and a close reaches it.
    Answers,
    /// Nothing listens at the socket.
    Gone,
    /// It was left running, for the reason given.
    Left(String),
}

/// What holds a terminal's foreground: its leader's pid and command, whether that is the
/// terminal's own process, and its directory where the OS shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForegroundProcess {
    pub pid: rustix::process::Pid,
    pub command: String,
    pub own: bool,
    pub cwd: Option<PathBuf>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HealthState {
    Healthy,
    NotRunning,
    Unreachable,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimeHealth {
    pub state: HealthState,
    pub version: String,
}

/// Which terminals this build serves in full, and which run on a holder sharing no major with it,
/// with the versions that holder speaks.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Compatibility {
    pub outdated: HashMap<TerminalId, Vec<String>>,
    pub served: HashSet<TerminalId>,
}

/// A holder that answered, the build it runs and the protocol versions it speaks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HolderBuild {
    pub terminal_id: TerminalId,
    /// `None` for a holder not run from an install, or that the kernel no longer shows.
    pub build: Option<String>,
    pub protocol: Versions,
    /// Whether it runs in a terminal's scope; `None` where that can't be read.
    pub contained: Option<bool>,
    pub socket: PathBuf,
    /// `None` for a holder that shares no protocol with this build, which names no pid.
    pub holder_pid: Option<Pid>,
    /// Its memory, as it reports it; `None` where it didn't.
    pub stats: Option<Stats>,
}

/// Why a ref names no process a verb can act on. Shown in the words the TypeScript daemon's
/// `StaleIncarnation` gave its reason in, since a client may match on them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StaleReason {
    /// No holder answers, and the one recorded no longer runs.
    Gone,
    /// Another holder answers at the terminal's socket.
    ServerReplaced,
    /// The holder runs another process of the terminal than the ref's.
    ProcessReplaced,
    /// The ref records no generation.
    Unnumbered,
}

impl std::fmt::Display for StaleReason {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Gone => "gone",
            Self::ServerReplaced => "server-replaced",
            Self::ProcessReplaced => "process-replaced",
            Self::Unnumbered => "unnumbered",
        })
    }
}

/// What a verb needs the terminal's process to be, and it isn't.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Needs {
    Running,
    Exited,
}

#[derive(Debug, thiserror::Error)]
pub enum RuntimeError {
    #[error("terminal {terminal_id}: {reason}")]
    Stale {
        terminal_id: TerminalId,
        reason: StaleReason,
    },
    /// No holder answers, and the recorded one isn't provably gone.
    #[error("terminal {terminal_id}: its holder can't be confirmed")]
    Unconfirmed {
        terminal_id: TerminalId,
        #[source]
        source: ConnectError,
    },
    /// The socket can't be read while the recorded holder may still run.
    #[error("terminal {terminal_id}: its holder can't be reached")]
    Unreachable {
        terminal_id: TerminalId,
        #[source]
        source: ConnectError,
    },
    /// Its holder shares no protocol with this build.
    #[error("terminal {terminal_id}: its holder (pid {holder_pid}) speaks {protocol:?} only")]
    Unservable {
        terminal_id: TerminalId,
        protocol: Option<Versions>,
        holder_pid: u64,
    },
    #[error("terminal {terminal_id}: its process isn't {needs:?}")]
    ProcessState {
        terminal_id: TerminalId,
        needs: Needs,
    },
    #[error("terminal {terminal_id}: its holder refused {}: {}", .refusal.request, .refusal.reason)]
    Refused {
        terminal_id: TerminalId,
        refusal: Box<HolderRefusal>,
    },
    #[error("terminal {terminal_id}: its holder didn't answer")]
    Unanswered {
        terminal_id: TerminalId,
        #[source]
        source: Option<Box<RequestError>>,
    },
    #[error("terminal {terminal_id}: no holder can be started: {why}")]
    NoBinary {
        terminal_id: TerminalId,
        why: String,
    },
    #[error("terminal {terminal_id}: its holder didn't start")]
    Start {
        terminal_id: TerminalId,
        #[source]
        source: StartError,
    },
    #[error("terminal {terminal_id}: its holder started but doesn't answer")]
    Unstarted {
        terminal_id: TerminalId,
        why: String,
    },
    #[error("terminal {terminal_id}: {why}")]
    Spec {
        terminal_id: TerminalId,
        why: String,
    },
    #[error(
        "terminal {terminal_id}: no holder can be started, as the caps of its scope are refused"
    )]
    Containment {
        terminal_id: TerminalId,
        #[source]
        source: CapsRefused,
    },
    /// The runtime is shutting down: no holder is started from now on.
    #[error("terminal {terminal_id}: no holder is started while the runtime shuts down")]
    ShuttingDown { terminal_id: TerminalId },
    #[error("the holders' directory can't be listed")]
    Unlistable(#[source] io::Error),
    #[error("the holders at {sockets:?} can't be read")]
    Unreadable { sockets: Vec<PathBuf> },
    #[error("terminal {terminal_id}: its foreground can't be read")]
    Foreground { terminal_id: TerminalId },
    /// A paste that typed nothing: the text may not be pasted, or the program wasn't reading it
    /// as text, as `PasteRefused` says. The reason never quotes the text.
    #[error("{reason}")]
    PasteRefused {
        terminal_id: TerminalId,
        reason: String,
    },
    /// Its holder predates `what`, which was asked of it; restarting the terminal starts it on one
    /// that has it.
    #[error("terminal {terminal_id} runs on a holder that predates {what}: restart it to use them")]
    Predates {
        terminal_id: TerminalId,
        what: &'static str,
    },
    /// Its screen can't be read just now, as when its holder has lost it; asking again may work
    /// (`ScreenUnreadable`).
    #[error("terminal {terminal_id}'s screen can't be read: {reason}")]
    ScreenUnreadable {
        terminal_id: TerminalId,
        reason: String,
    },
    #[error("terminal {terminal_id}: its stream didn't attach")]
    Stream {
        terminal_id: TerminalId,
        #[source]
        source: Box<StreamError>,
    },
}

/// What saying `hello` at a socket found.
#[derive(Debug)]
enum Reached {
    Holder(Box<Answered>),
    Not(Unreached),
}

/// A holder `found_holders` found: its entry, and the connection and events it was found on.
struct Listed {
    entry: InventoryEntry,
    client: HolderClient,
    events: HolderEvents,
}

/// A holder that answered, on the connection kept open for a caller that watches it.
#[derive(Debug)]
struct Answered {
    client: HolderClient,
    events: HolderEvents,
    stats: Option<Stats>,
}

/// Why no holder this build speaks to answered at a socket.
#[derive(Debug)]
pub(crate) enum Unreached {
    /// No holder listens there: no file, or one a holder that died left behind.
    None { stale: bool, source: ConnectError },
    /// Something may listen there, but couldn't be read: refused access, or no answer in time.
    Unreadable { source: ConnectError },
    /// A holder answers there that shares no protocol with this build: it runs, and can't be
    /// spoken to, so it is never called gone.
    Outdated { protocol: Option<Versions> },
}

impl From<ConnectError> for Unreached {
    fn from(source: ConnectError) -> Self {
        match &source {
            ConnectError::Hello { source: why, .. } => match why.as_ref() {
                RequestError::Refused(refusal) if refusal.code == ErrorCode::NoSharedVersion => {
                    Self::Outdated {
                        protocol: refusal.protocol.clone(),
                    }
                }
                _ => Self::Unreadable { source },
            },
            ConnectError::Connect { source: io, .. } => match io.kind() {
                io::ErrorKind::NotFound => Self::None {
                    stale: false,
                    source,
                },
                io::ErrorKind::ConnectionRefused => Self::None {
                    stale: true,
                    source,
                },
                _ => Self::Unreadable { source },
            },
            ConnectError::Timeout { .. } => Self::Unreadable { source },
        }
    }
}

/// Connects to `socket`, a second time if the holder hung up on `hello`: a closing holder removes
/// its socket before it exits, and its exit hangs up on a connection it never accepted, so the
/// second finds no holder, where a holder still running answers it or hangs up again.
async fn hello_at(
    socket: &Path,
    options: &ClientOptions,
) -> Result<(HolderClient, HolderEvents), ConnectError> {
    match connect(socket, options).await {
        Err(ConnectError::Hello { source, .. })
            if matches!(*source, RequestError::Disconnected(_)) =>
        {
            connect(socket, options).await
        }
        reached => reached,
    }
}

/// Says `hello` at `socket`, and asks for `stats` too `with_stats`, bounded by `bound`.
async fn reach(
    socket: PathBuf,
    options: ClientOptions,
    with_stats: bool,
    bound: Duration,
) -> (PathBuf, Reached) {
    let reached = match hello_at(&socket, &options).await {
        Ok((client, events)) => {
            // A holder that won't say still answered: it is listed, without its memory.
            let stats = if with_stats {
                tokio::time::timeout(bound, client.stats())
                    .await
                    .ok()
                    .and_then(Result::ok)
            } else {
                None
            };
            Reached::Holder(Box::new(Answered {
                client,
                events,
                stats,
            }))
        }
        Err(e) => Reached::Not(e.into()),
    };
    (socket, reached)
}

/// Removes the socket at `socket` of a holder shown gone, only while its terminal's lock is free
/// (`sockets::remove_dead`), and says what came of it.
fn remove_dead(socket: &Path) {
    match crate::sockets::remove_dead(socket) {
        Ok(DeadSocket::Removed) => {
            tracing::debug!(socket = %socket.display(), "removed a dead holder's socket");
        }
        Ok(DeadSocket::Absent) => {}
        Ok(kept @ (DeadSocket::NotASocket | DeadSocket::Kept(_))) => {
            tracing::debug!(socket = %socket.display(), ?kept, "a dead holder's socket stays");
        }
        Err(error) => {
            tracing::warn!(socket = %socket.display(), %error, "a stale holder socket stays");
        }
    }
}

/// What a doubted read of a refused socket came to, each logged once for each socket.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Doubted {
    /// It was passed over as gone, on a doubted `Unheld`.
    Gone,
    /// It wasn't taken for unstarted, its lock file missing.
    #[cfg(target_os = "macos")]
    Unproven,
}

/// Why no holder was shown listening at a terminal's socket.
enum Unproven {
    /// One may listen there: what would show it couldn't be read, or named no candidate.
    Unread(String),
    /// What would show it was read, and showed no candidate holding a socket listening there;
    /// with why that may be wrong, where the read couldn't see all it needed to.
    Unheld { why: String, doubt: Option<String> },
}

/// The terminal whose holder binds `socket`, by its name.
fn terminal_at(socket: &Path) -> Option<TerminalId> {
    let name = socket.file_name()?.to_str()?.strip_suffix(".sock")?;
    TerminalId::parse(name)
}

/// What a request's refusal means to the terminal's process.
fn refusal(terminal_id: &TerminalId, error: RequestError) -> RuntimeError {
    let terminal_id = terminal_id.clone();
    match error {
        RequestError::Refused(refusal) => match refusal.raw_code.as_str() {
            "exited" => RuntimeError::ProcessState {
                terminal_id,
                needs: Needs::Running,
            },
            "running" => RuntimeError::ProcessState {
                terminal_id,
                needs: Needs::Exited,
            },
            _ if refusal.code == ErrorCode::StaleGeneration => RuntimeError::Stale {
                terminal_id,
                reason: StaleReason::ProcessReplaced,
            },
            _ => RuntimeError::Refused {
                terminal_id,
                refusal: Box::new(refusal),
            },
        },
        other => RuntimeError::Unanswered {
            terminal_id,
            source: Some(Box::new(other)),
        },
    }
}

/// The holder protocol version that added `paste`, the gated paste (`holderHasPaste` in
/// packages/protocol).
const PASTE_VERSION: &str = "1.3";

/// The holder protocol version that added `screen`, the read of a screen as text
/// (`holderHasScreen` in packages/protocol).
const SCREEN_VERSION: &str = "1.4";

/// The holder protocol version that added a `signal`'s generation, which the holder checks in
/// the turn it signals.
const NUMBERED_SIGNAL_VERSION: &str = "1.5";

/// The version since which a holder answers its programs in the palette it is given.
const PALETTE_VERSION: &str = "1.9";

/// Whether a holder that agreed `agreed` speaks `since` or later in its major.
fn speaks(agreed: &str, since: &str) -> bool {
    negotiate(&[agreed], &[since])
        .map(|v| v.to_string())
        .as_deref()
        == Some(since)
}

/// Why `text` may not be pasted, or `None` when it may, in TypeScript's words: a control character
/// is a key, not text, and text that may arrive as keys, unmarked, must be printable ASCII as well.
/// A byte of 0x80 or more is a meta key to a line editor reading 8-bit input.
fn paste_text_refusal(text: &str, brackets: bool) -> Option<&'static str> {
    if text
        .chars()
        .any(|c| c < ' ' || ('\u{7f}'..='\u{9f}').contains(&c))
    {
        return Some("refusing to paste a control character");
    }
    if !brackets && !text.bytes().all(|b| (0x20..=0x7e).contains(&b)) {
        return Some("refusing to paste text beyond printable ASCII that may arrive as keys");
    }
    None
}

/// Text no two scopes of this process share, from the kernel's randomness where it gives some.
fn unit_random() -> String {
    use std::io::Read as _;
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let mut bytes = [0_u8; 8];
    let read = std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut bytes));
    if read.is_ok() {
        return format!("{:016x}", u64::from_ne_bytes(bytes));
    }
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    format!(
        "{}-{nanos}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    )
}

/// Says what the containment probe found, once.
fn log_containment(found: &Result<Containment, CapsRefused>) {
    match found {
        Ok(Containment::Scoped(scoped)) if scoped.oom_policy => {
            tracing::info!(caps = ?scoped.caps, "each terminal starts in a scope of its own");
        }
        Ok(Containment::Scoped(scoped)) => tracing::warn!(
            systemd = scoped.systemd,
            "each terminal starts in a scope of its own, but systemd before 253 takes no \
             OOMPolicy=continue: a terminal past its cap loses its holder too"
        ),
        Ok(Containment::Uncontained { why }) => tracing::warn!(
            why = %why,
            "terminals start uncontained: one can take all of the machine's memory"
        ),
        Err(refused) => tracing::error!(error = %refused, "no terminal can be started"),
    }
}

/// The mark of the process at the pid the holder that said hello on `client` named: `host` reads
/// it there, as a `bazhen-holder` that started when the holder said, and then the holder answers
/// on `client` within `bound`. The pid is the holder's own word: the answer after the read shows
/// that the holder at that pid, if the pid is its own, still ran as it was read, so the pid wasn't
/// free for another process to take; it doesn't show the pid is the peer's. A holder in another
/// pid namespace could name a pid that is another holder's here, and get its mark, as with none
/// it could pass by that holder's start. `None` when any of that fails, and the holder is then
/// checked by its start alone.
async fn proven_mark(host: &dyn Host, client: &HolderClient, bound: Duration) -> Option<u64> {
    let hello = client.hello();
    let holder = HolderProcess {
        pid: os_pid(hello.holder_pid)?,
        start: hello.holder_start.get(),
        mark: None,
    };
    let mark = host.mark(holder)?;
    tokio::time::timeout(bound, client.stats())
        .await
        .ok()?
        .ok()?;
    Some(mark)
}

/// Whether `hello` came from the holder this runtime started as `holder`.
fn is_started(hello: &HelloReply, holder: HolderProcess) -> bool {
    os_pid(hello.holder_pid) == Some(holder.pid)
        && hello.holder_start.get().abs_diff(holder.start) <= START_SKEW_S
}

/// What a create needs from its start on, in a task of the runtime's own.
/// The holder each create started that never answered, by its terminal.
type Unanswered = Mutex<HashMap<TerminalId, HolderProcess>>;

/// The sockets a listing found and couldn't list: those it couldn't read, those whose holder
/// speaks no protocol this build does, and, on macOS, those that refused the connection
/// (`Listing::refused`).
#[derive(Debug, Default)]
struct Unlisted {
    unreadable: Vec<PathBuf>,
    unservable: Vec<PathBuf>,
    refused: Vec<PathBuf>,
}

struct Starting {
    host: Arc<dyn Host>,
    watches: Arc<Watches>,
    unanswered: Arc<Unanswered>,
    hello: Duration,
    request: Duration,
}

impl Starting {
    /// Options for a connection to a holder just started, which shutdown doesn't end: once a
    /// holder runs, it is answered and watched, or told to close, either bounded by its deadline.
    fn client_options(&self) -> ClientOptions {
        ClientOptions {
            writer: false,
            connect: self.hello,
            ..ClientOptions::default()
        }
    }

    async fn start(
        self,
        terminal_id: TerminalId,
        socket: PathBuf,
        options: StartHolderOptions,
    ) -> Result<HolderRef, RuntimeError> {
        // Asked here, in the tracker's task: a shutdown that cancelled after this had not yet
        // closed the tracker as the task was spawned, so it waits for whatever this starts.
        if self.watches.token.is_cancelled() {
            return Err(RuntimeError::ShuttingDown { terminal_id });
        }
        let started = self
            .host
            .start(options)
            .await
            .map_err(|source| RuntimeError::Start {
                terminal_id: terminal_id.clone(),
                source,
            })?;
        if let Some(handle) = started.handle {
            self.watches.reap(handle);
        }
        let (_, reached) = reach(socket.clone(), self.client_options(), false, self.request).await;
        let why = match reached {
            Reached::Holder(answered) if is_started(answered.client.hello(), started.holder) => {
                let Answered { client, events, .. } = *answered;
                let terminal = HolderRef {
                    terminal_id,
                    locator: HolderLocator::of(socket, client.hello(), started.holder.mark),
                };
                self.watches.adopt(terminal.clone(), client, events);
                return Ok(terminal);
            }
            Reached::Holder(answered) => {
                // Another holder answers: not ours to close.
                let pid = answered.client.hello().holder_pid.get();
                return Err(RuntimeError::Unstarted {
                    terminal_id,
                    why: format!("pid {pid} answers at its socket"),
                });
            }
            Reached::Not(Unreached::Outdated { protocol }) => format!("it speaks {protocol:?}"),
            Reached::Not(Unreached::None { source, .. } | Unreached::Unreadable { source }) => {
                source.to_string()
            }
        };
        self.unanswered
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(terminal_id.clone(), started.holder);
        self.close_unanswered(socket, started.holder);
        Err(RuntimeError::Unstarted { terminal_id, why })
    }

    /// Best effort, in a task of its own: the holder started as `holder`, should it answer
    /// later, is told to close, rather than left with no record. Spawned from the create's own
    /// task, so the tracker holds one or the other throughout, and shutdown waits for it.
    fn close_unanswered(&self, socket: PathBuf, holder: HolderProcess) {
        let options = self.client_options();
        let bound = self.request;
        self.watches.tasks.spawn(async move {
            if let Ok((client, events)) = connect(&socket, &options).await {
                drop(events);
                // Another holder answers there now: not ours to close.
                if is_started(client.hello(), holder) {
                    // It won't close: there is nothing more to do from here.
                    let _ = tokio::time::timeout(bound, client.close()).await;
                }
                client.end();
            }
        });
    }
}

/// What new terminals start from: a shell's login files haven't run yet, an agent's have.
#[derive(Clone, Default)]
struct Envs {
    agents: BTreeMap<String, String>,
    shells: BTreeMap<String, String>,
}

/// By name alone: a value may be a secret of the user's.
impl std::fmt::Debug for Envs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Envs")
            .field("agents", &self.agents.keys().collect::<Vec<_>>())
            .field("shells", &self.shells.keys().collect::<Vec<_>>())
            .finish()
    }
}

/// Runs each terminal in a `bazhen-holder` of its own. Share it in an `Arc`; `shutdown` ends its
/// watches and connections.
#[derive(Debug)]
pub struct HolderRuntime {
    options: RuntimeOptions,
    env: Mutex<Envs>,
    host: Arc<dyn Host>,
    /// Whether this machine can contain terminals, probed at the first start that needs it.
    containment: OnceCell<Result<Containment, CapsRefused>>,
    /// The sockets reported unreadable, each reported again only once it has been readable.
    unreadable: Mutex<HashSet<PathBuf>>,
    /// The refused sockets read with a doubt, each logged only once for each `Doubted`.
    doubted: Mutex<HashSet<(PathBuf, Doubted)>>,
    /// The holder each create started that never answered, by its terminal, until it is seen
    /// ended: while it runs, it may yet bind its socket.
    unanswered: Arc<Unanswered>,
    watches: Arc<Watches>,
    /// Each terminal's control connection, shared by its streams.
    controls: Arc<Controls>,
}

/// Forgets a terminal's control connection once dropped, as a close ends.
struct Forgetting<'a> {
    controls: &'a Controls,
    terminal_id: &'a TerminalId,
}

impl Drop for Forgetting<'_> {
    fn drop(&mut self) {
        self.controls.forget(self.terminal_id);
    }
}

impl HolderRuntime {
    pub fn new(options: RuntimeOptions) -> Self {
        Self::with_host(options, Arc::new(System))
    }

    pub(crate) fn with_host(mut options: RuntimeOptions, host: Arc<dyn Host>) -> Self {
        let env = Envs {
            agents: std::mem::take(&mut options.env),
            shells: std::mem::take(&mut options.shell_env),
        };
        let runs = Arc::clone(&host);
        let watches = Watches::new(
            options.hello,
            Running::new(move |holder| runs.may_run(holder)),
        );
        #[cfg(target_os = "macos")]
        let watches = {
            let names = Arc::clone(&host);
            watches.naming(Naming::new(move |socket, candidates| {
                names.listener(socket, candidates)
            }))
        };
        let watches = Arc::new(watches);
        Self {
            options,
            env: Mutex::new(env),
            host,
            containment: OnceCell::new(),
            unreadable: Mutex::new(HashSet::new()),
            doubted: Mutex::new(HashSet::new()),
            unanswered: Arc::default(),
            watches,
            controls: Arc::default(),
        }
    }

    /// The environments every agent and every shell started from now on starts from.
    pub fn replace_env(&self, agents: BTreeMap<String, String>, shells: BTreeMap<String, String>) {
        *self.env.lock().unwrap_or_else(PoisonError::into_inner) = Envs { agents, shells };
    }

    /// What the watch tells from now on: every terminal found or created is watched, until it
    /// is closed or its holder lost. Subscribe before the first `inventory`, `create` or `watch`:
    /// what a watch tells as it opens, an exit its holder saw before and the title, is told once,
    /// and a receiver made after has missed it.
    pub fn events(&self) -> broadcast::Receiver<RuntimeEvent> {
        self.watches.subscribe()
    }

    /// What the first start that needed it found of this machine's containment, as `doctor`
    /// reports it; `None` before one has, or with no caps, when nothing is probed.
    pub fn containment(&self) -> Option<&Result<Containment, CapsRefused>> {
        self.containment.get()
    }

    /// Ends every watch and connection, and waits for them; holders run on.
    pub async fn shutdown(&self) {
        self.watches.shutdown().await;
    }

    fn client_options(&self) -> ClientOptions {
        self.watches.client_options(&self.watches.token)
    }

    fn socket_of(&self, terminal_id: &TerminalId) -> Result<PathBuf, RuntimeError> {
        let spec = |why: String| RuntimeError::Spec {
            terminal_id: terminal_id.clone(),
            why,
        };
        let id = bazhen_holder_proto::body::TerminalId::new(terminal_id.as_str())
            .map_err(|e| spec(e.to_string()))?;
        let socket = self.options.root.socket(&id);
        match holder_socket_refusal(&socket, self.options.root.path(), terminal_id.as_str()) {
            Some(why) => Err(spec(why)),
            None => Ok(socket),
        }
    }

    async fn bounded<T>(
        &self,
        terminal_id: &TerminalId,
        answer: Answer<T>,
    ) -> Result<T, RuntimeError> {
        match tokio::time::timeout(self.options.request, answer).await {
            Ok(answered) => answered.map_err(|e| refusal(terminal_id, e)),
            Err(_) => Err(RuntimeError::Unanswered {
                terminal_id: terminal_id.clone(),
                source: None,
            }),
        }
    }

    /// Whether the holder a create started for `terminal_id` that never answered may still run.
    /// One seen ended is forgotten.
    fn unanswered_runs(&self, terminal_id: &TerminalId) -> bool {
        let mut unanswered = self
            .unanswered
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let Some(holder) = unanswered.get(terminal_id).copied() else {
            return false;
        };
        if self.host.may_run(holder) {
            return true;
        }
        unanswered.remove(terminal_id);
        false
    }

    /// Whether the recorded holder may still own its pid.
    fn recorded_runs(&self, terminal: &HolderRef) -> bool {
        terminal
            .holder()
            .is_some_and(|holder| self.host.may_run(holder))
    }

    /// A connection to the holder `terminal` was made on, past `hello`; its events are dropped,
    /// as no verb waits on one but `respawn`, which keeps them.
    async fn holder_of(
        &self,
        terminal: &HolderRef,
    ) -> Result<(HolderClient, HolderEvents), RuntimeError> {
        let terminal_id = &terminal.terminal_id;
        let socket = self.socket_of(terminal_id)?;
        let (client, events) = match connect(&socket, &self.client_options()).await {
            Ok(connected) => connected,
            Err(e) => {
                return Err(match Unreached::from(e) {
                    Unreached::None { .. } if self.gone(terminal).await => RuntimeError::Stale {
                        terminal_id: terminal_id.clone(),
                        reason: StaleReason::Gone,
                    },
                    Unreached::Outdated { protocol } => RuntimeError::Unservable {
                        terminal_id: terminal_id.clone(),
                        protocol,
                        holder_pid: terminal.locator.holder_pid.get(),
                    },
                    Unreached::Unreadable { source } if self.recorded_runs(terminal) => {
                        RuntimeError::Unreachable {
                            terminal_id: terminal_id.clone(),
                            source,
                        }
                    }
                    Unreached::None { source, .. } | Unreached::Unreadable { source } => {
                        RuntimeError::Unconfirmed {
                            terminal_id: terminal_id.clone(),
                            source,
                        }
                    }
                });
            }
        };
        let hello = client.hello();
        if hello.terminal_id.as_str() != terminal_id.as_str()
            || !terminal.locator.is_holder_of(hello)
        {
            return Err(RuntimeError::Stale {
                terminal_id: terminal_id.clone(),
                reason: StaleReason::ServerReplaced,
            });
        }
        Ok((client, events))
    }

    /// `holder_of`, then the process `terminal` recorded: the same generation and child.
    async fn process_of(
        &self,
        terminal: &HolderRef,
    ) -> Result<(HolderClient, HolderEvents), RuntimeError> {
        let (client, events) = self.holder_of(terminal).await?;
        let hello = client.hello();
        let stale = |reason| RuntimeError::Stale {
            terminal_id: terminal.terminal_id.clone(),
            reason,
        };
        let locator = &terminal.locator;
        match locator.generation {
            None => Err(stale(StaleReason::Unnumbered)),
            Some(generation)
                if generation != hello.generation
                    || locator.child_pid != hello.child_pid
                    || locator.child_start != hello.child_start =>
            {
                Err(stale(StaleReason::ProcessReplaced))
            }
            Some(_) => Ok((client, events)),
        }
    }

    /// `process_of`, refusing a process that isn't as `needs` says.
    async fn process_that(
        &self,
        terminal: &HolderRef,
        needs: Needs,
    ) -> Result<(HolderClient, HolderEvents), RuntimeError> {
        let (client, events) = self.process_of(terminal).await?;
        let exited = client.hello().exit.is_some();
        if exited == (needs == Needs::Running) {
            return Err(RuntimeError::ProcessState {
                terminal_id: terminal.terminal_id.clone(),
                needs,
            });
        }
        Ok((client, events))
    }

    /// What the holder runs: the runtime's environment, for a shell the shells', then the
    /// terminal's own variables.
    fn process_spec(
        &self,
        terminal_id: &TerminalId,
        launch: &ProcessLaunch,
        shell: bool,
    ) -> Result<ProcessSpec, RuntimeError> {
        let spec = |why: String| RuntimeError::Spec {
            terminal_id: terminal_id.clone(),
            why,
        };
        let mut env = {
            let envs = self.env.lock().unwrap_or_else(PoisonError::into_inner);
            let from = if shell { &envs.shells } else { &envs.agents };
            from.clone()
        };
        env.extend(launch.env.clone());
        env.insert("TERM".to_owned(), "xterm-256color".to_owned());
        let colorterm = launch
            .env
            .get("COLORTERM")
            .map_or(DEFAULT_COLORTERM, String::as_str);
        env.insert("COLORTERM".to_owned(), colorterm.to_owned());
        Ok(ProcessSpec {
            argv: Argv::new(launch.argv.clone()).map_err(|e| spec(e.to_string()))?,
            cwd: NonEmpty::new(launch.cwd.clone()).map_err(|e| spec(e.to_string()))?,
            env: Env::new(env).map_err(|e| spec(e.to_string()))?,
            generation: launch.generation,
            theme: launch.theme,
            palette: launch.palette,
        })
    }

    /// The scope a new terminal's holder starts in: none without caps, or where terminals can't
    /// be contained.
    async fn scope(&self, terminal_id: &TerminalId) -> Result<Option<ScopeLaunch>, RuntimeError> {
        let Some(caps) = &self.options.caps else {
            return Ok(None);
        };
        let found = self
            .containment
            .get_or_init(|| async {
                let found = self.host.probe(caps.clone()).await;
                log_containment(&found);
                found
            })
            .await;
        match found {
            Ok(Containment::Scoped(scoped)) => Ok(Some(terminal_scope(
                scoped,
                terminal_id.as_str(),
                &unit_random(),
            ))),
            Ok(Containment::Uncontained { .. }) => Ok(None),
            Err(refused) => Err(RuntimeError::Containment {
                terminal_id: terminal_id.clone(),
                source: refused.clone(),
            }),
        }
    }

    /// Starts a holder for a new terminal, contained where terminals can be, and watches it.
    /// From the start on, it runs in a task of the runtime's own, so a caller that stops waiting,
    /// as a request whose client hung up does, leaves no holder started and never answered or
    /// told to close; shutdown waits for it.
    ///
    /// # Errors
    ///
    /// Once the runtime is shutting down, with no binary, a spec no holder takes, a start that
    /// fails, or a holder that started but doesn't answer, which is told to close should it
    /// answer later.
    pub async fn create(&self, spec: TerminalSpec) -> Result<HolderRef, RuntimeError> {
        let terminal_id = spec.terminal_id.clone();
        let Some(binary) = self.options.binary.clone() else {
            let why = self
                .options
                .unavailable
                .clone()
                .unwrap_or_else(|| "no bazhen-holder is installed".to_owned());
            return Err(RuntimeError::NoBinary { terminal_id, why });
        };
        let socket = self.socket_of(&terminal_id)?;
        let process = self.process_spec(
            &terminal_id,
            &spec.process,
            matches!(spec.tags, TerminalTags::Shell { .. }),
        )?;
        let invalid = |why: String| RuntimeError::Spec {
            terminal_id: terminal_id.clone(),
            why,
        };
        let holder_spec = SpawnSpec {
            argv: process.argv,
            cwd: process.cwd,
            env: process.env,
            generation: process.generation,
            theme: process.theme,
            palette: process.palette,
            protocol: Versions::spoken(),
            terminal_id: bazhen_holder_proto::body::TerminalId::new(terminal_id.as_str())
                .map_err(|e| invalid(e.to_string()))?,
            socket: NonEmpty::new(socket.to_string_lossy().into_owned())
                .map_err(|e| invalid(e.to_string()))?,
            tags: encode_tags(&spec.tags).map_err(|e| invalid(e.to_string()))?,
            size: spec.size,
            history_lines: spec.history_lines,
            containment: None,
        };
        let mut options =
            StartHolderOptions::new(binary, self.options.root.path().to_path_buf(), holder_spec);
        options.scope = self.scope(&terminal_id).await?;
        let starting = Starting {
            host: Arc::clone(&self.host),
            watches: Arc::clone(&self.watches),
            unanswered: Arc::clone(&self.unanswered),
            hello: self.options.hello,
            request: self.options.request,
        };
        let id = terminal_id.clone();
        self.watches
            .tasks
            .spawn(starting.start(id, socket, options))
            .await
            .unwrap_or_else(|ended| {
                Err(RuntimeError::Unstarted {
                    terminal_id,
                    why: format!("its start {}", how_it_ended(&ended)),
                })
            })
    }

    /// `hello` to every socket in the holders' directory, and `stats` too `with_stats`, at once.
    async fn reach_all(&self, with_stats: bool) -> Result<Vec<(PathBuf, Reached)>, RuntimeError> {
        let dir = self.options.root.holders_dir();
        let names = match std::fs::read_dir(&dir) {
            Ok(names) => names,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(RuntimeError::Unlistable(e)),
        };
        let mut reaching = JoinSet::new();
        for name in names {
            let path = name.map_err(RuntimeError::Unlistable)?.path();
            if path.extension() == Some(OsStr::new("sock")) {
                reaching.spawn(reach(
                    path,
                    self.client_options(),
                    with_stats,
                    self.options.request,
                ));
            }
        }
        let mut all = Vec::new();
        while let Some(done) = reaching.join_next().await {
            // A reach that panicked read nothing, as one that couldn't be read.
            if let Ok(reached) = done {
                all.push(reached);
            }
        }
        all.sort_by(|a, b| a.0.cmp(&b.0));
        Ok(all)
    }

    /// Reports `socket` unreadable, once until it reads again.
    fn report_unreadable(&self, socket: &Path, why: &dyn std::fmt::Display) {
        let mut unreadable = self
            .unreadable
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if unreadable.insert(socket.to_path_buf()) {
            tracing::warn!(socket = %socket.display(), why = %why, "a holder can't be read");
        }
    }

    /// The entries `inventory` reads, and the sockets that couldn't be read. Each holder found is
    /// watched. A holder is listed by what it says, as the TypeScript runtime listed it, whether
    /// or not the kernel vouches for its pid: one in another pid namespace names a pid this one
    /// can't read, and refusing it would refuse every inventory for as long as it runs.
    async fn listed(&self) -> Result<(Vec<InventoryEntry>, Unlisted), RuntimeError> {
        let (found, unlisted) = self.found_holders().await?;
        let entries = self.adopt_listed(found);
        Ok((entries, unlisted))
    }

    /// Each holder `listed` finds, with the connection that found it and its events, none of them
    /// watched yet, and the sockets that couldn't be read or spoken to.
    async fn found_holders(&self) -> Result<(Vec<Listed>, Unlisted), RuntimeError> {
        let all = self.reach_all(false).await?;
        {
            let listed: HashSet<&PathBuf> = all.iter().map(|(socket, _)| socket).collect();
            self.unreadable
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .retain(|socket| listed.contains(socket));
        }
        let mut entries = Vec::new();
        let mut unlisted = Unlisted::default();
        for (socket, reached) in all {
            let (client, events) = match reached {
                Reached::Holder(answered) => (answered.client, answered.events),
                Reached::Not(Unreached::Unreadable { source }) => {
                    self.report_unreadable(&socket, &source);
                    unlisted.unreadable.push(socket);
                    continue;
                }
                Reached::Not(unreached) => {
                    self.unreadable
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .remove(&socket);
                    match unreached {
                        Unreached::Outdated { .. } => unlisted.unservable.push(socket),
                        #[cfg(target_os = "macos")]
                        Unreached::None { stale: true, .. } => unlisted.refused.push(socket),
                        _ => {}
                    }
                    continue;
                }
            };
            let hello = client.hello();
            self.unreadable
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .remove(&socket);
            if let Some(entry) = self.entry(&socket, hello) {
                entries.push(Listed {
                    entry,
                    client,
                    events,
                });
            }
        }
        let marks = join_all(
            entries
                .iter()
                .map(|listed| proven_mark(&*self.host, &listed.client, self.mark_answer())),
        )
        .await;
        for (listed, mark) in entries.iter_mut().zip(marks) {
            listed.entry.terminal.locator.holder_mark = mark;
        }
        Ok((entries, unlisted))
    }

    /// Watches each holder found, on the connection that found it, and gives their entries.
    fn adopt_listed(&self, found: Vec<Listed>) -> Vec<InventoryEntry> {
        found
            .into_iter()
            .map(|listed| {
                self.watches
                    .adopt(listed.entry.terminal.clone(), listed.client, listed.events);
                listed.entry
            })
            .collect()
    }

    /// A holder answers at its own terminal's socket only, with tags this runtime wrote;
    /// anything else isn't one of ours.
    fn entry(&self, socket: &Path, hello: &HelloReply) -> Option<InventoryEntry> {
        let tags = decode_tags(&hello.tags)?;
        let terminal_id = TerminalId::parse(hello.terminal_id.as_str())?;
        if terminal_at(socket).as_ref() != Some(&terminal_id)
            || self.socket_of(&terminal_id).ok()? != socket
        {
            return None;
        }
        Some(InventoryEntry {
            terminal: HolderRef {
                terminal_id,
                locator: HolderLocator::of(socket.to_path_buf(), hello, None),
            },
            tags,
            exit: hello.exit.clone(),
        })
    }

    /// Every terminal a holder answers for, each watched from now on.
    ///
    /// # Errors
    ///
    /// When the holders can't be listed, or any can't be read: a reader that concludes from what
    /// is missing must not take a holder it couldn't read for one that isn't there. The others
    /// are watched all the same.
    pub async fn inventory(&self) -> Result<Vec<InventoryEntry>, RuntimeError> {
        let (entries, unlisted) = self.listed().await?;
        if unlisted.unreadable.is_empty() {
            Ok(entries)
        } else {
            Err(RuntimeError::Unreadable {
                sockets: unlisted.unreadable,
            })
        }
    }

    /// Every terminal a holder answers for, each watched from now on, with the terminals whose
    /// holders couldn't be read or spoken to named rather than failing the rest: for a reader that
    /// concludes on each terminal by what was read of that terminal alone.
    ///
    /// # Errors
    ///
    /// When the holders can't be listed.
    pub async fn listing(&self) -> Result<Listing, RuntimeError> {
        let (entries, unlisted) = self.listed().await?;
        let terminals = |sockets: Vec<PathBuf>| {
            sockets
                .iter()
                .filter_map(|socket| terminal_at(socket))
                .collect()
        };
        Ok(Listing {
            entries,
            unreadable: terminals(unlisted.unreadable),
            unservable: terminals(unlisted.unservable),
            refused: terminals(unlisted.refused),
        })
    }

    /// Ends the holder at `terminal_id`'s socket that this build can't speak to, as one that has
    /// hung or speaks no shared protocol, by SIGKILL. It is sent only to a holder shown listening
    /// at that socket in this runtime's root, and only when that is the holder `recorded` names,
    /// or the one this runtime's create started there and never heard from, and host-guard shows
    /// it still is that holder, by its name, start and mark. A holder that answers is left to a
    /// close.
    ///
    /// The listener is named without connecting (`Host::listener`). A hung holder's accept queue
    /// fills with the connections made to it, after which macOS refuses every connect, as it does
    /// where nothing listens; so there a refused connect is gone only once no candidate is shown
    /// holding the socket.
    ///
    /// # Errors
    ///
    /// When `terminal_id` names no socket this runtime would bind.
    pub async fn end_unanswering(
        &self,
        terminal_id: &TerminalId,
        recorded: Option<&HolderRef>,
    ) -> Result<Unanswering, RuntimeError> {
        let socket = self.socket_of(terminal_id)?;
        let refused = match reach(
            socket.clone(),
            self.client_options(),
            false,
            self.options.request,
        )
        .await
        {
            (_, Reached::Holder(answered)) => {
                answered.client.end();
                return Ok(Unanswering::Answers);
            }
            #[cfg(target_os = "macos")]
            (_, Reached::Not(Unreached::None { stale: true, .. })) => true,
            (_, Reached::Not(Unreached::None { .. })) => return Ok(Unanswering::Gone),
            (_, Reached::Not(Unreached::Unreadable { .. } | Unreached::Outdated { .. })) => false,
        };
        let started = self
            .unanswered
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(terminal_id)
            .copied();
        let candidates: Vec<HolderProcess> = recorded
            .and_then(HolderRef::holder)
            .into_iter()
            .chain(started)
            .collect();
        let holder = match self.proven_holder(&socket, &candidates).await {
            Ok(holder) => holder,
            Err(Unproven::Unheld { doubt, .. }) if refused => {
                match doubt {
                    Some(doubt) => self.doubted_once(&socket, &doubt, Doubted::Gone),
                    None if !candidates.iter().any(|holder| self.host.may_run(*holder)) => {
                        remove_dead(&socket);
                    }
                    None => {}
                }
                return Ok(Unanswering::Gone);
            }
            Err(Unproven::Unread(why) | Unproven::Unheld { why, .. }) => {
                return Ok(Unanswering::Left(why));
            }
        };
        Ok(match self.host.kill(holder) {
            Ok(true) => {
                self.unanswered
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .remove(terminal_id);
                Unanswering::Ended(holder)
            }
            Ok(false) => Unanswering::Left(format!(
                "pid {} isn't the holder recorded for it: its name, start or mark differ",
                holder.pid.as_raw_pid()
            )),
            Err(err) => Unanswering::Left(format!(
                "pid {} couldn't be sent SIGKILL: {err}",
                holder.pid.as_raw_pid()
            )),
        })
    }

    /// The one of `candidates` the kernel shows listening at `socket`; why not, where it shows
    /// none. It is named without connecting (`Host::listener`), so a holder whose queue is full is
    /// named too; only where that can't be asked at all is the socket connected to.
    async fn proven_holder(
        &self,
        socket: &Path,
        candidates: &[HolderProcess],
    ) -> Result<HolderProcess, Unproven> {
        let named = match self
            .named(socket, candidates)
            .await
            .map_err(Unproven::Unread)?
        {
            Ok(Named {
                listener: Listener::Held(pid),
                ..
            }) => {
                tracing::debug!(
                    socket = %socket.display(),
                    pid = pid.as_raw_pid(),
                    "the kernel names the listener"
                );
                pid
            }
            Ok(Named {
                listener: Listener::Unheld,
                doubt,
            }) => {
                return Err(Unproven::Unheld {
                    why: UNHELD.to_owned(),
                    doubt,
                });
            }
            Ok(Named {
                listener: Listener::Unlisted,
                ..
            }) => {
                return Err(Unproven::Unread(UNLISTED.to_owned()));
            }
            Err(Unnamed::Failed(why)) => {
                return Err(Unproven::Unread(format!(
                    "what listens at its socket can't be named: {why}"
                )));
            }
            #[cfg(target_os = "linux")]
            Err(Unnamed::Unavailable(why)) => {
                let pid = self.listener_at(socket).await.map_err(Unproven::Unread)?;
                tracing::debug!(
                    socket = %socket.display(),
                    pid = pid.as_raw_pid(),
                    %why,
                    "a connection names the listener"
                );
                pid
            }
        };
        if named.as_raw_pid() <= 1 {
            return Err(Unproven::Unread(format!(
                "pid {} listens at its socket",
                named.as_raw_pid()
            )));
        }
        candidates
            .iter()
            .copied()
            .find(|holder| holder.pid == named)
            .ok_or_else(|| {
                Unproven::Unread(format!(
                    "pid {} listens at its socket, and no holder recorded or started for it has that pid",
                    named.as_raw_pid()
                ))
            })
    }

    /// What `Host::listener` names at `socket` among `candidates`, asked on a blocking thread; why
    /// it couldn't be asked, or named nothing within a request's bound.
    async fn named(
        &self,
        socket: &Path,
        candidates: &[HolderProcess],
    ) -> Result<Result<Named, Unnamed>, String> {
        let pids: Vec<rustix::process::Pid> = candidates.iter().map(|holder| holder.pid).collect();
        let host = Arc::clone(&self.host);
        let at = socket.to_owned();
        let asked = tokio::time::timeout(
            self.options.request,
            tokio::task::spawn_blocking(move || host.listener(&at, &pids)),
        )
        .await;
        match asked {
            Err(_) => Err("the kernel named no listener at its socket in time".to_owned()),
            Ok(Err(failed)) => Err(format!(
                "its listener couldn't be asked for: the ask {}",
                how_it_ended(&failed)
            )),
            Ok(Ok(named)) => Ok(named),
        }
    }

    /// Logs, the first time only for each socket and each `what`, a doubted read of a refused
    /// socket: passed over as gone on an `Unheld` that `doubt` says may be wrong, or not proven
    /// unstarted. Nothing is signalled or removed on one: it is safe, and would otherwise pass
    /// unseen at every sweep.
    fn doubted_once(&self, socket: &Path, doubt: &str, what: Doubted) {
        let first = self
            .doubted
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert((socket.to_owned(), what));
        if !first {
            return;
        }
        match what {
            Doubted::Gone => tracing::warn!(
                socket = %socket.display(),
                %doubt,
                "no holder is shown holding a socket that refuses connections, so it is passed \
                 over as gone, though that read can't be sure; its socket is left"
            ),
            #[cfg(target_os = "macos")]
            Doubted::Unproven => tracing::warn!(
                socket = %socket.display(),
                %doubt,
                "a socket that refuses connections isn't taken for unstarted, as its lock can't \
                 show that no holder serves it; its socket is left"
            ),
        }
    }

    /// The pid the kernel names as listening at `socket`, from a connection it accepts; why not,
    /// where it accepts none or names no process this one can see.
    #[cfg(target_os = "linux")]
    async fn listener_at(&self, socket: &Path) -> Result<rustix::process::Pid, String> {
        let connected = tokio::time::timeout(
            self.options.request,
            tokio::net::UnixStream::connect(socket),
        )
        .await;
        let stream = match connected {
            Ok(Ok(stream)) => stream,
            Ok(Err(e)) => return Err(format!("its socket can't be connected to: {e}")),
            Err(_) => return Err("its socket accepted no connection in time".to_owned()),
        };
        bazhen_pid::peer_pid(std::os::fd::AsFd::as_fd(&stream))
            .map_err(|e| format!("what listens at its socket can't be named: {e}"))
    }

    /// How long a found holder has to prove its mark: `MARK_ANSWER`, or a request's bound where
    /// that is shorter.
    fn mark_answer(&self) -> Duration {
        MARK_ANSWER.min(self.options.request)
    }

    /// Watches `terminal` from now on, unless its holder is watched already.
    ///
    /// # Errors
    ///
    /// As a verb's, when its holder isn't the one `terminal` records.
    pub async fn watch(&self, terminal: &HolderRef) -> Result<(), RuntimeError> {
        let (client, events) = self.holder_of(terminal).await?;
        // The socket the runtime would bind, not the caller's: its watch says hello again there.
        let socket = self.socket_of(&terminal.terminal_id)?;
        let mark = match terminal.locator.holder_mark {
            Some(mark) => Some(mark),
            None => proven_mark(&*self.host, &client, self.mark_answer()).await,
        };
        let found = HolderRef {
            terminal_id: terminal.terminal_id.clone(),
            locator: HolderLocator::of(socket, client.hello(), mark),
        };
        self.watches.adopt(found, client, events);
        Ok(())
    }

    /// No holder answers at the terminal's socket, and the one `terminal` recorded is no longer
    /// the process at its pid. One that can't be read, or still runs, is no proof.
    ///
    /// On macOS a socket that refuses connections may be a hung holder's whose accept queue is
    /// full, so it is gone only once `Host::listener` shows no holder recorded or started for it
    /// holding it, with no doubt of that.
    pub async fn gone(&self, terminal: &HolderRef) -> bool {
        let Ok(socket) = self.socket_of(&terminal.terminal_id) else {
            return false;
        };
        let (_, reached) = reach(
            socket.clone(),
            self.client_options(),
            false,
            self.options.request,
        )
        .await;
        match reached {
            #[cfg(target_os = "macos")]
            Reached::Not(Unreached::None { stale: true, .. }) => {
                !self.recorded_runs(terminal) && self.unheld(&socket, terminal).await
            }
            Reached::Not(Unreached::None { .. }) => !self.recorded_runs(terminal),
            _ => false,
        }
    }

    /// Whether `Host::listener` shows no holder recorded or started for `terminal` holding the
    /// socket at `socket`, with no doubt of that.
    #[cfg(target_os = "macos")]
    async fn unheld(&self, socket: &Path, terminal: &HolderRef) -> bool {
        let started = self
            .unanswered
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&terminal.terminal_id)
            .copied();
        let candidates: Vec<HolderProcess> = terminal.holder().into_iter().chain(started).collect();
        matches!(
            self.named(socket, &candidates).await,
            Ok(Ok(Named {
                listener: Listener::Unheld,
                doubt: None,
            }))
        )
    }

    /// Nothing answers at the socket `terminal_id`'s holder would bind, and twice the holder's
    /// hello deadline has passed since `since`, a moment after which nothing could start one for
    /// it: a holder started before then has bound its socket by now, or never will. A holder
    /// this runtime started for it that never answered must have ended too, as late as it may
    /// be. For a terminal whose start recorded nothing to prove gone by.
    pub async fn unstarted(&self, terminal_id: &TerminalId, since: Instant) -> bool {
        if since.elapsed() < self.options.hello.saturating_mul(2)
            || self.unanswered_runs(terminal_id)
        {
            return false;
        }
        let Ok(socket) = self.socket_of(terminal_id) else {
            return false;
        };
        let (_, reached) = reach(
            socket.clone(),
            self.client_options(),
            false,
            self.options.request,
        )
        .await;
        match reached {
            #[cfg(target_os = "macos")]
            Reached::Not(Unreached::None { stale: true, .. }) => self.lock_is_free(&socket),
            Reached::Not(Unreached::None { .. }) => true,
            _ => false,
        }
    }

    /// Whether no holder holds the lock of the terminal whose socket at `socket` refuses
    /// connections, which on macOS may be a hung holder's whose accept queue is full: one no
    /// holder is recorded for to ask the host about. A lock held, or no lock file, is no proof;
    /// no lock file is logged once.
    #[cfg(target_os = "macos")]
    fn lock_is_free(&self, socket: &Path) -> bool {
        match crate::sockets::while_lock_free(socket, || ()) {
            Ok(Ok(())) => true,
            Ok(Err(crate::sockets::Untaken::Held)) => false,
            Ok(Err(crate::sockets::Untaken::Missing)) => {
                self.doubted_once(socket, crate::host::NO_LOCK, Doubted::Unproven);
                false
            }
            Err(error) => {
                tracing::warn!(socket = %socket.display(), %error, "its lock can't be taken");
                false
            }
        }
    }

    /// A stream of the terminal, on a connection of its own, attached on its holder's snapshot:
    /// at the size its holder says. What it sends goes through the terminal's control connection,
    /// shared by its streams.
    ///
    /// # Errors
    ///
    /// As a verb's, or `Stream` when the attach fails, which closes the stream.
    pub async fn attach(&self, terminal: &HolderRef) -> Result<Attached, RuntimeError> {
        let control = self.acquire(terminal)?;
        let (reader, events) = self.holder_of(terminal).await?;
        let watches = &self.watches;
        crate::stream::attach(
            reader,
            events,
            control,
            self.options.request,
            &watches.tasks,
            &watches.token,
        )
        .await
        .map_err(|source| RuntimeError::Stream {
            terminal_id: terminal.terminal_id.clone(),
            source: Box::new(source),
        })
    }

    /// A use of the terminal's control connection, for input with no stream to read the
    /// terminal: shared with its streams, and hung up once no stream or guard uses it.
    ///
    /// # Errors
    ///
    /// `Spec` for a terminal id no socket can be named for.
    pub fn control(&self, terminal: &HolderRef) -> Result<ControlGuard, RuntimeError> {
        self.acquire(terminal).map(|(guard, _)| guard)
    }

    fn acquire(
        &self,
        terminal: &HolderRef,
    ) -> Result<(ControlGuard, tokio::sync::mpsc::UnboundedReceiver<Notice>), RuntimeError> {
        let opening = Opening {
            socket: self.socket_of(&terminal.terminal_id)?,
            locator: terminal.locator.clone(),
            options: self.client_options(),
            request: self.options.request,
            drain: self.options.drain,
            writer_retry: self.options.writer_retry.clone(),
        };
        let watches = &self.watches;
        Ok(self.controls.acquire(
            &terminal.terminal_id,
            opening,
            &watches.tasks,
            &watches.token,
        ))
    }

    /// Closes the terminal: its holder ends its process and exits. One no holder answers for
    /// counts as closed once it is provably gone, its stale socket removed.
    ///
    /// The terminal isn't watched while it closes, so one whose close fails is watched again only
    /// at the next inventory or `watch`: a caller that keeps the terminal calls `watch` itself.
    ///
    /// # Errors
    ///
    /// As a verb's, or when the holder doesn't answer or hang up in time.
    pub async fn close(&self, terminal: &HolderRef) -> Result<(), RuntimeError> {
        let terminal_id = &terminal.terminal_id;
        let (client, events) = match self.holder_of(terminal).await {
            Ok(connected) => connected,
            Err(RuntimeError::Stale {
                reason: StaleReason::Gone,
                ..
            }) => {
                self.watches.closing(terminal).closed();
                self.controls.forget(terminal_id);
                let socket = self.socket_of(terminal_id)?;
                let (_, reached) = reach(
                    socket.clone(),
                    self.client_options(),
                    false,
                    self.options.request,
                )
                .await;
                if matches!(reached, Reached::Not(Unreached::None { stale: true, .. })) {
                    remove_dead(&socket);
                }
                return Ok(());
            }
            Err(e) => return Err(e),
        };
        drop(events);
        // Its control connection is hung up however this ends, a close dropped part-way too.
        let _forget = Forgetting {
            controls: &self.controls,
            terminal_id,
        };
        // Closed on purpose: no exit or loss of it is told, by its watch or by one an inventory
        // in flight would start.
        let closing = self.watches.closing(terminal);
        let closed = self.bounded(terminal_id, client.close()).await;
        let ended = tokio::time::timeout(self.options.request, client.ended()).await;
        client.end();
        closed?;
        ended.map_err(|_| RuntimeError::Unanswered {
            terminal_id: terminal_id.clone(),
            source: None,
        })?;
        closing.closed();
        Ok(())
    }

    /// Sends `signal` to the terminal's running process, through its holder, which sends it only
    /// if that process is still of the generation `terminal` names.
    ///
    /// # Errors
    ///
    /// [`RuntimeError::Predates`] for a holder before numbered signals, [`RuntimeError::Stale`]
    /// once a respawn has replaced the process; otherwise as a verb's, or when its process has
    /// exited.
    pub async fn signal(&self, terminal: &HolderRef, signal: Signal) -> Result<(), RuntimeError> {
        let (client, events) = self.process_that(terminal, Needs::Running).await?;
        drop(events);
        let hello = client.hello();
        let sent = if speaks(hello.version.as_str(), NUMBERED_SIGNAL_VERSION) {
            self.bounded(
                &terminal.terminal_id,
                client.signal(hello.generation, signal),
            )
            .await
        } else {
            Err(RuntimeError::Predates {
                terminal_id: terminal.terminal_id.clone(),
                what: "generation-checked signals",
            })
        };
        client.end();
        sent
    }

    /// Pastes `text` through the holder's gate, which types it only if the program would read it
    /// as text now, checked in the turn that queues it; marked with the bracketed-paste sequences
    /// when `brackets` is true. A holder older than the gate refuses every paste.
    ///
    /// # Errors
    ///
    /// [`RuntimeError::PasteRefused`] for text that may not be pasted, a holder before the gate,
    /// or a program not reading text; otherwise as a verb's, or when its process has exited.
    pub async fn paste(
        &self,
        terminal: &HolderRef,
        text: &str,
        brackets: bool,
    ) -> Result<(), RuntimeError> {
        let refused = |reason: String| RuntimeError::PasteRefused {
            terminal_id: terminal.terminal_id.clone(),
            reason,
        };
        if let Some(reason) = paste_text_refusal(text, brackets) {
            return Err(refused(reason.to_owned()));
        }
        let (client, events) = self.process_that(terminal, Needs::Running).await?;
        drop(events);
        let hello = client.hello();
        let request = if speaks(hello.version.as_str(), PASTE_VERSION) {
            PasteRequest::new(hello.generation, text, brackets).map_err(|e| refused(e.to_string()))
        } else {
            Err(refused(
                "this terminal's holder predates gated paste; restart the terminal to paste"
                    .to_owned(),
            ))
        };
        let pasted = match request {
            Err(err) => Err(err),
            Ok(request) => {
                match tokio::time::timeout(self.options.request, client.paste(request)).await {
                    Ok(Err(RequestError::Refused(said)))
                        if matches!(said.raw_code.as_str(), "not-ready" | "unavailable") =>
                    {
                        Err(refused(said.reason))
                    }
                    Ok(answered) => answered.map_err(|e| refusal(&terminal.terminal_id, e)),
                    Err(_) => Err(RuntimeError::Unanswered {
                        terminal_id: terminal.terminal_id.clone(),
                        source: None,
                    }),
                }
            }
        };
        client.end();
        pasted
    }

    /// Runs `launch` in the agent's terminal whose process has exited; the ref of the new process.
    ///
    /// # Errors
    ///
    /// As a verb's, when its process still runs, or when the holder doesn't say what it started.
    pub async fn respawn(
        &self,
        terminal: &HolderRef,
        launch: &ProcessLaunch,
    ) -> Result<HolderRef, RuntimeError> {
        let terminal_id = &terminal.terminal_id;
        let spec = self.process_spec(terminal_id, launch, false)?;
        let (client, mut events) = self.process_that(terminal, Needs::Exited).await?;
        let answered = self.bounded(terminal_id, client.respawn(spec)).await;
        client.end();
        answered?;
        // The holder sends `respawned` before its `ok`, so it has come by now.
        while let Some(event) = events.try_recv() {
            if let HolderEvent::Respawned(respawned) = event {
                let mut next = terminal.clone();
                next.locator.child_pid = respawned.child_pid;
                next.locator.child_start = respawned.child_start;
                next.locator.generation = Some(respawned.generation);
                return Ok(next);
            }
        }
        Err(RuntimeError::Unanswered {
            terminal_id: terminal_id.clone(),
            source: None,
        })
    }

    /// Replaces the terminal's tags.
    ///
    /// # Errors
    ///
    /// As a verb's, or tags no holder keeps.
    pub async fn set_tags(
        &self,
        terminal: &HolderRef,
        tags: &TerminalTags,
    ) -> Result<(), RuntimeError> {
        let terminal_id = &terminal.terminal_id;
        let tags = encode_tags(tags).map_err(|e| RuntimeError::Spec {
            terminal_id: terminal_id.clone(),
            why: e.to_string(),
        })?;
        let (client, _) = self.holder_of(terminal).await?;
        let set = self.bounded(terminal_id, client.set_tags(tags)).await;
        client.end();
        set
    }

    /// Drops the agent a shell is linked to from its tags.
    ///
    /// # Errors
    ///
    /// As a verb's.
    pub async fn unlink(&self, terminal: &HolderRef) -> Result<(), RuntimeError> {
        let terminal_id = &terminal.terminal_id;
        let (client, _) = self.holder_of(terminal).await?;
        let tags = unlinked(&client.hello().tags).map_err(|e| RuntimeError::Spec {
            terminal_id: terminal_id.clone(),
            why: e.to_string(),
        })?;
        let set = self.bounded(terminal_id, client.set_tags(tags)).await;
        client.end();
        set
    }

    /// Tells the terminal's process the theme it is drawn in, and `palette`, its colours. Whether
    /// its holder takes a palette: one before 1.9 ignores it.
    ///
    /// # Errors
    ///
    /// As a verb's.
    pub async fn set_theme(
        &self,
        terminal: &HolderRef,
        theme: Option<Theme>,
        palette: Option<Palette>,
    ) -> Result<bool, RuntimeError> {
        let (client, _) = self.process_of(terminal).await?;
        let takes_palette = speaks(client.hello().version.as_str(), PALETTE_VERSION);
        let set = self
            .bounded(&terminal.terminal_id, client.set_theme(theme, palette))
            .await;
        client.end();
        set.map(|()| takes_palette)
    }

    /// The screen shown as plain text, after the newest `history` rows of history, read on a
    /// reader's connection, which its holder answers after its process has exited too. It takes
    /// no writer's slot and sends nothing to the terminal.
    ///
    /// # Errors
    ///
    /// [`RuntimeError::Predates`] for a holder before screen reads, and
    /// [`RuntimeError::ScreenUnreadable`] for one that can't read it just now, or hangs up or
    /// doesn't answer before it has; otherwise as `hello`'s.
    pub async fn screen(
        &self,
        terminal: &HolderRef,
        history: Count,
    ) -> Result<Screen, RuntimeError> {
        let (client, events) = self.holder_of(terminal).await?;
        drop(events);
        let terminal_id = &terminal.terminal_id;
        let unreadable = |reason: String| RuntimeError::ScreenUnreadable {
            terminal_id: terminal_id.clone(),
            reason,
        };
        let read = if speaks(client.hello().version.as_str(), SCREEN_VERSION) {
            match tokio::time::timeout(self.options.request, client.screen(history)).await {
                Ok(Err(RequestError::Refused(said)))
                    if matches!(
                        said.code,
                        ErrorCode::Unavailable | ErrorCode::SnapshotTooLarge | ErrorCode::Failed
                    ) =>
                {
                    Err(unreadable(said.reason))
                }
                // A holder gone mid-read is a read to try again, as one that couldn't read it is.
                Ok(Err(RequestError::Disconnected(gone))) => Err(unreadable(gone.to_string())),
                Ok(answered) => answered.map_err(|e| refusal(terminal_id, e)),
                Err(_) => Err(unreadable("its holder didn't answer in time".to_owned())),
            }
        } else {
            Err(RuntimeError::Predates {
                terminal_id: terminal_id.clone(),
                what: "screen reads",
            })
        };
        client.end();
        read
    }

    /// The title in the holder's `hello`, with the generation of the process it is the title
    /// of: the holder sets both again together when it starts a process.
    ///
    /// # Errors
    ///
    /// As a verb's.
    pub async fn title(&self, terminal: &HolderRef) -> Result<(Generation, String), RuntimeError> {
        let (client, _) = self.holder_of(terminal).await?;
        let hello = client.hello();
        let title = (hello.generation, hello.title.clone());
        client.end();
        Ok(title)
    }

    /// The group holding the terminal's foreground as its holder names it, and its leader's
    /// start, so that a reused pid is refused.
    async fn foreground_group(
        &self,
        terminal: &HolderRef,
    ) -> Result<bazhen_holder_proto::body::Foreground, RuntimeError> {
        let (client, _) = self.process_that(terminal, Needs::Running).await?;
        let read = self
            .bounded(&terminal.terminal_id, client.foreground())
            .await;
        client.end();
        read
    }

    /// The leader of `group` as the kernel shows it, if it is still the one that started when
    /// the holder said.
    fn leader_of(
        &self,
        group: &bazhen_holder_proto::body::Foreground,
    ) -> Option<ForegroundProcess> {
        let pid = os_pid(group.pgid)?;
        let leader = self.host.leader(pid)?;
        if leader.start.abs_diff(group.pgid_start.get()) > START_SKEW_S {
            return None;
        }
        let command = Path::new(&leader.comm)
            .file_name()?
            .to_string_lossy()
            .into_owned();
        Some(ForegroundProcess {
            pid,
            command,
            own: group.pgid == group.child_pid,
            cwd: leader.cwd,
        })
    }

    /// What holds the terminal's foreground, from its PTY.
    ///
    /// # Errors
    ///
    /// As a verb's, when its process has exited, or when its leader can't be read.
    pub async fn foreground(
        &self,
        terminal: &HolderRef,
    ) -> Result<ForegroundProcess, RuntimeError> {
        let group = self.foreground_group(terminal).await?;
        self.leader_of(&group)
            .ok_or_else(|| RuntimeError::Foreground {
                terminal_id: terminal.terminal_id.clone(),
            })
    }

    /// The foreground of the holder `listed` found, with `at`, where it was in the listing, if it
    /// answers in time. Its connection goes to its watch once the ask has settled, whichever way:
    /// one that doesn't answer is left out of the answer and is watched all the same.
    async fn ask_foreground(
        &self,
        at: usize,
        listed: Listed,
    ) -> Option<(usize, HolderRef, ForegroundProcess)> {
        let read = self
            .bounded(
                &listed.entry.terminal.terminal_id,
                listed.client.foreground(),
            )
            .await
            .ok()
            .and_then(|group| self.leader_of(&group));
        let terminal = listed.entry.terminal.clone();
        drop(self.adopt_listed(vec![listed]));
        read.map(|foreground| (at, terminal, foreground))
    }

    /// The foregrounds of the running terminals among `terminal_ids`, leaving out each whose
    /// foreground can't be read.
    ///
    /// # Errors
    ///
    /// When the holders can't be listed.
    pub async fn foregrounds(
        &self,
        terminal_ids: &HashSet<TerminalId>,
    ) -> Result<Vec<(HolderRef, ForegroundProcess)>, RuntimeError> {
        if terminal_ids.is_empty() {
            return Ok(Vec::new());
        }
        let (found, _) = self.found_holders().await?;
        // Each holder is asked on the connection that found it, so no other is opened. A holder
        // not asked is watched at once, and each asked, once its own ask has settled, so none
        // waits on another's, and a watch never sees a reply to an ask.
        let (asked, unasked): (Vec<_>, Vec<_>) =
            found.into_iter().enumerate().partition(|(_, listed)| {
                listed.entry.exit.is_none()
                    && terminal_ids.contains(&listed.entry.terminal.terminal_id)
            });
        drop(self.adopt_listed(unasked.into_iter().map(|(_, listed)| listed).collect()));
        let asks: Vec<_> = asked
            .into_iter()
            .map(|(at, listed)| self.ask_foreground(at, listed))
            .collect();
        let mut read: Vec<(usize, HolderRef, ForegroundProcess)> = futures_util::stream::iter(asks)
            .buffer_unordered(FOREGROUND_ASKS)
            .filter_map(std::future::ready)
            .collect()
            .await;
        read.sort_by_key(|(at, ..)| *at);
        Ok(read
            .into_iter()
            .map(|(_, terminal, foreground)| (terminal, foreground))
            .collect())
    }

    /// `Unreachable` while a holder can't be read, or while one `recorded` names still runs with
    /// its socket gone, which is then told to bind it again. `NotRunning` only when no holder
    /// answers and none recorded still runs.
    pub async fn health(&self, recorded: &[HolderRef]) -> RuntimeHealth {
        let health = |state| RuntimeHealth {
            state,
            version: format!("holder/{PROTOCOL_VERSION}"),
        };
        let Ok(reached) = self.reach_all(false).await else {
            return health(HealthState::Unreachable);
        };
        let mut answering = HashSet::new();
        for (socket, reached) in &reached {
            match reached {
                Reached::Not(Unreached::Unreadable { .. }) => {
                    return health(HealthState::Unreachable);
                }
                Reached::Holder(answered) => {
                    answering.insert(answered.client.hello().terminal_id.as_str().to_owned());
                }
                // One that can't be spoken to still runs, so it is never told to rebind.
                Reached::Not(Unreached::Outdated { .. }) => {
                    if let Some(at) = terminal_at(socket) {
                        answering.insert(at.as_str().to_owned());
                    }
                }
                Reached::Not(Unreached::None { .. }) => {}
            }
        }
        drop(reached);
        let mut socketless = false;
        for terminal in recorded {
            if answering.contains(terminal.terminal_id.as_str()) {
                continue;
            }
            if let Some(holder) = terminal.holder()
                && matches!(self.host.rebind(holder).await, Ok(true))
            {
                socketless = true;
            }
        }
        health(if socketless {
            HealthState::Unreachable
        } else if answering.is_empty() {
            HealthState::NotRunning
        } else {
            HealthState::Healthy
        })
    }

    /// What each holder speaks, by the terminal its socket is named for: one at another's socket
    /// is neither. Reads only.
    ///
    /// # Errors
    ///
    /// When the holders can't be listed.
    pub async fn compatibility(&self) -> Result<Compatibility, RuntimeError> {
        let mut read = Compatibility::default();
        for (socket, reached) in self.reach_all(false).await? {
            let Some(at) = terminal_at(&socket) else {
                continue;
            };
            match reached {
                Reached::Not(Unreached::Outdated { protocol }) => {
                    let protocol = protocol.map_or_else(Vec::new, |versions| {
                        versions
                            .as_slice()
                            .iter()
                            .map(|v| v.as_str().to_owned())
                            .collect()
                    });
                    read.outdated.insert(at, protocol);
                }
                // This build says hello in its own major alone, so one that answers is served in
                // full: none agrees on an older major, as one the TypeScript daemon started may.
                Reached::Holder(answered) => {
                    if answered.client.hello().terminal_id.as_str() == at.as_str() {
                        read.served.insert(at);
                    }
                }
                Reached::Not(_) => {}
            }
        }
        Ok(read)
    }

    /// Each holder that answers, with the build its argv names if it started when it says, and
    /// whether it is contained. One sharing no protocol with this build is listed by its socket.
    /// Reads only.
    ///
    /// # Errors
    ///
    /// When the holders can't be listed.
    pub async fn builds(&self) -> Result<Vec<HolderBuild>, RuntimeError> {
        let mut builds = Vec::new();
        for (socket, reached) in self.reach_all(true).await? {
            match reached {
                Reached::Not(Unreached::Outdated { protocol }) => {
                    let (Some(terminal_id), Some(protocol)) = (terminal_at(&socket), protocol)
                    else {
                        continue;
                    };
                    builds.push(HolderBuild {
                        terminal_id,
                        build: None,
                        protocol,
                        contained: None,
                        socket,
                        holder_pid: None,
                        stats: None,
                    });
                }
                Reached::Holder(answered) => {
                    let hello = answered.client.hello();
                    let Some(terminal_id) = TerminalId::parse(hello.terminal_id.as_str()) else {
                        continue;
                    };
                    let pid = os_pid(hello.holder_pid);
                    let build = match (
                        &self.options.install_dir,
                        pid.and_then(|p| self.host.process(p)),
                    ) {
                        (Some(dir), Some((start, args)))
                            if start.abs_diff(hello.holder_start.get()) <= START_SKEW_S =>
                        {
                            holder_build_of(&args, dir).map(str::to_owned)
                        }
                        _ => None,
                    };
                    builds.push(HolderBuild {
                        terminal_id,
                        build,
                        protocol: hello.protocol.clone(),
                        // The pid is the one that just answered, so it can't have been reused.
                        contained: pid.and_then(|p| self.host.in_scope(p)),
                        socket,
                        holder_pid: Some(hello.holder_pid),
                        stats: answered.stats,
                    });
                }
                Reached::Not(Unreached::None { .. } | Unreached::Unreadable { .. }) => {}
            }
        }
        Ok(builds)
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;
    use std::sync::atomic::AtomicUsize;

    use bazhen_holder_proto::body::{
        ErrorBody, Foreground, OkBody, ProtocolVersion, StartTime, Tags, VersionText,
    };
    use bazhen_holder_proto::{Reply, Request};
    use bazhen_host_guard::scope::{Enforced, Scoped};
    use tokio::net::UnixListener;

    use super::*;
    use crate::fake_holder::{FakeHolder, fake_hello};

    #[test]
    fn tells_a_task_that_panicked_by_its_kind_and_never_by_its_message() {
        block_on(async {
            let secret = "typed-secret-4417";
            let tasks = tokio_util::task::TaskTracker::new();
            let panicked = tasks
                .spawn(async move { panic!("typed {secret}") })
                .await
                .unwrap_err();
            assert!(
                format!("{panicked}").contains(secret),
                "the control: tokio tells it"
            );
            assert_eq!(how_it_ended(&panicked), "panicked");
            let aborted = tasks.spawn(std::future::pending::<()>());
            aborted.abort();
            assert_eq!(how_it_ended(&aborted.await.unwrap_err()), "was cancelled");
        });
    }

    #[test]
    fn a_launch_shows_its_program_and_how_many_arguments_but_never_an_argument() {
        let launch = ProcessLaunch {
            argv: ["/bin/zsh", "-c", "export TOKEN=s3cret"]
                .map(str::to_owned)
                .to_vec(),
            cwd: "/home/me/project".to_owned(),
            env: BTreeMap::new(),
            generation: Generation::new(0).unwrap(),
            theme: None,
            palette: None,
        };
        for shown in [format!("{launch:?}"), format!("{launch:#?}")] {
            assert!(!shown.contains("s3cret"), "{shown}");
            assert!(shown.contains("/home/me/project"), "{shown}");
        }
        assert!(
            format!("{launch:?}").contains(r#"argv: Argv { program: "zsh", args: 2 }"#),
            "{launch:?}"
        );
    }

    #[test]
    fn runtime_options_show_their_environment_by_name_alone() {
        let mut options = RuntimeOptions::new(HolderRoot::of(Path::new("/run/bazhen"), 1000));
        options.env = BTreeMap::from([("API_KEY".to_owned(), "s3cret".to_owned())]);
        for shown in [format!("{options:?}"), format!("{options:#?}")] {
            assert!(!shown.contains("s3cret"), "{shown}");
            assert!(shown.contains(r#""API_KEY""#), "{shown}");
            assert!(shown.contains("/run/bazhen"), "{shown}");
        }
    }
    use crate::fake_host::{FakeHost, MARK, PID, START};
    use crate::host::Leader;
    use crate::test_support::{TempDir, block_on, me};

    /// How a fake at a socket answers `hello`.
    #[derive(Debug, Clone)]
    enum Answering {
        Hello(Box<HelloReply>),
        /// With `no-shared-version`, speaking 2.0 only.
        Outdated,
        /// Never.
        Silent,
        /// Never on the first connection, as `Hello` on each after.
        Late(Box<HelloReply>),
        /// Hangs up on it, its socket left in place.
        HangsUp,
        /// Removes its socket at this path and hangs up on it, as a holder that is closing.
        Closing(PathBuf),
    }

    /// Each connection at `listener`, its hello answered as `answering` says, and each request
    /// after as `answer` does. Every request after hello is put in `seen`.
    async fn serve(
        listener: UnixListener,
        answering: Answering,
        answer: fn(&Request) -> Vec<Reply>,
        seen: Arc<Mutex<Vec<Request>>>,
    ) {
        let mut connections = JoinSet::new();
        let mut first = true;
        while let Ok((stream, _)) = listener.accept().await {
            let answering = match (&answering, first) {
                (Answering::Late(_), true) => Answering::Silent,
                (Answering::Late(hello), false) => Answering::Hello(hello.clone()),
                (answering, _) => answering.clone(),
            };
            first = false;
            let seen = Arc::clone(&seen);
            connections.spawn(async move {
                let mut holder = FakeHolder::new(stream);
                match answering {
                    Answering::Hello(hello) => {
                        drop(holder.answer_hello_with(|h| *h = *hello).await);
                    }
                    Answering::Outdated => {
                        let id = holder.request().await.id();
                        let mut body = ErrorBody::new("hello", ErrorCode::NoSharedVersion, "no");
                        body.protocol =
                            Some(Versions::new(vec![VersionText::new("2.0").unwrap()]).unwrap());
                        holder.send(&[Reply::Error { id, body }]).await;
                    }
                    Answering::Silent | Answering::Late(_) => drop(holder.until_eof().await),
                    Answering::HangsUp => {
                        holder.request().await;
                        return;
                    }
                    Answering::Closing(socket) => {
                        holder.request().await;
                        std::fs::remove_file(socket).unwrap();
                        return;
                    }
                }
                while let Some(request) = holder.next().await {
                    let replies = answer(&request);
                    seen.lock().unwrap().push(request);
                    holder.send(&replies).await;
                }
            });
        }
    }

    fn ok(request: &Request) -> Vec<Reply> {
        let body = OkBody {
            request: "ok".to_owned(),
        };
        vec![Reply::Ok {
            id: request.id(),
            body,
        }]
    }

    fn answers(request: &Request) -> Vec<Reply> {
        let id = request.id();
        match request {
            Request::Foreground { .. } => vec![Reply::Foreground {
                id,
                body: Foreground {
                    child_pid: Pid::new(4243).unwrap(),
                    child_start: StartTime::new(START).unwrap(),
                    pgid: Pid::new(4250).unwrap(),
                    pgid_start: StartTime::new(START + 5).unwrap(),
                },
            }],
            Request::Stats { .. } => vec![Reply::Stats {
                id,
                body: Stats {
                    engine_bytes: 2048.try_into().unwrap(),
                    rss: Some(8192.try_into().unwrap()),
                    ring_bytes: 1024.try_into().unwrap(),
                    history_lines: 7.try_into().unwrap(),
                    engine_resets: None,
                },
            }],
            Request::Screen { body, .. } => vec![screen_answer(id, body.history.get())],
            Request::Signal { body, .. } if body.signal == Signal::Sigkill => vec![Reply::Error {
                id,
                body: ErrorBody::new(
                    "signal",
                    ErrorCode::StaleGeneration,
                    "the signal is for a child a respawn has replaced",
                ),
            }],
            Request::Paste { body, .. } if body.text() == "cat" => vec![Reply::Error {
                id,
                body: ErrorBody::new(
                    "paste",
                    ErrorCode::NotReady,
                    "the shell isn't reading at its prompt",
                ),
            }],
            _ => ok(request),
        }
    }

    /// A fake holder's answer to a screen read, by the rows of history asked for: the screen
    /// for none, and for each other a refusal.
    fn screen_answer(id: bazhen_holder_proto::RequestId, history: u64) -> Reply {
        let refused = |code: &str, message: &str| {
            let mut body = ErrorBody::new("screen", ErrorCode::Failed, message);
            code.clone_into(&mut body.code);
            Reply::Error { id, body }
        };
        match history {
            0 => Reply::Screen {
                id,
                body: Screen::new("$ make\nok\n", Count::new(0).unwrap()).unwrap(),
            },
            1 => refused("unavailable", "the holder has no engine"),
            2 => refused("snapshot-too-large", "the screen is past its cap"),
            3 => refused("failed", "the engine broke"),
            4 => refused("newer-than-this-build", "a code this build doesn't know"),
            _ => refused("invalid", "history is past the most"),
        }
    }

    /// A runtime under a root of its own, on `host`.
    struct Fixture {
        dir: TempDir,
        root: HolderRoot,
        runtime: HolderRuntime,
        servers: JoinSet<()>,
        seen: Arc<Mutex<Vec<Request>>>,
    }

    impl Fixture {
        fn new(host: FakeHost, edit: impl FnOnce(&mut RuntimeOptions)) -> (Self, Arc<FakeHost>) {
            let dir = TempDir::new();
            let root = HolderRoot::of(&dir.path().join("run"), me());
            root.make_private(me()).unwrap();
            let mut options = RuntimeOptions::new(root.clone());
            options.binary = Some(PathBuf::from(
                "/opt/bz/holder/0123456789abcdef/bazhen-holder",
            ));
            options.hello = Duration::from_millis(500);
            edit(&mut options);
            let seen = Arc::clone(&host.asked);
            let host = Arc::new(host);
            let runtime = HolderRuntime::with_host(options, Arc::clone(&host) as Arc<dyn Host>);
            let fixture = Self {
                dir,
                root,
                runtime,
                servers: JoinSet::new(),
                seen,
            };
            (fixture, host)
        }

        fn socket(&self, terminal_id: &TerminalId) -> PathBuf {
            self.root
                .socket(&bazhen_holder_proto::body::TerminalId::new(terminal_id.as_str()).unwrap())
        }

        /// A fake holder at `terminal_id`'s socket.
        fn serve(&mut self, terminal_id: &TerminalId, answering: Answering) {
            self.serve_with(terminal_id, answering, answers);
        }

        /// A fake holder at `terminal_id`'s socket, answering each request after hello as
        /// `answer` does.
        fn serve_with(
            &mut self,
            terminal_id: &TerminalId,
            answering: Answering,
            answer: fn(&Request) -> Vec<Reply>,
        ) {
            let socket = self.socket(terminal_id);
            let listener = UnixListener::bind(&socket).unwrap();
            // Held as a holder holds its own, which macOS's naming of the listener reads.
            let lock = std::fs::File::create(socket.with_extension("lock")).unwrap();
            let seen = Arc::clone(&self.seen);
            self.servers.spawn(async move {
                serve(listener, answering, answer, seen).await;
                drop(lock);
            });
        }

        /// A socket at `terminal_id`'s whose holder has gone, and the lock file it leaves unheld.
        fn stale(&self, terminal_id: &TerminalId) {
            let socket = self.socket(terminal_id);
            drop(std::os::unix::net::UnixListener::bind(&socket).unwrap());
            drop(std::fs::File::create(socket.with_extension("lock")).unwrap());
        }
    }

    fn id(n: u8) -> TerminalId {
        TerminalId::mint(1, [n; 16])
    }

    fn shell() -> TerminalTags {
        TerminalTags::Shell {
            linked_agent_id: None,
        }
    }

    /// The hello of `terminal_id`'s holder, with tags this runtime writes.
    fn hello_of(terminal_id: &TerminalId) -> HelloReply {
        let mut hello = fake_hello();
        hello.terminal_id =
            bazhen_holder_proto::body::TerminalId::new(terminal_id.as_str()).unwrap();
        hello.tags = encode_tags(&shell()).unwrap();
        hello
    }

    fn spec(terminal_id: &TerminalId) -> TerminalSpec {
        TerminalSpec {
            terminal_id: terminal_id.clone(),
            tags: shell(),
            size: fake_hello().size,
            history_lines: HistoryLines::new(1234).unwrap(),
            process: ProcessLaunch {
                argv: vec!["/bin/sh".to_owned()],
                cwd: "/".to_owned(),
                env: BTreeMap::from([("OWN".to_owned(), "1".to_owned())]),
                generation: Generation::new(0).unwrap(),
                theme: None,
                palette: None,
            },
        }
    }

    fn reference(fixture: &Fixture, terminal_id: &TerminalId) -> HolderRef {
        HolderRef {
            terminal_id: terminal_id.clone(),
            locator: HolderLocator::of(
                fixture.socket(terminal_id),
                &hello_of(terminal_id),
                Some(MARK),
            ),
        }
    }

    fn scoped() -> Containment {
        let caps = TerminalCaps {
            terminal: "1G".to_owned(),
            total: "4G".to_owned(),
            swap: "0".to_owned(),
        };
        Containment::Scoped(Scoped {
            systemd: 255,
            oom_policy: true,
            caps,
            enforced: Enforced {
                terminal: None,
                total: None,
                swap: None,
            },
            systemd_run: PathBuf::from("/usr/bin/systemd-run"),
            runtime_dir: "/run/user/1000".into(),
        })
    }

    #[test]
    fn says_why_a_terminal_is_stale_in_typescript_s_words() {
        let said = [
            StaleReason::Gone,
            StaleReason::ServerReplaced,
            StaleReason::ProcessReplaced,
            StaleReason::Unnumbered,
        ]
        .map(|reason| {
            RuntimeError::Stale {
                terminal_id: id(1),
                reason,
            }
            .to_string()
        });
        assert_eq!(
            said,
            ["gone", "server-replaced", "process-replaced", "unnumbered"]
                .map(|reason| format!("terminal {}: {reason}", id(1)))
        );
    }

    #[test]
    fn starts_a_holder_with_an_env_of_its_own_and_the_terminals_in_its_spec_and_watches_it() {
        let (mut fixture, host) = Fixture::new(FakeHost::default(), |o| {
            o.shell_env = BTreeMap::from([
                ("RUNTIME".to_owned(), "1".to_owned()),
                ("COLORTERM".to_owned(), "no".to_owned()),
            ]);
        });
        let terminal_id = id(1);
        block_on(async {
            fixture.serve(
                &terminal_id,
                Answering::Hello(Box::new(hello_of(&terminal_id))),
            );
            let mut told = fixture.runtime.events();
            let made = fixture.runtime.create(spec(&terminal_id)).await.unwrap();
            assert_eq!(made, reference(&fixture, &terminal_id));
            assert_eq!(
                told.recv().await.unwrap(),
                RuntimeEvent::Title {
                    terminal_id: terminal_id.clone()
                }
            );
            let started = host.started.lock().unwrap().clone();
            let [options] = started.as_slice() else {
                panic!("started {started:?}")
            };
            assert_eq!((options.env.len(), &options.scope), (0, &None));
            assert_eq!(options.spec.history_lines.get(), 1234);
            let env: Vec<_> = options
                .spec
                .env
                .as_map()
                .iter()
                .map(|(k, v)| format!("{k}={v}"))
                .collect();
            assert_eq!(
                env,
                [
                    "COLORTERM=truecolor",
                    "OWN=1",
                    "RUNTIME=1",
                    "TERM=xterm-256color"
                ]
            );
            fixture.runtime.shutdown().await;
        });
    }

    #[test]
    fn starts_an_agent_and_a_shell_after_a_replace_each_from_its_new_env_under_its_own() {
        let (fixture, _) = Fixture::new(FakeHost::default(), |o| {
            o.env = BTreeMap::from([
                ("OLD".to_owned(), "1".to_owned()),
                ("COLORTERM".to_owned(), "no".to_owned()),
            ]);
        });
        let shells = BTreeMap::from([("SHELLS".to_owned(), "3".to_owned())]);
        let agents = BTreeMap::from([
            ("NEW".to_owned(), "2".to_owned()),
            ("OWN".to_owned(), "the runtime's".to_owned()),
            ("TERM".to_owned(), "dumb".to_owned()),
        ]);
        fixture.runtime.replace_env(agents, shells);
        let started = |shell| -> Vec<String> {
            let process = fixture
                .runtime
                .process_spec(&id(1), &spec(&id(1)).process, shell)
                .unwrap();
            let env = process.env.as_map().iter();
            env.map(|(k, v)| format!("{k}={v}")).collect()
        };
        assert_eq!(
            [started(false), started(true)],
            [
                [
                    "COLORTERM=truecolor",
                    "NEW=2",
                    "OWN=1",
                    "TERM=xterm-256color"
                ],
                [
                    "COLORTERM=truecolor",
                    "OWN=1",
                    "SHELLS=3",
                    "TERM=xterm-256color"
                ]
            ]
        );
    }

    #[test]
    fn takes_no_terminal_for_unstarted_while_a_holder_its_create_started_unanswered_runs() {
        let proved = [Some(true), Some(false), None].map(|running| {
            let host = FakeHost {
                running,
                ..FakeHost::default()
            };
            let (fixture, _) = Fixture::new(host, |_| {});
            block_on(async {
                let created = fixture.runtime.create(spec(&id(1))).await;
                assert!(
                    matches!(created, Err(RuntimeError::Unstarted { .. })),
                    "{created:?}"
                );
                let long_ago = Instant::now().checked_sub(Duration::from_secs(60)).unwrap();
                let proved = fixture.runtime.unstarted(&id(1), long_ago).await;
                fixture.runtime.shutdown().await;
                proved
            })
        });
        assert_eq!(proved, [false, true, false]);
    }

    /// On macOS a socket that refuses connections may be an unrecorded hung holder's, so it is
    /// taken for unstarted only while its lock is free: held, or with no lock file, it isn't, and
    /// no lock file is logged once however often it is asked.
    #[cfg(target_os = "macos")]
    #[test]
    fn takes_a_refused_socket_for_unstarted_only_while_its_lock_is_free() {
        let (fixture, _) = Fixture::new(FakeHost::default(), |_| {});
        let long_ago = Instant::now().checked_sub(Duration::from_secs(60)).unwrap();
        let lock = |n: u8| fixture.socket(&id(n)).with_extension("lock");
        let mut proved = Vec::new();
        let log = crate::test_support::logged(|| {
            block_on(async {
                for n in 1..=3 {
                    fixture.stale(&id(n));
                }
                let held = std::fs::File::open(lock(2)).unwrap();
                rustix::fs::flock(&held, rustix::fs::FlockOperation::NonBlockingLockExclusive)
                    .unwrap();
                std::fs::remove_file(lock(3)).unwrap();
                for n in [1, 2, 3, 3] {
                    proved.push(fixture.runtime.unstarted(&id(n), long_ago).await);
                }
                fixture.runtime.shutdown().await;
            });
        });
        assert_eq!(proved, [true, false, false, false]);
        let told: Vec<&str> = log
            .lines()
            .filter(|line| line.contains("isn't taken for unstarted"))
            .collect();
        assert_eq!(told.len(), 1, "{log}");
        assert!(
            told[0].contains("no lock file is beside its socket"),
            "{log}"
        );
    }

    #[test]
    fn refuses_a_new_terminal_with_no_binary_saying_why_and_starts_nothing() {
        let (fixture, host) = Fixture::new(FakeHost::default(), |o| {
            o.binary = None;
            o.unavailable = Some("the install failed".to_owned());
        });
        let refused = block_on(fixture.runtime.create(spec(&id(1))));
        assert!(
            matches!(&refused, Err(RuntimeError::NoBinary { why, .. }) if why == "the install failed"),
            "{refused:?}"
        );
        assert!(host.started.lock().unwrap().is_empty());
    }

    #[test]
    fn starts_each_holder_in_a_scope_of_its_own_probing_once_and_only_when_starting() {
        let host = FakeHost {
            containment: Some(Ok(scoped())),
            ..FakeHost::default()
        };
        let (mut fixture, host) = Fixture::new(host, |o| {
            o.caps = Some(TerminalCaps {
                terminal: "1G".to_owned(),
                total: "4G".to_owned(),
                swap: "0".to_owned(),
            });
        });
        block_on(async {
            drop(fixture.runtime.inventory().await.unwrap());
            assert_eq!(host.probes.load(Ordering::Relaxed), 0);
            for n in [1, 2] {
                fixture.serve(&id(n), Answering::Hello(Box::new(hello_of(&id(n)))));
                fixture.runtime.create(spec(&id(n))).await.unwrap();
            }
            fixture.runtime.shutdown().await;
        });
        assert_eq!(host.probes.load(Ordering::Relaxed), 1);
        let units: Vec<_> = host
            .started
            .lock()
            .unwrap()
            .iter()
            .map(|o| {
                let scope = o.scope.clone().unwrap();
                assert_eq!(
                    scope.argv.first(),
                    Some(&OsString::from("/usr/bin/systemd-run"))
                );
                scope
                    .argv
                    .into_iter()
                    .find(|a| a.to_string_lossy().starts_with("--unit="))
                    .unwrap()
            })
            .collect();
        assert_ne!(units.first(), units.get(1));
    }

    #[test]
    fn starts_a_holder_uncontained_where_terminals_cant_be_and_none_once_the_caps_are_refused() {
        let caps = TerminalCaps {
            terminal: "lots".to_owned(),
            total: "4G".to_owned(),
            swap: "0".to_owned(),
        };
        let refused = CapsRefused {
            caps: caps.clone(),
            why: "not a size",
        };
        let found = [
            Ok(Containment::Uncontained {
                why: "no systemd".to_owned(),
            }),
            Err(refused),
        ];
        let started: Vec<_> = found
            .into_iter()
            .map(|found| {
                let host = FakeHost {
                    containment: Some(found),
                    ..FakeHost::default()
                };
                let (mut fixture, host) = Fixture::new(host, |o| o.caps = Some(caps.clone()));
                let created = block_on(async {
                    fixture.serve(&id(1), Answering::Hello(Box::new(hello_of(&id(1)))));
                    let created = fixture.runtime.create(spec(&id(1))).await;
                    fixture.runtime.shutdown().await;
                    created
                });
                let scopes: Vec<_> = host
                    .started
                    .lock()
                    .unwrap()
                    .iter()
                    .map(|o| o.scope.is_some())
                    .collect();
                (created.is_ok(), scopes)
            })
            .collect();
        assert_eq!(started, [(true, vec![false]), (false, vec![])]);
    }

    #[test]
    fn fails_a_create_whose_holder_doesnt_answer_and_closes_it_once_it_does_if_it_is_the_one_started()
     {
        let asked: Vec<_> = [PID, 4999]
            .into_iter()
            .map(|pid| {
                let (mut fixture, _) = Fixture::new(FakeHost::default(), |_| {});
                let terminal_id = id(1);
                let mut hello = hello_of(&terminal_id);
                hello.holder_pid = Pid::new(pid.try_into().unwrap()).unwrap();
                block_on(async {
                    fixture.serve(&terminal_id, Answering::Late(Box::new(hello)));
                    let created = fixture.runtime.create(spec(&terminal_id)).await;
                    assert!(
                        matches!(created, Err(RuntimeError::Unstarted { .. })),
                        "{created:?}"
                    );
                    // Shutdown waits for the close it was told.
                    fixture.runtime.shutdown().await;
                });
                let seen = fixture.seen.lock().unwrap();
                seen.iter()
                    .map(|r| matches!(r, Request::Close { .. }))
                    .collect::<Vec<_>>()
            })
            .collect();
        assert_eq!(asked, [vec![true], vec![]]);
    }

    #[test]
    fn refuses_to_start_a_holder_once_the_runtime_is_shutting_down() {
        // Shut down before the create, and as the create's start waits for its task to run.
        let refused: Vec<_> = [false, true]
            .into_iter()
            .map(|during| {
                let (fixture, host) = Fixture::new(FakeHost::default(), |_| {});
                let created = block_on(async {
                    if during {
                        let both = futures_util::future::join(
                            fixture.runtime.create(spec(&id(1))),
                            fixture.runtime.shutdown(),
                        );
                        both.await.0
                    } else {
                        fixture.runtime.shutdown().await;
                        fixture.runtime.create(spec(&id(1))).await
                    }
                });
                let started = host.started.lock().unwrap().len();
                (
                    matches!(created, Err(RuntimeError::ShuttingDown { terminal_id }) if terminal_id == id(1)),
                    started,
                )
            })
            .collect();
        assert_eq!(refused, [(true, 0), (true, 0)]);
    }

    #[test]
    fn says_what_containment_the_first_start_found_and_a_refusal_naming_the_terminal() {
        let caps = TerminalCaps {
            terminal: "1G".to_owned(),
            total: "4G".to_owned(),
            swap: "0".to_owned(),
        };
        let refused = CapsRefused {
            caps: caps.clone(),
            why: "not a size",
        };
        let found = [Ok(scoped()), Err(refused.clone())];
        let decided: Vec<_> = found
            .into_iter()
            .map(|found| {
                let host = FakeHost {
                    containment: Some(found),
                    ..FakeHost::default()
                };
                let (mut fixture, _) = Fixture::new(host, |o| o.caps = Some(caps.clone()));
                let before = fixture.runtime.containment().cloned();
                let created = block_on(async {
                    fixture.serve(&id(1), Answering::Hello(Box::new(hello_of(&id(1)))));
                    let created = fixture.runtime.create(spec(&id(1))).await;
                    fixture.runtime.shutdown().await;
                    created
                });
                let named = match created {
                    Ok(_) => None,
                    Err(RuntimeError::Containment { terminal_id, .. }) => Some(terminal_id),
                    Err(other) => panic!("{other:?}"),
                };
                (before, fixture.runtime.containment().cloned(), named)
            })
            .collect();
        assert_eq!(
            decided,
            [
                (None, Some(Ok(scoped())), None),
                (None, Some(Err(refused)), Some(id(1)))
            ]
        );
    }

    /// Each request but `stats`, answered as `answers` does: a holder that stops answering once
    /// its hello is.
    fn no_stats(request: &Request) -> Vec<Reply> {
        if matches!(request, Request::Stats { .. }) {
            Vec::new()
        } else {
            answers(request)
        }
    }

    /// A found holder's mark is the one read at the pid it named, kept only once it answers on
    /// its connection after the read: that answer shows it still ran as it was read, so the pid
    /// was still its own. A read that shows no holder, or an answer that doesn't come within
    /// `MARK_ANSWER`, well short of a request's bound, leaves it unmarked, to be checked by its
    /// start alone.
    #[test]
    fn marks_a_found_holder_only_with_a_mark_read_before_it_answered_again() {
        let found = |host: FakeHost, answer: fn(&Request) -> Vec<Reply>| {
            let host = FakeHost {
                running: Some(true),
                ..host
            };
            let (mut fixture, host) = Fixture::new(host, |_| {});
            block_on(async {
                fixture.serve_with(&id(1), Answering::Hello(Box::new(hello_of(&id(1)))), answer);
                let asked = Instant::now();
                let found = fixture.runtime.inventory().await.unwrap();
                let waited = asked.elapsed();
                fixture.runtime.shutdown().await;
                let marks: Vec<_> = found
                    .into_iter()
                    .map(|entry| entry.terminal.locator.holder_mark)
                    .collect();
                let asked_at_mark = host.asked_at_mark.lock().unwrap().clone();
                let first = host.asked.lock().unwrap().first().cloned();
                (
                    marks,
                    asked_at_mark,
                    first.is_some_and(|r| matches!(r, Request::Stats { .. })),
                    waited < REQUEST / 2,
                )
            })
        };
        assert_eq!(
            found(FakeHost::default(), answers),
            (vec![Some(MARK)], vec![0], true, true)
        );
        assert_eq!(
            found(FakeHost::default(), no_stats),
            (vec![None], vec![0], true, true)
        );
        let unshown = FakeHost {
            mark: None,
            ..FakeHost::default()
        };
        assert_eq!(found(unshown, answers), (vec![None], vec![0], false, true));
    }

    /// A watch keeps the mark its terminal was recorded with, and proves one for a terminal
    /// recorded with none, as for a found holder: what it tells of the terminal carries it.
    #[test]
    fn watches_a_holder_by_the_mark_it_was_recorded_with_or_one_it_proves() {
        let lost = |recorded: Option<u64>| {
            let (fixture, host) = Fixture::new(
                FakeHost {
                    running: Some(false),
                    ..FakeHost::default()
                },
                |_| {},
            );
            let terminal_id = id(1);
            let socket = fixture.socket(&terminal_id);
            block_on(async {
                let listener = UnixListener::bind(&socket).unwrap();
                let hello = hello_of(&terminal_id);
                let mut holder = JoinSet::new();
                holder.spawn(async move {
                    let (stream, _) = listener.accept().await.unwrap();
                    let mut holder = FakeHolder::new(stream);
                    drop(holder.answer_hello_with(|h| *h = hello).await);
                    while let Some(request) = holder.next().await {
                        holder.send(&answers(&request)).await;
                    }
                });
                let mut told = fixture.runtime.events();
                let terminal = HolderRef {
                    locator: HolderLocator {
                        holder_mark: recorded,
                        ..reference(&fixture, &terminal_id).locator
                    },
                    ..reference(&fixture, &terminal_id)
                };
                fixture.runtime.watch(&terminal).await.unwrap();
                holder.shutdown().await;
                std::fs::remove_file(&socket).unwrap();
                let lost = tokio::time::timeout(Duration::from_secs(10), async {
                    loop {
                        if let RuntimeEvent::Lost { terminal } = told.recv().await.unwrap() {
                            return terminal.locator.holder_mark;
                        }
                    }
                })
                .await
                .unwrap();
                fixture.runtime.shutdown().await;
                (lost, host.asked_at_mark.lock().unwrap().len())
            })
        };
        assert_eq!(
            [lost(Some(MARK + 1)), lost(None)],
            [(Some(MARK + 1), 0), (Some(MARK), 1)]
        );
    }

    #[test]
    fn finds_its_terminals_leaving_out_stale_sockets_foreign_holders_and_another_terminals_socket()
    {
        let (mut fixture, _) = Fixture::new(
            FakeHost {
                running: Some(true),
                ..FakeHost::default()
            },
            |_| {},
        );
        block_on(async {
            fixture.serve(&id(1), Answering::Hello(Box::new(hello_of(&id(1)))));
            let mut foreign = hello_of(&id(2));
            foreign.tags = Tags::default();
            fixture.serve(&id(2), Answering::Hello(Box::new(foreign)));
            fixture.serve(&id(3), Answering::Hello(Box::new(hello_of(&id(9)))));
            fixture.stale(&id(4));
            fixture.serve(&id(5), Answering::Outdated);
            let mut told = fixture.runtime.events();
            let found = fixture.runtime.inventory().await.unwrap();
            let ids: Vec<_> = found
                .iter()
                .map(|e| (e.terminal.terminal_id.clone(), e.tags.clone()))
                .collect();
            assert_eq!(ids, [(id(1), shell())]);
            assert_eq!(
                told.recv().await.unwrap(),
                RuntimeEvent::Title { terminal_id: id(1) }
            );
            fixture.runtime.shutdown().await;
        });
    }

    #[test]
    fn tells_the_terminals_it_serves_from_those_on_a_holder_it_cant_naming_what_that_speaks() {
        let (mut fixture, _) = Fixture::new(FakeHost::default(), |_| {});
        block_on(async {
            fixture.serve(&id(1), Answering::Hello(Box::new(hello_of(&id(1)))));
            fixture.serve(&id(2), Answering::Outdated);
            fixture.serve(&id(3), Answering::Hello(Box::new(hello_of(&id(9)))));
            fixture.stale(&id(4));
            let read = fixture.runtime.compatibility().await.unwrap();
            assert_eq!(
                read,
                Compatibility {
                    outdated: HashMap::from([(id(2), vec!["2.0".to_owned()])]),
                    served: HashSet::from([id(1)]),
                }
            );
            fixture.runtime.shutdown().await;
        });
    }

    #[test]
    fn finds_nothing_before_the_first_terminal_and_fails_when_the_holders_cant_be_listed() {
        let (fixture, _) = Fixture::new(FakeHost::default(), |_| {});
        std::fs::remove_dir(fixture.root.holders_dir()).unwrap();
        let before = block_on(fixture.runtime.inventory());
        std::fs::write(fixture.root.holders_dir(), "").unwrap();
        let unlistable = block_on(fixture.runtime.inventory());
        let listed = [before, unlistable]
            .map(|listed| listed.map_err(|e| matches!(e, RuntimeError::Unlistable(_))));
        assert_eq!(listed, [Ok(Vec::new()), Err(true)]);
        drop(fixture.dir);
    }

    #[test]
    fn refuses_an_inventory_while_a_holder_cant_be_read_and_watches_the_rest() {
        let (mut fixture, _) = Fixture::new(FakeHost::default(), |_| {});
        block_on(async {
            fixture.serve(&id(1), Answering::Hello(Box::new(hello_of(&id(1)))));
            fixture.serve(&id(2), Answering::Silent);
            let mut told = fixture.runtime.events();
            let listed = fixture.runtime.inventory().await;
            let want = vec![fixture.socket(&id(2))];
            assert!(
                matches!(&listed, Err(RuntimeError::Unreadable { sockets }) if *sockets == want),
                "{listed:?}"
            );
            assert_eq!(
                told.recv().await.unwrap(),
                RuntimeEvent::Title { terminal_id: id(1) }
            );
            fixture.runtime.shutdown().await;
        });
    }

    #[test]
    fn reads_a_holder_that_hangs_up_on_hello_once_its_socket_is_gone_as_no_holder() {
        let (mut fixture, _) = Fixture::new(FakeHost::default(), |_| {});
        let listed = block_on(async {
            fixture.serve(&id(1), Answering::Hello(Box::new(hello_of(&id(1)))));
            fixture.serve(&id(2), Answering::Closing(fixture.socket(&id(2))));
            let listed = fixture.runtime.inventory().await;
            fixture.runtime.shutdown().await;
            listed
        });
        let ids = listed
            .map(|entries| {
                entries
                    .into_iter()
                    .map(|e| e.terminal.terminal_id)
                    .collect()
            })
            .map_err(|e| e.to_string());
        assert_eq!(ids, Ok(vec![id(1)]));
    }

    #[test]
    fn refuses_an_inventory_while_a_holder_whose_socket_stays_hangs_up_on_hello() {
        let (mut fixture, _) = Fixture::new(FakeHost::default(), |_| {});
        block_on(async {
            fixture.serve(&id(1), Answering::HangsUp);
            let listed = fixture.runtime.inventory().await;
            let want = vec![fixture.socket(&id(1))];
            assert!(
                matches!(&listed, Err(RuntimeError::Unreadable { sockets }) if *sockets == want),
                "{listed:?}"
            );
            fixture.runtime.shutdown().await;
        });
    }

    #[test]
    fn lists_a_holder_whose_pid_the_kernel_wont_vouch_for_as_the_typescript_runtime_does() {
        // Taken for running by nothing: every pid is one the kernel won't vouch for.
        let (mut fixture, _) = Fixture::new(FakeHost::default(), |_| {});
        let listed = block_on(async {
            fixture.serve(&id(1), Answering::Hello(Box::new(hello_of(&id(1)))));
            let listed = fixture.runtime.inventory().await;
            fixture.runtime.shutdown().await;
            listed
        });
        let ids = listed
            .map(|entries| {
                entries
                    .into_iter()
                    .map(|e| e.terminal.terminal_id)
                    .collect()
            })
            .map_err(|e| e.to_string());
        assert_eq!(ids, Ok(vec![id(1)]));
    }

    #[test]
    fn refuses_a_ref_from_another_holder_generation_or_child_or_with_none_and_sends_it_nothing() {
        let (mut fixture, _) = Fixture::new(FakeHost::default(), |_| {});
        let terminal_id = id(1);
        let at = reference(&fixture, &terminal_id);
        let edits: [fn(&mut HolderLocator); 4] = [
            |l| l.holder_pid = Pid::new(1).unwrap(),
            |l| l.generation = Some(Generation::new(3).unwrap()),
            |l| l.child_start = StartTime::new(1).unwrap(),
            |l| l.generation = None,
        ];
        let reasons = block_on(async {
            fixture.serve(
                &terminal_id,
                Answering::Hello(Box::new(hello_of(&terminal_id))),
            );
            let mut reasons = Vec::new();
            for edit in edits {
                let mut terminal = at.clone();
                edit(&mut terminal.locator);
                match fixture.runtime.set_theme(&terminal, None, None).await {
                    Err(RuntimeError::Stale { reason, .. }) => reasons.push(reason),
                    other => panic!("{other:?}"),
                }
            }
            fixture.runtime.set_theme(&at, None, None).await.unwrap();
            reasons
        });
        assert_eq!(
            reasons,
            [
                StaleReason::ServerReplaced,
                StaleReason::ProcessReplaced,
                StaleReason::ProcessReplaced,
                StaleReason::Unnumbered
            ]
        );
        assert!(matches!(
            fixture.seen.lock().unwrap().as_slice(),
            [Request::SetTheme { .. }]
        ));
    }

    #[test]
    fn says_whether_a_holder_takes_the_palette_it_was_given() {
        let (mut fixture, _) = Fixture::new(FakeHost::default(), |_| {});
        let mut before_palettes = hello_of(&id(1));
        before_palettes.version = ProtocolVersion::new("1.8").unwrap();
        let takes = block_on(async {
            let mut takes = Vec::new();
            for (terminal_id, hello) in [(id(1), before_palettes), (id(2), hello_of(&id(2)))] {
                fixture.serve(&terminal_id, Answering::Hello(Box::new(hello)));
                let at = reference(&fixture, &terminal_id);
                takes.push(fixture.runtime.set_theme(&at, None, None).await.unwrap());
            }
            takes
        });
        assert_eq!(takes, [false, true]);
    }

    #[test]
    fn calls_a_terminal_gone_only_when_no_holder_answers_and_the_recorded_one_isnt_running() {
        let cases = [
            (false, Some(false)),
            (false, Some(true)),
            (false, None),
            (true, Some(false)),
        ];
        let gone: Vec<_> = cases
            .into_iter()
            .map(|(answers, running)| {
                let (mut fixture, _) = Fixture::new(
                    FakeHost {
                        running,
                        listener: Some(Ok(Listener::Unheld)),
                        ..FakeHost::default()
                    },
                    |_| {},
                );
                let terminal = reference(&fixture, &id(1));
                block_on(async {
                    if answers {
                        let hello = HelloReply {
                            generation: Generation::new(2).unwrap(),
                            ..hello_of(&id(1))
                        };
                        fixture.serve(&id(1), Answering::Hello(Box::new(hello)));
                    } else {
                        fixture.stale(&id(1));
                    }
                    let gone = fixture.runtime.gone(&terminal).await;
                    let title = fixture.runtime.title(&terminal).await;
                    (
                        gone,
                        title
                            .map(|(generation, title)| (generation.get(), title))
                            .map_err(|e| {
                                matches!(
                                    e,
                                    RuntimeError::Stale {
                                        reason: StaleReason::Gone,
                                        ..
                                    }
                                )
                            }),
                    )
                })
            })
            .collect();
        assert_eq!(
            gone,
            [
                (true, Err(true)),
                (false, Err(false)),
                (false, Err(false)),
                (false, Ok((2, String::new())))
            ]
        );
    }

    #[test]
    fn a_silent_holder_whose_process_cannot_be_read_is_unreachable() {
        let (mut fixture, _) = Fixture::new(
            FakeHost {
                running: None,
                ..FakeHost::default()
            },
            |_| {},
        );
        let terminal = reference(&fixture, &id(1));
        block_on(async {
            fixture.serve(&id(1), Answering::Silent);
            let reached = fixture.runtime.title(&terminal).await;
            assert!(
                matches!(reached, Err(RuntimeError::Unreachable { .. })),
                "{reached:?}"
            );
        });
    }

    /// `terminal_id`'s holder as recorded at `pid`: this test's own pid for a fake holder it
    /// serves, as the kernel names whatever listens at a socket this process bound.
    fn recorded_at(fixture: &Fixture, terminal_id: &TerminalId, pid: i32) -> HolderRef {
        let mut terminal = reference(fixture, terminal_id);
        terminal.locator.holder_pid = Pid::new(u64::try_from(pid).unwrap()).unwrap();
        terminal
    }

    /// A holder this build can't speak to, silent or outdated, is sent SIGKILL when the pid the
    /// kernel names at its socket is the holder recorded for it, or the one its create started and
    /// never heard from. One that answers, one gone, one recorded at another pid and one nothing
    /// recorded are each left, and so is one the host won't vouch for.
    #[test]
    fn ends_a_holder_it_cant_speak_to_only_at_the_pid_recorded_or_started_for_it() {
        let (mut fixture, host) = Fixture::new(FakeHost::default(), |_| {});
        let own = rustix::process::getpid();
        let started = HolderProcess {
            pid: own,
            start: START,
            mark: Some(MARK),
        };
        let ended = block_on(async {
            for n in [1, 3, 5, 6] {
                fixture.serve(&id(n), Answering::Silent);
            }
            fixture.serve(&id(2), Answering::Outdated);
            fixture.serve(&id(4), Answering::Hello(Box::new(hello_of(&id(4)))));
            fixture
                .runtime
                .unanswered
                .lock()
                .unwrap()
                .insert(id(6), started);
            let ours = |n| recorded_at(&fixture, &id(n), own.as_raw_pid());
            let asked = [
                (id(1), Some(ours(1))),
                (id(2), Some(ours(2))),
                (
                    id(3),
                    Some(recorded_at(&fixture, &id(3), own.as_raw_pid() + 1)),
                ),
                (id(4), Some(ours(4))),
                (id(5), None),
                (id(6), None),
                (id(7), Some(ours(7))),
            ];
            let mut ended = Vec::new();
            for (terminal_id, recorded) in &asked {
                let came = fixture
                    .runtime
                    .end_unanswering(terminal_id, recorded.as_ref())
                    .await
                    .unwrap();
                ended.push(match came {
                    Unanswering::Left(_) => "left",
                    Unanswering::Ended(_) => "ended",
                    Unanswering::Answers => "answers",
                    Unanswering::Gone => "gone",
                });
            }
            fixture.runtime.shutdown().await;
            ended
        });
        let holder = ours_at(own);
        assert_eq!(
            (ended, host.killed.lock().unwrap().clone()),
            (
                vec!["ended", "ended", "left", "answers", "left", "ended", "gone"],
                vec![holder, holder, started]
            )
        );
        assert!(
            !fixture
                .runtime
                .unanswered
                .lock()
                .unwrap()
                .contains_key(&id(6))
        );
    }

    /// The holder `recorded_at` names at `pid`, as host-guard is asked to vouch for it.
    fn ours_at(pid: rustix::process::Pid) -> HolderProcess {
        HolderProcess {
            pid,
            start: fake_hello().holder_start.get(),
            mark: Some(MARK),
        }
    }

    /// A listener at `terminal_id`'s socket that accepts nothing, as a hung holder's, its accept
    /// queue filled until a connect is refused, and the connections waiting in it.
    #[cfg(target_os = "macos")]
    fn hung_full(
        fixture: &Fixture,
        terminal_id: &TerminalId,
    ) -> (
        std::os::unix::net::UnixListener,
        Vec<std::os::unix::net::UnixStream>,
    ) {
        let socket = fixture.socket(terminal_id);
        let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
        rustix::net::listen(&listener, 2).unwrap();
        let mut queued = Vec::new();
        while let Ok(stream) = std::os::unix::net::UnixStream::connect(&socket) {
            queued.push(stream);
            assert!(
                queued.len() <= 16,
                "the queue took more than 16 connections"
            );
        }
        (listener, queued)
    }

    /// A hung holder whose accept queue is full refuses every connect on macOS. A listing names it
    /// refused, for the sweeps of ended terminals to look at, and not unreadable, which would fail
    /// an inventory: as it names a socket file nothing listens at.
    #[cfg(target_os = "macos")]
    #[test]
    fn lists_a_socket_that_refuses_connections_as_refused_and_not_unreadable() {
        let (mut fixture, _) = Fixture::new(FakeHost::default(), |_| {});
        let listing = block_on(async {
            let _hung = hung_full(&fixture, &id(1));
            fixture.stale(&id(2));
            fixture.serve(&id(3), Answering::Silent);
            let listing = fixture.runtime.listing().await.unwrap();
            fixture.runtime.shutdown().await;
            listing
        });
        let mut refused: Vec<&str> = listing.refused.iter().map(TerminalId::as_str).collect();
        refused.sort_unstable();
        assert_eq!(
            (refused, listing.unreadable),
            (vec![id(1).as_str(), id(2).as_str()], vec![id(3)])
        );
    }

    /// A hung holder's accept queue fills with the connections made to it, and then macOS refuses
    /// every connect, as where nothing listens. The holder recorded for it is still shown
    /// listening from its descriptors, and ended. One that holds no lock file of its socket's
    /// shows no holder there, which is gone, as one recorded at a pid no process has; one whose
    /// descriptors can't be read is left.
    #[cfg(target_os = "macos")]
    #[test]
    fn ends_a_hung_holder_whose_accept_queue_is_full() {
        let (fixture, host) = Fixture::new(FakeHost::default(), |_| {});
        let own = rustix::process::getpid();
        let came = block_on(async {
            let _hung = hung_full(&fixture, &id(1));
            let _lock =
                std::fs::File::create(fixture.socket(&id(1)).with_extension("lock")).unwrap();
            let _unlocked = hung_full(&fixture, &id(2));
            let _unread = hung_full(&fixture, &id(3));
            let _unread_lock =
                std::fs::File::create(fixture.socket(&id(3)).with_extension("lock")).unwrap();
            let _exited = hung_full(&fixture, &id(4));
            let _exited_lock =
                std::fs::File::create(fixture.socket(&id(4)).with_extension("lock")).unwrap();
            let mut child = std::process::Command::new("/usr/bin/true").spawn().unwrap();
            let exited = i32::try_from(child.id()).unwrap();
            child.wait().unwrap();
            let mut came = Vec::new();
            for (n, pid) in [
                (1, own.as_raw_pid()),
                (2, own.as_raw_pid()),
                (3, 1),
                (4, exited),
            ] {
                let recorded = recorded_at(&fixture, &id(n), pid);
                came.push(
                    fixture
                        .runtime
                        .end_unanswering(&id(n), Some(&recorded))
                        .await
                        .unwrap(),
                );
            }
            fixture.runtime.shutdown().await;
            came
        });
        assert!(
            matches!(
                came.as_slice(),
                [
                    Unanswering::Ended(_),
                    Unanswering::Gone,
                    Unanswering::Left(why),
                    Unanswering::Gone,
                ] if why.contains("pid 1")
            ),
            "{came:?}"
        );
        assert_eq!(host.killed.lock().unwrap().clone(), vec![ours_at(own)]);
    }

    /// A refused socket with no holder shown holding it, undoubted, whose recorded holder no
    /// longer runs, is gone, and its socket is removed while its lock is free. One whose lock a
    /// holder holds, one whose read is doubted, and one whose recorded holder still runs are gone
    /// too, and their sockets are left.
    #[cfg(target_os = "macos")]
    #[test]
    fn removes_a_gone_holders_socket_only_while_its_lock_is_free() {
        let own = rustix::process::getpid().as_raw_pid();
        let cases = [
            (Some(false), false, None, false),
            (Some(false), true, None, true),
            (Some(false), false, Some("no lock file"), true),
            (Some(true), false, None, true),
        ];
        let came: Vec<(Unanswering, bool)> = cases
            .into_iter()
            .map(|(running, lock_held, doubt, _)| {
                let (fixture, host) = Fixture::new(
                    FakeHost {
                        running,
                        listener: Some(Ok(Listener::Unheld)),
                        doubt: doubt.map(str::to_owned),
                        ..FakeHost::default()
                    },
                    |_| {},
                );
                let socket = fixture.socket(&id(1));
                let recorded = recorded_at(&fixture, &id(1), own);
                block_on(async {
                    fixture.stale(&id(1));
                    let lock = std::fs::File::open(socket.with_extension("lock")).unwrap();
                    if lock_held {
                        rustix::fs::flock(
                            &lock,
                            rustix::fs::FlockOperation::NonBlockingLockExclusive,
                        )
                        .unwrap();
                    }
                    let came = fixture
                        .runtime
                        .end_unanswering(&id(1), Some(&recorded))
                        .await
                        .unwrap();
                    fixture.runtime.shutdown().await;
                    assert_eq!(host.killed.lock().unwrap().clone(), Vec::new());
                    (came, socket.exists())
                })
            })
            .collect();
        let expected: Vec<(Unanswering, bool)> = cases
            .iter()
            .map(|&(.., kept)| (Unanswering::Gone, kept))
            .collect();
        assert_eq!(came, expected);
    }

    /// A refused socket passed over as gone on a doubted read is logged once, saying why, however
    /// many sweeps pass it over, and each other socket once of its own.
    #[cfg(target_os = "macos")]
    #[test]
    fn logs_a_gone_on_a_doubted_read_once_for_each_socket() {
        let (fixture, _) = Fixture::new(
            FakeHost {
                running: Some(false),
                listener: Some(Ok(Listener::Unheld)),
                doubt: Some("no lock file is beside its socket".to_owned()),
                ..FakeHost::default()
            },
            |_| {},
        );
        let own = rustix::process::getpid().as_raw_pid();
        let log = crate::test_support::logged(|| {
            block_on(async {
                for n in [1, 1, 2, 1] {
                    fixture.stale(&id(n));
                    let recorded = recorded_at(&fixture, &id(n), own);
                    let came = fixture
                        .runtime
                        .end_unanswering(&id(n), Some(&recorded))
                        .await
                        .unwrap();
                    assert_eq!(came, Unanswering::Gone);
                    std::fs::remove_file(fixture.socket(&id(n))).unwrap();
                }
                fixture.runtime.shutdown().await;
            });
        });
        let told: Vec<&str> = log
            .lines()
            .filter(|line| line.contains("passed over as gone"))
            .collect();
        assert_eq!(told.len(), 2, "{log}");
        assert!(
            told.iter()
                .all(|line| line.contains("no lock file is beside its socket")),
            "{log}"
        );
    }

    /// On macOS a socket that refuses connections, its recorded holder not running, is gone only
    /// once no holder is shown holding it, with no doubt of that: shown held, doubted or unread, it
    /// isn't. A close and every verb go by this before taking it for gone.
    #[cfg(target_os = "macos")]
    #[test]
    fn calls_a_refused_socket_gone_only_once_no_holder_is_shown_holding_it() {
        let own = rustix::process::getpid();
        let cases: [(Result<Listener, Unnamed>, Option<&str>, bool); 4] = [
            (Ok(Listener::Held(own)), None, false),
            (Ok(Listener::Unheld), Some("no lock file"), false),
            (Err(Unnamed::Failed("EPERM".to_owned())), None, false),
            (Ok(Listener::Unheld), None, true),
        ];
        for (listener, doubt, gone) in cases {
            let (fixture, host) = Fixture::new(
                FakeHost {
                    running: Some(false),
                    listener: Some(listener.clone()),
                    doubt: doubt.map(str::to_owned),
                    ..FakeHost::default()
                },
                |_| {},
            );
            let terminal = recorded_at(&fixture, &id(1), own.as_raw_pid());
            let called = block_on(async {
                fixture.stale(&id(1));
                let called = fixture.runtime.gone(&terminal).await;
                fixture.runtime.shutdown().await;
                called
            });
            assert_eq!(
                (called, host.listeners_asked.load(Ordering::Relaxed)),
                (gone, 1),
                "{listener:?} {doubt:?}"
            );
        }
    }

    /// A holder the host won't vouch for, its name, start or mark another's now, is left running,
    /// though the kernel names its pid at the socket.
    #[test]
    fn leaves_an_unanswering_holder_the_host_wont_vouch_for() {
        let (mut fixture, host) = Fixture::new(
            FakeHost {
                kills: false,
                ..FakeHost::default()
            },
            |_| {},
        );
        let own = rustix::process::getpid();
        let came = block_on(async {
            fixture.serve(&id(1), Answering::Silent);
            let recorded = recorded_at(&fixture, &id(1), own.as_raw_pid());
            let came = fixture
                .runtime
                .end_unanswering(&id(1), Some(&recorded))
                .await
                .unwrap();
            fixture.runtime.shutdown().await;
            came
        });
        assert!(
            matches!(&came, Unanswering::Left(why) if why.contains("isn't the holder recorded")),
            "{came:?}"
        );
        assert_eq!(host.killed.lock().unwrap().clone(), vec![ours_at(own)]);
    }

    /// A listener at `path` that never accepts, its queue filled until a connection to it fails,
    /// as a stopped holder's is once enough looks have queued theirs.
    #[cfg(target_os = "linux")]
    fn hung_at(
        path: &Path,
    ) -> (
        std::os::unix::net::UnixListener,
        Vec<std::os::unix::net::UnixStream>,
    ) {
        let listener = std::os::unix::net::UnixListener::bind(path).unwrap();
        rustix::net::listen(&listener, 0).unwrap();
        let queued = block_on(crate::test_support::queue_filled(path));
        (listener, queued)
    }

    /// A stopped holder's queue fills, and then a connection to it fails, so it is named by
    /// `sock_diag`, which connects to nothing.
    #[cfg(target_os = "linux")]
    #[test]
    fn ends_an_unanswering_holder_whose_queue_is_full() {
        let (fixture, host) = Fixture::new(FakeHost::default(), |_| {});
        let own = rustix::process::getpid();
        let _held = hung_at(&fixture.socket(&id(1)));
        let recorded = recorded_at(&fixture, &id(1), own.as_raw_pid());
        let came = block_on(async {
            let came = fixture
                .runtime
                .end_unanswering(&id(1), Some(&recorded))
                .await
                .unwrap();
            fixture.runtime.shutdown().await;
            came
        });
        assert_eq!(came, Unanswering::Ended(ours_at(own)));
        assert_eq!(host.killed.lock().unwrap().clone(), vec![ours_at(own)]);
    }

    /// Where `sock_diag` can't be asked at all, a connection names the listener, as it can while
    /// the holder's queue has room; where it was asked and couldn't say, said no candidate holds
    /// the socket, or listed none bound at its file, nothing is connected to or sent, and each is
    /// left saying which.
    #[cfg(target_os = "linux")]
    #[test]
    fn connects_to_name_a_listener_only_where_sock_diag_is_unavailable() {
        type Named = Result<Listener, Unnamed>;
        let own = rustix::process::getpid();
        let unavailable = Err(Unnamed::Unavailable("no unix_diag".to_owned()));
        let malformed = Err(Unnamed::Failed("a malformed sock_diag reply".to_owned()));
        let cases: [(Named, bool, &str); 5] = [
            (unavailable.clone(), false, "ended"),
            (unavailable, true, "can't be connected to"),
            (
                malformed,
                false,
                "can't be named: a malformed sock_diag reply",
            ),
            (Ok(Listener::Unheld), false, UNHELD),
            (Ok(Listener::Unlisted), false, UNLISTED),
        ];
        for (listener, full, expected) in cases {
            let (mut fixture, host) = Fixture::new(
                FakeHost {
                    listener: Some(listener),
                    ..FakeHost::default()
                },
                |_| {},
            );
            let recorded = recorded_at(&fixture, &id(1), own.as_raw_pid());
            let _held = full.then(|| hung_at(&fixture.socket(&id(1))));
            let came = block_on(async {
                if !full {
                    fixture.serve(&id(1), Answering::Silent);
                }
                let came = fixture
                    .runtime
                    .end_unanswering(&id(1), Some(&recorded))
                    .await
                    .unwrap();
                fixture.runtime.shutdown().await;
                came
            });
            let killed = host.killed.lock().unwrap().clone();
            match &came {
                Unanswering::Ended(holder) => {
                    assert_eq!(
                        (expected, *holder, killed),
                        ("ended", ours_at(own), vec![ours_at(own)])
                    );
                }
                Unanswering::Left(why) => {
                    assert!(why.contains(expected), "{expected}: {why}");
                    assert_eq!(killed, Vec::new(), "{expected}");
                }
                other => panic!("{expected}: {other:?}"),
            }
            assert_eq!(
                host.listeners_asked.load(Ordering::Relaxed),
                1,
                "{expected}"
            );
        }
    }

    /// A listing names the terminals whose holders speak no protocol this build does apart from
    /// those it couldn't read, and lists neither.
    #[test]
    fn lists_an_outdated_holder_as_unservable_and_a_silent_one_as_unreadable() {
        let (mut fixture, _) = Fixture::new(FakeHost::default(), |_| {});
        let listing = block_on(async {
            fixture.serve(&id(1), Answering::Hello(Box::new(hello_of(&id(1)))));
            fixture.serve(&id(2), Answering::Outdated);
            fixture.serve(&id(3), Answering::Silent);
            let listing = fixture.runtime.listing().await.unwrap();
            fixture.runtime.shutdown().await;
            listing
        });
        let entries: Vec<TerminalId> = listing
            .entries
            .iter()
            .map(|e| e.terminal.terminal_id.clone())
            .collect();
        assert_eq!(
            (entries, listing.unreadable, listing.unservable),
            (vec![id(1)], vec![id(3)], vec![id(2)])
        );
    }

    /// The runtime's watches ask the host as `gone` does: a holder whose process can't be read
    /// may still run, so one that hangs up on a hello is asked again, not told lost; one the host
    /// shows gone is told lost.
    #[test]
    fn watches_a_holder_whose_process_cannot_be_read_on_past_a_refused_hello() {
        let seen = [None, Some(false)].map(|running| {
            let (fixture, _) = Fixture::new(
                FakeHost {
                    running,
                    ..FakeHost::default()
                },
                |_| {},
            );
            let terminal_id = id(1);
            block_on(async {
                let listener = UnixListener::bind(fixture.socket(&terminal_id)).unwrap();
                let mut told = fixture.runtime.events();
                let hello = hello_of(&terminal_id);
                let answered = async || {
                    let (stream, _) = listener.accept().await.unwrap();
                    let mut holder = FakeHolder::new(stream);
                    drop(holder.answer_hello_with(|h| *h = hello.clone()).await);
                    holder
                };
                let (made, holder) = futures_util::future::join(
                    fixture.runtime.create(spec(&terminal_id)),
                    answered(),
                )
                .await;
                made.unwrap();
                assert_eq!(
                    told.recv().await.unwrap(),
                    RuntimeEvent::Title {
                        terminal_id: terminal_id.clone()
                    }
                );
                drop(holder);
                // Hung up on unanswered, as a holder serving all it can does.
                drop(listener.accept().await.unwrap());
                // Asked again, it answers and says its program exited; given up, it is told lost.
                let asked_again = async {
                    let mut holder = answered().await;
                    let exited = bazhen_holder_proto::body::Exited {
                        generation: Generation::new(0).unwrap(),
                        status: bazhen_holder_proto::body::ExitStatus::Unknown,
                    };
                    holder.send(&[Reply::Exited(exited)]).await;
                    std::future::pending::<()>().await;
                };
                let seen = tokio::time::timeout(Duration::from_secs(10), async {
                    let asked_again = std::pin::pin!(asked_again);
                    let told = std::pin::pin!(told.recv());
                    match futures_util::future::select(asked_again, told).await {
                        futures_util::future::Either::Right((told, _)) => told.ok(),
                        // It never ends: it waits, once it has sent the exit, to be dropped.
                        futures_util::future::Either::Left(((), _)) => None,
                    }
                })
                .await
                .ok()
                .flatten();
                fixture.runtime.shutdown().await;
                match seen {
                    Some(RuntimeEvent::Exited { .. }) => "exited",
                    Some(RuntimeEvent::Lost { .. }) => "lost",
                    _ => panic!("{seen:?}"),
                }
            })
        });
        assert_eq!(seen, ["exited", "lost"]);
    }

    #[test]
    fn is_unreachable_while_a_recorded_holder_runs_with_its_socket_gone_and_tells_it_to_bind_again()
    {
        let health: Vec<_> = [(false, false), (true, false), (false, true)]
            .into_iter()
            .map(|(answers, rebinds)| {
                let (mut fixture, host) = Fixture::new(
                    FakeHost {
                        rebinds,
                        ..FakeHost::default()
                    },
                    |_| {},
                );
                let recorded = [reference(&fixture, &id(1)), reference(&fixture, &id(2))];
                let state = block_on(async {
                    if answers {
                        fixture.serve(&id(1), Answering::Hello(Box::new(hello_of(&id(1)))));
                    }
                    fixture.runtime.health(&recorded).await
                });
                assert_eq!(state.version, "holder/1.9");
                (state.state, host.rebound.lock().unwrap().len())
            })
            .collect();
        assert_eq!(
            health,
            [
                (HealthState::NotRunning, 2),
                (HealthState::Healthy, 1),
                (HealthState::Unreachable, 2)
            ]
        );
    }

    #[test]
    fn reads_a_foreground_by_its_leader_refusing_one_started_at_another_time() {
        let leader = |start| Leader {
            comm: "/usr/bin/vim".into(),
            start,
            cwd: Some(PathBuf::from("/src")),
        };
        let read: Vec<_> = [START + 5, START + 5 + START_SKEW_S + 1]
            .into_iter()
            .map(|start| {
                let host = FakeHost {
                    leader: Some(leader(start)),
                    running: Some(true),
                    ..FakeHost::default()
                };
                let (mut fixture, _) = Fixture::new(host, |_| {});
                block_on(async {
                    fixture.serve(&id(1), Answering::Hello(Box::new(hello_of(&id(1)))));
                    let one = fixture
                        .runtime
                        .foreground(&reference(&fixture, &id(1)))
                        .await
                        .ok();
                    let all = fixture
                        .runtime
                        .foregrounds(&HashSet::from([id(1)]))
                        .await
                        .unwrap();
                    fixture.runtime.shutdown().await;
                    (one, all.into_iter().map(|(_, f)| f).collect::<Vec<_>>())
                })
            })
            .collect();
        let vim = ForegroundProcess {
            pid: rustix::process::Pid::from_raw(4250).unwrap(),
            command: "vim".to_owned(),
            own: false,
            cwd: Some(PathBuf::from("/src")),
        };
        assert_eq!(read, [(Some(vim.clone()), vec![vim]), (None, vec![])]);
    }

    /// What a fake holder does when asked its foreground.
    #[derive(Clone, Copy)]
    enum Asked {
        /// Answers after this long.
        After(Duration),
        /// Never answers in time: says its answer late and then an exit, once `released`.
        Hangs,
        /// Says it has exited as soon as it has spoken: not meant to be asked.
        Exits,
    }

    /// What the fakes of `foregrounds`' tests see together.
    #[derive(Default)]
    struct Seen {
        accepted: AtomicUsize,
        asking: AtomicUsize,
        most_asking: AtomicUsize,
        /// When each fake that answered did.
        answered: Mutex<Vec<Instant>>,
        /// When the one that hangs was asked.
        hung_asked: Mutex<Option<Instant>>,
        released: tokio::sync::Notify,
    }

    /// A fake holder at `terminal_id`'s socket, which takes each connection as `asked` says.
    fn serve_asked(
        fixture: &mut Fixture,
        terminal_id: &TerminalId,
        asked: Asked,
        seen: &Arc<Seen>,
    ) {
        let listener = UnixListener::bind(fixture.socket(terminal_id)).unwrap();
        let hello = hello_of(terminal_id);
        let seen = Arc::clone(seen);
        fixture.servers.spawn(async move {
            let mut connections = JoinSet::new();
            while let Ok((stream, _)) = listener.accept().await {
                seen.accepted.fetch_add(1, Ordering::SeqCst);
                let (hello, seen) = (hello.clone(), Arc::clone(&seen));
                connections.spawn(async move {
                    let mut holder = FakeHolder::new(stream);
                    drop(holder.answer_hello_with(|h| *h = hello).await);
                    if matches!(asked, Asked::Exits) {
                        let exited = bazhen_holder_proto::body::Exited {
                            generation: Generation::new(0).unwrap(),
                            status: bazhen_holder_proto::body::ExitStatus::Unknown,
                        };
                        holder.send(&[Reply::Exited(exited)]).await;
                    }
                    while let Some(request) = holder.next().await {
                        if !matches!(request, Request::Foreground { .. }) {
                            holder.send(&answers(&request)).await;
                            continue;
                        }
                        match asked {
                            Asked::After(wait) => {
                                let now = seen.asking.fetch_add(1, Ordering::SeqCst) + 1;
                                seen.most_asking.fetch_max(now, Ordering::SeqCst);
                                tokio::time::sleep(wait).await;
                                seen.asking.fetch_sub(1, Ordering::SeqCst);
                                holder.send(&answers(&request)).await;
                                seen.answered.lock().unwrap().push(Instant::now());
                            }
                            Asked::Exits => holder.send(&answers(&request)).await,
                            Asked::Hangs => {
                                *seen.hung_asked.lock().unwrap() = Some(Instant::now());
                                seen.released.notified().await;
                                // The answer comes late, and then an exit, on a connection the
                                // runtime has given to its watch by now: the exit is told only
                                // if the watch lived through the stale answer.
                                let exited = bazhen_holder_proto::body::Exited {
                                    generation: Generation::new(0).unwrap(),
                                    status: bazhen_holder_proto::body::ExitStatus::Unknown,
                                };
                                let mut replies = answers(&request);
                                replies.push(Reply::Exited(exited));
                                holder.send(&replies).await;
                            }
                        }
                    }
                });
            }
        });
    }

    fn vim_host() -> FakeHost {
        FakeHost {
            leader: Some(Leader {
                comm: "/usr/bin/vim".into(),
                start: START + 5,
                cwd: Some(PathBuf::from("/src")),
            }),
            running: Some(true),
            ..FakeHost::default()
        }
    }

    #[test]
    fn reads_foregrounds_together_on_one_connection_each_never_more_than_its_bound_at_once() {
        const HOLDERS: u8 = 20;
        let (mut fixture, _) = Fixture::new(vim_host(), |_| {});
        let seen = Arc::new(Seen::default());
        let read = block_on(async {
            for n in 1..=HOLDERS {
                serve_asked(
                    &mut fixture,
                    &id(n),
                    Asked::After(Duration::from_millis(100)),
                    &seen,
                );
            }
            let asked: HashSet<TerminalId> = (1..=HOLDERS).map(id).collect();
            let started = Instant::now();
            let read = fixture.runtime.foregrounds(&asked).await.unwrap();
            let took = started.elapsed();
            fixture.runtime.shutdown().await;
            (read, took)
        });
        let (read, took) = read;
        let ids: Vec<TerminalId> = read.iter().map(|(t, _)| t.terminal_id.clone()).collect();
        let mut sorted = ids.clone();
        sorted.sort_by_key(|t| fixture.socket(t));
        assert_eq!(ids, sorted, "answers are in the listing's order");
        assert_eq!(ids.len(), usize::from(HOLDERS));
        assert_eq!(seen.accepted.load(Ordering::SeqCst), usize::from(HOLDERS));
        assert_eq!(
            seen.most_asking.load(Ordering::SeqCst),
            FOREGROUND_ASKS,
            "as many in flight as the bound lets, and no more"
        );
        // Serial, 20 asks of 100 ms take 2 s; at 8 at once, 3 rounds.
        assert!(took < Duration::from_millis(1500), "{took:?}");
    }

    #[test]
    fn a_holder_that_never_answers_its_foreground_holds_up_no_other_and_is_still_watched() {
        let (mut fixture, _) = Fixture::new(vim_host(), |o| o.request = Duration::from_millis(600));
        let seen = Arc::new(Seen::default());
        let (read, told) = block_on(async {
            // First in the listing, as a serial read would stop at it.
            serve_asked(&mut fixture, &id(1), Asked::Hangs, &seen);
            for n in 2..=4 {
                serve_asked(
                    &mut fixture,
                    &id(n),
                    Asked::After(Duration::from_millis(10)),
                    &seen,
                );
            }
            let mut events = fixture.runtime.events();
            let asked: HashSet<TerminalId> = (1..=4).map(id).collect();
            let read = fixture.runtime.foregrounds(&asked).await.unwrap();
            seen.released.notify_waiters();
            let told = tokio::time::timeout(Duration::from_secs(5), async {
                while let Ok(event) = events.recv().await {
                    if matches!(event, RuntimeEvent::Exited { .. }) {
                        return Some(event);
                    }
                }
                None
            })
            .await
            .ok()
            .flatten();
            fixture.runtime.shutdown().await;
            (read, told)
        });
        let ids: Vec<TerminalId> = read.into_iter().map(|(t, _)| t.terminal_id).collect();
        assert_eq!(ids, [id(2), id(3), id(4)]);
        let hung = seen.hung_asked.lock().unwrap().unwrap();
        for answered in seen.answered.lock().unwrap().iter() {
            assert!(
                answered.duration_since(hung) < Duration::from_millis(300),
                "answered only after the hung holder's bound: {:?}",
                answered.duration_since(hung)
            );
        }
        assert_eq!(seen.accepted.load(Ordering::SeqCst), 4);
        // The hung one's exit reached its watch, and its late answer did no harm.
        assert!(
            matches!(told, Some(RuntimeEvent::Exited { ref terminal_id, .. }) if *terminal_id == id(1)),
            "{told:?}"
        );
    }

    #[test]
    fn watches_a_holder_it_doesnt_ask_while_an_ask_of_another_is_still_pending() {
        let (mut fixture, _) = Fixture::new(vim_host(), |o| o.request = Duration::from_millis(600));
        let seen = Arc::new(Seen::default());
        let (watched_after, read_after) = block_on(async {
            serve_asked(&mut fixture, &id(1), Asked::Hangs, &seen);
            serve_asked(&mut fixture, &id(2), Asked::Exits, &seen);
            let mut events = fixture.runtime.events();
            // Of the two, only the first is asked.
            let asked = HashSet::from([id(1)]);
            let started = Instant::now();
            let read = async {
                let read = fixture.runtime.foregrounds(&asked).await.unwrap();
                (read.len(), started.elapsed())
            };
            let watched = async {
                while let Ok(event) = events.recv().await {
                    if matches!(event, RuntimeEvent::Exited { ref terminal_id, .. } if *terminal_id == id(2))
                    {
                        return Some(started.elapsed());
                    }
                }
                None
            };
            let ((read, took), watched) = futures_util::future::join(read, watched).await;
            seen.released.notify_waiters();
            fixture.runtime.shutdown().await;
            assert_eq!(read, 0);
            (watched, took)
        });
        let watched_after = watched_after.expect("the holder not asked was never watched");
        assert!(
            watched_after + Duration::from_millis(300) < read_after,
            "watched after {watched_after:?}, with the read taking {read_after:?}"
        );
    }

    #[test]
    fn pastes_only_text_the_gate_takes_on_a_holder_with_the_gate_saying_why_it_typed_nothing() {
        let pasted = |hello: HelloReply, text: &'static str, brackets: bool| {
            let (mut fixture, _) = Fixture::new(FakeHost::default(), |_| {});
            block_on(async {
                fixture.serve(&id(1), Answering::Hello(Box::new(hello)));
                let at = reference(&fixture, &id(1));
                let pasted = match fixture.runtime.paste(&at, text, brackets).await {
                    Ok(()) => Ok(()),
                    Err(RuntimeError::PasteRefused { reason, .. }) => Err(reason),
                    Err(other) => panic!("{other:?}"),
                };
                fixture.runtime.shutdown().await;
                let sent: Vec<(String, bool)> = fixture
                    .seen
                    .lock()
                    .unwrap()
                    .iter()
                    .filter_map(|r| match r {
                        Request::Paste { body, .. } => {
                            Some((body.text().to_owned(), body.brackets()))
                        }
                        _ => None,
                    })
                    .collect();
                (pasted, sent)
            })
        };
        let mut before_gate = hello_of(&id(1));
        before_gate.version = ProtocolVersion::new("1.2").unwrap();
        let sent = |text: &str, brackets| vec![(text.to_owned(), brackets)];
        assert_eq!(
            [
                pasted(hello_of(&id(1)), "echo café", true),
                pasted(hello_of(&id(1)), "make", false),
                pasted(hello_of(&id(1)), "cat", false),
                pasted(hello_of(&id(1)), "echo café", false),
                pasted(hello_of(&id(1)), "make\r", true),
                pasted(before_gate, "make", false),
            ],
            [
                (Ok(()), sent("echo café", true)),
                (Ok(()), sent("make", false)),
                (
                    Err("the shell isn't reading at its prompt".to_owned()),
                    sent("cat", false)
                ),
                (
                    Err("refusing to paste text beyond printable ASCII that may arrive as keys"
                        .to_owned()),
                    vec![]
                ),
                (Err("refusing to paste a control character".to_owned()), vec![]),
                (
                    Err("this terminal's holder predates gated paste; restart the terminal to paste"
                        .to_owned()),
                    vec![]
                ),
            ]
        );
    }

    /// The fake holder refuses every SIGKILL as stale, as a holder would one read after a
    /// respawn.
    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn signals_for_the_generation_hello_told_and_refuses_a_holder_that_cant_check_it() {
        bazhen_test_signal::require_sandbox().unwrap();
        let signal = |hello: HelloReply, signal: Signal| {
            let (mut fixture, _) = Fixture::new(FakeHost::default(), |_| {});
            block_on(async {
                let at = HolderRef {
                    terminal_id: id(1),
                    locator: HolderLocator::of(fixture.socket(&id(1)), &hello, Some(MARK)),
                };
                fixture.serve(&id(1), Answering::Hello(Box::new(hello)));
                let sent = fixture.runtime.signal(&at, signal).await;
                fixture.runtime.shutdown().await;
                let asked: Vec<_> = fixture
                    .seen
                    .lock()
                    .unwrap()
                    .iter()
                    .filter_map(|r| match r {
                        Request::Signal { body, .. } => Some((body.signal, body.generation)),
                        _ => None,
                    })
                    .collect();
                (sent.map_err(|e| e.to_string()), asked)
            })
        };
        let mut numbered = hello_of(&id(1));
        numbered.generation = Generation::new(4).unwrap();
        let mut before_numbers = numbered.clone();
        before_numbers.version = ProtocolVersion::new("1.4").unwrap();
        let t = id(1);
        let told = Some(Generation::new(4).unwrap());
        assert_eq!(
            [
                signal(numbered.clone(), Signal::Sigterm),
                signal(numbered, Signal::Sigkill),
                signal(before_numbers, Signal::Sigterm),
            ],
            [
                (Ok(()), vec![(Signal::Sigterm, told)]),
                (
                    Err(RuntimeError::Stale {
                        terminal_id: t.clone(),
                        reason: StaleReason::ProcessReplaced,
                    }
                    .to_string()),
                    vec![(Signal::Sigkill, told)]
                ),
                (
                    Err(format!(
                        "terminal {t} runs on a holder that predates generation-checked signals: restart it to use them"
                    )),
                    vec![]
                ),
            ]
        );
    }

    #[test]
    fn a_holder_speaks_a_version_from_its_minor_on_and_never_across_a_major() {
        let at = |agreed: &[&str]| agreed.iter().map(|a| speaks(a, "1.5")).collect::<Vec<_>>();
        assert_eq!(
            at(&["1.4", "1.5", "1.6", "1.10", "2.0", "0.9", "x"]),
            [false, true, true, true, false, false, false]
        );
    }

    #[test]
    fn reads_a_screen_as_text_and_a_refusal_to_read_one_now_as_unreadable_and_any_other_as_said() {
        let read = |hello: HelloReply, history: u64| {
            let (mut fixture, _) = Fixture::new(FakeHost::default(), |_| {});
            block_on(async {
                fixture.serve(&id(1), Answering::Hello(Box::new(hello)));
                let at = reference(&fixture, &id(1));
                let read = fixture
                    .runtime
                    .screen(&at, Count::new(history).unwrap())
                    .await;
                fixture.runtime.shutdown().await;
                let asked: Vec<u64> = fixture
                    .seen
                    .lock()
                    .unwrap()
                    .iter()
                    .filter_map(|r| match r {
                        Request::Screen { body, .. } => Some(body.history.get()),
                        _ => None,
                    })
                    .collect();
                let read = read
                    .map(|screen| screen.text().to_owned())
                    .map_err(|e| e.to_string());
                (read, asked)
            })
        };
        let mut before_screens = hello_of(&id(1));
        before_screens.version = ProtocolVersion::new("1.3").unwrap();
        let t = id(1);
        let unreadable =
            |reason: &str| Err(format!("terminal {t}'s screen can't be read: {reason}"));
        assert_eq!(
            [
                read(hello_of(&id(1)), 0),
                read(hello_of(&id(1)), 1),
                read(hello_of(&id(1)), 2),
                read(hello_of(&id(1)), 3),
                read(hello_of(&id(1)), 4),
                read(hello_of(&id(1)), 5),
                read(before_screens, 0),
            ],
            [
                (Ok("$ make\nok\n".to_owned()), vec![0]),
                (unreadable("the holder has no engine"), vec![1]),
                (unreadable("the screen is past its cap"), vec![2]),
                (unreadable("the engine broke"), vec![3]),
                (unreadable("a code this build doesn't know"), vec![4]),
                (
                    Err(format!(
                        "terminal {t}: its holder refused screen: history is past the most"
                    )),
                    vec![5]
                ),
                (
                    Err(format!(
                        "terminal {t} runs on a holder that predates screen reads: restart it to use them"
                    )),
                    vec![]
                ),
            ]
        );
    }

    #[test]
    fn reads_a_holder_that_hangs_up_mid_read_as_a_screen_to_read_again() {
        let (fixture, _) = Fixture::new(FakeHost::default(), |_| {});
        let (read, asked) = block_on(async {
            let listener = UnixListener::bind(fixture.socket(&id(1))).unwrap();
            let hello = hello_of(&id(1));
            let mut serving = JoinSet::new();
            serving.spawn(async move {
                let (stream, _) = listener.accept().await.unwrap();
                let mut holder = FakeHolder::new(stream);
                drop(holder.answer_hello_with(|h| *h = hello).await);
                // It takes the read, then hangs up without answering it.
                holder.request().await
            });
            let at = reference(&fixture, &id(1));
            let read = fixture.runtime.screen(&at, Count::new(0).unwrap()).await;
            let asked = serving.join_next().await.unwrap().unwrap();
            fixture.runtime.shutdown().await;
            (read.map_err(|e| e.to_string()), asked)
        });
        assert!(matches!(asked, Request::Screen { .. }), "{asked:?}");
        assert_eq!(
            read,
            Err(format!(
                "terminal {}'s screen can't be read: holder connection ended: hung up",
                id(1)
            ))
        );
    }

    #[test]
    fn reads_a_holder_that_never_answers_a_screen_read_as_one_to_read_again_in_time() {
        let (fixture, _) = Fixture::new(FakeHost::default(), |o| {
            o.request = Duration::from_millis(50);
        });
        let (read, asked) = block_on(async {
            let listener = UnixListener::bind(fixture.socket(&id(1))).unwrap();
            let hello = hello_of(&id(1));
            let (release, released) = tokio::sync::oneshot::channel::<()>();
            let mut serving = JoinSet::new();
            serving.spawn(async move {
                let (stream, _) = listener.accept().await.unwrap();
                let mut holder = FakeHolder::new(stream);
                drop(holder.answer_hello_with(|h| *h = hello).await);
                // It takes the read and never answers it, holding the connection open.
                let asked = holder.request().await;
                drop(released.await);
                asked
            });
            let at = reference(&fixture, &id(1));
            // Bounded here too, so a read with no bound of its own fails this test's assertion
            // rather than waiting until the test is stuck.
            let read = tokio::time::timeout(
                Duration::from_secs(5),
                fixture.runtime.screen(&at, Count::new(0).unwrap()),
            )
            .await
            .map(|read| read.map_err(|e| e.to_string()));
            release.send(()).unwrap();
            let asked = serving.join_next().await.unwrap().unwrap();
            fixture.runtime.shutdown().await;
            (read, asked)
        });
        assert!(matches!(asked, Request::Screen { .. }), "{asked:?}");
        assert_eq!(
            read.map_err(|_| "the read waited past five seconds"),
            Ok(Err(format!(
                "terminal {}'s screen can't be read: its holder didn't answer in time",
                id(1)
            )))
        );
    }

    #[test]
    fn lists_each_holder_with_its_build_memory_and_scope_and_one_it_cant_speak_to_by_its_socket() {
        let (mut fixture, _) = Fixture::new(FakeHost::default(), |o| {
            o.install_dir = Some(PathBuf::from("/opt/bz/holder"));
        });
        let builds = block_on(async {
            fixture.serve(&id(1), Answering::Hello(Box::new(hello_of(&id(1)))));
            fixture.serve(&id(2), Answering::Outdated);
            fixture.runtime.builds().await.unwrap()
        });
        let listed: Vec<_> = builds
            .iter()
            .map(|b| {
                (
                    b.terminal_id.clone(),
                    b.build.as_deref(),
                    b.contained,
                    b.holder_pid.map(Pid::get),
                    b.stats.map(|s| s.rss),
                )
            })
            .collect();
        assert_eq!(
            listed,
            [
                (
                    id(1),
                    Some("0123456789abcdef"),
                    Some(true),
                    Some(4242),
                    Some(Some(8192.try_into().unwrap()))
                ),
                (id(2), None, None, None, None),
            ]
        );
    }

    #[test]
    fn writes_the_scope_unit_from_the_kernels_randomness() {
        let (a, b) = (unit_random(), unit_random());
        assert_ne!(a, b);
        assert_eq!(a.len(), 16);
    }
}
