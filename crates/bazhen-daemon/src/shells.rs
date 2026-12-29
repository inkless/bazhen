//! Shell terminals: opening, closing, restarting and renaming them, and closing one at once when
//! its shell exits. Commands on one shell run one at a time. A shell beside an agent opens in its
//! directory, in the agent's turn, so the agent's close sees it.
//!
//! - `reconcile`: what a restarted daemon makes of the shells it finds, and those it doesn't;
//! - `foreground`: what each running shell's foreground holds, kept current from process facts;
//! - `integration`: the snippets shells source to report the lines they run;
//! - `reports`: what a shell's integration reports, proved with the shell's own token;
//! - `retype`: the lines restarts type back into their new shells, held until the first prompt.
//! - `with_agent`: closing an agent with its linked shells, keeping those it names standalone.

pub(crate) mod foreground;
pub(crate) mod integration;
pub(crate) mod reconcile;
pub(crate) mod reports;
pub(crate) mod retype;
pub(crate) mod strays;
mod theme;
pub(crate) mod with_agent;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::future::Future;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use bazhen_protocol::agents::{AgentState, CWD_MAX_BYTES};
use bazhen_protocol::events::{
    RuntimeRefPayload, TerminalClosed, TerminalClosedReason, TerminalFailed, TerminalFailedReason,
    TerminalIncarnation, TerminalOpened, TerminalRenamed,
};
use bazhen_protocol::ids::{AgentId, DeviceId, TerminalId};
use bazhen_protocol::record::Record;
use bazhen_protocol::shells::{
    BusyShell, CloseShellRequest, OpenShellRequest, RenameShellRequest, RestartShellRequest,
    ShellCommand, ShellCommandResponse, TerminalState, TuiTheme, UnlinkShellRequest,
    shell_commands,
};
use bazhen_protocol::theme::Colours;
use bazhen_store::{
    Actor, AppendError, NewEvent, OnceError, ShellRow, TerminalChange, Writer as StoreWriter,
};
use rustix::process::Pid;
use serde::Serialize;
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;

use self::integration::Integration;
use self::reports::new_shell_token;
use self::retype::{PendingRetypes, Typing};
use crate::budget::{Budget, Counts, TerminalLimit};
use crate::doing::{Doing, Subject, unconfirmed_words, unservable_words};
use crate::stays::Stays;
use crate::terminals::{
    Event, Exit, Kind, NewTerminal, Recorded, ShellsFound, TerminalError, Terminals,
};
use crate::turns::Turns;
use crate::writer::Writer;

/// The runtime every shell this daemon opens is created on.
pub(crate) const RUNTIME: &str = "holder";

/// Why a command on a shell did nothing, in the kinds its answer tells apart.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub(crate) enum ShellError {
    /// The request breaks a rule, or names a directory that isn't one.
    #[error("{0}")]
    Invalid(String),
    #[error(transparent)]
    Limit(#[from] TerminalLimit),
    #[error("idempotency key {0} was first used for a different request")]
    Idempotency(String),
    #[error("no shell {0}")]
    Unknown(String),
    #[error("no agent {0}")]
    UnknownAgent(String),
    /// Its state doesn't allow the command, or its terminal isn't the one recorded.
    #[error("{0}")]
    Conflict(String),
    #[error("shell {id} is at generation {generation}")]
    Stale { id: String, generation: u64 },
    /// Something other than the shell runs in it, so a close must be confirmed.
    #[error("{message}")]
    Busy {
        message: String,
        busy: Vec<BusyShell>,
    },
    /// The runtime could not open it; it is recorded failed.
    #[error("shell {0} failed to open")]
    OpenFailed(String),
    #[error("{0}")]
    ServerUnconfirmed(String),
    #[error("{0}")]
    NeedsRestart(String),
    /// A close already recorded couldn't be finished for `why`: it stands, and `stays` says what
    /// finishes it.
    #[error("{why}. {stays}")]
    Closing { why: Box<Self>, stays: Stays },
    /// The runtime could not act just now; the command can be repeated.
    #[error("{0}")]
    Unavailable(String),
    /// A failure no command expects, which is the daemon's.
    #[error("{0}")]
    Internal(String),
}

impl From<rusqlite::Error> for ShellError {
    fn from(err: rusqlite::Error) -> Self {
        Self::Internal(err.to_string())
    }
}

impl From<AppendError> for ShellError {
    fn from(err: AppendError) -> Self {
        Self::Internal(err.to_string())
    }
}

impl From<OnceError> for ShellError {
    fn from(err: OnceError) -> Self {
        match err {
            OnceError::Conflict(key) => Self::Idempotency(key),
            other => Self::Internal(other.to_string()),
        }
    }
}

impl From<crate::writer::Closed> for ShellError {
    fn from(err: crate::writer::Closed) -> Self {
        Self::Internal(err.to_string())
    }
}

/// The runtime's failure as a command on shell `id` answers it, in the words of what the command
/// was doing. A shell has no exited state to be in, so a process found not as expected is a
/// replaced one.
fn from_runtime(id: &str, doing: Doing, cause: TerminalError) -> ShellError {
    match cause {
        TerminalError::Stale(_) | TerminalError::Gone(_) | TerminalError::ProcessState(_) => {
            ShellError::Conflict(format!(
                "shell {id}'s terminal is not the one recorded; its holder has changed"
            ))
        }
        TerminalError::Unservable {
            protocol,
            holder_pid,
        } => ShellError::NeedsRestart(unservable_words(
            Subject::Shell,
            id,
            doing,
            &protocol,
            holder_pid,
        )),
        TerminalError::Unconfirmed(_) => {
            ShellError::ServerUnconfirmed(unconfirmed_words(Subject::Shell, id, doing))
        }
        // A screen read's own failures among them, which no command on a shell meets.
        other @ (TerminalError::Other(_)
        | TerminalError::Unknown(_)
        | TerminalError::Unreachable(_)
        | TerminalError::Predates { .. }
        | TerminalError::Unreadable { .. }) => ShellError::Unavailable(format!(
            "could not reach the environment running shell {id}: {other}"
        )),
    }
}

/// The request as the idempotency key keeps it, as `JSON.stringify` writes
/// `{ command, terminalId, ...req }`: the command first, then the shell, then the request's keys
/// in its schema's order.
#[derive(Serialize)]
struct Asked<'a, R> {
    command: &'a str,
    #[serde(rename = "terminalId", skip_serializing_if = "Option::is_none")]
    terminal_id: Option<&'a str>,
    #[serde(flatten)]
    request: &'a R,
}

fn asked<R: Serialize>(
    command: &str,
    terminal_id: Option<&str>,
    request: &R,
) -> Result<String, ShellError> {
    serde_json::to_string(&Asked {
        command,
        terminal_id,
        request,
    })
    .map_err(|e| ShellError::Internal(e.to_string()))
}

/// `path` with `.` and `..` taken out and its slashes single, as Node's `path.join` leaves one.
fn normalized(path: &Path) -> PathBuf {
    let mut out = PathBuf::from("/");
    for part in path.components() {
        match part {
            Component::Normal(name) => out.push(name),
            Component::ParentDir => {
                out.pop();
            }
            Component::RootDir | Component::CurDir | Component::Prefix(_) => {}
        }
    }
    out
}

/// The directory a launch asked for, as the daemon will use it. A leading `~` is the daemon user's
/// home, as a shell reads it; anything else must be absolute, and an existing directory. A refusal
/// says it as it was asked for.
pub(crate) fn resolve_directory(requested: &str, home: &str) -> Result<String, ShellError> {
    let path = if requested == "~" {
        home.to_owned()
    } else if let Some(rest) = requested.strip_prefix("~/") {
        // Joined as text, as `path.join` joins: a path's own join would take `~//tmp` for `/tmp`.
        let mut joined = normalized(Path::new(&format!("{home}/{rest}")))
            .to_string_lossy()
            .into_owned();
        // `path.join` keeps a trailing slash, as `~/work/` asks.
        if rest.ends_with('/') && !joined.ends_with('/') {
            joined.push('/');
        }
        joined
    } else {
        requested.to_owned()
    };
    if !path.starts_with('/') {
        return Err(ShellError::Invalid(format!(
            "\"{requested}\" is not a full path: start it with / or ~/"
        )));
    }
    if path.len() > CWD_MAX_BYTES {
        return Err(ShellError::Invalid(format!(
            "a folder's path is at most {CWD_MAX_BYTES} bytes; this one is {}",
            path.len()
        )));
    }
    match std::fs::metadata(&path) {
        Ok(found) if found.is_dir() => Ok(path),
        Ok(_) => Err(ShellError::Invalid(format!(
            "{requested} is not a directory"
        ))),
        // Only a missing path is the request's fault; anything else, such as EACCES, is the
        // daemon's.
        Err(err)
            if matches!(
                err.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
            ) =>
        {
            Err(ShellError::Invalid(format!("{requested} does not exist")))
        }
        Err(err) => Err(ShellError::Internal(format!(
            "{requested} can't be read: {err}"
        ))),
    }
}

/// What a shell's lifecycle needs.
#[derive(Debug)]
pub(crate) struct ShellsDeps {
    pub(crate) store: Writer,
    pub(crate) terminals: Arc<dyn Terminals>,
    pub(crate) budget: Arc<Budget>,
    /// The daemon user's home: a shell's default directory, and what `~` names.
    pub(crate) home: String,
    /// The shell a new terminal tab would run.
    pub(crate) shell: String,
    /// The daemon's socket, handed to every shell as `BAZHEN_SOCKET`.
    pub(crate) socket: String,
    /// The daemon's tasks, which every command runs on to its end.
    pub(crate) tracker: TaskTracker,
    /// The daemon's stop, which ends a wait for a restarted shell's prompt.
    pub(crate) stop: CancellationToken,
    /// With `shells.retype_last_command` on, what each new shell reports its lines with; without
    /// it, shells report nothing.
    pub(crate) integration: Option<Integration>,
    /// How many of the shells' reports wait to be handled at most: as many as the socket serves
    /// connections. The report routes are served there alone, and a connection has one request at a
    /// time, so it is every report that can be waiting while its hook waits too. A hook that hangs up
    /// frees its connection for another while its report still waits, so more can come behind a slow
    /// store: those wait for room, and no more work than this is held. Nothing caps the rate on a
    /// connection, so this is the bound.
    pub(crate) reports_waiting: usize,
    /// Commands on shells and agents, one at a time by what each acts on, shared with the
    /// agents.
    pub(crate) turns: Arc<Turns>,
}

/// How long an exited shell's failed close waits to be tried again, at first and at most.
const RETRY_FIRST: Duration = Duration::from_millis(100);
const RETRY_MOST: Duration = Duration::from_secs(30);

/// Why an exited shell's terminal wasn't ended.
#[derive(Debug)]
enum Unended {
    /// A later try may end it: its runtime or the store couldn't be reached just now.
    Again(ShellError),
    /// No try can: it has no terminal recorded, or what runs there is provably not the one
    /// recorded or speaks no protocol this build does, the failures a forced close can't record
    /// past either. The shell stays `state`.
    Never {
        state: TerminalState,
        err: ShellError,
    },
}

impl From<ShellError> for Unended {
    fn from(err: ShellError) -> Self {
        Self::Again(err)
    }
}

/// Shell terminals: whoever can reach the daemon's API can open and close them, confirming a
/// busy close included, as with agents' own commands.
#[derive(Debug)]
pub(crate) struct Shells {
    deps: ShellsDeps,
    /// Exited shells whose terminal couldn't be ended and is being tried again, by terminal and
    /// generation, each said once. One no try can end is said once as it is given up, and not
    /// kept, since nothing tries it again.
    unended: Mutex<HashSet<String>>,
    /// The last failure of a read of the shells' foregrounds, so a lasting one is said once.
    foreground_fault: Mutex<Option<String>>,
    /// Which terminals need a restart, as last read.
    restarts: crate::restarts::Restarts,
    /// What has the views show a new theme, which no event tells of.
    nudge: crate::nudge::Nudge,
    /// The terminals of agents a command held as the theme changed, each to be drawn after it.
    undrawn: Mutex<HashSet<String>>,
    /// The lines restarts are to type back, each until its new shell's first prompt.
    retypes: PendingRetypes,
    /// What handles the shells' reports, each to its end.
    keeper: self::reports::Keeper,
    /// The shells the start's reconcile read and couldn't yet settle, and those a close since left
    /// closing, by id, tried again each tick, and what the last try of them said.
    unreconciled: Mutex<reconcile::Unreconciled>,
    /// The holders of ended shells whose close failed, each tried again after a backoff and said
    /// once.
    strays: Mutex<strays::Strays>,
    /// When this daemon started: nothing it didn't start could start a terminal after it.
    started: std::time::Instant,
    /// `started`, on the clock the store's times are on, for the deadlines served.
    started_at: jiff::Timestamp,
    /// How long after `started` a shell a daemon before it was opening, its start neither seen
    /// nor proved never to have been, is given up: recorded closing, to be closed once its holder
    /// answers or is proved never to have started. A shell this daemon opened is given up as long
    /// after its own opening.
    give_up: Duration,
    /// When each shell this daemon opened began opening, while it may still be opening.
    opening: Mutex<HashMap<String, std::time::Instant>>,
    /// What a test holds of each start between its record and its turn.
    #[cfg(test)]
    opens_held: Option<crate::terminals::fake::Held>,
}

/// How long after the daemon starts it gives up on a shell a daemon before it was opening:
/// far past any holder's hello deadline, so one whose socket still answers but can't be read
/// is hung rather than slow, and past any one read's bound, so a holder briefly unreadable
/// elsewhere has answered first.
const START_GIVE_UP: Duration = Duration::from_mins(2);

/// A new shell, as `start` opens it.
struct Opening {
    cwd: String,
    /// The agent it closes with.
    linked_agent_id: Option<AgentId>,
    cols: Option<u16>,
    rows: Option<u16>,
    restart_of: Option<TerminalId>,
    /// The paired device that asked for it, which its environment names.
    opened_by: Option<DeviceId>,
    /// A line to type at its first prompt.
    retype: Option<String>,
}

/// The line may hold a secret typed at the shell's prompt, so only whether there is one is shown.
impl std::fmt::Debug for Opening {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Opening")
            .field("cwd", &self.cwd)
            .field("linked_agent_id", &self.linked_agent_id)
            .field("cols", &self.cols)
            .field("rows", &self.rows)
            .field("restart_of", &self.restart_of)
            .field("opened_by", &self.opened_by)
            .field(
                "retype",
                &self.retype.as_ref().map(|_| format_args!("<withheld>")),
            )
            .finish()
    }
}

/// A command's last step: an answer made already, or changes to record with the key's answer.
#[derive(Debug)]
enum Last {
    Answer(ShellCommandResponse),
    Record {
        done: Vec<u64>,
        then: Vec<TerminalChange>,
    },
}

/// A command past its checks: the first answer to its key, or the shell to act on.
#[derive(Debug)]
enum Begun {
    Prior(ShellCommandResponse),
    Found(ShellRow),
}

fn recorded(found: &ShellRow) -> Option<Recorded> {
    Some(Recorded {
        terminal_id: found.id.clone(),
        locator: found.locator.clone()?,
    })
}

/// What a forced close leaves running, as its log line says it.
fn still_running(found: &ShellRow) -> String {
    let pid = found
        .locator
        .as_deref()
        .and_then(|text| serde_json::from_str::<Record<String>>(text).ok())
        .and_then(|locator| {
            locator
                .entries()
                .iter()
                .find(|(key, _)| key == "holderPid")
                .map(|(_, pid)| pid.clone())
        })
        .unwrap_or_else(|| "unknown".to_owned());
    format!("its holder (pid {pid}) may still be running it")
}

fn offers(command: ShellCommand) -> impl Fn(&ShellRow) -> bool {
    move |found| shell_commands(found.state, found.linked_agent_id.is_some()).contains(&command)
}

/// The states of an agent a shell may be opened beside (`LINKABLE`): those before its close.
const LINKABLE: [AgentState; 3] = [
    AgentState::Starting,
    AgentState::Running,
    AgentState::Exited,
];

/// The keys of a locator that name the process in a terminal, which a later one changes; every
/// other key names what runs it, the same for each of its processes.
const PROCESS_KEYS: [&str; 3] = ["generation", "childPid", "childStart"];
/// The key of a locator's holder mark, which a daemon records only where it read one: two locators
/// of one holder may have it or not, but two that both have it and differ are of two launches at
/// that pid.
const HOLDER_MARK: &str = "holderMark";

/// The largest integer JavaScript's `Number` holds exactly, past which a generation can't be
/// counted as the TypeScript daemon counted one.
const MAX_SAFE_INTEGER: u64 = (1 << 53) - 1;

/// A locator's generation, where it is a whole number the daemon can count, as it records one.
pub(crate) fn generation_of(locator: &Record<String>) -> Option<u64> {
    let (_, text) = locator
        .entries()
        .iter()
        .find(|(key, _)| key == "generation")?;
    let whole = text == "0" || (!text.starts_with('0') && text.bytes().all(|b| b.is_ascii_digit()));
    text.parse()
        .ok()
        .filter(|n| whole && *n <= MAX_SAFE_INTEGER)
}

pub(crate) fn locator_of(terminal: &Recorded) -> Option<Record<String>> {
    serde_json::from_str(&terminal.locator).ok()
}

fn value_of<'a>(locator: &'a Record<String>, key: &str) -> Option<&'a str> {
    locator
        .entries()
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.as_str())
}

/// Whether two locators are the same in every key but a process's and the mark.
fn same_unmarked_holder(before: &Record<String>, after: &Record<String>) -> bool {
    before
        .entries()
        .iter()
        .chain(after.entries())
        .map(|(key, _)| key.as_str())
        .filter(|key| !PROCESS_KEYS.contains(key) && *key != HOLDER_MARK)
        .all(|key| value_of(before, key) == value_of(after, key))
}

fn marks_differ(before: &Record<String>, after: &Record<String>) -> bool {
    matches!(
        (value_of(before, HOLDER_MARK), value_of(after, HOLDER_MARK)),
        (Some(a), Some(b)) if a != b
    )
}

/// Whether two locators name one holder: the same in every key but a process's, and in its mark
/// where both have one.
fn same_holder(before: &Record<String>, after: &Record<String>) -> bool {
    same_unmarked_holder(before, after) && !marks_differ(before, after)
}

/// Whether `found` is at the socket, pid and start of the holder `recorded` names, but with a
/// mark not the one recorded: another launch at that pid, never a process of the recorded holder.
pub(crate) fn another_launch(recorded: Option<&Recorded>, found: &Recorded) -> bool {
    let (Some(before), Some(after)) = (recorded.and_then(locator_of), locator_of(found)) else {
        return false;
    };
    same_unmarked_holder(&before, &after) && marks_differ(&before, &after)
}

/// Whether `found` is a later process of the terminal `recorded` names, run by the same holder
/// one the daemon didn't start when `recorded` is the latest it did.
pub(crate) fn later_generation(recorded: &Recorded, found: &Recorded) -> bool {
    let (Some(before), Some(after)) = (locator_of(recorded), locator_of(found)) else {
        return false;
    };
    match (generation_of(&before), generation_of(&after)) {
        (Some(before_gen), Some(after_gen)) => {
            found.terminal_id == recorded.terminal_id
                && same_holder(&before, &after)
                && after_gen > before_gen
        }
        _ => false,
    }
}

/// `found`, a locator the runtime read of the holder `recorded` names, with the mark `recorded`
/// has where `found` has none: a listing that couldn't prove the mark doesn't take it from the
/// record, or the guard would check that holder by its start alone from then on.
pub(crate) fn with_recorded_mark(
    recorded: Option<&Recorded>,
    found: Record<String>,
) -> Record<String> {
    let Some(before) = recorded.and_then(locator_of) else {
        return found;
    };
    match value_of(&before, HOLDER_MARK) {
        Some(mark) if value_of(&found, HOLDER_MARK).is_none() && same_holder(&before, &found) => {
            let mut entries = found.entries().to_vec();
            entries.push((HOLDER_MARK.to_owned(), mark.to_owned()));
            Record::new(entries)
        }
        _ => found,
    }
}

/// Whether a running shell's terminal runs `at` as a process started outside the daemon: a later
/// generation of the same holder than its record names, past the one the store counts (`adopts`).
fn adopts(found: &ShellRow, at: &Recorded) -> bool {
    found.state == TerminalState::Running
        && found.runtime.as_deref() == Some(RUNTIME)
        && recorded(found).is_some_and(|before| later_generation(&before, at))
        && locator_of(at)
            .and_then(|locator| generation_of(&locator))
            .is_some_and(|generation| generation > found.generation)
}

/// `at` as `found`'s adoption records it, keeping the mark its record has (`with_recorded_mark`).
fn adopted(found: &ShellRow, at: &Recorded) -> Result<TerminalChange, ShellError> {
    let mut incarnation = incarnation(at)?;
    incarnation.runtime_ref.locator =
        with_recorded_mark(recorded(found).as_ref(), incarnation.runtime_ref.locator);
    Ok(TerminalChange::ProcessAdopted(incarnation))
}

/// `terminal` as an event records the incarnation the runtime runs it in.
fn incarnation(terminal: &Recorded) -> Result<TerminalIncarnation, ShellError> {
    let locator = serde_json::from_str(&terminal.locator)
        .map_err(|e| ShellError::Internal(format!("its locator isn't one: {e}")))?;
    Ok(TerminalIncarnation {
        runtime_ref: RuntimeRefPayload {
            runtime: RUNTIME.to_owned(),
            locator,
        },
    })
}

impl Shells {
    pub(crate) fn new(deps: ShellsDeps) -> Self {
        let retypes = PendingRetypes::new(deps.tracker.clone(), deps.stop.clone());
        Self {
            retypes,
            deps,
            unended: Mutex::new(HashSet::new()),
            foreground_fault: Mutex::new(None),
            restarts: crate::restarts::Restarts::default(),
            nudge: crate::nudge::Nudge::default(),
            undrawn: Mutex::new(HashSet::new()),
            keeper: self::reports::Keeper::default(),
            unreconciled: Mutex::new(reconcile::Unreconciled::default()),
            strays: Mutex::new(strays::Strays::default()),
            started: std::time::Instant::now(),
            started_at: jiff::Timestamp::now(),
            give_up: START_GIVE_UP,
            opening: Mutex::new(HashMap::new()),
            #[cfg(test)]
            opens_held: None,
        }
    }

    /// Notes that this daemon began opening the shell `id` names now.
    pub(crate) fn began_opening(&self, id: &str) {
        self.opening
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(id.to_owned(), std::time::Instant::now());
    }

    /// When a shell still opening is given up on, as the snapshot serves it.
    pub(crate) fn opening_give_up(&self) -> bazhen_store::OpeningGiveUp {
        bazhen_store::OpeningGiveUp {
            from: self.started_at,
            after: self.give_up,
        }
    }

    /// These shells, giving up `after` a shell's opening or the daemon's start, whichever is
    /// later, rather than `START_GIVE_UP`.
    #[cfg(test)]
    pub(crate) fn giving_up(mut self, after: Duration) -> Self {
        self.give_up = after;
        self
    }

    /// These shells, each start held by `held` between its record and its turn.
    #[cfg(test)]
    pub(crate) fn holding_opens(mut self, held: crate::terminals::fake::Held) -> Self {
        self.opens_held = Some(held);
        self
    }

    /// Whether nothing answers for the shell `id` names, whose start recorded nothing to prove it
    /// gone by, and nothing will: a daemon before this one opened it, so nothing could start it
    /// after this one started.
    async fn unstarted(&self, id: &TerminalId) -> bool {
        self.deps.terminals.unstarted(id, self.started).await
    }

    /// The turns its commands take, which the agents share.
    #[cfg(test)]
    pub(crate) fn turns(&self) -> &Arc<crate::turns::Turns> {
        &self.deps.turns
    }

    /// Whether new shells report the lines they run, so a lost one's can be typed back.
    pub(crate) fn reports(&self) -> bool {
        self.deps.integration.is_some()
    }

    /// The same shells, nudging `nudge` as the theme changes, and as a read proves a holder to end
    /// or proves one no more.
    pub(crate) fn nudging(self, nudge: crate::nudge::Nudge) -> Self {
        Self {
            restarts: crate::restarts::Restarts::nudging(nudge.clone()),
            nudge,
            ..self
        }
    }

    /// Which terminals need a restart, as last read.
    pub(crate) fn restarts(&self) -> &crate::restarts::Restarts {
        &self.restarts
    }

    /// Reads again which terminals need a restart, recording each change.
    ///
    /// # Errors
    ///
    /// When the runtime or the store can't be read: nothing changes.
    pub(crate) async fn sweep_restarts(&self) -> Result<(), String> {
        self.restarts
            .sweep(&self.deps.store, self.deps.terminals.as_ref())
            .await
    }

    pub(crate) fn terminals(&self) -> &Arc<dyn Terminals> {
        &self.deps.terminals
    }

    pub(crate) fn budget(&self) -> &Arc<Budget> {
        &self.deps.budget
    }

    /// Runs `command` to its end on the daemon's tasks, whether or not its caller waits for the
    /// answer: a client that goes away mid-command would otherwise leave a shell recorded opened
    /// and never running, holding its slot in the budget, as the TypeScript daemon's promise,
    /// which ran on, never did.
    pub(crate) async fn completing<T, F>(
        self: &Arc<Self>,
        command: impl FnOnce(Arc<Self>) -> F,
    ) -> Result<T, ShellError>
    where
        F: Future<Output = Result<T, ShellError>> + Send + 'static,
        T: Send + 'static,
    {
        self.deps
            .tracker
            .spawn(command(Arc::clone(self)))
            .await
            .map_err(|err| {
                ShellError::Internal(format!("a shell's command {}", crate::joined::ended(&err)))
            })?
    }

    async fn write<T: Send + 'static>(
        &self,
        job: impl FnOnce(&StoreWriter<'_>) -> Result<T, ShellError> + Send + 'static,
    ) -> Result<T, ShellError> {
        self.deps.store.run(move |store| store.write(job)).await?
    }

    async fn shell(&self, id: &str) -> Result<Option<ShellRow>, ShellError> {
        let id = id.to_owned();
        Ok(self
            .deps
            .store
            .run(move |store| store.reads().shell(&id))
            .await??)
    }

    async fn record(
        &self,
        terminal: &TerminalId,
        actor: Actor,
        change: TerminalChange,
    ) -> Result<u64, ShellError> {
        let terminal = terminal.clone();
        self.write(move |w| {
            Ok(w.append(&NewEvent::Terminal {
                terminal,
                actor,
                change,
            })?)
        })
        .await
    }

    /// The first answer to `key`, unless the shell it named has failed to open, which a repeat
    /// says again.
    async fn replayed(
        &self,
        key: &str,
        request: &str,
    ) -> Result<Option<ShellCommandResponse>, ShellError> {
        let (key, request) = (key.to_owned(), request.to_owned());
        let prior = self
            .write(move |w| Ok(w.replay::<ShellCommandResponse>(&key, &request)?))
            .await?;
        let Some(prior) = prior else { return Ok(None) };
        self.unless_failed(prior).await.map(Some)
    }

    async fn unless_failed(
        &self,
        prior: ShellCommandResponse,
    ) -> Result<ShellCommandResponse, ShellError> {
        let id = prior.terminal_id.as_str();
        match self.shell(id).await? {
            Some(found) if found.state == TerminalState::Failed => {
                Err(ShellError::OpenFailed(id.to_owned()))
            }
            _ => Ok(prior),
        }
    }

    /// Opens a shell, linked to a live agent in its directory or standalone. The terminal is
    /// recorded before the runtime starts it, and the key's answer with it, so a retry opens
    /// nothing new.
    pub(crate) async fn open(
        &self,
        req: &OpenShellRequest,
        opened_by: Option<DeviceId>,
    ) -> Result<ShellCommandResponse, ShellError> {
        // Without its size, which a repeat from a window resized since gives anew.
        let request = asked(
            "open",
            None,
            &OpenShellRequest {
                cols: None,
                rows: None,
                ..req.clone()
            },
        )?;
        // In the agent's turn, so a linked shell is opened wholly before or after its agent's
        // close, and that close always sees it.
        let _turn = match &req.linked_agent_id {
            Some(agent) => Some(self.deps.turns.take(agent.as_str()).await),
            None => None,
        };
        if let Some(prior) = self.replayed(&req.idempotency_key, &request).await? {
            return Ok(prior);
        }
        let (cwd, linked_agent_id) = match &req.linked_agent_id {
            Some(agent) => (self.linkable(agent).await?, Some(agent.clone())),
            None => (
                resolve_directory(req.cwd.as_deref().unwrap_or("~"), &self.deps.home)?,
                None,
            ),
        };
        let opening = Opening {
            cwd,
            linked_agent_id,
            cols: req.cols,
            rows: req.rows,
            restart_of: None,
            opened_by,
            retype: None,
        };
        self.start(opening, &req.idempotency_key, &request).await
    }

    /// The directory a shell linked to `agent` opens in, the agent's own: refused for an agent the
    /// store doesn't know, or one closing or gone.
    async fn linkable(&self, agent: &AgentId) -> Result<String, ShellError> {
        let id = agent.as_str().to_owned();
        let (found, cwd, elsewhere) = self
            .deps
            .store
            .run(move |store| {
                let reads = store.reads();
                let elsewhere = reads.works_elsewhere(&id)?;
                Ok::<_, rusqlite::Error>((
                    reads.agent_terminal(&id)?,
                    reads.agent_cwd(&id)?,
                    elsewhere,
                ))
            })
            .await??;
        let (Some(found), Some(cwd)) = (found, cwd) else {
            return Err(ShellError::UnknownAgent(agent.as_str().to_owned()));
        };
        if elsewhere {
            return Err(ShellError::Conflict(format!(
                "agent {agent} works on another computer, where Bazhen opens no shell"
            )));
        }
        if !LINKABLE.contains(&found.state) {
            return Err(ShellError::Conflict(format!(
                "agent {agent} is {}",
                found.state.as_str()
            )));
        }
        Ok(cwd)
    }

    /// `agent`, while a shell may still be opened beside it, for a restart to link its new shell
    /// to; `None` once it is closing or gone.
    async fn still_linkable(&self, agent: AgentId) -> Result<Option<AgentId>, ShellError> {
        let id = agent.as_str().to_owned();
        let found = self
            .deps
            .store
            .run(move |store| store.reads().agent_terminal(&id))
            .await??;
        Ok(found
            .filter(|found| LINKABLE.contains(&found.state))
            .map(|_| agent))
    }

    /// Records a new shell, admitted by the budget and answered under `key` in the one
    /// transaction, then starts it on the runtime and records it running, or failed.
    async fn start(
        &self,
        opening: Opening,
        key: &str,
        request: &str,
    ) -> Result<ShellCommandResponse, ShellError> {
        let budget = Arc::clone(&self.deps.budget);
        let (key, request) = (key.to_owned(), request.to_owned());
        let (cwd, linked_agent_id, restart_of) = (
            opening.cwd.clone(),
            opening.linked_agent_id.clone(),
            opening.restart_of.clone(),
        );
        let (cols, rows) = (opening.cols, opening.rows);
        let reporting = self
            .deps
            .integration
            .as_ref()
            .map(|_| new_shell_token())
            .transpose()?;
        let hash = reporting.as_ref().map(|reporting| reporting.hash.clone());
        let opened = self
            .write(move |w| {
                // Under the same transaction as the record, so two opens with one key make one.
                if let Some(prior) = w.replay::<ShellCommandResponse>(&key, &request)? {
                    return Ok(Err(prior));
                }
                let reads = w.reads();
                budget.admit(Counts {
                    open: reads.open_terminals()?,
                    starting: reads.starting_terminals()?,
                })?;
                let terminal = w.mint_terminal()?;
                let payload = TerminalOpened {
                    environment_id: w.local_environment()?,
                    cwd,
                    linked_agent_id,
                    theme: Some(reads.themed()?.look),
                    restart_of,
                    runtime: Some(RUNTIME.to_owned()),
                };
                let id = w.append(&NewEvent::Terminal {
                    terminal: terminal.clone(),
                    actor: Actor::User,
                    change: TerminalChange::Opened(payload),
                })?;
                if let Some(hash) = &hash {
                    w.note_shell_token(terminal.as_str(), hash)?;
                }
                w.note_terminal_size(terminal.as_str(), cols, rows)?;
                let response = ShellCommandResponse {
                    terminal_id: terminal,
                    event_ids: vec![id],
                };
                w.answered(&key, &request, &response)?;
                Ok(Ok(response))
            })
            .await?;
        let opened = match opened {
            Ok(opened) => opened,
            Err(prior) => return self.unless_failed(prior).await,
        };
        let terminal = opened.terminal_id.clone();
        self.began_opening(terminal.as_str());
        #[cfg(test)]
        crate::terminals::fake::Held::pass(self.opens_held.clone()).await;
        // Held until it is recorded running or failed: an exit told while the runtime still
        // starts it waits, and then finds it running, to close.
        let _turn = self.deps.turns.take(terminal.as_str()).await;
        // A close can take the turn first, once the record is seen: nothing is started for the
        // shell it ends, which nothing would then close.
        let Some(found) = self.still_opening(&terminal).await? else {
            return Ok(opened);
        };
        // Held before the shell starts, which may reach its prompt before its start answers here.
        if let Some(line) = opening.retype.clone() {
            self.retypes.hold(terminal.as_str(), line);
        }
        let drawn = self.deps.store.run(|store| store.reads().drawn());
        let spec = self.spec(
            &terminal,
            opening,
            (found.theme, drawn.await??.colours),
            reporting.map(|reporting| reporting.token),
        );
        match self.deps.terminals.create(spec).await {
            Err(cause) => {
                tracing::error!("bazhen: shell {terminal} failed to open: {cause}");
                self.retypes.drop(terminal.as_str());
                self.sweep_strays_soon();
                self.record(
                    &terminal,
                    Actor::User,
                    TerminalChange::Failed(TerminalFailed {
                        reason: TerminalFailedReason::OpenRejected,
                    }),
                )
                .await?;
                Err(ShellError::OpenFailed(terminal.as_str().to_owned()))
            }
            Ok(locator) => {
                let started = self.started(opened, locator).await;
                if let Err(cause) = &started {
                    self.retypes.unrecorded(terminal.as_str(), cause);
                }
                started
            }
        }
    }

    /// The shell `terminal`, recorded opening and in its turn, while it is still to be started. A
    /// close that took its turn first ended it, or left it closing unable to prove nothing
    /// started: nothing did, so it is recorded closed here.
    async fn still_opening(&self, terminal: &TerminalId) -> Result<Option<ShellRow>, ShellError> {
        let found = self.shell(terminal.as_str()).await?;
        match found.as_ref().map(|found| found.state) {
            Some(TerminalState::Creating) => Ok(found),
            Some(TerminalState::Closing) => {
                let closed = TerminalChange::Closed(TerminalClosed {
                    reason: TerminalClosedReason::User,
                });
                self.record(terminal, Actor::User, closed).await?;
                Ok(None)
            }
            _ => Ok(None),
        }
    }

    /// Records the shell `opened` running at `locator`, and types a line held for it once it
    /// has reported its prompt.
    async fn started(
        &self,
        opened: ShellCommandResponse,
        locator: Record<String>,
    ) -> Result<ShellCommandResponse, ShellError> {
        let terminal = opened.terminal_id;
        let at = Recorded {
            terminal_id: terminal.clone(),
            locator: serde_json::to_string(&locator)
                .map_err(|e| ShellError::Internal(format!("its locator isn't one: {e}")))?,
        };
        let running = self
            .record(
                &terminal,
                Actor::User,
                TerminalChange::Running(TerminalIncarnation {
                    runtime_ref: RuntimeRefPayload {
                        runtime: RUNTIME.to_owned(),
                        locator,
                    },
                }),
            )
            .await?;
        if let Some(typing) = self.retypes.opened(terminal.as_str(), at) {
            self.type_back(typing);
        }
        let mut event_ids = opened.event_ids;
        event_ids.push(running);
        Ok(ShellCommandResponse {
            terminal_id: terminal,
            event_ids,
        })
    }

    /// The user's shell as a login shell drawn as `look` says, told its terminal and the daemon's
    /// socket, the paired device that opened it, and, with `token`, what its integration reports
    /// with and where.
    fn spec(
        &self,
        terminal: &TerminalId,
        opening: Opening,
        (theme, colours): (Option<TuiTheme>, Colours),
        token: Option<String>,
    ) -> NewTerminal {
        let mut env = BTreeMap::from([
            (
                "BAZHEN_TERMINAL_ID".to_owned(),
                terminal.as_str().to_owned(),
            ),
            ("BAZHEN_SOCKET".to_owned(), self.deps.socket.clone()),
        ]);
        if let Some(device) = opening.opened_by {
            env.insert("BAZHEN_DEVICE_ID".to_owned(), device.as_str().to_owned());
        }
        if let (Some(token), Some(integration)) = (token, &self.deps.integration) {
            env.insert("BAZHEN_SHELL_TOKEN".to_owned(), token);
            env.insert("BAZHEN_HOOK".to_owned(), integration.hook.clone());
            env.insert(
                "BAZHEN_SHELL_INTEGRATION".to_owned(),
                integration.dir.clone(),
            );
        }
        NewTerminal {
            terminal_id: terminal.clone(),
            kind: Kind::Shell {
                linked_agent_id: opening.linked_agent_id,
            },
            argv: vec![self.deps.shell.clone(), "-l".to_owned(), "-i".to_owned()],
            cwd: opening.cwd,
            env,
            theme,
            colours,
            cols: opening.cols,
            rows: opening.rows,
            generation: 0,
        }
    }

    /// A command's checks, under its shell's turn: a repeated key gets the first answer;
    /// otherwise the shell must be in a state the command accepts, at the generation it names.
    async fn begin(
        &self,
        id: &str,
        key: &str,
        request: &str,
        generation: Option<u64>,
        accepts: impl Fn(&ShellRow) -> bool,
    ) -> Result<Begun, ShellError> {
        if let Some(prior) = self.replayed(key, request).await? {
            return Ok(Begun::Prior(prior));
        }
        let found = self
            .shell(id)
            .await?
            .ok_or_else(|| ShellError::Unknown(id.to_owned()))?;
        if !accepts(&found) {
            return Err(ShellError::Conflict(format!(
                "shell {id} is {}",
                found.state.as_str()
            )));
        }
        if let Some(asked) = generation
            && asked != found.generation
        {
            return Err(ShellError::Stale {
                id: id.to_owned(),
                generation: found.generation,
            });
        }
        Ok(Begun::Found(found))
    }

    /// Records a command's last step with the key's answer, in one transaction.
    async fn finish(
        &self,
        terminal: &TerminalId,
        key: &str,
        request: &str,
        last: Last,
    ) -> Result<ShellCommandResponse, ShellError> {
        let (terminal, key, request) = (terminal.clone(), key.to_owned(), request.to_owned());
        self.write(move |w| {
            let response = match last {
                Last::Answer(response) => response,
                Last::Record { mut done, then } => {
                    for change in then {
                        done.push(w.append(&NewEvent::Terminal {
                            terminal: terminal.clone(),
                            actor: Actor::User,
                            change,
                        })?);
                    }
                    ShellCommandResponse {
                        terminal_id: terminal,
                        event_ids: done,
                    }
                }
            };
            w.answered(&key, &request, &response)?;
            Ok(response)
        })
        .await
    }

    /// Ends a shell and everything in it, asking first (`busy`) when the shell isn't what runs in
    /// its foreground, other than `caller`, the process asking. A lost shell is only taken off the
    /// list: there is nothing left to end. A failed one never started, so it is recorded closed at
    /// once, with no closing step.
    pub(crate) async fn close(
        &self,
        id: &str,
        req: &CloseShellRequest,
        caller: Option<Pid>,
    ) -> Result<ShellCommandResponse, ShellError> {
        let request = asked("close", Some(id), req)?;
        let key = &req.idempotency_key;
        let force = req.force == Some(true);
        let accepts = |found: &ShellRow| {
            found.state == TerminalState::Closed
                || if force {
                    found.state == TerminalState::Closing
                } else {
                    offers(ShellCommand::Close)(found)
                }
        };
        let _turn = self.deps.turns.take(id).await;
        let found = match self
            .begin(id, key, &request, Some(req.generation), accepts)
            .await?
        {
            Begun::Prior(prior) => return Ok(prior),
            Begun::Found(found) => found,
        };
        let last = if found.state == TerminalState::Closed {
            Last::Answer(ShellCommandResponse {
                terminal_id: found.id.clone(),
                event_ids: Vec::new(),
            })
        } else {
            if found.state == TerminalState::Running && req.confirm_busy != Some(true) {
                let confirmed = req.confirmed_program.as_deref();
                let subject = format!("shell {}", found.id);
                self.refuse_busy(&subject, [&found], |_| confirmed, caller)
                    .await?;
            }
            let mut done = Vec::new();
            let ended = matches!(found.state, TerminalState::Failed);
            if found.state != TerminalState::Closing && !ended {
                done.push(
                    self.record(&found.id, Actor::User, TerminalChange::Closing)
                        .await?,
                );
            }
            if found.state != TerminalState::Lost
                && !ended
                && let Err(err) = self.end(&found, force).await
            {
                return Err(self.unfinished(&found.id, err));
            }
            // A create with no clear answer may have left a holder, which the sweep ends now.
            if ended {
                self.sweep_strays_soon();
            }
            Last::Record {
                done,
                then: vec![TerminalChange::Closed(TerminalClosed {
                    reason: TerminalClosedReason::User,
                })],
            }
        };
        let closing = matches!(&last, Last::Record { .. }) && found.state != TerminalState::Failed;
        let finished = self.finish(&found.id, key, &request, last).await;
        finished.map_err(|err| {
            if closing {
                self.unfinished(&found.id, err)
            } else {
                err
            }
        })
    }

    /// The answer to a close of shell `id` that is recorded but failed for `err`: it stands, and is
    /// tried again each tick. A failure of the daemon's own is told in the log alone.
    fn unfinished(&self, id: &TerminalId, err: ShellError) -> ShellError {
        self.try_again(id);
        let (why, stays) = match err {
            ShellError::Closing { .. } => return err,
            ShellError::Internal(why) => {
                tracing::error!("bazhen: shell {id}: couldn't finish closing it: {why}");
                let said =
                    format!("Bazhen couldn't finish closing shell {id} just now; its log says why");
                (ShellError::Unavailable(said), Stays::Retried)
            }
            err => (err, Stays::Answers),
        };
        ShellError::Closing {
            why: Box::new(why),
            stays,
        }
    }

    /// Refuses a close while something other than its shell runs in any running one of `shells`,
    /// but for `caller`, the process asking, where it leads there, and the program `confirmed`
    /// says the user was shown running there and chose to end, naming `subject` and each busy
    /// shell. A shell already dead runs nothing.
    async fn refuse_busy<'a>(
        &self,
        subject: &str,
        shells: impl IntoIterator<Item = &'a ShellRow>,
        confirmed: impl Fn(&TerminalId) -> Option<&'a str>,
        caller: Option<Pid>,
    ) -> Result<(), ShellError> {
        let mut busy = Vec::new();
        for found in shells {
            let Some(terminal) = recorded(found).filter(|_| found.state == TerminalState::Running)
            else {
                continue;
            };
            let program = match self.deps.terminals.foreground(&terminal, caller).await {
                Ok(program) => program,
                // A shell already dead runs nothing, as one whose holder died with it: the close
                // ends what is left of it, where a refusal would leave the user no way past.
                Err(TerminalError::ProcessState(_) | TerminalError::Gone(_)) => None,
                Err(cause) => return Err(from_runtime(found.id.as_str(), Doing::Close, cause)),
            };
            match program {
                Some(program) if Some(program.as_str()) != confirmed(&found.id) => {
                    busy.push(BusyShell {
                        terminal_id: found.id.clone(),
                        program,
                    });
                }
                _ => {}
            }
        }
        if busy.is_empty() {
            return Ok(());
        }
        let programs: Vec<&str> = busy.iter().map(|b| b.program.as_str()).collect();
        let verb = if busy.len() == 1 { "is" } else { "are" };
        Err(ShellError::Busy {
            message: format!(
                "{} {verb} running in {subject}; close anyway to end it",
                programs.join(", ")
            ),
            busy,
        })
    }

    /// Ends the shell's terminal; a forced close records past what may still run it.
    async fn end(&self, found: &ShellRow, force: bool) -> Result<(), ShellError> {
        let Some(terminal) = recorded(found) else {
            return self.end_unrecorded(found, force).await;
        };
        self.close_at(found, &terminal, force).await
    }

    /// Ends a shell whose start recorded nowhere it runs, as one a daemon died opening: the
    /// holder the runtime lists for it, or nothing once nothing could start it. What can't be
    /// proved either way is left for force.
    async fn end_unrecorded(&self, found: &ShellRow, force: bool) -> Result<(), ShellError> {
        let why = match self
            .deps
            .terminals
            .shells()
            .await
            .and_then(ShellsFound::whole)
        {
            Ok(listed) => {
                if let Some(listed) = listed
                    .into_iter()
                    .find(|listed| listed.terminal.terminal_id == found.id)
                {
                    return self.close_at(found, &listed.terminal, force).await;
                }
                "nothing yet proves no holder started it".to_owned()
            }
            Err(err) => format!("its runtime's shells can't be read: {err}"),
        };
        if self.unstarted(&found.id).await {
            return Ok(());
        }
        let id = &found.id;
        if force {
            tracing::warn!("bazhen: shell {id} closed by force; its holder may run, as {why}");
            self.sweep_strays_soon();
            return Ok(());
        }
        Err(ShellError::Closing {
            why: Box::new(ShellError::ServerUnconfirmed(format!(
                "shell {id} may have started, and {why}"
            ))),
            stays: Stays::AnswersOrUnstarted {
                shell: Some(id.clone()),
            },
        })
    }

    /// Ends the shell's terminal where `terminal` says it runs.
    async fn close_at(
        &self,
        found: &ShellRow,
        terminal: &Recorded,
        force: bool,
    ) -> Result<(), ShellError> {
        match self.deps.terminals.close(terminal).await {
            Ok(()) => Ok(()),
            Err(cause) if force && cause.forceable() => {
                tracing::warn!(
                    "bazhen: shell {} closed by force; {}",
                    found.id,
                    still_running(found)
                );
                self.sweep_strays_soon();
                Ok(())
            }
            Err(cause) => {
                let stays = Stays::after(Some(&found.id), &cause);
                let why = from_runtime(found.id.as_str(), Doing::Closing, cause);
                Err(ShellError::Closing {
                    why: Box::new(why),
                    stays,
                })
            }
        }
    }

    /// Starts a new shell in a lost one's directory, and takes the lost one off the list once
    /// the new one runs: a restart that fails leaves it lost, to be restarted again. The answer
    /// names the new shell.
    pub(crate) async fn restart(
        &self,
        id: &str,
        req: &RestartShellRequest,
        opened_by: Option<DeviceId>,
    ) -> Result<ShellCommandResponse, ShellError> {
        let request = asked("restart", Some(id), req)?;
        let key = &req.idempotency_key;
        let _turn = self.deps.turns.take(id).await;
        let found = match self
            .begin(
                id,
                key,
                &request,
                Some(req.generation),
                offers(ShellCommand::Restart),
            )
            .await?
        {
            Begun::Prior(prior) => return Ok(prior),
            Begun::Found(found) => found,
        };
        let retype = if req.retype == Some(true) {
            Some(self.retypeable(&found).await?)
        } else {
            None
        };
        // As a linked open: in the agent's turn, so it can't link to an agent mid-close.
        let linked = found.linked_agent_id.as_deref().and_then(AgentId::parse);
        let _agent_turn = match &linked {
            Some(agent) => Some(self.deps.turns.take(agent.as_str()).await),
            None => None,
        };
        let linked_agent_id = match linked {
            Some(agent) => self.still_linkable(agent).await?,
            None => None,
        };
        let sized = found.id.clone();
        let (cols, rows) = self
            .deps
            .store
            .run(move |store| store.reads().terminal_size(sized.as_str()))
            .await??;
        let opening = Opening {
            cwd: self.restart_cwd(&found)?,
            linked_agent_id,
            cols,
            rows,
            restart_of: Some(found.id.clone()),
            opened_by,
            retype,
        };
        let response = self.start(opening, key, &request).await?;
        let old = found.id.clone();
        self.write(move |w| {
            for change in [
                TerminalChange::Closing,
                TerminalChange::Closed(TerminalClosed {
                    reason: TerminalClosedReason::Restarted,
                }),
            ] {
                w.append(&NewEvent::Terminal {
                    terminal: old.clone(),
                    actor: Actor::User,
                    change,
                })?;
            }
            Ok(())
        })
        .await?;
        self.finish(&found.id, key, &request, Last::Answer(response))
            .await
    }

    /// The lost shell's last line, for a restart to type back: refused when none is kept, or
    /// when new shells can't report the prompt it waits for. It is held in memory only from here
    /// on, and the lost shell's row forgets it as it closes.
    async fn retypeable(&self, found: &ShellRow) -> Result<String, ShellError> {
        let id = found.id.as_str().to_owned();
        let line = self
            .deps
            .store
            .run(move |store| store.reads().last_shell_command(&id))
            .await??
            .ok_or_else(|| {
                ShellError::Conflict(format!(
                    "shell {} is lost with no last command kept",
                    found.id
                ))
            })?;
        if self.deps.integration.is_none() {
            return Err(ShellError::Conflict(
                "shell integration is off, so a new shell can't report its prompt".to_owned(),
            ));
        }
        Ok(line)
    }

    /// Types a restart's line into its new shell, on the daemon's tasks, until its stop; a paste
    /// that types nothing says why.
    fn type_back(&self, typing: Typing) {
        let terminals = Arc::clone(&self.deps.terminals);
        let stop = self.deps.stop.clone();
        self.deps.tracker.spawn(async move {
            if let Some(Err(why)) = stop
                .run_until_cancelled(retype::paste(terminals.as_ref(), &typing))
                .await
            {
                retype::skipped(&typing.terminal_id, &why);
            }
        });
    }

    /// Where a restart opens: the directory the shell was last seen in, while it is still a
    /// directory, else the one it opened in. Only a directory gone or not one is passed over;
    /// one that can't be read is the daemon's failure.
    fn restart_cwd(&self, found: &ShellRow) -> Result<String, ShellError> {
        match resolve_directory(&found.current_cwd, &self.deps.home) {
            Err(ShellError::Invalid(_)) => Ok(found.cwd.clone()),
            resolved => resolved,
        }
    }

    /// Gives a shell a name, or, given none, takes it away. `req.name` is the name as checked,
    /// trimmed.
    pub(crate) async fn rename(
        &self,
        id: &str,
        req: &RenameShellRequest,
    ) -> Result<ShellCommandResponse, ShellError> {
        let request = asked("rename", Some(id), req)?;
        let key = &req.idempotency_key;
        let _turn = self.deps.turns.take(id).await;
        let found = match self
            .begin(id, key, &request, None, offers(ShellCommand::Rename))
            .await?
        {
            Begun::Prior(prior) => return Ok(prior),
            Begun::Found(found) => found,
        };
        let last = Last::Record {
            done: Vec::new(),
            then: vec![TerminalChange::Renamed(TerminalRenamed {
                name: req.name.clone(),
            })],
        };
        self.finish(&found.id, key, &request, last).await
    }

    /// Makes a running linked shell standalone: its terminal stops naming the agent, then the
    /// store records it unlinked, so its agent's close no longer takes it.
    pub(crate) async fn unlink(
        &self,
        id: &str,
        req: &UnlinkShellRequest,
    ) -> Result<ShellCommandResponse, ShellError> {
        let request = asked("unlink", Some(id), req)?;
        let key = &req.idempotency_key;
        let _turn = self.deps.turns.take(id).await;
        let found = match self
            .begin(
                id,
                key,
                &request,
                Some(req.generation),
                offers(ShellCommand::Unlink),
            )
            .await?
        {
            Begun::Prior(prior) => return Ok(prior),
            Begun::Found(found) => found,
        };
        self.untag(&found).await?;
        let last = Last::Record {
            done: Vec::new(),
            then: vec![TerminalChange::Unlinked],
        };
        self.finish(&found.id, key, &request, last).await
    }

    /// Takes the agent's tag off the shell's terminal where it runs.
    async fn untag(&self, found: &ShellRow) -> Result<(), ShellError> {
        let terminal = recorded(found)
            .ok_or_else(|| ShellError::Conflict("the shell has no terminal recorded".to_owned()))?;
        self.deps
            .terminals
            .unlink(&terminal)
            .await
            .map_err(|cause| from_runtime(found.id.as_str(), Doing::Unlink, cause))
    }

    /// Follows what the runtime tells of each shell, until `stop`: one whose process ends is
    /// closed, a process started in one outside the daemon is adopted, and one whose holder is
    /// lost is marked so. Each is handled on `tracker`, so one slow close holds up no other. The
    /// daemon's follower hands each event to `heard` beside the agents'.
    #[cfg(test)]
    pub(crate) async fn watch(
        self: Arc<Self>,
        mut events: Box<dyn crate::terminals::Events>,
        tracker: TaskTracker,
        stop: CancellationToken,
    ) {
        while let Some(Some(event)) = stop.run_until_cancelled(events.next()).await {
            self.heard(event, &tracker, &stop);
        }
    }

    /// What `watch` does with one event, on `tracker`.
    pub(crate) fn heard(
        self: &Arc<Self>,
        event: Event,
        tracker: &TaskTracker,
        stop: &CancellationToken,
    ) {
        let (shells, stop) = (Arc::clone(self), stop.clone());
        match event {
            Event::Exited(exit) => tracker.spawn(async move { shells.exited(exit, &stop).await }),
            Event::Respawned(at) => tracker.spawn(async move { shells.respawned(&at).await }),
            Event::Lost(at) => tracker.spawn(async move { shells.lost(&at).await }),
            // A title is the readiness follower's.
            Event::Title(_) | Event::TitlesMissed => return,
        };
    }

    /// A process started outside the daemon runs in a shell's terminal, as the runtime finds on
    /// each watch: adopted as the shell's own, once, under the shell's turn.
    async fn respawned(&self, at: &Recorded) {
        let id = at.terminal_id.as_str();
        let adopted = async {
            if !self
                .shell(id)
                .await?
                .is_some_and(|found| adopts(&found, at))
            {
                return Ok(());
            }
            let _turn = self.deps.turns.take(id).await;
            if let Some(found) = self.shell(id).await?
                && adopts(&found, at)
            {
                self.record(&at.terminal_id, Actor::System, adopted(&found, at)?)
                    .await?;
            }
            Ok::<_, ShellError>(())
        };
        if let Err(err) = adopted.await {
            tracing::warn!("bazhen: shell {id}: could not adopt its new process: {err}");
        }
    }

    /// The holder of a shell's terminal is lost, as the runtime tells: once what ran it is
    /// provably gone, the shell is lost, or, left closing, closed, as a restarted daemon's
    /// reconcile finds it. One whose holder may still run is left as it is.
    async fn lost(&self, at: &Recorded) {
        let id = at.terminal_id.as_str();
        let marked = async {
            let _turn = self.deps.turns.take(id).await;
            let Some(found) = self.shell(id).await? else {
                return Ok(());
            };
            let Some(terminal) = recorded(&found) else {
                return Ok(());
            };
            // Whatever process it ran, what is proved gone is the holder the store records.
            if !matches!(found.state, TerminalState::Running | TerminalState::Closing) {
                return Ok(());
            }
            if !self.deps.terminals.gone(&terminal).await {
                tracing::warn!(
                    "bazhen: shell {id}'s holder is lost, but may still run it; left as it is"
                );
                return Ok(());
            }
            self.record(&found.id, Actor::System, gone_from(found.state))
                .await
                .map(drop)
        };
        if let Err(err) = marked.await {
            tracing::warn!("bazhen: shell {id}: could not mark it lost: {err}");
        }
    }

    /// A shell that exits closes at once, with no warning. Closing goes first, so a view whose
    /// stream ends with the terminal is told it closed, not that it disconnected. A close that
    /// fails leaves it closing and is tried again, less often each time, until it ends, the shell
    /// is closed or replaced another way, or `stop`: the runtime tells each exit once, so nothing
    /// else would end it while the daemon runs. An exit at a later generation is of a process
    /// started outside the daemon, adopted as it closes.
    pub(crate) async fn exited(&self, exit: Exit, stop: &CancellationToken) {
        let id = exit.terminal_id.as_str().to_owned();
        let incarnation = format!("{id}:{}", exit.generation);
        let mut wait = RETRY_FIRST;
        loop {
            let ended = {
                let _turn = self.deps.turns.take(&id).await;
                self.close_exited(&id, &exit).await
            };
            {
                let mut unended = self.unended.lock().unwrap_or_else(PoisonError::into_inner);
                match ended {
                    Ok(()) => {
                        unended.remove(&incarnation);
                        return;
                    }
                    Err(Unended::Never { state, err }) => {
                        unended.remove(&incarnation);
                        tracing::warn!(
                            "bazhen: shell {id}: can't end it after it exited, so it stays {}: {err}",
                            state.as_str()
                        );
                        return;
                    }
                    Err(Unended::Again(err)) => {
                        if unended.insert(incarnation.clone()) {
                            tracing::warn!(
                                "bazhen: shell {id}: could not end it after it exited: {err}"
                            );
                        }
                    }
                }
            }
            if stop
                .run_until_cancelled(tokio::time::sleep(wait))
                .await
                .is_none()
            {
                return;
            }
            wait = (wait * 2).min(RETRY_MOST);
        }
    }

    async fn close_exited(&self, id: &str, exit: &Exit) -> Result<(), Unended> {
        let Some(mut found) = self.shell(id).await? else {
            return Ok(());
        };
        if !matches!(found.state, TerminalState::Running | TerminalState::Closing) {
            return Ok(());
        }
        if let Some(at) = &exit.found
            && adopts(&found, at)
        {
            found = self.adopt(&found, at).await?;
        }
        if found.generation != exit.generation {
            return Ok(());
        }
        self.end_exited(&found).await
    }

    /// Records `at` as the shell's own process, answering the shell as it is now.
    async fn adopt(&self, found: &ShellRow, at: &Recorded) -> Result<ShellRow, ShellError> {
        self.record(&found.id, Actor::System, adopted(found, at)?)
            .await?;
        self.shell(found.id.as_str())
            .await?
            .ok_or_else(|| ShellError::Unknown(found.id.as_str().to_owned()))
    }

    /// Ends a shell whose process has exited, and records it closed.
    async fn end_exited(&self, found: &ShellRow) -> Result<(), Unended> {
        let id = found.id.as_str();
        let terminal = recorded(found).ok_or_else(|| Unended::Never {
            state: found.state,
            err: ShellError::Conflict("the shell has no terminal recorded".to_owned()),
        })?;
        if found.state != TerminalState::Closing {
            self.record(&found.id, Actor::System, TerminalChange::Closing)
                .await?;
        }
        self.deps
            .terminals
            .close(&terminal)
            .await
            .map_err(|cause| {
                if cause.forceable() {
                    Unended::Again(from_runtime(id, Doing::Closing, cause))
                } else {
                    Unended::Never {
                        state: TerminalState::Closing,
                        err: from_runtime(id, Doing::Closing, cause),
                    }
                }
            })?;
        self.record(
            &found.id,
            Actor::System,
            TerminalChange::Closed(TerminalClosed {
                reason: TerminalClosedReason::Exited,
            }),
        )
        .await?;
        Ok(())
    }
}

/// What a shell whose terminal is provably gone becomes: lost, or closed if it was closing.
fn gone_from(state: TerminalState) -> TerminalChange {
    if state == TerminalState::Closing {
        TerminalChange::Closed(TerminalClosed {
            reason: TerminalClosedReason::User,
        })
    } else {
        TerminalChange::Lost
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::collections::HashMap;
    use std::sync::Mutex as StdMutex;
    use std::time::{Duration, Instant};

    use bazhen_protocol::shells::{Shell, ShellReport};
    use bazhen_protocol::theme::{ChooseThemeRequest, Theme};
    use bazhen_store::SnapshotView;

    use super::*;
    use crate::budget::tests::{Machine, roomy};
    use crate::terminals::fake::{Fake, MARK, OnClose};
    use crate::testing::{TempDir, runtime};

    /// Shells on a fake runtime whose user's shell is zsh, over a store of their own.
    pub(crate) struct Harness {
        pub(crate) shells: Arc<Shells>,
        pub(crate) fake: Fake,
        pub(crate) store: Writer,
        pub(crate) home: String,
        pub(crate) dir: TempDir,
        thread: Option<crate::writer::Thread>,
    }

    impl Drop for Harness {
        fn drop(&mut self) {
            if let Some(thread) = self.thread.take() {
                thread.finish();
            }
        }
    }

    pub(crate) fn setup(max: u64) -> Harness {
        setup_with(max, None)
    }

    /// What new shells report their lines with in a test, where nothing is written to either.
    pub(crate) fn integration() -> Integration {
        Integration {
            hook: "/state/hook/bazhen-hook".to_owned(),
            dir: "/state/shell-integration".to_owned(),
        }
    }

    /// The same, with new shells told to report with `integration`.
    pub(crate) fn setup_with(max: u64, integration: Option<Integration>) -> Harness {
        let dir = TempDir::new("shells");
        let path = dir.path().join("bazhen.db");
        let (store, thread) =
            crate::writer::start(bazhen_store::Store::open(&path).unwrap(), &path).unwrap();
        let home = dir.path().join("home");
        std::fs::create_dir(&home).unwrap();
        let home = home.to_string_lossy().into_owned();
        let fake = Fake::default();
        let budget = Budget::new(
            max,
            Arc::new(Machine(StdMutex::new(roomy()))),
            Box::new(|_| {}),
        );
        let shells = Shells::new(ShellsDeps {
            reports_waiting: 16,
            turns: Arc::default(),
            store: store.clone(),
            terminals: Arc::new(fake.clone()),
            budget: Arc::new(budget),
            home: home.clone(),
            shell: "/bin/zsh".to_owned(),
            socket: "/run/b.sock".to_owned(),
            tracker: TaskTracker::new(),
            stop: CancellationToken::new(),
            integration,
        });
        Harness {
            shells: Arc::new(shells),
            fake,
            store,
            home,
            dir,
            thread: Some(thread),
        }
    }

    pub(crate) fn opening(key: &str) -> OpenShellRequest {
        OpenShellRequest {
            idempotency_key: key.to_owned(),
            linked_agent_id: None,
            cwd: None,
            cols: None,
            rows: None,
        }
    }

    fn closing(key: &str, generation: u64) -> CloseShellRequest {
        CloseShellRequest {
            idempotency_key: key.to_owned(),
            generation,
            confirm_busy: None,
            confirmed_program: None,
            force: None,
        }
    }

    /// A close the user confirmed after being shown nvim running in the shell.
    fn confirming_nvim(key: &str) -> CloseShellRequest {
        CloseShellRequest {
            confirmed_program: Some("nvim".to_owned()),
            ..closing(key, 0)
        }
    }

    fn restarting(key: &str) -> RestartShellRequest {
        RestartShellRequest {
            idempotency_key: key.to_owned(),
            generation: 0,
            retype: None,
        }
    }

    fn terminal(id: &str) -> TerminalId {
        TerminalId::parse(id).unwrap()
    }

    impl Harness {
        /// Other shells over the same store and runtime, as a daemon started again would run, with
        /// new shells told to report with `integration`.
        pub(crate) fn again(&self, integration: Option<Integration>) -> Shells {
            Shells::new(ShellsDeps {
                reports_waiting: 16,
                turns: Arc::default(),
                store: self.store.clone(),
                terminals: Arc::new(self.fake.clone()),
                budget: Arc::new(Budget::new(
                    100,
                    Arc::new(Machine(StdMutex::new(roomy()))),
                    Box::new(|_| {}),
                )),
                home: self.home.clone(),
                shell: "/bin/zsh".to_owned(),
                socket: "/run/b.sock".to_owned(),
                tracker: TaskTracker::new(),
                stop: CancellationToken::new(),
                integration,
            })
        }

        /// The token the shell `id` names was told to report with, if any.
        pub(crate) fn token_of(&self, id: &str) -> Option<String> {
            self.fake.spec_of(id).env.get("BAZHEN_SHELL_TOKEN").cloned()
        }

        pub(crate) async fn open(&self, key: &str) -> Result<String, ShellError> {
            self.shells
                .open(&opening(key), None)
                .await
                .map(|opened| opened.terminal_id.as_str().to_owned())
        }

        pub(crate) fn shell(&self, id: &str) -> Option<ShellRow> {
            self.store.reader().unwrap().reads().shell(id).unwrap()
        }

        pub(crate) fn state_of(&self, id: &str) -> Option<TerminalState> {
            self.shell(id).map(|found| found.state)
        }

        /// The holder mark the shell's recorded locator has.
        pub(crate) fn recorded_mark(&self, id: &str) -> Option<String> {
            let locator = locator_of(&recorded(&self.shell(id)?)?)?;
            value_of(&locator, HOLDER_MARK).map(str::to_owned)
        }

        /// How many shells the store holds that aren't lost, closed or failed.
        pub(crate) fn recoverable(&self) -> usize {
            let reader = self.store.reader().unwrap();
            reader.reads().recoverable_shells().unwrap().len()
        }

        /// The shells the state lists.
        pub(crate) fn listed(&self) -> Vec<Shell> {
            let view = SnapshotView {
                host: "h".to_owned(),
                restart_holders: HashMap::new(),
                shells_report: self.shells.reports(),
                opening_give_up: Some(self.shells.opening_give_up()),
            };
            let reader = self.store.reader().unwrap();
            reader.reads().snapshot(&view).unwrap().shells
        }

        /// Has shells opened from now on look as `look`, and none that runs.
        pub(crate) async fn looks(&self, look: TuiTheme) {
            let looks = self.shells.write(move |w| Ok(w.use_page_look(look)?));
            looks.await.unwrap();
        }

        /// A shell opened in `theme` whose holder has gone, as reconciliation records it.
        pub(crate) async fn lost(&self, theme: TuiTheme) -> String {
            self.looks(theme).await;
            let id = self.shells.open(&opening("lost"), None).await;
            let id = id.unwrap().terminal_id;
            self.fake.set(|state| {
                state.running.remove(id.as_str());
            });
            self.shells
                .record(&id, Actor::System, TerminalChange::Lost)
                .await
                .unwrap();
            id.as_str().to_owned()
        }

        /// Records `agent` launched in `cwd`, starting.
        pub(crate) async fn launched(&self, agent: &bazhen_protocol::ids::AgentId, cwd: &str) {
            use bazhen_protocol::agent_events::AgentLaunched;
            use bazhen_protocol::agents::HarnessId;
            let (agent, cwd) = (agent.clone(), cwd.to_owned());
            self.shells
                .write(move |w| {
                    let environment_id = w.local_environment()?;
                    w.append(&NewEvent::Agent {
                        agent,
                        actor: "system".to_owned(),
                        change: bazhen_store::AgentChange::Launched(AgentLaunched {
                            environment_id,
                            harness: HarnessId::ClaudeCode,
                            project: "p".to_owned(),
                            cwd,
                            terminal_id: None,
                            launched_by: None,
                            name: None,
                            name_ordinal: None,
                            runtime: None,
                            prompt_hash: None,
                            compact_window_tokens: None,
                            model: None,
                            effort: None,
                            permission_mode: None,
                            launcher: None,
                            launcher_digest: None,
                            remote: None,
                        }),
                    })?;
                    Ok(())
                })
                .await
                .unwrap();
        }

        /// Records `agent` failed, so no shell may be opened beside it.
        pub(crate) async fn failed(&self, agent: &bazhen_protocol::ids::AgentId) {
            use bazhen_protocol::agent_events::{AgentFailed, AgentFailedReason};
            let agent = agent.clone();
            self.shells
                .write(move |w| {
                    w.append(&NewEvent::Agent {
                        agent,
                        actor: "system".to_owned(),
                        change: bazhen_store::AgentChange::Failed(AgentFailed {
                            reason: AgentFailedReason::LaunchRejected,
                            detail: None,
                        }),
                    })?;
                    Ok(())
                })
                .await
                .unwrap();
        }

        /// A shell opened beside `agent` under `key`, then lost.
        pub(crate) async fn lost_beside(
            &self,
            key: &str,
            agent: &bazhen_protocol::ids::AgentId,
        ) -> String {
            let req = OpenShellRequest {
                linked_agent_id: Some(agent.clone()),
                ..opening(key)
            };
            let id = self.shells.open(&req, None).await.unwrap().terminal_id;
            self.fake.set(|state| {
                state.running.remove(id.as_str());
            });
            self.mark(id.as_str(), TerminalChange::Lost).await;
            id.as_str().to_owned()
        }

        /// Records `change` of the shell `id` names, as the system would.
        pub(crate) async fn mark(&self, id: &str, change: TerminalChange) {
            self.shells
                .record(&terminal(id), Actor::System, change)
                .await
                .unwrap();
        }

        /// The shell was last seen in `cwd`, as its shell's reports note it.
        pub(crate) async fn seen_in(&self, id: &str, cwd: &str) {
            let (id, cwd) = (id.to_owned(), cwd.to_owned());
            self.store
                .run(move |store| {
                    store.write(|w| -> rusqlite::Result<()> {
                        w.connection().execute(
                            "UPDATE terminals SET current_cwd = ? WHERE id = ?",
                            (&cwd, &id),
                        )?;
                        Ok(())
                    })
                })
                .await
                .unwrap()
                .unwrap();
        }

        /// Closes shells as their shells exit, until the token is cancelled.
        pub(crate) fn watch(&self) -> CancellationToken {
            let (tracker, stop) = (TaskTracker::new(), CancellationToken::new());
            let watching =
                Arc::clone(&self.shells).watch(self.fake.events(), tracker.clone(), stop.clone());
            tracker.spawn(watching);
            stop
        }

        pub(crate) async fn until(&self, id: &str, state: TerminalState) {
            let deadline = Instant::now() + Duration::from_secs(5);
            while self.state_of(id) != Some(state) {
                assert!(
                    Instant::now() < deadline,
                    "shell {id} is {:?}, never {state:?}",
                    self.state_of(id)
                );
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        }

        /// Notes each shell's state as its close reaches the runtime.
        pub(crate) fn note_states_at_close(&self) -> Arc<StdMutex<Vec<Option<TerminalState>>>> {
            let seen = Arc::new(StdMutex::new(Vec::new()));
            let (store, at) = (self.store.clone(), Arc::clone(&seen));
            *self.fake.on_close.lock().unwrap() = Some(OnClose(Box::new(move |id| {
                let found = store.reader().unwrap().reads().shell(id).unwrap();
                at.lock().unwrap().push(found.map(|f| f.state));
            })));
            seen
        }
    }

    #[test]
    fn opens_a_shell_at_the_size_asked_which_a_repeat_of_its_key_may_give_anew() {
        let h = setup(100);
        runtime().block_on(async {
            let sized = |cols, rows| OpenShellRequest {
                cols: Some(cols),
                rows: Some(rows),
                ..opening("k")
            };
            let first = h.shells.open(&sized(132, 43), None).await.unwrap();
            let again = h.shells.open(&sized(80, 24), None).await.unwrap();
            let spec = h.fake.spec_of(first.terminal_id.as_str());
            assert_eq!(
                (again.terminal_id, spec.cols, spec.rows),
                (first.terminal_id, Some(132), Some(43)),
                "a window resized between the two asks for the same shell"
            );
        });
    }

    #[test]
    fn an_opening_shows_whether_it_will_type_a_line_but_never_the_line() {
        let opening = |retype: Option<&str>| Opening {
            cwd: "/home/me/project".to_owned(),
            linked_agent_id: None,
            cols: None,
            rows: None,
            restart_of: None,
            opened_by: None,
            retype: retype.map(str::to_owned),
        };
        let kept = opening(Some("export TOKEN=s3cret"));
        for shown in [format!("{kept:?}"), format!("{kept:#?}")] {
            assert!(!shown.contains("s3cret"), "{shown}");
            assert!(shown.contains("/home/me/project"), "{shown}");
        }
        assert!(
            format!("{kept:?}").contains("retype: Some(<withheld>)"),
            "{kept:?}"
        );
        let none = opening(None);
        assert!(format!("{none:?}").contains("retype: None"), "{none:?}");
    }

    #[test]
    fn runs_the_users_shell_as_a_login_shell_in_their_home_told_its_terminal_but_no_agent() {
        let h = setup(100);
        runtime().block_on(async {
            h.looks(TuiTheme::Light).await;
            let opened = h.shells.open(&opening("o"), None).await;
            let id = opened.unwrap().terminal_id;
            let spec = h.fake.spec_of(id.as_str());
            assert_eq!(
                (spec.argv, spec.cwd, spec.kind, spec.theme),
                (
                    vec!["/bin/zsh".to_owned(), "-l".to_owned(), "-i".to_owned()],
                    h.home.clone(),
                    Kind::Shell {
                        linked_agent_id: None
                    },
                    Some(TuiTheme::Light)
                )
            );
            assert_eq!(
                spec.env,
                BTreeMap::from([
                    ("BAZHEN_TERMINAL_ID".to_owned(), id.as_str().to_owned()),
                    ("BAZHEN_SOCKET".to_owned(), "/run/b.sock".to_owned()),
                ])
            );
            assert_eq!(h.state_of(id.as_str()), Some(TerminalState::Running));
        });
    }

    pub(crate) fn choosing(key: &str, look: TuiTheme) -> ChooseThemeRequest {
        ChooseThemeRequest {
            idempotency_key: key.to_owned(),
            theme: match look {
                TuiTheme::Light => Theme::Light,
                TuiTheme::Dark => Theme::Dark,
            },
        }
    }

    /// A lost shell, opened with the integration on, whose integration reported `line` first.
    pub(crate) async fn lost_shell(h: &Harness, line: Option<&str>) -> (String, String) {
        let id = h.open("lost").await.unwrap();
        let token = h.token_of(&id).unwrap();
        if let Some(line) = line {
            let report = ShellReport {
                token: token.clone(),
                at: 1,
                command: Some(line.to_owned()),
            };
            h.shells.report(&id, report).await.unwrap();
        }
        h.fake.set(|state| {
            state.running.remove(&id);
        });
        h.mark(&id, TerminalChange::Lost).await;
        (id, token)
    }

    /// The agent `n` names.
    pub(crate) fn agent(n: u8) -> bazhen_protocol::ids::AgentId {
        bazhen_protocol::ids::AgentId::parse(&format!("agent_0190a1b2c3d47abc8def01234567{n:04x}"))
            .unwrap()
    }

    pub(crate) fn beside(key: &str, agent: &bazhen_protocol::ids::AgentId) -> OpenShellRequest {
        OpenShellRequest {
            linked_agent_id: Some(agent.clone()),
            ..opening(key)
        }
    }

    #[test]
    fn opens_a_shell_beside_a_live_agent_in_its_directory_and_none_beside_one_gone_or_unknown() {
        let h = setup(100);
        runtime().block_on(async {
            let (live, failed) = (agent(1), agent(2));
            h.launched(&live, "/repo/live").await;
            h.launched(&failed, "/repo/failed").await;
            h.failed(&failed).await;
            let id = h.shells.open(&beside("o", &live), None).await.unwrap().terminal_id;
            let spec = h.fake.spec_of(id.as_str());
            assert_eq!(
                (spec.cwd, spec.kind, h.shell(id.as_str()).unwrap().linked_agent_id),
                (
                    "/repo/live".to_owned(),
                    Kind::Shell {
                        linked_agent_id: Some(live.clone())
                    },
                    Some(live.as_str().to_owned())
                )
            );
            let gone = h.shells.open(&beside("f", &failed), None).await;
            assert!(
                matches!(&gone, Err(ShellError::Conflict(m)) if *m == format!("agent {failed} is failed")),
                "{gone:?}"
            );
            let unknown = h.shells.open(&beside("u", &agent(3)), None).await;
            assert!(
                matches!(&unknown, Err(ShellError::UnknownAgent(a)) if *a == agent(3).as_str()),
                "{unknown:?}"
            );
            assert_eq!(h.recoverable(), 1);
        });
    }

    #[test]
    fn opens_a_shell_beside_an_agent_only_in_the_agents_turn() {
        let h = setup(100);
        runtime().block_on(async {
            let live = agent(1);
            h.launched(&live, "/repo/live").await;
            let turn = h.shells.deps.turns.take(live.as_str()).await;
            let req = beside("o", &live);
            let held = async {
                let deadline = Instant::now() + Duration::from_secs(10);
                while !h.shells.deps.turns.waiting(live.as_str()) {
                    assert!(
                        Instant::now() < deadline,
                        "the open never waited for the agent's turn"
                    );
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
                let listed = h.recoverable();
                drop(turn);
                listed
            };
            let (opened, listed_while_held) = tokio::join!(h.shells.open(&req, None), held);
            opened.unwrap();
            assert_eq!(listed_while_held, 0);
            assert_eq!(h.recoverable(), 1);
        });
    }

    fn unlinking(key: &str, generation: u64) -> UnlinkShellRequest {
        UnlinkShellRequest {
            idempotency_key: key.to_owned(),
            generation,
        }
    }

    #[test]
    fn opens_no_shell_beside_an_agent_on_another_computer() {
        let h = setup(100);
        runtime().block_on(async {
            let far = agent(1);
            h.launched(&far, "/repo/far").await;
            let id = far.clone();
            let elsewhere = h.shells.deps.store.run(move |store| {
                store.write(|w| {
                    let sql =
                        r#"UPDATE agent_sessions SET remote = '{"folder":"/w"}' WHERE id = ?"#;
                    w.connection().execute(sql, [id.as_str()])?;
                    Ok::<_, bazhen_store::AppendError>(())
                })
            });
            elsewhere.await.unwrap().unwrap();
            let refused = h.shells.open(&beside("o", &far), None).await.unwrap_err();
            let words =
                format!("agent {far} works on another computer, where Bazhen opens no shell");
            assert_eq!(refused, ShellError::Conflict(words));
        });
    }

    #[test]
    fn unlinks_a_running_linked_shell_where_it_runs_then_in_the_store_once_for_a_repeated_key() {
        let h = setup(100);
        runtime().block_on(async {
            let live = agent(1);
            h.launched(&live, "/repo/live").await;
            let id = h
                .shells
                .open(&beside("o", &live), None)
                .await
                .unwrap()
                .terminal_id;
            let id = id.as_str();
            let generation = h.shell(id).unwrap().generation;
            let first = h
                .shells
                .unlink(id, &unlinking("u", generation))
                .await
                .unwrap();
            let again = h
                .shells
                .unlink(id, &unlinking("u", generation))
                .await
                .unwrap();
            let linked = h
                .store
                .reader()
                .unwrap()
                .reads()
                .linked_shells(live.as_str())
                .unwrap();
            let unlinked = h.fake.state.lock().unwrap().unlinked.clone();
            assert_eq!(
                (
                    first.event_ids.len(),
                    again == first,
                    unlinked,
                    h.fake.spec_of(id).kind,
                    h.shell(id).unwrap().linked_agent_id,
                    linked.len(),
                ),
                (
                    1,
                    true,
                    vec![id.to_owned()],
                    Kind::Shell {
                        linked_agent_id: None
                    },
                    None,
                    0,
                )
            );
        });
    }

    #[test]
    fn refuses_to_unlink_a_standalone_shell_or_one_at_another_generation_untagging_nothing() {
        let h = setup(100);
        runtime().block_on(async {
            let live = agent(1);
            h.launched(&live, "/repo/live").await;
            let standalone = h.open("s").await.unwrap();
            let linked = h
                .shells
                .open(&beside("o", &live), None)
                .await
                .unwrap()
                .terminal_id;
            let linked = linked.as_str();
            let generation = h.shell(linked).unwrap().generation;
            let alone = h.shells.unlink(&standalone, &unlinking("a", 0)).await;
            let stale = h
                .shells
                .unlink(linked, &unlinking("b", generation + 1))
                .await;
            assert!(matches!(alone, Err(ShellError::Conflict(_))), "{alone:?}");
            assert!(matches!(stale, Err(ShellError::Stale { .. })), "{stale:?}");
            let unlinked = h.fake.state.lock().unwrap().unlinked.clone();
            assert_eq!(
                (unlinked, h.shell(linked).unwrap().linked_agent_id),
                (Vec::<String>::new(), Some(live.as_str().to_owned()))
            );
        });
    }

    #[test]
    fn restarts_a_shell_beside_an_agent_only_in_the_agents_turn() {
        let h = setup(100);
        runtime().block_on(async {
            let live = agent(1);
            h.launched(&live, "/repo/live").await;
            let lost = h.lost_beside("l", &live).await;
            let turn = h.shells.deps.turns.take(live.as_str()).await;
            let held = async {
                let deadline = Instant::now() + Duration::from_secs(10);
                while !h.shells.deps.turns.waiting(live.as_str()) {
                    assert!(
                        Instant::now() < deadline,
                        "the restart never waited for the agent's turn"
                    );
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
                let state = h.state_of(&lost);
                drop(turn);
                state
            };
            let req = restarting("r");
            let (restarted, while_held) = tokio::join!(h.shells.restart(&lost, &req, None), held);
            restarted.unwrap();
            assert_eq!(
                (while_held, h.state_of(&lost)),
                (Some(TerminalState::Lost), Some(TerminalState::Closed))
            );
        });
    }

    #[test]
    fn restarts_a_shell_beside_its_agent_while_it_is_live_and_standalone_once_it_is_gone() {
        let h = setup(100);
        runtime().block_on(async {
            let (live, failed) = (agent(1), agent(2));
            h.launched(&live, "/repo/live").await;
            h.launched(&failed, "/repo/failed").await;
            let beside_live = h.lost_beside("l", &live).await;
            let beside_failed = h.lost_beside("f", &failed).await;
            h.failed(&failed).await;
            let mut linked = Vec::new();
            for (key, lost) in [("rl", &beside_live), ("rf", &beside_failed)] {
                let new = h
                    .shells
                    .restart(lost, &restarting(key), None)
                    .await
                    .unwrap();
                let new = new.terminal_id.as_str();
                linked.push((
                    h.fake.spec_of(new).kind,
                    h.shell(new).unwrap().linked_agent_id,
                ));
            }
            assert_eq!(
                linked,
                [
                    (
                        Kind::Shell {
                            linked_agent_id: Some(live.clone())
                        },
                        Some(live.as_str().to_owned())
                    ),
                    (
                        Kind::Shell {
                            linked_agent_id: None
                        },
                        None
                    ),
                ]
            );
        });
    }

    #[test]
    fn answers_a_repeated_key_with_the_first_shell_opening_no_second_one() {
        let h = setup(100);
        runtime().block_on(async {
            let first = h.open("same").await.unwrap();
            let again = h.open("same").await.unwrap();
            let elsewhere = OpenShellRequest {
                cwd: Some("/".to_owned()),
                ..opening("same")
            };
            let conflict = h.shells.open(&elsewhere, None).await;
            assert_eq!(again, first);
            assert_eq!(h.fake.state.lock().unwrap().running.len(), 1);
            assert_eq!(conflict, Err(ShellError::Idempotency("same".to_owned())));
        });
    }

    #[test]
    fn opens_in_the_directory_asked_reading_a_tilde_as_home_and_refuses_any_other() {
        let dir = TempDir::new("cwd");
        let home = dir.path().to_string_lossy().into_owned();
        std::fs::create_dir(dir.path().join("b")).unwrap();
        std::fs::create_dir_all(dir.path().join("a/b")).unwrap();
        std::fs::write(dir.path().join("file"), "").unwrap();
        let resolved = |asked: &str| resolve_directory(asked, &home);
        assert_eq!(resolved("~"), Ok(home.clone()));
        assert_eq!(resolved("~/a/../b"), Ok(format!("{home}/b")));
        assert_eq!(resolved("~/a/./b/"), Ok(format!("{home}/a/b/")));
        assert_eq!(resolved("~//b"), Ok(format!("{home}/b")));
        assert_eq!(resolved(&format!("{home}/b")), Ok(format!("{home}/b")));
        let longest = format!("/{}a", "a/".repeat(CWD_MAX_BYTES / 2));
        assert_eq!(
            [
                resolved("work"),
                resolved("/no/such/dir"),
                resolved(&format!("{home}/file")),
                resolved("~/nowhere"),
                resolved("~/a/../file"),
                resolved(&longest),
            ],
            [
                Err(ShellError::Invalid(
                    "\"work\" is not a full path: start it with / or ~/".to_owned()
                )),
                Err(ShellError::Invalid(
                    "/no/such/dir does not exist".to_owned()
                )),
                Err(ShellError::Invalid(format!(
                    "{home}/file is not a directory"
                ))),
                Err(ShellError::Invalid("~/nowhere does not exist".to_owned())),
                Err(ShellError::Invalid(
                    "~/a/../file is not a directory".to_owned()
                )),
                Err(ShellError::Invalid(format!(
                    "a folder's path is at most {CWD_MAX_BYTES} bytes; this one is {}",
                    CWD_MAX_BYTES + 1
                ))),
            ]
        );
    }

    #[test]
    fn keeps_each_request_as_json_stringify_writes_it_command_and_shell_first() {
        let req = CloseShellRequest {
            confirm_busy: Some(true),
            ..closing("k", 0)
        };
        assert_eq!(
            asked("close", Some("term_x"), &req).unwrap(),
            r#"{"command":"close","terminalId":"term_x","idempotencyKey":"k","generation":0,"confirmBusy":true}"#
        );
        assert_eq!(
            asked("open", None, &opening("o")).unwrap(),
            r#"{"command":"open","idempotencyKey":"o"}"#
        );
    }

    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn refuses_while_a_program_runs_in_it_naming_it_and_closes_once_that_is_confirmed() {
        bazhen_test_signal::require_sandbox().unwrap();
        let h = setup(100);
        runtime().block_on(async {
            let id = h.open("open").await.unwrap();
            h.fake.run_in_foreground(&id, "nvim");
            let refused = h.shells.close(&id, &closing("c1", 0), None).await;
            let before = (h.state_of(&id), h.fake.carries(&id));
            let confirmed = CloseShellRequest {
                confirm_busy: Some(true),
                ..closing("c2", 0)
            };
            h.shells.close(&id, &confirmed, None).await.unwrap();
            assert_eq!(
                refused,
                Err(ShellError::Busy {
                    message: format!("nvim is running in shell {id}; close anyway to end it"),
                    busy: vec![BusyShell {
                        terminal_id: terminal(&id),
                        program: "nvim".to_owned(),
                    }],
                })
            );
            assert_eq!(before, (Some(TerminalState::Running), true));
            assert_eq!(
                (h.state_of(&id), h.fake.carries(&id)),
                (Some(TerminalState::Closed), false)
            );
        });
    }

    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn closes_without_asking_a_shell_whose_process_died_before_its_exit_was_seen() {
        bazhen_test_signal::require_sandbox().unwrap();
        let h = setup(100);
        runtime().block_on(async {
            let id = h.open("open").await.unwrap();
            h.fake.run_in_foreground(&id, "nvim");
            h.fake.exit_unseen(&id);
            h.shells.close(&id, &closing("c", 0), None).await.unwrap();
            assert_eq!(
                (h.state_of(&id), h.fake.carries(&id)),
                (Some(TerminalState::Closed), false)
            );
        });
    }

    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn closes_without_asking_a_running_shell_whose_holder_died_with_it() {
        bazhen_test_signal::require_sandbox().unwrap();
        let h = setup(100);
        runtime().block_on(async {
            let id = h.open("open").await.unwrap();
            h.fake.run_in_foreground(&id, "nvim");
            h.fake.gone(&id);
            h.shells.close(&id, &closing("c", 0), None).await.unwrap();
            assert_eq!(
                (h.state_of(&id), h.fake.carries(&id)),
                (Some(TerminalState::Closed), false)
            );
        });
    }

    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn closes_for_the_program_the_user_confirmed_and_refuses_one_started_since() {
        bazhen_test_signal::require_sandbox().unwrap();
        let h = setup(100);
        runtime().block_on(async {
            let confirmed = h.open("a").await.unwrap();
            let replaced = h.open("b").await.unwrap();
            h.fake.run_in_foreground(&confirmed, "nvim");
            h.fake.run_in_foreground(&replaced, "htop");
            h.shells
                .close(&confirmed, &confirming_nvim("c1"), None)
                .await
                .unwrap();
            let refused = h
                .shells
                .close(&replaced, &confirming_nvim("c2"), None)
                .await;
            assert!(
                matches!(refused, Err(ShellError::Busy { .. })),
                "{refused:?}"
            );
            assert_eq!(
                (h.state_of(&confirmed), h.state_of(&replaced)),
                (Some(TerminalState::Closed), Some(TerminalState::Running))
            );
        });
    }

    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn closes_a_shell_at_its_prompt_without_asking_and_lists_it_no_more() {
        bazhen_test_signal::require_sandbox().unwrap();
        let h = setup(100);
        runtime().block_on(async {
            let id = h.open("open").await.unwrap();
            let listed = h.listed().len();
            h.shells.close(&id, &closing("c", 0), None).await.unwrap();
            assert_eq!(
                (h.state_of(&id), h.fake.carries(&id)),
                (Some(TerminalState::Closed), false)
            );
            assert_eq!((listed, h.listed()), (1, vec![]));
        });
    }

    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn answers_a_repeated_close_the_same_and_one_of_a_closed_shell_with_no_events() {
        bazhen_test_signal::require_sandbox().unwrap();
        let h = setup(100);
        runtime().block_on(async {
            let id = h.open("open").await.unwrap();
            let first = h.shells.close(&id, &closing("c", 0), None).await.unwrap();
            let again = h.shells.close(&id, &closing("c", 0), None).await.unwrap();
            let after = h.shells.close(&id, &closing("d", 0), None).await.unwrap();
            assert_eq!(first.event_ids.len(), 2);
            assert_eq!(again, first);
            assert_eq!(after.event_ids, Vec::<u64>::new());
        });
    }

    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn refuses_a_close_naming_an_earlier_generation_and_a_shell_it_doesnt_know() {
        bazhen_test_signal::require_sandbox().unwrap();
        let h = setup(100);
        runtime().block_on(async {
            let id = h.open("open").await.unwrap();
            let stale = h.shells.close(&id, &closing("c", 1), None).await;
            let unknown = h.shells.close("term_nope", &closing("d", 0), None).await;
            assert_eq!(
                stale,
                Err(ShellError::Stale {
                    id: id.clone(),
                    generation: 0
                })
            );
            assert_eq!(unknown, Err(ShellError::Unknown("term_nope".to_owned())));
            assert_eq!(h.state_of(&id), Some(TerminalState::Running));
        });
    }

    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn leaves_a_shell_closing_when_its_terminal_cant_be_reached_and_closes_it_by_force() {
        bazhen_test_signal::require_sandbox().unwrap();
        let h = setup(100);
        runtime().block_on(async {
            let id = h.open("open").await.unwrap();
            h.fake.set(|state| state.fail_closes = true);
            let unreached = h.shells.close(&id, &closing("c", 0), None).await;
            let left = h.state_of(&id);
            let forced = CloseShellRequest {
                force: Some(true),
                ..closing("f", 0)
            };
            h.shells.close(&id, &forced, None).await.unwrap();
            assert_eq!(
                unreached,
                Err(ShellError::Closing {
                    why: Box::new(ShellError::Unavailable(format!(
                        "could not reach the environment running shell {id}: the fake is unreachable"
                    ))),
                    stays: Stays::Answers,
                })
            );
            assert_eq!(
                (left, h.state_of(&id)),
                (Some(TerminalState::Closing), Some(TerminalState::Closed))
            );
        });
    }

    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn closes_a_shell_a_daemon_died_opening_once_its_socket_proves_none_started() {
        bazhen_test_signal::require_sandbox().unwrap();
        let h = setup(100);
        runtime().block_on(async {
            let id = h.opening_unanswered().await;
            let closed = h.shells.close(&id, &closing("c", 0), None).await;
            assert_eq!(
                (closed.is_ok(), h.state_of(&id), h.starting()),
                (true, Some(TerminalState::Closed), 0),
                "{closed:?}"
            );
        });
    }

    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn closes_the_holder_the_runtime_lists_for_a_shell_a_daemon_died_opening() {
        bazhen_test_signal::require_sandbox().unwrap();
        let h = setup(100);
        runtime().block_on(async {
            let id = h.opening_unanswered().await;
            h.start_unrecorded(&id, None);
            h.fake
                .set(|state| state.hello_margin = Duration::from_secs(3600));
            let closed = h.shells.close(&id, &closing("c", 0), None).await;
            assert_eq!(
                (closed.is_ok(), h.state_of(&id), h.fake.carries(&id)),
                (true, Some(TerminalState::Closed), false),
                "{closed:?}"
            );
        });
    }

    /// A close that takes a shell's turn after its open is recorded but before that open takes it
    /// ends a shell nothing started: the open then starts nothing for it.
    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn starts_nothing_for_a_shell_closed_between_its_record_and_its_start() {
        bazhen_test_signal::require_sandbox().unwrap();
        let h = setup(100);
        let held = crate::terminals::fake::Held::shut();
        let shells = Arc::new(h.again(None).holding_opens(held.clone()));
        runtime().block_on(async {
            let opening = TaskTracker::new().spawn({
                let shells = Arc::clone(&shells);
                async move { shells.open(&opening("o"), None).await }
            });
            held.reached().await;
            let id = h
                .listed()
                .into_iter()
                .find(|shell| shell.state == TerminalState::Creating)
                .map(|shell| shell.id.as_str().to_owned())
                .unwrap();
            let closed = shells.close(&id, &closing("c", 0), None).await;
            held.go.add_permits(1);
            let opened = opening.await.unwrap();
            assert_eq!(
                (
                    closed.is_ok(),
                    opened.is_ok(),
                    h.state_of(&id),
                    h.fake.carries(&id),
                    h.starting()
                ),
                (true, true, Some(TerminalState::Closed), false, 0),
                "{closed:?} {opened:?}"
            );
        });
    }

    /// A close in that gap that can't prove nothing started leaves the shell closing: the open,
    /// which started nothing, records it closed.
    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn closes_a_shell_left_closing_between_its_record_and_its_start_once_its_open_starts_nothing() {
        bazhen_test_signal::require_sandbox().unwrap();
        let h = setup(100);
        let held = crate::terminals::fake::Held::shut();
        let shells = Arc::new(h.again(None).holding_opens(held.clone()));
        runtime().block_on(async {
            let opening = TaskTracker::new().spawn({
                let shells = Arc::clone(&shells);
                async move { shells.open(&opening("o"), None).await }
            });
            held.reached().await;
            let id = h
                .listed()
                .into_iter()
                .find(|shell| shell.state == TerminalState::Creating)
                .map(|shell| shell.id.as_str().to_owned())
                .unwrap();
            h.fake.set(|state| {
                state.unproven.insert(id.clone());
            });
            let unproved = shells.close(&id, &closing("c", 0), None).await;
            let left = h.state_of(&id);
            held.go.add_permits(1);
            let opened = opening.await.unwrap();
            assert_eq!(
                (
                    unproved.is_err(),
                    left,
                    opened.is_ok(),
                    h.state_of(&id),
                    h.fake.carries(&id)
                ),
                (
                    true,
                    Some(TerminalState::Closing),
                    true,
                    Some(TerminalState::Closed),
                    false
                ),
                "{unproved:?} {opened:?}"
            );
        });
    }

    /// A close that can't prove what a daemon died opening frees its start and leaves it closing,
    /// for reconcile to finish; force records it closed, as a dismissal does.
    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn leaves_closing_a_shell_a_daemon_died_opening_that_nothing_proves_and_closes_it_by_force() {
        bazhen_test_signal::require_sandbox().unwrap();
        let h = setup(100);
        runtime().block_on(async {
            let id = h.opening_unanswered().await;
            h.fake.set(|state| {
                state.unproven.insert(id.clone());
            });
            let unproved = h.shells.close(&id, &closing("c", 0), None).await;
            let left = (h.state_of(&id), h.starting(), h.recoverable());
            let forced = CloseShellRequest {
                force: Some(true),
                ..closing("f", 0)
            };
            let dismissed = h.shells.close(&id, &forced, None).await;
            assert_eq!(
                unproved,
                Err(ShellError::Closing {
                    why: Box::new(ShellError::ServerUnconfirmed(format!(
                        "shell {id} may have started, and nothing yet proves no holder started it"
                    ))),
                    stays: Stays::AnswersOrUnstarted {
                        shell: TerminalId::parse(&id),
                    },
                })
            );
            assert_eq!(
                (left, dismissed.is_ok(), h.state_of(&id)),
                (
                    (Some(TerminalState::Closing), 0, 1),
                    true,
                    Some(TerminalState::Closed)
                ),
                "{dismissed:?}"
            );
        });
    }

    #[test]
    fn closes_a_shell_at_once_when_its_shell_exits_recorded_closing_before_its_session_ends() {
        let h = setup(100);
        runtime().block_on(async {
            let id = h.open("open").await.unwrap();
            let at_close = h.note_states_at_close();
            let stop = h.watch();
            h.fake.exit(&id);
            h.until(&id, TerminalState::Closed).await;
            stop.cancel();
            assert!(!h.fake.carries(&id));
            assert_eq!(*at_close.lock().unwrap(), [Some(TerminalState::Closing)]);
        });
    }

    #[test]
    fn leaves_running_a_shell_whose_exit_is_of_another_generation_than_the_one_recorded() {
        let h = setup(100);
        runtime().block_on(async {
            let id = h.open("open").await.unwrap();
            let stop = CancellationToken::new();
            h.shells
                .exited(
                    Exit {
                        terminal_id: terminal(&id),
                        generation: 1,
                        status: bazhen_holder_proto::body::ExitStatus::Unknown,
                        found: None,
                    },
                    &stop,
                )
                .await;
            assert_eq!(
                (h.state_of(&id), h.fake.carries(&id)),
                (Some(TerminalState::Running), true)
            );
        });
    }

    /// A holder's locator with its mark and one without name one holder, as a daemon that read
    /// no mark, or proved none on a listing, records it: a later process of it is adopted either
    /// way. Another holder at the socket is not.
    #[test]
    fn takes_a_later_process_of_a_holder_recorded_with_its_mark_or_without_for_one_holder() {
        let at = |generation: u8, holder_pid: &str, mark: &str| Recorded {
            terminal_id: terminal("term_0190a1b2c3d47abc8def0123456789a1"),
            locator: format!(
                r#"{{"socket":"/s","holderPid":"{holder_pid}","holderStart":"1700000000","childPid":"70{generation}","childStart":"1700000001","generation":"{generation}"{mark}}}"#
            ),
        };
        let marked = r#","holderMark":"4200017""#;
        assert_eq!(
            [
                later_generation(&at(0, "700", ""), &at(1, "700", marked)),
                later_generation(&at(0, "700", marked), &at(1, "700", "")),
                later_generation(&at(0, "700", marked), &at(1, "700", marked)),
                later_generation(&at(0, "700", ""), &at(1, "701", marked)),
            ],
            [true, true, true, false]
        );
    }

    /// One terminal's process of `generation`, run by a holder at `holder_pid`, with `mark` where
    /// it has one.
    fn at_mark(generation: u64, holder_pid: u64, mark: Option<u64>) -> Recorded {
        let mut recorded = crate::terminals::fake::marked_recorded_at(
            "term_0190a1b2c3d47abc8def0123456789a1",
            generation,
            mark,
        );
        recorded.locator = recorded.locator.replace(
            &format!(r#""holderPid":"{}""#, crate::terminals::fake::HOLDER_PID),
            &format!(r#""holderPid":"{holder_pid}""#),
        );
        recorded
    }

    /// Two locators whose holder has a mark in each, and a different one, are of two launches at
    /// one pid: the later process isn't the recorded holder's, whatever its socket, pid and start.
    #[test]
    fn takes_no_later_process_of_a_holder_whose_mark_differs_from_the_one_recorded() {
        let pid = crate::terminals::fake::HOLDER_PID;
        assert_eq!(
            [
                later_generation(
                    &at_mark(0, pid, Some(MARK)),
                    &at_mark(1, pid, Some(MARK + 1))
                ),
                later_generation(&at_mark(0, pid, Some(MARK)), &at_mark(1, pid, Some(MARK))),
            ],
            [false, true]
        );
    }

    /// What the runtime found of a holder keeps the mark its record has where none was proved of
    /// it, and only for the holder the record names; a mark that was proved is the one kept.
    #[test]
    fn keeps_the_recorded_mark_of_a_holder_found_with_none() {
        let pid = crate::terminals::fake::HOLDER_PID;
        let kept = |recorded: Option<Recorded>, found: Recorded| {
            let kept = with_recorded_mark(recorded.as_ref(), locator_of(&found).unwrap());
            value_of(&kept, HOLDER_MARK).map(str::to_owned)
        };
        let mark = |mark: u64| Some(mark.to_string());
        assert_eq!(
            [
                kept(Some(at_mark(0, pid, Some(MARK))), at_mark(1, pid, None)),
                kept(Some(at_mark(0, pid, None)), at_mark(1, pid, Some(MARK))),
                kept(
                    Some(at_mark(0, pid, Some(MARK))),
                    at_mark(1, pid, Some(MARK))
                ),
                kept(
                    Some(at_mark(0, pid, Some(MARK))),
                    at_mark(1, pid, Some(MARK + 1))
                ),
                kept(Some(at_mark(0, pid, Some(MARK))), at_mark(1, pid + 1, None)),
                kept(None, at_mark(1, pid, None)),
            ],
            [
                mark(MARK),
                mark(MARK),
                mark(MARK),
                mark(MARK + 1),
                None,
                None
            ]
        );
    }

    /// Each `terminal.process_adopted` the store holds, by the holder mark its locator has.
    fn adopted_marks(h: &Harness) -> Vec<Option<String>> {
        events_of(h)
            .into_iter()
            .filter(|(kind, _)| kind == "terminal.process_adopted")
            .map(|(_, payload)| {
                let payload: serde_json::Value = serde_json::from_str(&payload).unwrap();
                payload["runtimeRef"]["locator"]["holderMark"]
                    .as_str()
                    .map(str::to_owned)
            })
            .collect()
    }

    #[test]
    fn keeps_the_recorded_mark_adopting_a_process_whose_exit_is_told_with_none() {
        let h = setup(100);
        runtime().block_on(async {
            h.fake.set(|state| state.mark = Some(MARK));
            let id = h.open("open").await.unwrap();
            h.fake.set(|state| state.mark = None);
            let stop = h.watch();
            h.fake.exit_unseen(&id);
            h.fake.respawn_unseen(&id);
            h.fake.exit(&id);
            h.until(&id, TerminalState::Closed).await;
            stop.cancel();
            assert_eq!(adopted_marks(&h), vec![Some(MARK.to_string())]);
        });
    }

    #[test]
    fn keeps_the_recorded_mark_adopting_a_process_told_started_with_none() {
        let h = setup(100);
        runtime().block_on(async {
            h.fake.set(|state| state.mark = Some(MARK));
            let id = h.open("open").await.unwrap();
            h.fake.exit_unseen(&id);
            let later = h.fake.respawn_unseen(&id);
            h.shells
                .respawned(&crate::terminals::fake::marked_recorded_at(
                    &id, later, None,
                ))
                .await;
            assert_eq!(
                (h.shell(&id).map(|s| s.generation), h.recorded_mark(&id)),
                (Some(later), Some(MARK.to_string()))
            );
        });
    }

    #[test]
    fn adopts_a_process_whose_exit_is_of_a_later_generation_closing_the_shell_at_it() {
        let h = setup(100);
        runtime().block_on(async {
            let id = h.open("open").await.unwrap();
            let stop = h.watch();
            h.fake.exit_unseen(&id);
            h.fake.respawn_unseen(&id);
            h.fake.exit(&id);
            h.until(&id, TerminalState::Closed).await;
            stop.cancel();
            assert_eq!(
                (h.shell(&id).map(|s| s.generation), h.fake.carries(&id)),
                (Some(1), false)
            );
        });
    }

    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn adopts_a_process_started_in_a_shells_terminal_outside_the_daemon_as_it_is_told() {
        bazhen_test_signal::require_sandbox().unwrap();
        let h = setup(100);
        runtime().block_on(async {
            let id = h.open("open").await.unwrap();
            let stop = h.watch();
            h.fake.exit_unseen(&id);
            h.fake.respawn(&id);
            let deadline = Instant::now() + Duration::from_secs(5);
            while h.shell(&id).map(|s| s.generation) != Some(1) {
                assert!(Instant::now() < deadline, "never adopted");
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            stop.cancel();
            assert_eq!(h.state_of(&id), Some(TerminalState::Running));
        });
    }

    #[test]
    fn marks_a_shell_lost_once_its_holder_is_told_lost_and_what_ran_it_is_gone() {
        let h = setup(100);
        runtime().block_on(async {
            let id = h.open("open").await.unwrap();
            let stop = h.watch();
            h.fake.lose(&id);
            h.until(&id, TerminalState::Lost).await;
            stop.cancel();
        });
    }

    #[test]
    fn leaves_a_shell_whose_holder_is_told_lost_while_what_ran_it_may_still_run_it() {
        let h = setup(100);
        let said = Said::default();
        let _logging = said.logging();
        runtime().block_on(async {
            let id = h.open("open").await.unwrap();
            h.fake.set(|state| {
                state.unproven.insert(id.clone());
            });
            let stop = h.watch();
            h.fake.lose(&id);
            let deadline = Instant::now() + Duration::from_secs(5);
            while said.times("is lost, but may still run it") == 0 {
                assert!(Instant::now() < deadline, "never read");
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            stop.cancel();
            assert_eq!(h.state_of(&id), Some(TerminalState::Running));
        });
    }

    /// Each event recorded, as its type and payload, oldest first.
    fn events_of(h: &Harness) -> Vec<(String, String)> {
        let reader = h.store.reader().unwrap();
        let events = reader.reads().events(0, 1000).unwrap();
        events.into_iter().map(|e| (e.kind, e.payload)).collect()
    }

    #[test]
    fn closes_a_closing_shell_as_the_user_asked_once_its_holder_is_lost_and_gone() {
        let h = setup(100);
        runtime().block_on(async {
            let id = h.open("open").await.unwrap();
            h.mark(&id, TerminalChange::Closing).await;
            h.fake.gone(&id);
            h.shells
                .lost(&crate::terminals::fake::recorded_at(&id, 0))
                .await;
            assert_eq!(
                (h.state_of(&id), events_of(&h).pop()),
                (
                    Some(TerminalState::Closed),
                    Some((
                        "terminal.closed".to_owned(),
                        r#"{"reason":"user"}"#.to_owned()
                    ))
                )
            );
        });
    }

    #[test]
    fn ignores_a_lost_holder_of_a_shell_already_closed_or_lost_saying_nothing() {
        let h = setup(100);
        let said = Said::default();
        let _logging = said.logging();
        runtime().block_on(async {
            let closed = h.open("closed").await.unwrap();
            h.mark(&closed, TerminalChange::Closing).await;
            h.mark(
                &closed,
                TerminalChange::Closed(TerminalClosed {
                    reason: TerminalClosedReason::User,
                }),
            )
            .await;
            h.fake.gone(&closed);
            let lost = h.lost(TuiTheme::Dark).await;
            let before = events_of(&h);
            for id in [&closed, &lost] {
                h.shells
                    .lost(&crate::terminals::fake::recorded_at(id, 0))
                    .await;
            }
            assert_eq!(
                (h.state_of(&closed), h.state_of(&lost)),
                (Some(TerminalState::Closed), Some(TerminalState::Lost))
            );
            assert_eq!(events_of(&h), before);
            assert_eq!(said.times("bazhen: shell"), 0);
        });
    }

    /// What the daemon logs while it is set as the thread's subscriber.
    #[derive(Debug, Clone, Default)]
    pub(crate) struct Said(Arc<StdMutex<Vec<u8>>>);

    impl std::io::Write for Said {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl Said {
        /// Captures what this thread logs until the guard drops, and what the threads of a
        /// `testing` runtime built meanwhile log.
        pub(crate) fn logging(&self) -> tracing::subscriber::DefaultGuard {
            let said = self.clone();
            let subscriber = tracing_subscriber::fmt()
                .with_ansi(false)
                .with_writer(move || said.clone())
                .finish();
            tracing::subscriber::set_default(subscriber)
        }

        /// As `logging`, at every level, the most verbose included.
        pub(crate) fn logging_everything(&self) -> tracing::subscriber::DefaultGuard {
            let said = self.clone();
            let subscriber = tracing_subscriber::fmt()
                .with_ansi(false)
                .with_max_level(tracing::Level::TRACE)
                .with_writer(move || said.clone())
                .finish();
            tracing::subscriber::set_default(subscriber)
        }

        /// Everything logged so far.
        pub(crate) fn text(&self) -> String {
            String::from_utf8_lossy(&self.0.lock().unwrap()).into_owned()
        }

        pub(crate) fn times(&self, text: &str) -> usize {
            String::from_utf8_lossy(&self.0.lock().unwrap())
                .matches(text)
                .count()
        }
    }

    impl Harness {
        /// How many closes have reached the runtime from now on.
        pub(crate) fn count_closes(&self) -> Arc<std::sync::atomic::AtomicUsize> {
            let tries = Arc::new(std::sync::atomic::AtomicUsize::new(0));
            let counted = Arc::clone(&tries);
            *self.fake.on_close.lock().unwrap() = Some(OnClose(Box::new(move |_| {
                counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            })));
            tries
        }

        /// Handles the exit of `id`'s shell as the watch does, until `stop`.
        pub(crate) fn exit_told(
            &self,
            id: &str,
            stop: &CancellationToken,
        ) -> tokio::task::JoinHandle<()> {
            let (shells, stop) = (Arc::clone(&self.shells), stop.clone());
            let exit = Exit {
                terminal_id: terminal(id),
                generation: 0,
                status: bazhen_holder_proto::body::ExitStatus::Unknown,
                found: None,
            };
            TaskTracker::new().spawn(async move { shells.exited(exit, &stop).await })
        }
    }

    async fn until_tried(tries: &std::sync::atomic::AtomicUsize, times: usize) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while tries.load(std::sync::atomic::Ordering::SeqCst) < times {
            assert!(
                Instant::now() < deadline,
                "tried {tries:?} times, never {times}"
            );
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    #[test]
    fn tries_again_to_end_an_exited_shell_it_couldnt_saying_so_once_until_it_ends() {
        let h = setup(100);
        let said = Said::default();
        let _logging = said.logging();
        runtime().block_on(async {
            let id = h.open("open").await.unwrap();
            let tries = h.count_closes();
            h.fake.set(|state| state.fail_closes = true);
            let ending = h.exit_told(&id, &CancellationToken::new());
            until_tried(&tries, 3).await;
            let unended = h.shells.unended.lock().unwrap().clone();
            let left = h.state_of(&id);
            h.fake.set(|state| state.fail_closes = false);
            tokio::time::timeout(Duration::from_secs(5), ending)
                .await
                .unwrap()
                .unwrap();
            assert_eq!(unended, HashSet::from([format!("{id}:0")]));
            assert_eq!(left, Some(TerminalState::Closing));
            assert_eq!(h.state_of(&id), Some(TerminalState::Closed));
            assert!(h.shells.unended.lock().unwrap().is_empty());
            assert_eq!(said.times("could not end it after it exited"), 1);
        });
    }

    #[test]
    fn gives_up_at_once_ending_an_exited_shell_no_try_can_end_saying_so_once() {
        let h = setup(100);
        let said = Said::default();
        let _logging = said.logging();
        runtime().block_on(async {
            let id = h.open("open").await.unwrap();
            let tries = h.count_closes();
            let replaced = TerminalError::Stale("another holder answers".to_owned());
            h.fake.set(|state| state.closes_refused = Some(replaced));
            let ending = h.exit_told(&id, &CancellationToken::new());
            tokio::time::timeout(Duration::from_secs(5), ending)
                .await
                .unwrap()
                .unwrap();
            assert_eq!(tries.load(std::sync::atomic::Ordering::SeqCst), 1);
            assert_eq!(h.state_of(&id), Some(TerminalState::Closing));
            // Nothing tries it again, so nothing is kept to say it once more.
            assert!(h.shells.unended.lock().unwrap().is_empty());
            assert_eq!(
                [
                    said.times("can't end it after it exited, so it stays closing"),
                    said.times("could not end it after it exited"),
                ],
                [1, 0]
            );
        });
    }

    #[test]
    fn stops_trying_to_end_an_exited_shell_once_the_daemon_stops() {
        let h = setup(100);
        runtime().block_on(async {
            let id = h.open("open").await.unwrap();
            let tries = h.count_closes();
            h.fake.set(|state| state.fail_closes = true);
            let stop = CancellationToken::new();
            let ending = h.exit_told(&id, &stop);
            until_tried(&tries, 1).await;
            stop.cancel();
            let ended = tokio::time::timeout(Duration::from_secs(5), ending).await;
            assert!(matches!(ended, Ok(Ok(()))), "{ended:?}");
            assert_eq!(h.state_of(&id), Some(TerminalState::Closing));
        });
    }

    #[test]
    fn tells_the_shell_a_paired_device_opens_or_restarts_which_device_that_was() {
        let h = setup(100);
        runtime().block_on(async {
            let lost = h.lost(TuiTheme::Light).await;
            let phone = DeviceId::parse("dev_0190a1b2c3d47abc8def0123456789ad").unwrap();
            let opened = h
                .shells
                .open(&opening("by-phone"), Some(phone.clone()))
                .await
                .unwrap();
            let restarted = h
                .shells
                .restart(&lost, &restarting("r"), Some(phone.clone()))
                .await
                .unwrap();
            let device_of = |id: &TerminalId| {
                h.fake
                    .spec_of(id.as_str())
                    .env
                    .get("BAZHEN_DEVICE_ID")
                    .cloned()
            };
            assert_eq!(
                [
                    device_of(&opened.terminal_id),
                    device_of(&restarted.terminal_id)
                ],
                [
                    Some(phone.as_str().to_owned()),
                    Some(phone.as_str().to_owned())
                ]
            );
        });
    }

    #[test]
    fn restarts_as_a_new_standalone_shell_in_its_directory_and_in_the_look_of_now() {
        let h = setup(100);
        runtime().block_on(async {
            let lost = h.lost(TuiTheme::Dark).await;
            h.looks(TuiTheme::Light).await;
            let restarted = h
                .shells
                .restart(&lost, &restarting("r"), None)
                .await
                .unwrap();
            let new = restarted.terminal_id.as_str();
            let spec = h.fake.spec_of(new);
            assert_eq!(
                (h.state_of(&lost), h.state_of(new)),
                (Some(TerminalState::Closed), Some(TerminalState::Running))
            );
            assert_eq!(
                (spec.cwd, spec.kind, spec.theme),
                (
                    h.home.clone(),
                    Kind::Shell {
                        linked_agent_id: None
                    },
                    Some(TuiTheme::Light)
                )
            );
            assert_eq!(h.listed().len(), 1);
        });
    }

    #[test]
    fn restarts_at_the_size_it_last_had_and_so_does_a_replacement_no_view_opened() {
        let h = setup(100);
        runtime().block_on(async {
            let lost = h.lost(TuiTheme::Light).await;
            let sized = lost.clone();
            h.shells
                .write(move |w| Ok(w.note_terminal_size(&sized, Some(80), Some(24))?))
                .await
                .unwrap();
            let first = h
                .shells
                .restart(&lost, &restarting("r-1"), None)
                .await
                .unwrap()
                .terminal_id;
            let first_size = h.fake.created_at(first.as_str());
            h.shells
                .record(&first, Actor::System, TerminalChange::Lost)
                .await
                .unwrap();
            let second = h
                .shells
                .restart(first.as_str(), &restarting("r-2"), None)
                .await
                .unwrap()
                .terminal_id;
            assert_eq!(
                [first_size, h.fake.created_at(second.as_str())],
                [Some((Some(80), Some(24))); 2]
            );
        });
    }

    #[test]
    fn stays_lost_when_its_restart_fails_and_a_repeat_says_so_so_it_can_be_restarted_again() {
        let h = setup(100);
        runtime().block_on(async {
            let lost = h.lost(TuiTheme::Light).await;
            h.fake
                .set(|state| state.creates_refused = Some(crate::terminals::fake::refused()));
            let failed = h.shells.restart(&lost, &restarting("r"), None).await;
            let repeated = h.shells.restart(&lost, &restarting("r"), None).await;
            let between = h.state_of(&lost);
            h.fake.set(|state| state.creates_refused = None);
            let again = h
                .shells
                .restart(&lost, &restarting("r2"), None)
                .await
                .unwrap();
            assert!(
                matches!(failed, Err(ShellError::OpenFailed(_))),
                "{failed:?}"
            );
            assert_eq!(repeated, failed);
            assert_eq!(between, Some(TerminalState::Lost));
            assert_eq!(
                (h.state_of(&lost), h.state_of(again.terminal_id.as_str())),
                (Some(TerminalState::Closed), Some(TerminalState::Running))
            );
        });
    }

    #[test]
    fn restarts_in_the_directory_it_was_last_seen_in_not_the_one_it_opened_in() {
        let h = setup(100);
        runtime().block_on(async {
            let lost = h.lost(TuiTheme::Light).await;
            let moved = h.dir.path().join("moved");
            std::fs::create_dir(&moved).unwrap();
            let moved = moved.to_string_lossy().into_owned();
            h.seen_in(&lost, &moved).await;
            let restarted = h
                .shells
                .restart(&lost, &restarting("r"), None)
                .await
                .unwrap();
            assert_eq!(h.fake.spec_of(restarted.terminal_id.as_str()).cwd, moved);
        });
    }

    #[test]
    fn restarts_in_the_directory_it_opened_in_once_the_one_it_was_last_seen_in_is_gone() {
        let h = setup(100);
        runtime().block_on(async {
            let lost = h.lost(TuiTheme::Light).await;
            let gone = h.dir.path().join("gone").to_string_lossy().into_owned();
            h.seen_in(&lost, &gone).await;
            let restarted = h
                .shells
                .restart(&lost, &restarting("r"), None)
                .await
                .unwrap();
            assert_eq!(h.fake.spec_of(restarted.terminal_id.as_str()).cwd, h.home);
        });
    }

    #[test]
    fn fails_a_restart_whose_last_directory_cant_be_read_rather_than_pass_it_over() {
        let h = setup(100);
        runtime().block_on(async {
            let lost = h.lost(TuiTheme::Light).await;
            // A link to itself, which no stat can follow: neither gone nor a file, but unreadable.
            let looped = h.dir.path().join("looped");
            std::os::unix::fs::symlink(&looped, &looped).unwrap();
            h.seen_in(&lost, &looped.to_string_lossy()).await;
            let failed = h.shells.restart(&lost, &restarting("r"), None).await;
            assert!(
                matches!(&failed, Err(ShellError::Internal(why)) if why.contains("can't be read")),
                "{failed:?}"
            );
            assert_eq!(h.state_of(&lost), Some(TerminalState::Lost));
        });
    }

    #[test]
    fn refuses_to_type_back_a_line_the_lost_shell_kept_none_of() {
        let h = setup(100);
        runtime().block_on(async {
            let lost = h.lost(TuiTheme::Light).await;
            let req = RestartShellRequest {
                retype: Some(true),
                ..restarting("r")
            };
            let refused = h.shells.restart(&lost, &req, None).await;
            assert_eq!(
                refused,
                Err(ShellError::Conflict(format!(
                    "shell {lost} is lost with no last command kept"
                )))
            );
            assert_eq!(h.state_of(&lost), Some(TerminalState::Lost));
        });
    }

    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn closes_a_lost_shell_reaching_no_terminal_since_none_is_left() {
        bazhen_test_signal::require_sandbox().unwrap();
        let h = setup(100);
        runtime().block_on(async {
            let lost = h.lost(TuiTheme::Dark).await;
            h.shells.close(&lost, &closing("c", 0), None).await.unwrap();
            assert_eq!(h.state_of(&lost), Some(TerminalState::Closed));
            assert_eq!(h.fake.state.lock().unwrap().closed, Vec::<String>::new());
        });
    }

    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn keeps_a_shell_whose_open_was_rejected_listed_after_a_restart_until_close_takes_it_off() {
        bazhen_test_signal::require_sandbox().unwrap();
        let h = setup(100);
        runtime().block_on(async {
            h.fake
                .set(|state| state.creates_refused = Some(crate::terminals::fake::refused()));
            let Err(ShellError::OpenFailed(id)) = h.open("open").await else {
                panic!("an open the runtime refused didn't fail");
            };
            h.fake.set(|state| state.creates_refused = None);
            let restarted = h.again(None);
            let listed = h
                .listed()
                .into_iter()
                .map(|shell| (shell.id.as_str().to_owned(), shell.failure, shell.commands))
                .collect::<Vec<_>>();
            let first = restarted.close(&id, &closing("c", 0), None).await;
            let again = restarted.close(&id, &closing("c", 0), None).await;
            let recorded = h
                .store
                .reader()
                .unwrap()
                .reads()
                .events(0, 1000)
                .unwrap()
                .into_iter()
                .filter(|event| event.entity_id == id)
                .map(|event| event.kind)
                .collect::<Vec<_>>();
            assert_eq!(
                (
                    listed,
                    first.as_ref().ok() == again.as_ref().ok(),
                    first.map(|closed| closed.event_ids.len()).ok(),
                    recorded,
                    h.listed().len(),
                    h.fake.state.lock().unwrap().closed.clone(),
                ),
                (
                    vec![(
                        id.clone(),
                        Some(bazhen_protocol::shells::ShellFailure {
                            reason: TerminalFailedReason::OpenRejected
                        }),
                        vec![ShellCommand::Close]
                    )],
                    true,
                    Some(1),
                    vec![
                        "terminal.opened".to_owned(),
                        "terminal.failed".to_owned(),
                        "terminal.closed".to_owned()
                    ],
                    0,
                    Vec::<String>::new(),
                )
            );
        });
    }

    #[test]
    fn shows_the_name_given_and_none_once_it_is_taken_away() {
        let h = setup(100);
        runtime().block_on(async {
            let id = h.open("open").await.unwrap();
            let rename = |key: &str, name: Option<&str>| RenameShellRequest {
                idempotency_key: key.to_owned(),
                name: name.map(str::to_owned),
            };
            h.shells
                .rename(&id, &rename("n1", Some("dev server")))
                .await
                .unwrap();
            let named = h.listed()[0].name.clone();
            h.shells.rename(&id, &rename("n2", None)).await.unwrap();
            assert_eq!(
                (named, h.listed()[0].name.clone()),
                (Some("dev server".to_owned()), None)
            );
        });
    }

    #[test]
    fn refuses_a_shell_past_the_budget_recording_none() {
        let h = setup(1);
        runtime().block_on(async {
            h.open("a").await.unwrap();
            let refused = h.open("b").await;
            assert!(matches!(refused, Err(ShellError::Limit(_))), "{refused:?}");
            assert_eq!(h.listed().len(), 1);
        });
    }

    #[test]
    fn admits_only_one_of_two_shells_racing_for_the_last_slot() {
        let h = setup(1);
        runtime().block_on(async {
            let both = tokio::join!(h.open("a"), h.open("b"));
            let refused = [&both.0, &both.1]
                .into_iter()
                .filter(|opened| matches!(opened, Err(ShellError::Limit(_))))
                .count();
            let opened = [&both.0, &both.1]
                .into_iter()
                .filter(|opened| opened.is_ok())
                .count();
            assert_eq!((opened, refused), (1, 1), "{both:?}");
        });
    }

    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn gives_a_shells_slot_back_once_it_is_closed() {
        bazhen_test_signal::require_sandbox().unwrap();
        let h = setup(1);
        runtime().block_on(async {
            let id = h.open("a").await.unwrap();
            h.shells.close(&id, &closing("c", 0), None).await.unwrap();
            assert!(h.open("b").await.is_ok());
        });
    }

    #[test]
    fn gives_a_shells_slot_back_once_its_shell_exits() {
        let h = setup(1);
        runtime().block_on(async {
            let id = h.open("a").await.unwrap();
            let stop = h.watch();
            h.fake.exit(&id);
            h.until(&id, TerminalState::Closed).await;
            stop.cancel();
            assert!(h.open("b").await.is_ok());
        });
    }

    #[test]
    fn gives_a_shells_slot_back_when_it_fails_to_open() {
        let h = setup(1);
        runtime().block_on(async {
            h.fake
                .set(|state| state.creates_refused = Some(crate::terminals::fake::refused()));
            let failed = h.open("a").await;
            h.fake.set(|state| state.creates_refused = None);
            assert!(
                matches!(failed, Err(ShellError::OpenFailed(_))),
                "{failed:?}"
            );
            assert!(h.open("b").await.is_ok());
        });
    }

    #[test]
    fn restarts_a_lost_shell_into_the_slot_it_gave_back_and_refuses_one_with_none_left() {
        let (roomy, full) = (setup(1), setup(1));
        runtime().block_on(async {
            let roomy_lost = roomy.lost(TuiTheme::Light).await;
            let full_lost = full.lost(TuiTheme::Light).await;
            full.open("fills-the-slot").await.unwrap();
            let restarted = roomy
                .shells
                .restart(&roomy_lost, &restarting("r"), None)
                .await;
            let refused = full
                .shells
                .restart(&full_lost, &restarting("r"), None)
                .await;
            assert!(restarted.is_ok(), "{restarted:?}");
            assert!(matches!(refused, Err(ShellError::Limit(_))), "{refused:?}");
            assert_eq!(full.state_of(&full_lost), Some(TerminalState::Lost));
        });
    }

    /// Creates wait until the test lets each through with a permit of the gate.
    fn held(h: &Harness) -> (Arc<tokio::sync::Semaphore>, crate::terminals::fake::Held) {
        let gate = Arc::new(tokio::sync::Semaphore::new(0));
        let held = crate::terminals::fake::Held::gated(Arc::clone(&gate));
        h.fake.set(|state| state.hold_creates = Some(held.clone()));
        (gate, held)
    }

    /// Asks for `command` and stops waiting for its answer once its create is held, by which
    /// time its shell is recorded.
    async fn gone_mid_command<F>(
        h: &Harness,
        held: &crate::terminals::fake::Held,
        command: impl FnOnce(Arc<Shells>) -> F,
    ) where
        F: Future<Output = Result<ShellCommandResponse, ShellError>> + Send + 'static,
    {
        tokio::select! {
            answered = h.shells.completing(command) => {
                panic!("answered with its create held: {answered:?}")
            }
            () = held.reached() => {}
        }
    }

    fn typing_into_a_panic(typed: &str) -> Result<ShellCommandResponse, ShellError> {
        panic!("typed {typed}")
    }

    #[test]
    fn tells_a_command_that_panicked_without_its_message() {
        let h = setup(100);
        runtime().block_on(async {
            let secret = "typed-secret-4417";
            let told = h
                .shells
                .completing(|_| async move { typing_into_a_panic(secret) })
                .await;
            let Err(ShellError::Internal(why)) = told else {
                panic!("not an internal failure: {told:?}")
            };
            assert!(why.contains("panicked"), "{why}");
            assert!(!why.contains(secret), "{why}");
        });
    }

    #[test]
    fn records_running_a_shell_whose_caller_went_away_while_it_opened() {
        let h = setup(100);
        runtime().block_on(async {
            let (gate, held) = held(&h);
            gone_mid_command(&h, &held, |shells| async move {
                shells.open(&opening("o"), None).await
            })
            .await;
            gate.add_permits(1);
            let id = h.listed()[0].id.as_str().to_owned();
            h.until(&id, TerminalState::Running).await;
            assert_eq!(h.open("o").await, Ok(id));
        });
    }

    #[test]
    fn closes_the_lost_shell_of_a_restart_whose_caller_went_away_while_it_opened() {
        let h = setup(100);
        runtime().block_on(async {
            let lost = h.lost(TuiTheme::Light).await;
            let (gate, held) = held(&h);
            let old = lost.clone();
            gone_mid_command(&h, &held, |shells| async move {
                shells.restart(&old, &restarting("r"), None).await
            })
            .await;
            gate.add_permits(1);
            h.until(&lost, TerminalState::Closed).await;
            let listed = h.listed();
            assert_eq!(
                listed.iter().map(|shell| shell.state).collect::<Vec<_>>(),
                [TerminalState::Running]
            );
        });
    }

    #[test]
    fn closes_a_shell_whose_shell_exits_before_its_start_has_answered() {
        let h = setup(100);
        runtime().block_on(async {
            h.fake.set(|state| state.exit_as_created = true);
            let stop = h.watch();
            let id = h.open("o").await.unwrap();
            h.until(&id, TerminalState::Closed).await;
            stop.cancel();
            assert!(!h.fake.carries(&id));
        });
    }

    #[test]
    fn words_an_unlink_its_holder_cant_serve_as_an_unlink_not_a_close() {
        let h = setup(100);
        runtime().block_on(async {
            let live = agent(1);
            h.launched(&live, "/repo/live").await;
            let id = h
                .shells
                .open(&beside("o", &live), None)
                .await
                .unwrap()
                .terminal_id;
            let id = id.as_str();
            let generation = h.shell(id).unwrap().generation;
            h.fake.state.lock().unwrap().unlinks_refused = Some(TerminalError::Unservable {
                protocol: vec!["holder/2.0".to_owned()],
                holder_pid: Some(42),
            });
            let refused = h.shells.unlink(id, &unlinking("u", generation)).await;
            assert_eq!(
                refused,
                Err(ShellError::NeedsRestart(format!(
                    "shell {id}'s terminal runs on a holder that speaks only holder/2.0, which this version of Bazhen doesn't, so it can't be unlinked from here: its holder, pid 42, keeps running until its process is ended. Once it has, restart it, or close it."
                )))
            );
        });
    }

    #[test]
    fn answers_each_runtime_failure_in_the_words_a_shells_command_says_it() {
        let id = "term_x";
        assert_eq!(
            [
                from_runtime(id, Doing::Close, TerminalError::Stale("moved".to_owned())),
                from_runtime(
                    id,
                    Doing::Close,
                    TerminalError::Unservable {
                        protocol: vec!["holder/2.0".to_owned()],
                        holder_pid: Some(42),
                    }
                ),
                from_runtime(
                    id,
                    Doing::Close,
                    TerminalError::Unservable {
                        protocol: vec!["holder/2.0".to_owned(), "holder/3.0".to_owned()],
                        holder_pid: None,
                    }
                ),
                from_runtime(id, Doing::Close, TerminalError::Unconfirmed("gone".to_owned())),
            ],
            [
                ShellError::Conflict(
                    "shell term_x's terminal is not the one recorded; its holder has changed".to_owned()
                ),
                ShellError::NeedsRestart(
                    "shell term_x's terminal runs on a holder that speaks only holder/2.0, which this version of Bazhen doesn't, so it can't be closed from here: its holder, pid 42, keeps running until its process is ended. Once it has, close it again, or restart it.".to_owned()
                ),
                ShellError::NeedsRestart(
                    "shell term_x's terminal runs on a holder that speaks only holder/2.0, holder/3.0, which this version of Bazhen doesn't, so it can't be closed from here: its holder keeps running until its process is ended. Once it has, close it again, or restart it.".to_owned()
                ),
                ShellError::ServerUnconfirmed(
                    "shell term_x's terminal is no longer where it ran, but what ran it may still be running it; close it with force to record it closed anyway".to_owned()
                ),
            ]
        );
    }
}
