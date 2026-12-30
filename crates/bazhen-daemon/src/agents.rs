//! Agents: each a harness's TUI in a terminal of its own, which the daemon launches. The daemon
//! mints every id and records the launch before anything starts (foundation-design §8.1), and the
//! request's key makes a retry answer as the first did instead of launching twice (§5.1).

mod connects;
pub(crate) mod elsewhere;
pub(crate) mod lifecycle;
pub(crate) mod prompts;
pub(crate) mod reconcile;
pub(crate) mod restart;
pub(crate) mod told;
pub(crate) mod transcript;
pub(crate) mod view;
pub(crate) mod watch;

use std::collections::{BTreeMap, HashMap};
use std::convert::Infallible;
use std::future::Future;
use std::path::Path;
use std::sync::{Arc, OnceLock};

use bazhen_client::layout::Reader;
use bazhen_harness::{
    ChannelPort, ELSEWHERE, Harness, Harnesses, LaunchError, LaunchRequest, LaunchSpec, Launcher,
    ModelInUse, ServerId, SessionRef,
};
use bazhen_protocol::agent_events::{AgentFailed, AgentFailedReason, AgentLaunched, AgentRunning};
use bazhen_protocol::agents::{
    DefaultAgentNameRequest, DefaultAgentNameResponse, ExternalRef, ExternalRefKind, HarnessId,
    HarnessModel, LaunchAgentRequest, LaunchAgentResponse, LaunchInstructions, PastSession,
    PermissionMode, RemoteStart, RemoteWork, StartDetail, typed,
};
use bazhen_protocol::events::RuntimeRefPayload;
use bazhen_protocol::ids::{AgentId, EnvironmentId, TerminalId};
use bazhen_protocol::names::{
    Effort, LabelWord, LauncherName, ModelName, NameOrNone, PastSessionId, folder_name,
};
use bazhen_protocol::record::Record;
use bazhen_protocol::shells::TuiTheme;
use bazhen_store::{
    AgentChange, AppendError, Drawn, LabelRefused, NewEvent, OnceError, Prompt,
    Writer as StoreWriter,
};
use serde::{Deserialize, Serialize};
use tokio::time::Instant;
use tokio_util::task::TaskTracker;

use self::elsewhere::may_go;
use self::lifecycle::from_runtime;
use self::prompts::{Composed, Prompts};
use self::restart::Failed;
use crate::budget::{Budget, Counts, TerminalLimit};
use crate::channel::reconnect::Channel;
use crate::channels::Channels;
use crate::doing::Doing;
use crate::failure::failure_detail;
use crate::hooks::limits;
use crate::in_force::{InForce, Live};
use crate::kept_program;
use crate::launchers::{Found, Unfound};
use crate::no_hook::NoHook;
use crate::promised::{Naming, PlaceAsked, ToldNow, Worktree};
use crate::shells::{RUNTIME, ShellError, resolve_directory};
use crate::stays::Stays;
use crate::terminals::{Kind, NewTerminal, TerminalError, Terminals};
use crate::tokens::AgentTokens;
use crate::turns::Turns;
use crate::worktrees::{Site, Step, Worktrees};
use crate::writer::Writer;
use bazhen_secret::random_bytes;

/// Why a command on an agent did nothing, in the kinds its answer tells apart.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub(crate) enum AgentError {
    /// The request breaks a rule, names a directory that isn't one, or a preset none defines.
    #[error("{0}")]
    Invalid(String),
    /// This environment runs no such harness.
    #[error("{0}")]
    Unsupported(String),
    #[error(transparent)]
    Limit(#[from] TerminalLimit),
    #[error("idempotency key {0} was first used for a different request")]
    Idempotency(String),
    /// Another live agent holds the name asked for.
    #[error("another agent is named {0}; close it or pick another name")]
    NameTaken(String),
    /// The agent is recorded failed; `why` carries no secret, and is all a person who asked for the
    /// launch is told: the daemon's log names the agent.
    #[error("{why}")]
    LaunchFailed { agent: String, why: String },
    /// The agent's harness wouldn't start it again, which left it as it was; the harness's own
    /// reason, carrying no secret.
    #[error("{0}")]
    HarnessRefused(String),
    #[error("no agent {0}")]
    Unknown(String),
    /// The past session a launch names isn't one its harness lists for the folder.
    #[error("{0}")]
    NoSession(String),
    #[error("there is no worktree {0}: bazhen worktrees list --all shows those there are")]
    NoWorktree(String),
    /// Its state doesn't allow the command, or its terminal isn't the one recorded.
    #[error("{0}")]
    Conflict(String),
    #[error("agent {id} is at generation {}", generation.map_or_else(|| "null".to_owned(), |g| g.to_string()))]
    Stale { id: String, generation: Option<u64> },
    /// The agent has no harness session that starting it again could resume, or its harness
    /// can't resume the one it has.
    #[error("{0}")]
    NotResumable(String),
    /// The session it would resume is another agent's too, for a harness whose sessions are one
    /// agent's at a time; answered as not resumable.
    #[error("{0}")]
    SessionTaken(String),
    #[error("{0}")]
    ServerUnconfirmed(String),
    #[error("{0}")]
    NeedsRestart(String),
    /// The daemon can't do it as it runs now, or the environment couldn't just now.
    #[error("{0}")]
    Unavailable(String),
    /// The computer of a launcher isn't connected, or is being connected now.
    #[error("{0}")]
    NotConnected(String),
    /// The calling agent may not ask it.
    #[error("{0}")]
    Forbidden(String),
    /// The person asking wasn't shown the launcher as it is now.
    #[error("{0}")]
    LauncherChanged(String),
    /// It is at work, or may be, and stopping it wasn't confirmed.
    #[error("{0}")]
    AtWork(String),
    /// A close already recorded couldn't be finished for `why`: it stands, and `stays` says what
    /// finishes it.
    #[error("{why}. {stays}")]
    Closing { why: Box<Self>, stays: Stays },
    /// A step on the agent's linked shells, answered as the shells' own.
    #[error(transparent)]
    Shells(ShellError),
    /// A failure no command expects, which is the daemon's.
    #[error("{0}")]
    Internal(String),
}

impl From<rusqlite::Error> for AgentError {
    fn from(err: rusqlite::Error) -> Self {
        Self::Internal(err.to_string())
    }
}

impl From<AppendError> for AgentError {
    fn from(err: AppendError) -> Self {
        Self::Internal(err.to_string())
    }
}

impl From<OnceError> for AgentError {
    fn from(err: OnceError) -> Self {
        match err {
            OnceError::Conflict(key) => Self::Idempotency(key),
            other => Self::Internal(other.to_string()),
        }
    }
}

impl From<crate::writer::Closed> for AgentError {
    fn from(err: crate::writer::Closed) -> Self {
        Self::Internal(err.to_string())
    }
}

/// A directory's refusal, as a launch answers it.
impl From<ShellError> for AgentError {
    fn from(err: ShellError) -> Self {
        match err {
            ShellError::Invalid(message) => Self::Invalid(message),
            other => Self::Internal(other.to_string()),
        }
    }
}

/// Why a harness with a server of its own can't be started before the daemon has started its
/// channels, which it does once its agents are reconciled.
pub(crate) const NO_CHANNEL: &str =
    "the daemon is still starting: try again once it serves its agents";

/// The word the part of a prompt that says what there is to say of the agent's worktree is kept
/// under.
const WORKTREE: &str = "worktree";

/// The request as a launch key keeps it: as it was asked, before its directory was resolved.
/// It doesn't say which agent launches it, as the TypeScript daemon's didn't: a launch an agent
/// makes is under a key that names it, so keeping it too would only make this daemon's records differ from that
/// one's. A prompt a layer gives it is kept by its hash alone, and its labels as they are, so a
/// repeat of the key with another prompt or other labels is another request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Asked {
    harness: HarnessId,
    cwd: String,
    project: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    effort: Option<Effort>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    permission_mode: Option<PermissionMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    given_hash: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    labels: BTreeMap<LabelWord, LabelWord>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    session: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    instructions: Option<LaunchInstructions>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    launcher: Option<LauncherName>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    remote: Option<RemoteStart>,
    #[serde(default, skip_serializing_if = "Worktree::is_folder")]
    worktree: Worktree,
}

/// What a layer gives its launch beyond what a request asks: the prompt, which the core files,
/// hashes and hands the harness with only its folder and its name filled in, and the labels it
/// records the agent with.
#[derive(Clone)]
pub(crate) struct Given {
    pub(crate) prompt: Prompt,
    pub(crate) labels: BTreeMap<LabelWord, LabelWord>,
    /// Whether a person's call asks for it.
    pub(crate) by_person: bool,
    pub(crate) worktree: Worktree,
}

impl Asked {
    fn of(req: &LaunchAgentRequest, given: Option<&Given>) -> Self {
        Self {
            harness: req.harness,
            cwd: req.cwd.clone(),
            project: asked_for(req.project.as_ref(), &req.cwd),
            name: req.name.as_ref().map(|name| name.as_str().to_owned()),
            model: req.model.as_ref().map(|model| model.as_str().to_owned()),
            effort: req.effort.clone(),
            permission_mode: req.permission_mode,
            given_hash: given.map(|given| crate::tokens::hash_of(given.prompt.text())),
            labels: given.map_or_else(BTreeMap::new, |given| given.labels.clone()),
            session: req.session.as_ref().map(|s| s.as_str().to_owned()),
            instructions: req.instructions,
            launcher: req.launcher.clone(),
            remote: req.remote.clone(),
            worktree: given.map_or(Worktree::Folder, |given| given.worktree.clone()),
        }
    }
}

/// What a launch key remembers: the request, and how that launch ended.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct LaunchRecord {
    request: Asked,
    response: LaunchAgentResponse,
    failed: bool,
}

/// How `harness` starts the TUI `request` asks for: on a copy of `past`, or on a new session.
async fn spec_of(
    harness: &dyn Harness,
    request: &LaunchRequest,
    past: Option<&PastSessionId>,
    channel: Option<&Channel>,
) -> Result<LaunchSpec, LaunchError> {
    reach_through(request, channel).await?;
    let port = channel.map(|c| c as &dyn ChannelPort);
    match past {
        Some(past) => harness.fork(request, past.as_str(), port).await,
        None => harness.launch(request, port).await,
    }
}

/// Brings up the server of the launcher `request` goes through, where its harness runs one: only a
/// launch or a respawn may.
async fn reach_through(
    request: &LaunchRequest,
    channel: Option<&Channel>,
) -> Result<(), LaunchError> {
    if let (Some(_), Some(channel)) = (&request.launcher, channel) {
        channel.connect_to_launch().await?;
    }
    Ok(())
}

/// The session a start gave, as `environment` keeps it.
fn bound_in(environment: EnvironmentId, session: SessionRef) -> ExternalRef {
    ExternalRef {
        environment_id: environment,
        kind: session.kind,
        id: session.id,
    }
}

/// The project a launch asks for, as its key keeps it: the folder's name for one that says nothing,
/// as launches recorded before projects were the layer's keep it, so a repeat of one still matches.
fn asked_for(asked: Option<&NameOrNone>, cwd: &str) -> String {
    match asked {
        Some(NameOrNone::Name(project)) => project.clone(),
        Some(NameOrNone::None) => String::new(),
        None => folder_name(cwd).to_owned(),
    }
}

/// `argv` started through `shell` as a login shell, re-reading the user's rc as a new terminal tab
/// does: fish takes its arguments as `$argv`, any other shell as `"$@"`.
fn login_argv(shell: &str, argv: Vec<String>) -> Vec<String> {
    let fish = Path::new(shell)
        .file_name()
        .is_some_and(|name| name == "fish");
    let head: &[&str] = if fish {
        &["-l", "-i", "-c", "exec $argv"]
    } else {
        &["-l", "-i", "-c", "exec \"$@\"", "sh"]
    };
    std::iter::once(shell.to_owned())
        .chain(head.iter().map(|&arg| arg.to_owned()))
        .chain(argv)
        .collect()
}

/// A harness session as its terminal carries it, in the order `JSON.stringify` writes it there.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SessionTag<'a> {
    kind: ExternalRefKind,
    id: &'a str,
    environment_id: &'a EnvironmentId,
}

fn session_tag(session: &ExternalRef) -> Result<String, AgentError> {
    serde_json::to_string(&SessionTag {
        kind: session.kind,
        id: &session.id,
        environment_id: &session.environment_id,
    })
    .map_err(|err| AgentError::Internal(err.to_string()))
}

fn now_ms() -> u64 {
    u64::try_from(jiff::Timestamp::now().as_millisecond()).unwrap_or(0)
}

fn minted<K: bazhen_protocol::ids::Kind>() -> Result<bazhen_protocol::ids::Id<K>, AgentError> {
    let random = random_bytes::<16>()
        .map_err(|err| AgentError::Internal(format!("no id can be made: {err}")))?;
    Ok(bazhen_protocol::ids::Id::mint(now_ms(), random))
}

/// A launch its key already answered: the answer so far, and whether the launch has settled,
/// its start recorded as well as its launch.
struct Replayed {
    response: LaunchAgentResponse,
    settled: bool,
}

/// The first answer `key` got, if any: the same response, or the same failure. A launch the
/// daemon died in the middle of is settled after the key was answered, so whether it failed is
/// read from the agent as well.
fn replayed(w: &StoreWriter<'_>, key: &str, asked: &Asked) -> Result<Option<Replayed>, AgentError> {
    let Some(prior) = w.recall(key)? else {
        return Ok(None);
    };
    // A record that isn't a launch's was kept for another kind of request, which a conflict
    // answers as the store's own replay does, and never by quoting it.
    let Ok(prior) = serde_json::from_value::<LaunchRecord>(prior) else {
        return Err(AgentError::Idempotency(key.to_owned()));
    };
    if prior.request != *asked {
        return Err(AgentError::Idempotency(key.to_owned()));
    }
    let agent = prior.response.agent_id.as_str();
    let reads = w.reads();
    if prior.failed || reads.agent_state(agent)?.as_deref() == Some("failed") {
        let why = reads.agent_failure_detail(agent)?.map_or_else(
            || "an earlier attempt failed".to_owned(),
            |detail| format!("an earlier attempt failed: {detail}"),
        );
        return Err(AgentError::LaunchFailed {
            agent: agent.to_owned(),
            why,
        });
    }
    // Only its `agent.launched` is recorded until its start settles, running or failed.
    let settled = prior.response.event_ids.len() > 1;
    Ok(Some(Replayed {
        response: prior.response,
        settled,
    }))
}

/// Who reads the answer to what a person asks for, or else an agent.
fn reader(is_person: bool) -> Reader {
    if is_person {
        Reader::Person
    } else {
        Reader::Agent
    }
}

/// Why a launch didn't start its agent.
enum StartFailed {
    /// Nothing started: the launch is recorded failed.
    Refused(String),
    /// Nothing started, as the harness's own program isn't there.
    Unfound(Unfound),
    /// Nothing started, as a program of Bazhen's own isn't there: which.
    Missing(String),
    /// Its terminal's create reached the runtime, which didn't say what came of it: the agent is
    /// left launched, its token kept, for the daemon to settle once it can tell.
    Unknown(String),
}

impl From<LaunchError> for StartFailed {
    fn from(err: LaunchError) -> Self {
        match err {
            LaunchError::Missing(fact) => Self::Missing(fact),
            err => Self::Refused(Failed::Harness(err).why()),
        }
    }
}

impl StartFailed {
    /// Why, for a person, or else for an agent.
    fn told(&self, to_person: bool) -> String {
        match self {
            Self::Unfound(unfound) => unfound.told(to_person),
            Self::Missing(fact) => kept_program::missing(fact, reader(to_person)),
            Self::Refused(why) | Self::Unknown(why) => why.clone(),
        }
    }
}

/// What an agent's launch needs.
#[derive(Debug)]
pub(crate) struct AgentsDeps {
    pub(crate) store: Writer,
    pub(crate) terminals: Arc<dyn Terminals>,
    pub(crate) budget: Arc<Budget>,
    /// The daemon user's home, which a launch directory's leading `~` names.
    pub(crate) home: String,
    /// The daemon's socket, handed to every agent as `BAZHEN_SOCKET`.
    pub(crate) socket: String,
    /// The daemon's tasks, which every command runs on to its end.
    pub(crate) tracker: TaskTracker,
    /// What an agent is told at a launch that gives it no prompt of its own.
    pub(crate) told: crate::promised::Told,
    /// What one started again is told besides.
    pub(crate) also_told: crate::promised::AlsoTold,
    /// The folder each agent may use beyond its own.
    pub(crate) folders: bazhen_folders::Folders,
    /// The project each agent starts in.
    pub(crate) places: crate::promised::Places,
    pub(crate) harnesses: Arc<Harnesses>,
    /// What runs a harness's own program to ask it what it takes.
    pub(crate) run: Arc<crate::commands::Commands>,
    pub(crate) worktrees: Worktrees,
    /// The launchers, and the size a launch that names none has its harness compact at.
    pub(crate) live: Live,
    /// Why there is no hook client for agents to report through; none where there is one.
    pub(crate) no_hook: Option<NoHook>,
    pub(crate) tokens: AgentTokens,
    pub(crate) prompts: Prompts,
    /// With `agents.shell = "login"`, the shell every agent starts through.
    pub(crate) login_shell: Option<String>,
    /// Commands on agents and shells, one at a time by what each acts on, shared with the
    /// shells: a linked shell opens in its agent's turn.
    pub(crate) turns: Arc<Turns>,
    /// What the agents' hooks keep between requests, which the routes take as theirs: a closed
    /// agent's waiter is answered here, whatever closed it.
    pub(crate) hooks: Arc<crate::hooks::Hooks>,
    /// Where a write that queued mail hands it for delivery once it commits.
    pub(crate) handing: crate::mail::Handing,
    /// What the layers do in the write that records an agent closed.
    pub(crate) on_close: crate::promised::OnCloses,
}

/// Whether `effort` is one that `models`, which are `harness`'s, list for `model`, or for any where
/// it is none of them, or why it isn't, for a person.
fn effort_fits(
    harness: HarnessId,
    model: Option<&ModelName>,
    effort: &Effort,
    models: &[HarnessModel],
) -> Result<(), String> {
    let of = models.iter().find(|m| Some(&m.id) == model);
    let mut taken: Vec<&str> = Vec::new();
    for one in of.map_or(models, std::slice::from_ref) {
        for word in one.efforts.iter().map(Effort::as_str) {
            if !taken.contains(&word) {
                taken.push(word);
            }
        }
    }
    if taken.contains(&effort.as_str()) {
        return Ok(());
    }
    let who = of.map_or_else(
        || harness.as_str().to_owned(),
        |of| format!("{}'s {}", harness.as_str(), of.id),
    );
    Err(if taken.is_empty() {
        format!("{who} takes no effort")
    } else {
        format!(
            "{who} has no effort {effort}: it takes {}",
            taken.join(", ")
        )
    })
}

/// The launcher `name` of the settings `now`, to start an agent on `tool` through, or why none can
/// be; none for no name.
fn launcher_of(
    now: &InForce,
    name: Option<&LauncherName>,
    tool: HarnessId,
) -> Result<Option<Found>, String> {
    name.map(|name| now.launchers.find(name, tool)).transpose()
}

/// Refuses a `launch` that what is recorded by now speaks against: who starts it, what it goes
/// through, or the session it goes on with.
fn check_recorded(reads: bazhen_store::Reads<'_>, launch: &Recording) -> Result<(), AgentError> {
    if let Some(by) = &launch.launched_by {
        check_launcher_live(reads, by)?;
        check_launchers_mode(reads, by, launch)?;
    }
    if let Some(through) = &launch.launcher
        && launch.by_person
    {
        check_launcher_shown(reads, through)?;
    }
    if let Some(work) = &launch.remote {
        check_free(reads, work)?;
    }
    Ok(())
}

/// Refuses a launch by `by` once it has ended.
fn check_launcher_live(reads: bazhen_store::Reads<'_>, by: &AgentId) -> Result<(), AgentError> {
    match reads.agent_state(by.as_str())? {
        Some(state) if crate::mail::CLOSED_CALLER.contains(&state.as_str()) => Err(
            AgentError::Conflict(format!("{by} is {state}, so it launches no agent")),
        ),
        _ => Ok(()),
    }
}

/// Refuses to pick up `past` on the server of a launcher: past sessions are listed from the
/// harness's own, which knows none of another's.
fn check_past(
    harness: &dyn Harness,
    server: &ServerId,
    past: Option<&PastSessionId>,
) -> Result<(), AgentError> {
    let (Some(launcher), Some(_), Some(_)) = (&server.launcher, past, harness.session()) else {
        return Ok(());
    };
    Err(AgentError::Invalid(format!(
        "a past session can't be picked up through the launcher {launcher}, whose {} keeps \
         sessions of its own: launch it without the launcher, or through it without a session",
        server.harness.as_str()
    )))
}

/// Whether an agent in permission mode `own` may start one on `harness` in `asked`. One with no
/// mode recorded runs in its harness's default, which nothing here knows, so it may pick only the
/// strictest.
fn may_start_in(
    own: Option<PermissionMode>,
    harness: HarnessId,
    asked: Option<PermissionMode>,
) -> bool {
    asked.map_or_else(
        || own.and_then(|own| own.on(harness)).is_none(),
        |asked| own.unwrap_or(PermissionMode::Plan).allows(asked),
    )
}

/// Holds what the checks before the write settled for a launch by `by`: that its permission mode
/// is one `by` may start an agent in. A launch that isn't was asked past them, a fault of the
/// daemon's own.
fn check_launchers_mode(
    reads: bazhen_store::Reads<'_>,
    by: &AgentId,
    launch: &Recording,
) -> Result<(), AgentError> {
    let mode = reads
        .agent_launch(by.as_str())?
        .ok_or_else(|| AgentError::Unknown(by.as_str().to_owned()))?
        .permission_mode;
    let may = match &launch.remote {
        Some(_) => may_go(mode),
        None => may_start_in(mode, launch.harness, launch.permission_mode),
    };
    if !may {
        return Err(AgentError::Internal(format!(
            "a launch by {by} was asked outside its permission mode"
        )));
    }
    Ok(())
}

/// Refuses a person's start through a launcher that isn't as they were shown it, or, when the
/// start doesn't say what that was, that no person has started an agent through as it is now:
/// their start is what allows its command, so it is never one they haven't read.
fn check_launcher_shown(
    reads: bazhen_store::Reads<'_>,
    through: &Through,
) -> Result<(), AgentError> {
    let read = match &through.shown {
        Some(shown) => *shown == through.digest,
        None => reads.person_started_launcher(&through.digest)?,
    };
    if read {
        return Ok(());
    }
    let connects = through
        .connect
        .as_ref()
        .map_or_else(String::new, |connect| {
            format!(", and `{}` to connect", typed(connect))
        });
    Err(AgentError::LauncherChanged(format!(
        "nothing was started: the launcher {} runs `{}` now{connects}, which isn't what you were shown. \
         Start it again if that should run",
        through.name,
        typed(&through.command)
    )))
}

/// The launcher a start goes through, as it is recorded.
struct Through {
    name: LauncherName,
    command: Vec<String>,
    /// What opens the way to its computer, once a person says so.
    connect: Option<Vec<String>>,
    digest: String,
    /// The digest the start was asked with: what a person asking was shown.
    shown: Option<String>,
}

impl Through {
    fn of(found: &Found, shown: Option<&str>) -> Self {
        Self {
            name: found.name.clone(),
            command: found.launcher.command.clone(),
            connect: found.launcher.connect.clone(),
            digest: found.digest.clone(),
            shown: shown.map(str::to_owned),
        }
    }
}

/// Why a start with a task or a preset is refused through the launcher `name`: what they tell an
/// agent of its work names files and commands of this computer, which it has none of.
fn only_plain(name: &LauncherName) -> AgentError {
    AgentError::Invalid(format!(
        "an agent through {name} works on another computer, where it can't be given a task or a \
         preset yet: bazhen agents launch {name} starts one with neither"
    ))
}

/// Refuses a launch on a session another agent is on, in the write that records it, so of two at
/// once only one gets it.
fn check_free(reads: bazhen_store::Reads<'_>, work: &RemoteWork) -> Result<(), AgentError> {
    let Some(session) = &work.session else {
        return Ok(());
    };
    let on = reads.holders_of(ELSEWHERE.session_kind(), session)?;
    let Some(on) = on.first() else {
        return Ok(());
    };
    Err(AgentError::SessionTaken(format!(
        "session {session} is {on}'s: go on in that agent, or close it first"
    )))
}

/// What a launch records of itself before anything starts.
struct Recording {
    agent: AgentId,
    terminal: TerminalId,
    harness: HarnessId,
    project: String,
    /// As resolved.
    cwd: String,
    /// Its prompt, kept for its restarts, which file it again as it is.
    prompt: Composed,
    compact_window_tokens: Option<u32>,
    model: Option<ModelName>,
    effort: Option<Effort>,
    permission_mode: Option<PermissionMode>,
    launcher: Option<Through>,
    /// Whether a person asked for it, not an agent nor the daemon itself.
    by_person: bool,
    cols: Option<u16>,
    rows: Option<u16>,
    /// The agent launching it, to delegate to it; none for the human's launch.
    launched_by: Option<AgentId>,
    /// What a layer labels it with.
    labels: BTreeMap<LabelWord, LabelWord>,
    worktree: Option<Site>,
    /// Where it works, for one on another computer.
    remote: Option<RemoteWork>,
}

/// What a launch settles before it is recorded.
struct Settled {
    /// As resolved.
    cwd: String,
    worktree: Option<Site>,
    project: String,
    /// The folder it may use beyond `cwd`.
    folder: Option<String>,
    prompt: Composed,
    compact_window_tokens: Option<u32>,
    model: Option<ModelName>,
    effort: Option<Effort>,
    /// Whether its effort isn't checked: one its launch names is, once the harness's server is up.
    effort_unchecked: bool,
    /// Where it works, for one on another computer.
    remote: Option<RemoteWork>,
}

/// What a recorded launch goes on to start with.
struct Launching<'a> {
    server: ServerId,
    harness: &'a dyn Harness,
    /// The channel to its server, for a harness that has one.
    channel: Option<&'a Channel>,
    agent: AgentId,
    /// Whether a person asked for it, not an agent.
    by_person: bool,
    terminal: TerminalId,
    environment: EnvironmentId,
    cwd: String,
    name: String,
    prompt: Composed,
    prompt_file: String,
    drawn: Drawn,
    cols: Option<u16>,
    rows: Option<u16>,
    compact_window_tokens: Option<u32>,
    model: Option<ModelName>,
    effort: Option<Effort>,
    /// Whether `effort` is still to be checked, once the harness's server is up.
    effort_unchecked: bool,
    permission_mode: Option<PermissionMode>,
    launcher: Option<Launcher>,
    /// The folder it may use beyond `cwd`.
    folder: Option<String>,
    /// The past session it starts on a copy of, or none for a new one.
    session: Option<PastSessionId>,
    /// Where it works, for one on another computer.
    remote: Option<RemoteWork>,
}

/// A launch that started no agent.
struct LaunchFailed;

/// What a start gave: where its terminal runs, its harness session and its model, where the harness
/// said it, and the theme it drew for.
struct Started {
    locator: Record<String>,
    external_ref: Option<ExternalRef>,
    theme: Option<TuiTheme>,
    model: Option<ModelInUse>,
}

/// The agents this daemon launches.
#[derive(Debug)]
pub(crate) struct Agents {
    deps: AgentsDeps,
    /// When this daemon started: nothing it didn't start could start a terminal after it.
    started: std::time::Instant,
    /// When each create this daemon asked for and saw refused returned: nothing starts the
    /// terminal after it, though a holder it spawned may yet answer.
    refused: std::sync::Mutex<HashMap<TerminalId, std::time::Instant>>,
    unreconciled: std::sync::Mutex<reconcile::Unreconciled>,
    /// Each served harness's channel to its server, once the daemon has started them.
    channels: OnceLock<Channels>,
    /// The agents being started in a worktree.
    preparing: std::sync::Mutex<HashMap<AgentId, Preparing>>,
    /// The ways to other computers that people had opened.
    connects: connects::Connects,
}

impl Agents {
    pub(crate) fn new(deps: AgentsDeps) -> Self {
        Self {
            deps,
            started: std::time::Instant::now(),
            refused: std::sync::Mutex::default(),
            unreconciled: std::sync::Mutex::default(),
            channels: OnceLock::new(),
            preparing: std::sync::Mutex::default(),
            connects: connects::Connects::default(),
        }
    }

    /// Hands the agents the channels the daemon started, which their starts go over from now.
    /// Only the first is kept: the daemon starts its channels once.
    pub(crate) fn serve(&self, channels: Channels) {
        if self.channels.set(channels).is_err() {
            tracing::warn!("bazhen: the agents were handed their harnesses' channels again");
        }
    }

    /// The harness that talks to `server`.
    fn harness_at(&self, server: &ServerId) -> Result<&dyn Harness, AgentError> {
        self.deps
            .harnesses
            .at(server)
            .ok_or_else(|| AgentError::Unsupported(format!("this environment cannot run {server}")))
    }

    /// The channel the starts on `server` go over, none for a harness with no server. One with a
    /// server can't be started before the daemon has started its channel, so it is refused with
    /// nothing recorded, rather than failed for want of a server; nor can one on a server this
    /// daemon has no harness for.
    pub(crate) fn channel(&self, server: &ServerId) -> Result<Option<&Channel>, AgentError> {
        let harness = self.harness_at(server)?;
        if let Some(channels) = self.channels.get() {
            return Ok(channels.get(server));
        }
        if harness.session().is_some() {
            return Err(AgentError::Unavailable(NO_CHANNEL.to_owned()));
        }
        Ok(None)
    }

    /// `started`, once a start it records has `channel` connect, now that the agent is bound to
    /// one of its server's sessions, if no connection is up: one that went down while the agent
    /// started, when none was bound, isn't made again otherwise. Off the async tasks, as it reads
    /// the store.
    fn keep_connected<T, E>(
        &self,
        channel: Option<&Channel>,
        started: Result<T, E>,
    ) -> Result<T, E> {
        if let (Ok(_), Some(channel)) = (&started, channel.cloned()) {
            self.deps
                .tracker
                .spawn_blocking(move || channel.keep_connected());
        }
        started
    }

    /// Runs `command` to its end on the daemon's tasks, whether or not its caller waits for the
    /// answer, as the TypeScript daemon's promise ran on: a client gone mid-launch would
    /// otherwise leave an agent recorded launched and never started.
    pub(crate) async fn completing<T, F>(
        self: &Arc<Self>,
        command: impl FnOnce(Arc<Self>) -> F,
    ) -> Result<T, AgentError>
    where
        F: Future<Output = Result<T, AgentError>> + Send + 'static,
        T: Send + 'static,
    {
        self.deps
            .tracker
            .spawn(command(Arc::clone(self)))
            .await
            .map_err(|err| {
                AgentError::Internal(format!("an agent's command {}", crate::joined::ended(&err)))
            })?
    }

    /// Runs `work` on the agents' tracker, which the daemon drains before it stops.
    pub(crate) fn spawn<T: Send + 'static>(
        &self,
        work: impl Future<Output = T> + Send + 'static,
    ) -> tokio::task::JoinHandle<T> {
        self.deps.tracker.spawn(work)
    }

    async fn write<T: Send + 'static>(
        &self,
        job: impl FnOnce(&StoreWriter<'_>) -> Result<T, AgentError> + Send + 'static,
    ) -> Result<T, AgentError> {
        self.deps.store.run(move |store| store.write(job)).await?
    }

    /// What terminals start in.
    async fn drawn(&self) -> Result<Drawn, AgentError> {
        let drawn = self.deps.store.run(|store| store.reads().drawn());
        Ok(drawn.await??)
    }

    /// Waits until what `agent`'s ended program left running in its harness's server was ended, or
    /// the server took too long. One bound to no server has nothing there.
    async fn stopped(&self, agent: &AgentId) -> Result<(), AgentError> {
        let id = agent.clone();
        let binding = self
            .write(move |w| Ok(w.reads().agent_binding(id.as_str())?))
            .await?;
        if let Some(server) = binding.and_then(|binding| binding.server()) {
            self.deps.hooks.releases.stopped(&server, agent).await;
        }
        Ok(())
    }

    /// What the state's agents are described with now: the harnesses served.
    pub(crate) fn view(self: &Arc<Self>) -> view::AgentsView {
        view::AgentsView::new(Arc::clone(self))
    }

    /// What an agent launched with no prompt of its own and labelled `labels` is told now, taken
    /// off the routes' threads, as the layer that words it may read files.
    pub(crate) async fn told(
        &self,
        labels: BTreeMap<LabelWord, LabelWord>,
    ) -> Result<ToldNow, AgentError> {
        let told = self.deps.told.clone();
        self.deps
            .tracker
            .spawn_blocking(move || told.now(&labels))
            .await
            .map_err(|err| {
                AgentError::Internal(format!(
                    "what an agent is told {}",
                    crate::joined::ended(&err)
                ))
            })
    }

    /// What a Plain agent launched now is told, taken as `told` takes it.
    pub(crate) async fn told_plain(&self) -> Result<Prompt, AgentError> {
        let told = self.deps.told.clone();
        self.deps
            .tracker
            .spawn_blocking(move || told.plain_now())
            .await
            .map_err(|err| {
                AgentError::Internal(format!(
                    "what a Plain agent is told {}",
                    crate::joined::ended(&err)
                ))
            })
    }

    /// The project of an agent `by` starts in `cwd`, having `asked` for one, taken off the routes'
    /// threads.
    async fn project(
        &self,
        asked: Option<NameOrNone>,
        by: Option<&AgentId>,
        cwd: &str,
    ) -> Result<String, AgentError> {
        let (store, places) = (self.deps.store.clone(), self.deps.places);
        let (by, cwd) = (by.cloned(), cwd.to_owned());
        self.deps
            .tracker
            .spawn_blocking(move || {
                let start = PlaceAsked {
                    asked: asked.as_ref(),
                    by: by.as_ref(),
                    cwd: &cwd,
                };
                places.find(&store, &start)
            })
            .await
            .map_err(|err| {
                AgentError::Internal(format!("an agent's project {}", crate::joined::ended(&err)))
            })?
    }

    /// The folder an agent in `project` may use beyond its own, taken off the routes' threads, as it
    /// is made if it isn't there.
    async fn folder_beyond(&self, project: &str) -> Result<Option<String>, AgentError> {
        let (folders, project) = (self.deps.folders.clone(), project.to_owned());
        self.deps
            .tracker
            .spawn_blocking(move || folders.of(&project))
            .await
            .map_err(|err| {
                AgentError::Internal(format!("an agent's folder {}", crate::joined::ended(&err)))
            })
    }

    /// That folder, if it is there.
    async fn folder_there(&self, project: &str) -> Result<Option<String>, AgentError> {
        let (folders, project) = (self.deps.folders.clone(), project.to_owned());
        self.deps
            .tracker
            .spawn_blocking(move || folders.there(&project, Path::new("")))
            .await
            .map_err(|err| {
                AgentError::Internal(format!("an agent's folder {}", crate::joined::ended(&err)))
            })
    }

    /// Writes `agent`'s prompt to its file, for its harness to read: the file's path.
    fn file_prompt(&self, agent: &AgentId, prompt: &Composed) -> Result<String, AgentError> {
        filed(&self.deps.prompts, agent, prompt)
    }

    /// The turns its commands take, which the shells share.
    #[cfg(test)]
    pub(crate) fn turns(&self) -> &Arc<crate::turns::Turns> {
        &self.deps.turns
    }

    pub(crate) fn harnesses(&self) -> &Harnesses {
        &self.deps.harnesses
    }

    /// The folder each agent may use beyond its own.
    pub(crate) fn folders(&self) -> &bazhen_folders::Folders {
        &self.deps.folders
    }

    pub(crate) fn harnesses_shared(&self) -> &Arc<Harnesses> {
        &self.deps.harnesses
    }

    /// Hands what a write queued for delivery, once it has committed. With the daemon stopping
    /// and nothing left to deliver it, the mail stays queued for the agent's next read of it.
    pub(crate) fn hand(&self, queued: Vec<crate::mail::Queued>) {
        for queued in queued {
            if self.deps.handing.send(queued).is_err() {
                return;
            }
        }
    }

    /// The agents a daemon started again over the same store and runtime would have, with none
    /// of this one's turns or tasks, its hook client built or not as `hook_built` says.
    #[cfg(test)]
    pub(crate) fn restarted(&self, hook_built: bool) -> Arc<Self> {
        self.restarted_with(hook_built, self.deps.live.clone())
    }

    /// The same, its `config.toml` naming `launchers` now.
    #[cfg(test)]
    pub(crate) fn restarted_naming(
        &self,
        hook_built: bool,
        launchers: crate::launchers::Launchers,
    ) -> Arc<Self> {
        let live = Live::new(InForce {
            launchers,
            shorten_at: self.deps.live.now().shorten_at,
            ..InForce::default()
        });
        self.restarted_with(hook_built, live)
    }

    #[cfg(test)]
    fn restarted_with(&self, hook_built: bool, live: Live) -> Arc<Self> {
        let deps = &self.deps;
        Arc::new(Self::new(AgentsDeps {
            store: deps.store.clone(),
            terminals: Arc::clone(&deps.terminals),
            budget: Arc::clone(&deps.budget),
            home: deps.home.clone(),
            socket: deps.socket.clone(),
            tracker: TaskTracker::new(),
            told: deps.told.clone(),
            also_told: deps.also_told,
            folders: deps.folders.clone(),
            places: deps.places,
            harnesses: Arc::clone(&deps.harnesses),
            run: Arc::clone(&deps.run),
            worktrees: deps.worktrees.clone(),
            live,
            no_hook: (!hook_built).then_some(NoHook::Unbuilt),
            tokens: deps.tokens.clone(),
            prompts: deps.prompts.clone(),
            login_shell: None,
            turns: Arc::default(),
            hooks: Arc::clone(&deps.hooks),
            handing: deps.handing.clone(),
            on_close: deps.on_close.clone(),
        }))
    }

    /// Whether a command waits for agent `id`'s turn behind the one holding it.
    #[cfg(feature = "testing")]
    pub(crate) fn waits_on(&self, id: &str) -> bool {
        self.deps.turns.waiting(id)
    }

    /// Whether nothing is left to take what [`Agents::hand`] hands over: the daemon's drain has
    /// stopped, or never started.
    #[cfg(test)]
    pub(crate) fn handing_closed(&self) -> bool {
        self.deps.handing.is_closed()
    }

    pub(crate) fn terminals(&self) -> &Arc<dyn Terminals> {
        &self.deps.terminals
    }

    /// Launches one agent. A repeat of the key while the launch is in flight gets the answer so
    /// far.
    pub(crate) async fn launch(
        &self,
        req: &LaunchAgentRequest,
    ) -> Result<LaunchAgentResponse, AgentError> {
        self.launch_as(req, None).await
    }

    /// Launches one agent for the agent `by`, as `launch` does, held to what `by` may do unasked.
    pub(crate) async fn launch_by(
        &self,
        req: &LaunchAgentRequest,
        by: &AgentId,
    ) -> Result<LaunchAgentResponse, AgentError> {
        self.launch_as(&self.held_to_launcher(req, by).await?, Some(by))
            .await
    }

    /// The name a launch in `req`'s folder asking for no name would take now, and its project,
    /// found as the launch finds them. Nothing is held for it.
    pub(crate) async fn default_name(
        &self,
        req: DefaultAgentNameRequest,
    ) -> Result<DefaultAgentNameResponse, AgentError> {
        let (store, home) = (self.deps.store.clone(), self.deps.home.clone());
        let places = self.deps.places;
        self.deps
            .tracker
            .spawn_blocking(move || {
                let cwd = resolve_directory(&req.cwd, &home)?;
                let start = PlaceAsked {
                    asked: req.project.as_ref(),
                    by: None,
                    cwd: &cwd,
                };
                let project = places.find(&store, &start)?;
                let (name, _) = store.reader()?.reads().next_default_name(&project, &cwd)?;
                Ok(DefaultAgentNameResponse { name, project })
            })
            .await
            .map_err(|err| {
                AgentError::Internal(format!(
                    "a default name's read {}",
                    crate::joined::ended(&err)
                ))
            })?
    }

    /// Launches one agent, as `launch` does, for `by` when an agent launches it, which the launch
    /// records.
    async fn launch_as(
        &self,
        req: &LaunchAgentRequest,
        by: Option<&AgentId>,
    ) -> Result<LaunchAgentResponse, AgentError> {
        Ok(self.launch_composed(req, by).await?.0)
    }

    /// Launches one agent told what [`AgentsDeps::told`] words, as `launch_as` does, answering
    /// whether the launch has settled.
    async fn launch_composed(
        &self,
        req: &LaunchAgentRequest,
        by: Option<&AgentId>,
    ) -> Result<(LaunchAgentResponse, bool), AgentError> {
        let nothing = |_: &StoreWriter<'_>, _: &AgentId| Ok::<(), Infallible>(());
        match self.launch_recorded(req, by, None, unnamed(nothing)).await {
            Ok(launched) => Ok((launched.answer, launched.settled)),
            Err(Refusal::Agent(err)) => Err(err),
        }
    }

    /// Launches one agent for a layer, as the human's launch does, on the prompt and labels
    /// `given`, and what `naming` and the write it answers do in the transaction that records it. A
    /// repeat of the key answers what the first did and runs neither, answering none of what they
    /// wrote.
    ///
    /// It is answered once it has settled, a repeat's too. Launched by `by`, it is held as
    /// `launch_by` holds an agent's launch.
    pub(crate) async fn launch_given<A, T, E>(
        &self,
        req: &LaunchAgentRequest,
        given: Given,
        by: Option<&AgentId>,
        naming: impl FnOnce(&StoreWriter<'_>, &str) -> Result<Naming<A>, E> + Send + 'static,
    ) -> Result<Launched<T>, Refusal<E>>
    where
        A: FnOnce(&StoreWriter<'_>, &AgentId) -> Result<T, E>,
        T: Send + 'static,
        E: Send + 'static,
    {
        let req = &match by {
            Some(by) => self.held_to_launcher(req, by).await?,
            None => req.clone(),
        };
        let launched = self
            .launch_recorded(req, by, Some(given.clone()), naming)
            .await?;
        if launched.settled {
            return Ok(launched);
        }
        let agent = launched.answer.agent_id.as_str();
        drop(self.deps.turns.take(agent).await);
        let nothing = |_: &StoreWriter<'_>, _: &AgentId| Ok::<(), Infallible>(());
        match self
            .launch_recorded(req, by, Some(given), unnamed(nothing))
            .await
        {
            Ok(launched) => Ok(Launched {
                answer: launched.answer,
                settled: true,
                wrote: None,
                said: None,
            }),
            Err(Refusal::Agent(err)) => Err(err.into()),
            Err(Refusal::Also(never)) => match never {},
        }
    }

    /// `req` as `by` may launch it: in the permission mode it picks, or `by`'s own on its harness,
    /// so no agent widens what it may do by launching one, and refused where it picks a looser
    /// one. An agent that has ended is refused in the write that records the launch.
    async fn held_to_launcher(
        &self,
        req: &LaunchAgentRequest,
        by: &AgentId,
    ) -> Result<LaunchAgentRequest, AgentError> {
        let own = self.mode_of(by).await?;
        let through = self.launcher(req.launcher.as_ref(), req.harness);
        // What it may do there no mode here says: whether `by` may start one is asked where the
        // launch settles where it works.
        if through.is_ok_and(|found| found.is_some_and(|found| found.remote)) {
            return Ok(req.clone());
        }
        let auto = Some(PermissionMode::Auto);
        let permission_mode = req
            .permission_mode
            .filter(|asked| own != auto || Some(*asked) != auto)
            .or_else(|| own.and_then(|own| own.on(req.harness)));
        if let Some(asked) = permission_mode
            && !may_start_in(own, req.harness, permission_mode)
        {
            let asked = asked.as_str();
            return Err(AgentError::Invalid(own.map_or_else(
                || {
                    format!(
                        "{by} was started in no permission mode, so for an agent it starts it can \
                         pick only plan or readOnly, not {asked}"
                    )
                },
                |own| {
                    format!(
                        "{by} runs in permission mode {}, so it can't start an agent in {asked}, \
                         which is looser",
                        own.as_str()
                    )
                },
            )));
        }
        Ok(LaunchAgentRequest {
            permission_mode,
            ..req.clone()
        })
    }

    /// The launcher `name`, to start an agent on `tool` through, or why none can be; none for no
    /// name.
    fn launcher(
        &self,
        name: Option<&LauncherName>,
        tool: HarnessId,
    ) -> Result<Option<Found>, String> {
        launcher_of(&self.in_force(), name, tool)
    }

    /// What makes the worktrees agents start in.
    pub(crate) fn worktrees(&self) -> &Worktrees {
        &self.deps.worktrees
    }

    /// The settings that count at once, the launchers among them, as they are now.
    pub(crate) fn in_force(&self) -> Arc<InForce> {
        self.deps.live.now()
    }

    /// The folder `asked` names, as a launch resolves its own.
    pub(crate) fn folder(&self, asked: &str) -> Result<String, AgentError> {
        Ok(resolve_directory(asked, &self.deps.home)?)
    }

    /// The folder the last agent in the worktree of `name` works in.
    async fn folder_of(&self, name: &str) -> Result<String, AgentError> {
        let within = format!("{}/{name}", self.deps.worktrees.root());
        let last = self.write(move |w| Ok(w.reads().last_cwd_below(&within)?));
        last.await?
            .filter(|cwd| Path::new(cwd).is_dir())
            .ok_or_else(|| {
                AgentError::Invalid(format!(
                    "{name} has no worktree to start in: no agent was started in one, or it is gone"
                ))
            })
    }

    /// The folder `req` launches in, resolved, having listed the past session `req` names, if it
    /// names one.
    async fn launch_folder(
        &self,
        req: &LaunchAgentRequest,
        worktree: &Worktree,
    ) -> Result<String, AgentError> {
        if let Worktree::Of(name) = worktree {
            return self.folder_of(name).await;
        }
        let cwd = resolve_directory(&req.cwd, &self.deps.home)?;
        if let Some(session) = &req.session {
            self.listed_past(req.harness, &cwd, session).await?;
        }
        Ok(cwd)
    }

    /// What the launch `req` settles before it is recorded: where its agent works, in which
    /// project, and what it is told and starts on.
    async fn settle_first(
        &self,
        req: &LaunchAgentRequest,
        by: Option<&AgentId>,
        given: Option<&Given>,
        found: Option<&Found>,
        harness: &dyn Harness,
    ) -> Result<Settled, AgentError> {
        if let Some(found) = found.filter(|found| found.remote) {
            if given.is_some() {
                return Err(only_plain(&found.name));
            }
            return self.settle_elsewhere(req, by, found).await;
        }
        if req.remote.is_some() {
            return Err(AgentError::Invalid(
                "only a launcher whose sessions are on another computer takes a folder or a \
                 session there"
                    .to_owned(),
            ));
        }
        let asked = given.map_or(&Worktree::Folder, |given| &given.worktree);
        let cwd = self.launch_folder(req, asked).await?;
        // A session it goes on with has a model and an effort of its own.
        let (model, effort) = (req.model.as_ref(), req.effort.as_ref());
        let (model, effort) = match req.session {
            Some(_) => (model.cloned(), effort.cloned()),
            None => (self.in_force()).starts_on(req.harness, found, model, effort),
        };
        let fits = self.takes_effort(req, harness, model.as_ref(), effort.as_ref());
        let effort_unchecked = match fits.await {
            // It stands behind every start, so none waits on a harness that doesn't list its models.
            Err(AgentError::Unavailable(_)) if req.effort.is_none() => true,
            Err(AgentError::Invalid(why)) if req.effort.is_none() => {
                let own = format!("[harnesses.{}] in config.toml", req.harness.as_str());
                return Err(AgentError::Invalid(format!(
                    "{why}. The effort is from {own}."
                )));
            }
            fits => !fits?,
        };
        let worktree = self.deps.worktrees.found(asked, &cwd).await;
        let project = self.project(req.project.clone(), by, &cwd).await?;
        // A given prompt is the launch's instructions, so a request with one can't also ask for none.
        debug_assert!(
            given.is_none() || req.instructions.is_none(),
            "a launch given its prompt names no instructions"
        );
        let folder = self.folder_beyond(&project).await?;
        let prompt = match (given, req.instructions) {
            (Some(given), _) => Composed::naming(&given.prompt, folder.as_deref()),
            (None, Some(LaunchInstructions::None)) => Composed::given(self.told_plain().await?),
            (None, None) => {
                Composed::naming(&self.told(BTreeMap::new()).await?.prompt, folder.as_deref())
            }
        };
        Ok(Settled {
            cwd,
            worktree,
            project,
            folder,
            prompt,
            compact_window_tokens: req.compact_window_tokens.or(self.in_force().shorten_at),
            model,
            effort,
            effort_unchecked,
            remote: None,
        })
    }

    /// Launches one agent, as `launch_as` does, its prompt `given` or else what it is told,
    /// answering whether the launch has settled, one this call started has, and one its key
    /// replays may still be starting, and what the write `naming` answers wrote, none for a replay.
    async fn launch_recorded<A, T, E>(
        &self,
        req: &LaunchAgentRequest,
        by: Option<&AgentId>,
        given: Option<Given>,
        naming: impl FnOnce(&StoreWriter<'_>, &str) -> Result<Naming<A>, E> + Send + 'static,
    ) -> Result<Launched<T>, Refusal<E>>
    where
        A: FnOnce(&StoreWriter<'_>, &AgentId) -> Result<T, E>,
        T: Send + 'static,
        E: Send + 'static,
    {
        let asked = Asked::of(req, given.as_ref());
        let key = req.idempotency_key.clone();
        // A retry gets the first answer, whatever has happened to the directory since.
        let (k, a) = (key.clone(), asked.clone());
        if let Some(prior) = self.write(move |w| replayed(w, &k, &a)).await? {
            return Ok(prior.into());
        }
        let by_person = by.is_none() && given.as_ref().is_none_or(|given| given.by_person);
        self.can_report(by_person)?;
        let now = self.in_force();
        let found = launcher_of(&now, req.launcher.as_ref(), req.harness);
        let found = found.map_err(AgentError::Invalid)?;
        let server = ServerId::of(req.harness, req.launcher.clone());
        let harness = self.harness_at(&server)?;
        check_past(harness, &server, req.session.as_ref())?;
        let channel = self.channel(&server)?;
        let settled = self
            .settle_first(req, by, given.as_ref(), found.as_ref(), harness)
            .await?;
        let Settled {
            cwd,
            worktree,
            project,
            folder,
            prompt,
            compact_window_tokens,
            model,
            effort,
            effort_unchecked,
            remote,
        } = settled;
        let agent: AgentId = minted()?;
        let terminal: TerminalId = minted()?;
        // Taken before the agent is recorded, so nothing else settles it while it starts.
        let _turn = self.deps.turns.take(agent.as_str()).await;
        let recording = Recording {
            agent: agent.clone(),
            terminal: terminal.clone(),
            harness: req.harness,
            project,
            cwd: cwd.clone(),
            prompt,
            compact_window_tokens,
            model: model.clone(),
            effort: effort.clone(),
            permission_mode: req.permission_mode,
            launcher: found
                .as_ref()
                .map(|found| Through::of(found, req.launcher_digest.as_deref())),
            by_person,
            cols: req.cols,
            rows: req.rows,
            launched_by: by.cloned(),
            labels: given.map_or_else(BTreeMap::new, |given| given.labels),
            worktree,
            remote: remote.clone(),
        };
        let recorded = self
            .record_launch(&key, asked.clone(), recording, naming)
            .await
            .inspect_err(|_| self.deps.prompts.remove(&agent))?;
        let (mut recorded, wrote) = match recorded {
            Ok(recorded) => recorded,
            Err(prior) => return Ok(prior.into()),
        };
        recorded.answer.effort_unchecked = effort_unchecked && req.effort.is_none();
        let launching = Launching {
            server,
            harness,
            channel,
            agent,
            by_person,
            terminal,
            environment: recorded.environment,
            cwd: recorded.step.as_ref().map_or(cwd, Step::cwd),
            name: recorded.name,
            prompt: recorded.prompt,
            prompt_file: recorded.prompt_file,
            drawn: self.drawn().await?,
            cols: req.cols,
            rows: req.rows,
            compact_window_tokens,
            model,
            effort,
            effort_unchecked: effort_unchecked && req.effort.is_some(),
            permission_mode: req.permission_mode,
            launcher: found.map(|found| found.launcher),
            folder,
            session: req.session.clone(),
            remote,
        };
        let (answer, said) = self
            .settle_start(&key, asked, recorded.answer, launching, recorded.step)
            .await?;
        Ok(Launched {
            answer,
            settled: true,
            wrote: Some(wrote),
            said,
        })
    }

    /// The folder `cwd`'s past sessions on harness `id`, as it lists them. It lists them off the
    /// runtime, as a harness may read many files to.
    async fn listed(
        &self,
        id: HarnessId,
        cwd: &str,
    ) -> Result<Vec<bazhen_harness::PastSession>, AgentError> {
        let harnesses = Arc::clone(&self.deps.harnesses);
        let channel = self.channel(&ServerId::own(id))?.cloned();
        let cwd = cwd.to_owned();
        let runtime = tokio::runtime::Handle::current();
        let listed = self
            .deps
            .tracker
            .spawn_blocking(move || {
                let harness = harnesses.get(id).ok_or_else(|| {
                    LaunchError::Unavailable(format!("this environment cannot run {}", id.as_str()))
                })?;
                let port = channel.as_ref().map(|c| c as &dyn ChannelPort);
                runtime.block_on(harness.past_sessions(&cwd, port))
            })
            .await
            .map_err(|err| {
                AgentError::Internal(format!(
                    "a past sessions list {}",
                    crate::joined::ended(&err)
                ))
            })?;
        listed.map_err(|err| match err {
            LaunchError::Refused(why) => AgentError::HarnessRefused(format!(
                "the folder's past sessions can't be listed: {}",
                failure_detail(&why)
            )),
            LaunchError::Unavailable(why)
            | LaunchError::Unloading(why)
            | LaunchError::Missing(why) => AgentError::Unavailable(format!(
                "the folder's past sessions can't be listed: {}",
                failure_detail(&why)
            )),
        })
    }

    /// That `session` is one of the folder `cwd`'s past sessions on harness `id`.
    async fn listed_past(
        &self,
        id: HarnessId,
        cwd: &str,
        session: &PastSessionId,
    ) -> Result<(), AgentError> {
        let past = self.listed(id, cwd).await?;
        if past.iter().any(|p| p.id == session.as_str()) {
            return Ok(());
        }
        Err(AgentError::NoSession(format!(
            "{} lists no session {} in {cwd}: bazhen agents sessions {} lists those it has",
            id.as_str(),
            session.as_str(),
            id.as_str()
        )))
    }

    /// Up to 50 of the folder `cwd`'s past sessions on `harness`, newest first, each with the agent
    /// not ended that holds it, if one does.
    pub(crate) async fn past_sessions(
        &self,
        id: HarnessId,
        cwd: &str,
    ) -> Result<Vec<PastSession>, AgentError> {
        if self.deps.harnesses.get(id).is_none() {
            return Err(AgentError::Unsupported(format!(
                "this environment cannot run {}",
                id.as_str()
            )));
        }
        let cwd = resolve_directory(cwd, &self.deps.home)?;
        let past = self.listed(id, &cwd).await?;
        let (store, kind) = (self.deps.store.clone(), id.session_kind());
        let ids: Vec<String> = past.iter().map(|p| p.id.clone()).collect();
        let holders = self
            .deps
            .tracker
            .spawn_blocking(move || -> Result<Vec<Option<String>>, AgentError> {
                let reader = store.reader()?;
                let reads = reader.reads();
                ids.iter()
                    .map(|id| Ok(reads.holders_of(kind, id)?.into_iter().next()))
                    .collect()
            })
            .await
            .map_err(|err| {
                AgentError::Internal(format!(
                    "a past sessions read {}",
                    crate::joined::ended(&err)
                ))
            })??;
        Ok(past
            .into_iter()
            .zip(holders)
            .filter_map(|(p, held)| {
                Some(PastSession {
                    id: PastSessionId::parse(&p.id)?,
                    title: p.title,
                    updated_at: p.updated_at,
                    held_by: held.as_deref().and_then(AgentId::parse),
                })
            })
            .collect())
    }

    /// The models `id` offers now, asked of it through `run` or its server.
    pub(crate) async fn models(
        &self,
        id: HarnessId,
        run: &dyn bazhen_harness::RunPort,
    ) -> Result<Vec<HarnessModel>, AgentError> {
        let harness = self.deps.harnesses.get(id).ok_or_else(|| {
            AgentError::Unsupported(format!("this environment cannot run {}", id.as_str()))
        })?;
        let channel = self.channel(&ServerId::own(id))?.cloned();
        let port = channel.as_ref().map(|c| c as &dyn ChannelPort);
        let within = harness.models_within();
        let listed = tokio::time::timeout(within, harness.models(port, run))
            .await
            .map_err(|_| {
                let installing = channel.as_ref().and_then(Channel::installing);
                AgentError::Unavailable(match installing {
                    Some(StartDetail { doing, .. }) => format!(
                        "{} is {doing}, which it does once: ask for its models again when that is \
                         done",
                        id.as_str()
                    ),
                    None => format!(
                        "{} didn't list its models in {} seconds",
                        id.as_str(),
                        within.as_secs()
                    ),
                })
            })?;
        let models = listed
            .map_err(|err| AgentError::Unavailable(failure_detail(&err.to_string()).clone()))?;
        Ok(models
            .into_iter()
            .map(|m| HarnessModel {
                id: m.id,
                name: m.name,
                description: m.description,
                efforts: m.efforts,
            })
            .collect())
    }

    /// Refuses a launch while there is no hook client for its agent to report through, and says why
    /// to the person who asks for it, or else to an agent.
    fn can_report(&self, by_person: bool) -> Result<(), AgentError> {
        self.deps.no_hook.as_ref().map_or(Ok(()), |none| {
            Err(AgentError::Unavailable(none.told(reader(by_person))))
        })
    }

    /// Refuses an `effort` that `harness` doesn't list for `model`, or for any where that is none
    /// or one the harness doesn't list, such as another name of one it does. Harnesses
    /// take a wrong word without one of their own, and go on as if none were given.
    ///
    /// False when the harness's server, which lists them, is still starting after the time a list
    /// may take, as one that is installed first can be for minutes: the launch goes on, to show
    /// that, and the effort is checked once the server is up.
    ///
    /// A launcher's models aren't the harness's own, and asking for them would run the user's
    /// command, which may want a sign-in, so its effort goes to the harness as it is.
    async fn takes_effort(
        &self,
        req: &LaunchAgentRequest,
        harness: &dyn Harness,
        model: Option<&ModelName>,
        effort: Option<&Effort>,
    ) -> Result<bool, AgentError> {
        let (Some(effort), None) = (effort, &req.launcher) else {
            return Ok(true);
        };
        if model.is_none() {
            harness.lone_effort().map_err(AgentError::Invalid)?;
        }
        let not_started = |why: &str| {
            AgentError::Unavailable(format!(
                "no agent was started, as its effort can't be checked: {why}"
            ))
        };
        if let Some(channel) = self.channel(&ServerId::own(req.harness))? {
            let up = tokio::time::timeout(harness.models_within(), channel.connect_to_launch());
            match up.await {
                Ok(up) => up.map_err(|err| not_started(&failure_detail(&err.message)))?,
                Err(_) => return Ok(false),
            }
        }
        let fits = self.fits(req.harness, model, effort).await;
        fits.map_err(|err| match err {
            AgentError::Unavailable(why) => not_started(&why),
            other => other,
        })?;
        Ok(true)
    }

    /// Refuses an `effort` that `harness`, asked now, doesn't list for `model`.
    async fn fits(
        &self,
        harness: HarnessId,
        model: Option<&ModelName>,
        effort: &Effort,
    ) -> Result<(), AgentError> {
        let models = self.models(harness, self.deps.run.as_ref()).await?;
        effort_fits(harness, model, effort, &models).map_err(AgentError::Invalid)
    }

    /// Why nothing can be started for `launching`, for a person: its harness's program is missing, or
    /// takes no such effort.
    async fn startable(&self, launching: &Launching<'_>) -> Result<(), StartFailed> {
        self.installed(&launching.server)
            .map_err(StartFailed::Unfound)?;
        let fits = self.takes_effort_late(launching).await;
        fits.map_err(StartFailed::Refused)
    }

    /// Checks the effort of a launch whose harness's server took too long to start for
    /// [`Self::takes_effort`], once that is up: why the agent can't start at it, for a person.
    async fn takes_effort_late(&self, launching: &Launching<'_>) -> Result<(), String> {
        let (true, Some(effort)) = (launching.effort_unchecked, &launching.effort) else {
            return Ok(());
        };
        if let Some(channel) = launching.channel {
            let up = channel.connect_to_launch().await;
            up.map_err(|err| Failed::Harness(err.into()).why())?;
        }
        let (harness, model) = (launching.server.harness, launching.model.as_ref());
        let fits = self.fits(harness, model, effort).await;
        fits.map_err(|err| match err {
            AgentError::Invalid(why) => why,
            other => format!("its effort can't be checked: {other}"),
        })
    }

    /// Has the folder `launching` starts in there, as `step` says, and tells the agent what there is
    /// to say of it, answering that too.
    async fn prepared(
        &self,
        launching: &mut Launching<'_>,
        step: Option<Step>,
    ) -> Result<Option<String>, StartFailed> {
        let Some(step) = step else {
            return Ok(None);
        };
        let agent = launching.agent.clone();
        self.note_preparing(&agent, Preparing::Making);
        let said = self.deps.worktrees.take(step).await;
        self.note_preparing(&agent, Preparing::ThereSince(Instant::now()));
        let said = said.map_err(StartFailed::Refused)?;
        let prompt = launching.prompt.prompt.clone();
        let prompt = prompt.with(WORKTREE, &format!("\n\n{said}"));
        let prompt = Composed::given(prompt.trimmed_start());
        let (id, given) = (agent.clone(), prompt.clone());
        let kept = self
            .write(move |w| Ok(w.replace_prompt(id.as_str(), &given.prompt, &given.hash)?))
            .await;
        launching.prompt_file = kept
            .and_then(|()| self.file_prompt(&agent, &prompt))
            .map_err(|err| StartFailed::Refused(err.to_string()))?;
        launching.prompt = prompt;
        Ok(Some(said))
    }

    fn note_preparing(&self, agent: &AgentId, how_far: Preparing) {
        if let Ok(mut preparing) = self.preparing.lock() {
            preparing.insert(agent.clone(), how_far);
        }
    }

    /// How far the worktree is that `agent` is started in: none for an agent that starts in no
    /// worktree, or whose start has settled.
    pub(crate) fn preparing(&self, agent: &str) -> Option<Preparing> {
        let preparing = self.preparing.lock().ok()?;
        let (_, how_far) = preparing.iter().find(|(id, _)| id.as_str() == agent)?;
        Some(*how_far)
    }

    /// Starts what `launched` recorded, once the folder `step` names is there, and records how it
    /// went, answering the key with it, and what there is to say of that folder. A failure is
    /// answered in words for a person or for an agent, as `launching` says, and kept in an agent's.
    async fn settle_start(
        &self,
        key: &str,
        asked: Asked,
        launched: LaunchAgentResponse,
        mut launching: Launching<'_>,
        step: Option<Step>,
    ) -> Result<(LaunchAgentResponse, Option<String>), AgentError> {
        let agent = launching.agent.clone();
        let name = launching.name.clone();
        let (by_person, channel) = (launching.by_person, launching.channel);
        let prepared = self.prepared(&mut launching, step).await;
        let (started, said) = match prepared {
            Ok(said) => {
                let started = match self.startable(&launching).await {
                    Ok(()) => self.start(launching).await,
                    Err(failed) => Err(failed),
                };
                (started, said)
            }
            Err(err) => (Err(err), None),
        };
        if let Ok(mut preparing) = self.preparing.lock() {
            preparing.remove(&agent);
        }
        match started {
            Ok(started) => {
                let running = self.running(key, asked, launched, &name, started).await;
                let answer = self.keep_connected(channel, running)?;
                Ok((answer, said))
            }
            Err(StartFailed::Unknown(cause)) => {
                let detail = failure_detail(&cause);
                tracing::warn!("bazhen: agent {agent}'s launch may have started it: {detail}");
                Err(from_runtime(
                    agent.as_str(),
                    Doing::Start,
                    TerminalError::Unknown(cause),
                ))
            }
            Err(failed) => {
                let detail = failure_detail(&failed.told(false));
                tracing::error!("bazhen: agent {agent} failed to launch: {detail}");
                self.deps.prompts.remove(&agent);
                self.failed(key, asked, launched, &detail).await?;
                Err(AgentError::LaunchFailed {
                    agent: agent.as_str().to_owned(),
                    why: failure_detail(&failed.told(by_person)),
                })
            }
        }
    }

    /// Records the launch, its name chosen and the budget's slot taken, and the key's answer, in
    /// one transaction: a repeat sees exactly what has been done so far, and two launches can't
    /// take one name. A launch the key already answered, meanwhile, is that answer.
    ///
    /// `naming`, told the project, runs in that transaction before the agent is recorded, and the
    /// write it answers after, so what a name is made from is written with the launch. A refusal
    /// of either records nothing. The launch's event is the system's, as the human's is, whoever
    /// asked for it.
    async fn record_launch<A, T, E>(
        &self,
        key: &str,
        asked: Asked,
        launch: Recording,
        naming: impl FnOnce(&StoreWriter<'_>, &str) -> Result<Naming<A>, E> + Send + 'static,
    ) -> Result<Result<(Recorded, T), Replayed>, Refusal<E>>
    where
        A: FnOnce(&StoreWriter<'_>, &AgentId) -> Result<T, E>,
        T: Send + 'static,
        E: Send + 'static,
    {
        let budget = Arc::clone(&self.deps.budget);
        let prompts = self.deps.prompts.clone();
        let key = key.to_owned();
        let job =
            move |w: &StoreWriter<'_>| -> Result<Result<(Recorded, T), Replayed>, Refusal<E>> {
                let agent = launch.agent.clone();
                let labels = launch.labels.clone();
                let wordless =
                    asked.instructions == Some(LaunchInstructions::None) || launch.remote.is_some();
                let (recorded, also) =
                    match record(w, &key, asked, launch, &budget, &prompts, naming)? {
                        Ok(recorded) => recorded,
                        Err(prior) => return Ok(Err(prior)),
                    };
                w.give_prompt(agent.as_str(), recorded.prompt.prompt.clone())
                    .map_err(AgentError::from)?;
                if wordless {
                    w.told_no_words(agent.as_str()).map_err(AgentError::from)?;
                }
                w.label_launched(agent.as_str(), &labels)
                    .map_err(|err| match err {
                        LabelRefused::TooLong => AgentError::Invalid(err.to_string()),
                        LabelRefused::Sqlite(err) => err.into(),
                    })?;
                let wrote = also(w, &agent).map_err(Refusal::Also)?;
                Ok(Ok((recorded, wrote)))
            };
        self.deps
            .store
            .run(move |store| store.write(job))
            .await
            .map_err(AgentError::from)?
    }
}

/// A launch as it was recorded.
struct Recorded {
    /// The key's answer.
    answer: LaunchAgentResponse,
    name: String,
    environment: EnvironmentId,
    /// What is left to do for its folder.
    step: Option<Step>,
    /// What its agent is told, its name filled in.
    prompt: Composed,
    /// The file that is in, for its harness to read.
    prompt_file: String,
}

/// Writes `agent`'s prompt to its file among `prompts`: the file's path.
fn filed(prompts: &Prompts, agent: &AgentId, prompt: &Composed) -> Result<String, AgentError> {
    let file = prompts.write(agent, prompt.prompt.text()).map_err(|err| {
        AgentError::Internal(format!("agent {agent}'s prompt can't be written: {err}"))
    })?;
    Ok(file.to_string_lossy().into_owned())
}

/// How far the worktree is that an agent is started in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Preparing {
    Making,
    /// It is there, and the agent's harness starts.
    ThereSince(Instant),
}

/// What a launch answers.
pub(crate) struct Launched<T> {
    pub(crate) answer: LaunchAgentResponse,
    /// Whether its start has settled: one this call made has, one its key replays may not have.
    pub(crate) settled: bool,
    /// What the write its caller added wrote, none for a replay.
    pub(crate) wrote: Option<T>,
    /// What there is to say of the agent's folder, none for a replay.
    pub(crate) said: Option<String>,
}

impl<T> From<Replayed> for Launched<T> {
    fn from(prior: Replayed) -> Self {
        Self {
            answer: prior.response,
            settled: prior.settled,
            wrote: None,
            said: None,
        }
    }
}

/// `also` as the write a launch adds, its agent named as its request says.
pub(crate) fn unnamed<A, E>(
    also: A,
) -> impl FnOnce(&StoreWriter<'_>, &str) -> Result<Naming<A>, E> {
    |_, _| {
        Ok(Naming {
            name: None,
            worktree: false,
            also,
        })
    }
}

/// Why a launch was refused: the core's reason, or what the write its caller added refused.
#[derive(Debug)]
pub(crate) enum Refusal<E> {
    Agent(AgentError),
    Also(E),
}

impl<E> From<AgentError> for Refusal<E> {
    fn from(err: AgentError) -> Self {
        Self::Agent(err)
    }
}

impl<E> From<rusqlite::Error> for Refusal<E> {
    fn from(err: rusqlite::Error) -> Self {
        Self::Agent(err.into())
    }
}

/// Records the launch, its name chosen and the budget's slot taken, and the key's answer, in
/// `w`'s transaction, as `record_launch` describes, answering the write `naming` left to run.
fn record<A, E>(
    w: &StoreWriter<'_>,
    key: &str,
    asked: Asked,
    launch: Recording,
    budget: &Budget,
    prompts: &Prompts,
    naming: impl FnOnce(&StoreWriter<'_>, &str) -> Result<Naming<A>, E>,
) -> Result<Result<(Recorded, A), Replayed>, Refusal<E>> {
    // Under the same transaction as the record, so two launches with one key make one.
    if let Some(prior) = replayed(w, key, &asked)? {
        return Ok(Err(prior));
    }
    let reads = w.reads();
    check_recorded(reads, &launch)?;
    let (launcher, launcher_digest) = launch
        .launcher
        .map(|through| (through.name, through.digest))
        .unzip();
    let Naming {
        name: named,
        worktree: new,
        also,
    } = naming(w, &launch.project).map_err(Refusal::Also)?;
    let named = named.map(|name| name.as_str().to_owned());
    let (name, name_ordinal) = match named.as_ref().or(asked.name.as_ref()) {
        None => {
            let at = launch.remote.as_ref().map(|work| &work.folder);
            let at = at.unwrap_or(&launch.cwd);
            let (name, ordinal) = reads.next_default_name(&launch.project, at)?;
            (name, Some(ordinal))
        }
        Some(name) if reads.live_agent_named(name)?.is_some() => {
            return Err(AgentError::NameTaken(name.clone()).into());
        }
        Some(name) => (name.clone(), None),
    };
    let prompt = launch.prompt.named(&name);
    let step = match launch.worktree {
        Some(found) => found.choose(reads, named.as_deref(), new)?,
        None => None,
    };
    budget
        .admit(Counts {
            open: reads.open_terminals()?,
            starting: reads.starting_terminals()?,
        })
        .map_err(AgentError::from)?;
    let environment = w.local_environment().map_err(AgentError::from)?;
    let id = w
        .append(&NewEvent::Agent {
            agent: launch.agent.clone(),
            actor: "system".to_owned(),
            change: AgentChange::Launched(AgentLaunched {
                environment_id: environment.clone(),
                harness: launch.harness,
                project: launch.project,
                cwd: step.as_ref().map_or(launch.cwd, Step::cwd),
                terminal_id: Some(launch.terminal.clone()),
                launched_by: launch.launched_by.clone(),
                name: Some(name.clone()),
                name_ordinal,
                runtime: Some(RUNTIME.to_owned()),
                prompt_hash: Some(prompt.hash.clone()),
                compact_window_tokens: launch.compact_window_tokens,
                model: launch.model.clone(),
                effort: launch.effort.clone(),
                permission_mode: launch.permission_mode,
                launcher,
                launcher_digest: launcher_digest.filter(|_| launch.by_person),
                remote: launch.remote.map(Box::new),
            }),
        })
        .map_err(AgentError::from)?;
    w.note_terminal_size(launch.terminal.as_str(), launch.cols, launch.rows)?;
    let response = LaunchAgentResponse {
        agent_id: launch.agent,
        terminal_id: Some(launch.terminal),
        event_ids: vec![id],
        model: launch.model,
        effort: launch.effort,
        effort_unchecked: false,
    };
    w.remember(
        key,
        &LaunchRecord {
            request: asked,
            response: response.clone(),
            failed: false,
        },
    )
    .map_err(AgentError::from)?;
    // Within the record's transaction, so a write that fails records nothing.
    let prompt_file = filed(prompts, &response.agent_id, &prompt)?;
    let recorded = Recorded {
        answer: response,
        name,
        environment,
        step,
        prompt,
        prompt_file,
    };
    Ok(Ok((recorded, also)))
}

impl Agents {
    /// Starts the agent's harness in its terminal, with a token of this start's own, which is
    /// kept if it starts and abandoned if not. A token that can't be written fails the launch as
    /// the runtime refusing it would. The error is the failure's own text.
    async fn start(&self, launching: Launching<'_>) -> Result<Started, StartFailed> {
        let Launching {
            server,
            harness,
            channel,
            agent,
            by_person: _,
            terminal,
            environment,
            cwd,
            name,
            prompt,
            prompt_file,
            drawn,
            cols,
            rows,
            compact_window_tokens,
            model,
            effort,
            effort_unchecked: _,
            permission_mode,
            launcher,
            folder,
            session: past,
            remote,
        } = launching;
        let token = self.deps.tokens.mint(&agent).await;
        let token = token.map_err(|err| StartFailed::Refused(err.to_string()))?;
        let (instructions, instructions_file) = prompt.handed(prompt_file);
        let request = LaunchRequest {
            cwd: cwd.clone(),
            theme: Some(drawn.look),
            instructions,
            instructions_file,
            // Its first start: there is no prompt before it to differ from.
            instructions_changed: false,
            name: (!name.is_empty()).then_some(name),
            compact_window_tokens: compact_window_tokens.map(u64::from),
            model,
            effort,
            permission_mode,
            agent: Some(agent.clone()),
            launcher,
            folder,
            remote,
        };
        let given = match spec_of(harness, &request, past.as_ref(), channel).await {
            Ok(spec) => spec,
            Err(err) => {
                token.abandoned().await;
                return Err(StartFailed::from(err));
            }
        };
        let external_ref = given.session.map(|session| bound_in(environment, session));
        let harness_session = match external_ref.as_ref().map(session_tag).transpose() {
            Ok(tag) => tag,
            Err(err) => {
                token.abandoned().await;
                self.unused(&server, external_ref);
                return Err(StartFailed::Refused(err.to_string()));
            }
        };
        let (argv, env) = self.process_of(&agent, &token.file, given.argv, given.env);
        let spec = NewTerminal {
            terminal_id: terminal.clone(),
            kind: Kind::Agent {
                agent_id: agent,
                harness_session,
            },
            argv,
            cwd,
            env,
            theme: given.theme,
            colours: drawn.colours,
            cols,
            rows,
            generation: 0,
        };
        match self.deps.terminals.create(spec).await {
            Ok(locator) => {
                token.kept().await;
                Ok(Started {
                    locator,
                    external_ref,
                    theme: given.theme,
                    model: given.model,
                })
            }
            Err(err) => {
                self.refused(terminal);
                // A holder that may run started with the token's file, which it may still read.
                if matches!(err, TerminalError::Unknown(_)) {
                    return Err(StartFailed::Unknown(err.to_string()));
                }
                token.abandoned().await;
                self.unused(&server, external_ref);
                Err(StartFailed::Refused(Failed::Terminal(err).why()))
            }
        }
    }

    /// What the agents' hooks keep between requests: a closed agent's waiter is answered there,
    /// and whether mail reaches an agent is read there.
    pub(crate) fn hooks(&self) -> &Arc<crate::hooks::Hooks> {
        &self.deps.hooks
    }

    /// Lets go of `session`, which `server` gave a start that failed.
    fn unused(&self, server: &ServerId, session: Option<ExternalRef>) {
        if let Some(session) = session {
            self.deps.hooks.releases.unused(server, session.id);
        }
    }

    /// Notes that the create of `terminal` returned refused, now.
    fn refused(&self, terminal: TerminalId) {
        self.refused
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(terminal, std::time::Instant::now());
    }

    /// Whether nothing answers for `terminal`, whose start recorded nothing to prove it gone by,
    /// and nothing will, by the runtime's rule from a moment after which nothing could start it:
    /// when its create returned refused, or else when this daemon started, for one a daemon
    /// before it asked for. Once proved, that moment is forgotten, never needed again.
    async fn unstarted(&self, terminal: &TerminalId) -> bool {
        let refused = || {
            self.refused
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
        };
        let since = refused().get(terminal).copied().unwrap_or(self.started);
        let unstarted = self.deps.terminals.unstarted(terminal, since).await;
        if unstarted {
            refused().remove(terminal);
        }
        unstarted
    }

    /// The argv and variables an agent's process starts with, each start: its harness's, with
    /// the daemon's own for it, through the login shell where one is set.
    fn process_of(
        &self,
        agent: &AgentId,
        token_file: &Path,
        argv: Vec<String>,
        env: Vec<(String, String)>,
    ) -> (Vec<String>, BTreeMap<String, String>) {
        let mut vars: BTreeMap<String, String> = env.into_iter().collect();
        vars.insert("BAZHEN_AGENT_ID".to_owned(), agent.as_str().to_owned());
        // Not named for its token: Codex's default shell environment policy strips every
        // variable whose name holds KEY, SECRET or TOKEN from the commands an agent runs.
        vars.insert(
            "BAZHEN_AGENT_AUTH_FILE".to_owned(),
            token_file.to_string_lossy().into_owned(),
        );
        vars.insert("BAZHEN_SOCKET".to_owned(), self.deps.socket.clone());
        let argv = match &self.deps.login_shell {
            Some(shell) => login_argv(shell, argv),
            None => argv,
        };
        (argv, vars)
    }

    /// Records the agent running on its terminal, and the key's answer with it.
    async fn running(
        &self,
        key: &str,
        asked: Asked,
        launched: LaunchAgentResponse,
        name: &str,
        started: Started,
    ) -> Result<LaunchAgentResponse, AgentError> {
        let change = AgentChange::Running(AgentRunning {
            external_ref: started.external_ref,
            runtime_ref: Some(RuntimeRefPayload {
                runtime: RUNTIME.to_owned(),
                locator: started.locator,
            }),
            theme: started.theme,
            // What its harness was started as, which a rename doesn't reach.
            harness_name: (!name.is_empty()).then(|| name.to_owned()),
        });
        self.settle(key, asked, launched, change, Ok(started.model))
            .await
    }

    /// Records the launch failed, saying why, and the key's answer with it, running each layer's
    /// hook on an agent's end in the same write.
    async fn failed(
        &self,
        key: &str,
        asked: Asked,
        launched: LaunchAgentResponse,
        detail: &str,
    ) -> Result<LaunchAgentResponse, AgentError> {
        let change = AgentChange::Failed(AgentFailed {
            reason: AgentFailedReason::LaunchRejected,
            detail: Some(detail.to_owned()),
        });
        self.settle(key, asked, launched, change, Err(LaunchFailed))
            .await
    }

    /// Records how the launch ended, and the key's answer with it: started, on the model its
    /// harness said, where it said one, or failed.
    async fn settle(
        &self,
        key: &str,
        asked: Asked,
        launched: LaunchAgentResponse,
        change: AgentChange,
        started: Result<Option<ModelInUse>, LaunchFailed>,
    ) -> Result<LaunchAgentResponse, AgentError> {
        let key = key.to_owned();
        let closing = self.closing();
        let failed = started.is_err();
        let (response, mail) = self
            .write(move |w| {
                let id = w.append(&NewEvent::Agent {
                    agent: launched.agent_id.clone(),
                    actor: "system".to_owned(),
                    change,
                })?;
                if let Ok(Some(model)) = started {
                    limits::runs_on(w, &launched.agent_id, model)?;
                }
                let mut response = launched;
                response.event_ids.push(id);
                // An agent that failed to start has ended, as one closed has.
                let ended = failed
                    .then(|| lifecycle::ended(w, &closing, &response.agent_id, id))
                    .transpose()?;
                let mail = ended.map(|ended| {
                    response.event_ids.extend(ended.ids);
                    ended.mail
                });
                w.remember(
                    &key,
                    &LaunchRecord {
                        request: asked,
                        response: response.clone(),
                        failed,
                    },
                )?;
                Ok((response, mail))
            })
            .await?;
        // Its hooks' mail is handed now the write has committed.
        drop(mail);
        Ok(response)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use crate::launchers::Launchers;
    use std::os::unix::fs::PermissionsExt as _;
    use std::path::PathBuf;
    use std::sync::Mutex as StdMutex;

    use bazhen_harness::{Delivery, LaunchError};
    use bazhen_protocol::agents::{HarnessDefaults, LauncherStarted};
    use bazhen_protocol::names::AgentName;

    use super::*;
    use crate::budget::{Machine, roomy};
    use crate::terminals::fake::Fake;
    use crate::testing::fake::Acts as _;
    use crate::testing::stub_harness::{
        STUB_ARGV, STUB_FORKED, STUB_SESSION, StubHarness, codex_through_for_test,
        production_for_test, pull, stub_models,
    };
    use crate::testing::{TempDir, runtime};

    /// Agents on a fake runtime, over a store of their own, whose user's home holds `repo`.
    pub(crate) struct Fixture {
        pub(crate) agents: Arc<Agents>,
        fake: Fake,
        pub(crate) store: Writer,
        pub(crate) home: String,
        run: PathBuf,
        /// What the agents hand over for delivery.
        handed: StdMutex<tokio::sync::mpsc::UnboundedReceiver<crate::mail::Queued>>,
        _dir: TempDir,
        thread: Option<crate::writer::Thread>,
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            if let Some(thread) = self.thread.take() {
                thread.finish();
            }
        }
    }

    pub(crate) struct Setup {
        pub(crate) harnesses: Harnesses,
        pub(crate) launchers: Launchers,
        pub(crate) no_hook: Option<NoHook>,
        pub(crate) max: u64,
        pub(crate) login_shell: Option<String>,
        pub(crate) shorten_at: Option<u32>,
        /// The layers its store opens with.
        pub(crate) layers: &'static [bazhen_store::Segment],
        /// The layers whose hooks run as an agent closes, each among `layers`.
        pub(crate) closing: &'static [crate::layer::Layer],
        /// What an agent launched with no prompt of its own is told.
        pub(crate) told: crate::promised::Told,
        /// The folder each agent may use beyond its own.
        pub(crate) folders: bazhen_folders::Folders,
        /// The layer that says which project each agent starts in, among `layers`.
        pub(crate) placing: &'static [crate::layer::Layer],
        /// The layer that says what an agent started again is told besides, among `layers`.
        pub(crate) telling: &'static [crate::layer::Layer],
        /// What makes its agents' worktrees, in place of the git of its home.
        pub(crate) worktrees: Option<Worktrees>,
        /// Leaves a database at its store's path before the store opens.
        pub(crate) stored: fn(&std::path::Path),
    }

    impl Default for Setup {
        fn default() -> Self {
            Self {
                harnesses: StubHarness::new(pull()).served_as(HarnessId::ClaudeCode),
                launchers: Launchers::default(),
                no_hook: None,
                max: 100,
                login_shell: None,
                shorten_at: None,
                layers: &[],
                closing: &[],
                told: crate::testing::told(),
                folders: bazhen_folders::Folders::default(),
                placing: &[],
                telling: &[],
                worktrees: None,
                stored: |_| {},
            }
        }
    }

    pub(crate) fn setup_with(setup: Setup) -> Fixture {
        let dir = TempDir::new("agents");
        let path = dir.path().join("bazhen.db");
        (setup.stored)(&path);
        let opened = bazhen_store::Store::open_layered(&path, setup.layers).unwrap();
        let (store, thread) = crate::writer::start(opened, &path).unwrap();
        let home = dir.path().join("home");
        std::fs::create_dir_all(home.join("repo")).unwrap();
        let home = home.to_string_lossy().into_owned();
        let run = dir.path().join("run");
        let fake = Fake::default();
        let budget = Budget::new(
            setup.max,
            Arc::new(Machine(StdMutex::new(roomy()))),
            Box::new(|_| {}),
        );
        let uid = rustix::process::getuid().as_raw();
        let hooks = Arc::new(crate::hooks::Hooks::default());
        let (handing, handed) = tokio::sync::mpsc::unbounded_channel();
        let agents = Agents::new(AgentsDeps {
            store: store.clone(),
            terminals: Arc::new(fake.clone()),
            budget: Arc::new(budget),
            home: home.clone(),
            socket: "/run/b.sock".to_owned(),
            tracker: TaskTracker::new(),
            told: setup.told,
            also_told: crate::layer::also_told(&store, setup.telling).unwrap(),
            folders: setup.folders,
            places: crate::layer::places(&store, setup.placing).unwrap(),
            harnesses: Arc::new(setup.harnesses),
            run: Arc::new(crate::commands::Commands::new(crate::env::Env::default())),
            worktrees: setup
                .worktrees
                .unwrap_or_else(|| Worktrees::for_test(&home)),
            live: Live::new(InForce {
                launchers: setup.launchers,
                shorten_at: setup.shorten_at,
                ..InForce::default()
            }),
            no_hook: setup.no_hook,
            tokens: AgentTokens::new(run.join("agents"), uid, store.clone()),
            prompts: prompts::daemon_prompts(&run, uid),
            login_shell: setup.login_shell,
            turns: Arc::default(),
            hooks: Arc::clone(&hooks),
            handing,
            on_close: crate::layer::on_closes(&store, setup.closing).unwrap(),
        });
        Fixture {
            agents: Arc::new(agents),
            fake,
            store,
            home,
            run,
            handed: StdMutex::new(handed),
            _dir: dir,
            thread: Some(thread),
        }
    }

    fn setup() -> Fixture {
        setup_with(Setup::default())
    }

    /// The launch `req` asks for, in a worktree of the agent's own, named LK-1.
    pub(crate) async fn launched_in_worktree(
        agents: &Arc<Agents>,
        req: &LaunchAgentRequest,
    ) -> Result<LaunchAgentResponse, AgentError> {
        let given = Given {
            prompt: "Keep the notes short.".into(),
            labels: BTreeMap::new(),
            by_person: true,
            worktree: Worktree::Own { from: None },
        };
        let naming = |_: &bazhen_store::Writer<'_>, _: &str| {
            Ok(Naming {
                name: AgentName::parse("LK-1").ok(),
                worktree: true,
                also: |_: &bazhen_store::Writer<'_>, _: &AgentId| Ok::<(), Infallible>(()),
            })
        };
        match agents.launch_given(req, given, None, naming).await {
            Ok(launched) => Ok(launched.answer),
            Err(Refusal::Agent(err)) => Err(err),
            Err(Refusal::Also(never)) => match never {},
        }
    }

    /// Until `agents` makes the worktree of an agent it launches, which it answers.
    pub(crate) async fn making_a_worktree(agents: &Agents) -> AgentId {
        loop {
            let making = agents.preparing.lock().unwrap().keys().next().cloned();
            if let Some(agent) = making {
                return agent;
            }
            tokio::task::yield_now().await;
        }
    }

    /// The stub `setup` serves, with what it was asked.
    pub(crate) fn stubbed(stub: &StubHarness) -> Fixture {
        setup_with(Setup {
            harnesses: stub.served_as(HarnessId::ClaudeCode),
            ..Setup::default()
        })
    }

    pub(crate) fn request(key: &str) -> LaunchAgentRequest {
        LaunchAgentRequest {
            idempotency_key: key.to_owned(),
            harness: HarnessId::ClaudeCode,
            cwd: "~/repo".to_owned(),
            project: None,
            cols: None,
            rows: None,
            name: None,
            compact_window_tokens: None,
            model: None,
            effort: None,
            permission_mode: None,
            session: None,
            instructions: None,
            launcher: None,
            launcher_digest: None,

            remote: None,
        }
    }

    fn named(key: &str, name: &str) -> LaunchAgentRequest {
        LaunchAgentRequest {
            name: Some(AgentName::parse(name).unwrap()),
            ..request(key)
        }
    }

    impl Fixture {
        pub(crate) async fn launch(
            &self,
            req: LaunchAgentRequest,
        ) -> Result<LaunchAgentResponse, AgentError> {
            self.agents.launch(&req).await
        }

        /// An agent `by` launched, or the human for none.
        pub(crate) fn launched_by(&self, by: Option<&AgentId>, key: &str) -> AgentId {
            runtime()
                .block_on(self.agents.launch_as(&request(key), by))
                .unwrap()
                .agent_id
        }

        /// The token of an agent started once.
        pub(crate) fn token_of(&self, agent: &AgentId) -> String {
            let files = self.token_files();
            let file = files
                .iter()
                .find(|file| file.starts_with(agent.as_str()))
                .unwrap();
            std::fs::read_to_string(self.run.join("agents").join(file)).unwrap()
        }

        /// Has what starts from now on look as `look`.
        pub(crate) fn looks(&self, look: TuiTheme) {
            let looks = self
                .store
                .run(move |store| store.write(|w| Ok::<_, AppendError>(w.use_page_look(look)?)));
            runtime().block_on(looks).unwrap().unwrap();
        }

        /// The agent's current terminal.
        pub(crate) fn terminal_of(&self, agent: &str) -> String {
            self.store
                .reader()
                .unwrap()
                .reads()
                .agent_terminal(agent)
                .unwrap()
                .and_then(|found| found.terminal_id)
                .unwrap()
                .as_str()
                .to_owned()
        }

        /// Shells on the agents' own runtime, store, budget and turns, as serve.rs builds them.
        pub(crate) fn shells(&self) -> Arc<crate::shells::Shells> {
            Arc::new(crate::shells::Shells::new(crate::shells::ShellsDeps {
                reports_waiting: crate::accept::SOCKET_MAX,
                turns: Arc::clone(&self.agents.deps.turns),
                store: self.store.clone(),
                terminals: Arc::new(self.fake.clone()),
                budget: Arc::clone(&self.agents.deps.budget),
                home: self.home.clone(),
                shell: "/bin/zsh".to_owned(),
                socket: "/run/b.sock".to_owned(),
                tracker: TaskTracker::new(),
                stop: tokio_util::sync::CancellationToken::new(),
                integration: None,
            }))
        }

        /// Agents over the same store, runtime, token files and hooks, as a daemon started again
        /// builds them: no command's turn held, and nothing a start remembered.
        pub(crate) fn restarted(&self) -> Arc<Agents> {
            self.agents.restarted(self.agents.deps.no_hook.is_none())
        }

        /// The fake runtime the agents run on.
        pub(crate) fn fake(&self) -> &Fake {
            &self.fake
        }

        /// The token files the agents' starts left.
        pub(crate) fn token_files(&self) -> Vec<String> {
            self.files_in("agents")
        }

        /// The prompt files the agents' starts left.
        pub(crate) fn prompt_files(&self) -> Vec<String> {
            self.files_in("prompts")
        }

        fn files_in(&self, dir: &str) -> Vec<String> {
            std::fs::read_dir(self.run.join(dir)).map_or_else(
                |_| Vec::new(),
                |dir| {
                    dir.map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                        .collect()
                },
            )
        }

        /// The signals the runtime was asked to send, in order.
        pub(crate) fn fake_signalled(&self) -> Vec<(String, bazhen_protocol::agents::Signal)> {
            let mut signalled = Vec::new();
            self.fake
                .set(|state| signalled.clone_from(&state.signalled));
            signalled
        }

        /// The terminal's process ends, told to no one.
        pub(crate) fn fake_exit_unseen(&self, terminal: &str) {
            self.fake.exit_unseen(terminal);
        }

        /// Each event recorded, as its type and payload, oldest first.
        fn events(&self) -> Vec<(String, serde_json::Value)> {
            let reader = self.store.reader().unwrap();
            let events = reader.reads().events(0, 1000).unwrap();
            events
                .into_iter()
                .map(|e| (e.kind, serde_json::from_str(&e.payload).unwrap()))
                .collect()
        }

        pub(crate) fn types(&self) -> Vec<String> {
            self.events().into_iter().map(|(kind, _)| kind).collect()
        }

        /// The agents the mail handed over since the last call is for, in the order handed.
        pub(crate) fn handed(&self) -> Vec<AgentId> {
            let mut handed = self.handed.lock().unwrap();
            std::iter::from_fn(|| handed.try_recv().ok())
                .map(|queued| queued.agent)
                .collect()
        }

        /// The payload of the last event of `kind`.
        pub(crate) fn last(&self, kind: &str) -> serde_json::Value {
            self.last_of(kind).unwrap()
        }

        /// The payload of the last event of `kind`, where one was recorded.
        pub(crate) fn last_of(&self, kind: &str) -> Option<serde_json::Value> {
            self.events()
                .into_iter()
                .rev()
                .find(|(k, _)| k == kind)
                .map(|(_, payload)| payload)
        }

        fn state(&self, agent: &AgentId) -> Option<String> {
            let reader = self.store.reader().unwrap();
            reader.reads().agent_state(agent.as_str()).unwrap()
        }

        /// The effort `agent` is shown to run at.
        pub(crate) fn effort_of(&self, agent: &AgentId) -> Option<String> {
            let reader = self.store.reader().unwrap();
            let usage = reader.reads().agent_usage(agent.as_str()).unwrap();
            usage.and_then(|usage| usage.effort.map(|effort| effort.as_str().to_owned()))
        }

        /// The model `agent` is shown to be on.
        pub(crate) fn model_of(&self, agent: &AgentId) -> Option<String> {
            let reader = self.store.reader().unwrap();
            let usage = reader.reads().agent_usage(agent.as_str()).unwrap();
            usage.and_then(|usage| usage.model)
        }

        fn spec(&self, answer: &LaunchAgentResponse) -> NewTerminal {
            self.fake
                .spec_of(answer.terminal_id.as_ref().unwrap().as_str())
        }

        pub(crate) fn prompts(&self) -> Vec<String> {
            std::fs::read_dir(self.run.join("prompts")).map_or_else(
                |_| Vec::new(),
                |dir| {
                    dir.map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                        .collect()
                },
            )
        }
    }

    #[test]
    fn names_each_agent_its_projects_next_number_and_starts_its_harness_under_that_name() {
        let stub = StubHarness::new(pull());
        let f = stubbed(&stub);
        runtime().block_on(async {
            f.launch(request("k-1")).await.unwrap();
            f.launch(request("k-2")).await.unwrap();
        });
        let launched: Vec<_> = f
            .events()
            .into_iter()
            .filter(|(kind, _)| kind == "agent.launched")
            .map(|(_, p)| (p["name"].clone(), p["nameOrdinal"].clone()))
            .collect();
        let started: Vec<_> = stub
            .launches
            .lock()
            .unwrap()
            .iter()
            .map(|l| l.name.clone())
            .collect();
        assert_eq!(
            launched,
            [
                (serde_json::json!("repo-agent-1"), serde_json::json!(1)),
                (serde_json::json!("repo-agent-2"), serde_json::json!(2))
            ]
        );
        assert_eq!(
            started,
            [
                Some("repo-agent-1".to_owned()),
                Some("repo-agent-2".to_owned())
            ]
        );
    }

    #[test]
    fn launches_under_the_name_asked_for_and_refuses_one_a_live_agent_holds_recording_nothing() {
        let f = setup();
        runtime().block_on(async {
            f.launch(named("k-1", "lead")).await.unwrap();
            let before = f.events().len();
            let taken = f.launch(named("k-2", "LEAD")).await;
            assert_eq!(
                taken.map_err(|e| e.to_string()),
                Err("another agent is named LEAD; close it or pick another name".to_owned())
            );
            assert_eq!(f.events().len(), before);
        });
        let launched = f.last("agent.launched");
        assert_eq!(
            (&launched["name"], launched.get("nameOrdinal")),
            (&serde_json::json!("lead"), None)
        );
        assert_eq!(f.prompts().len(), 1);
    }

    #[test]
    fn records_the_agent_that_launched_one_and_none_for_the_humans_launch() {
        let f = setup();
        let by = runtime().block_on(async {
            let by = f.launch(request("k-1")).await.unwrap().agent_id;
            f.agents
                .launch_as(&request("k-2"), Some(&by))
                .await
                .unwrap();
            by
        });
        let launchers: Vec<Option<serde_json::Value>> = f
            .events()
            .into_iter()
            .filter(|(kind, _)| kind == "agent.launched")
            .map(|(_, p)| p.get("launchedBy").cloned())
            .collect();
        assert_eq!(launchers, [None, Some(serde_json::json!(by.as_str()))]);
    }

    #[test]
    fn refuses_to_record_a_launch_by_an_agent_asked_outside_its_permission_mode() {
        let f = setup();
        runtime().block_on(async {
            let planning = LaunchAgentRequest {
                permission_mode: Some(PermissionMode::Plan),
                ..request("k-1")
            };
            let by = f.launch(planning).await.unwrap().agent_id;
            let before = f.events().len();
            let outside = f.agents.launch_as(&request("k-2"), Some(&by)).await;
            assert_eq!(
                (outside.map_err(|e| e.to_string()), f.events().len()),
                (
                    Err(format!(
                        "a launch by {by} was asked outside its permission mode"
                    )),
                    before
                ),
                "no check before the write took the launcher's mode: the write itself refuses it"
            );
        });
    }

    #[test]
    fn refuses_a_launch_by_an_agent_that_has_ended_in_the_write_that_would_record_it() {
        let f = setup();
        runtime().block_on(async {
            let by = f.launch(request("k-1")).await.unwrap().agent_id;
            let ended = by.clone();
            f.store
                .run(move |store| {
                    store.write(|w| {
                        lifecycle::append(w, &ended, bazhen_store::Actor::System, AgentChange::Lost)
                    })
                })
                .await
                .unwrap()
                .unwrap();
            let before = f.events().len();
            let refused = f.agents.launch_as(&request("k-2"), Some(&by)).await;
            assert_eq!(
                (refused.map_err(|e| e.to_string()), f.events().len()),
                (
                    Err(format!("{by} is lost, so it launches no agent")),
                    before
                ),
                "no check before the write reads the launcher: the write itself refuses it"
            );
        });
    }

    #[test]
    fn launches_once_for_one_key_asked_twice_at_once() {
        let f = setup();
        runtime().block_on(async {
            let by = f.launch(request("k-1")).await.unwrap().agent_id;
            let (first, second) = (request("k-2"), request("k-2"));
            // Both pass the first replay before either records, as the writer runs its jobs
            // in the order they were first polled: only the write's own replay answers the second.
            let (a, b) = tokio::join!(
                f.agents.launch_as(&first, Some(&by)),
                f.agents.launch_as(&second, Some(&by)),
            );
            let launched = f
                .types()
                .iter()
                .filter(|kind| *kind == "agent.launched")
                .count();
            assert_eq!(
                (a.map(|r| r.agent_id).map_err(|e| e.to_string()), launched),
                (b.map(|r| r.agent_id).map_err(|e| e.to_string()), 2)
            );
        });
    }

    #[test]
    fn launches_an_agent_at_the_size_asked_which_a_repeat_of_its_key_may_give_anew() {
        let f = setup();
        runtime().block_on(async {
            let sized = |cols, rows| LaunchAgentRequest {
                cols: Some(cols),
                rows: Some(rows),
                ..request("k-1")
            };
            let first = f.launch(sized(132, 43)).await.unwrap();
            let again = f.launch(sized(80, 24)).await.unwrap();
            let spec = f.spec(&first);
            assert_eq!(
                (again.agent_id, spec.cols, spec.rows),
                (first.agent_id, Some(132), Some(43)),
                "a window resized between the two asks for the same agent"
            );
        });
    }

    #[test]
    fn refuses_a_repeat_of_a_launchs_key_naming_another_name_model_mode_or_launcher() {
        let f = setup();
        runtime().block_on(async {
            f.launch(named("k-1", "lead")).await.unwrap();
            let renamed = f.launch(named("k-1", "worker")).await;
            let moded = f
                .launch(LaunchAgentRequest {
                    permission_mode: Some(PermissionMode::Plan),
                    ..named("k-1", "lead")
                })
                .await;
            let modelled = f
                .launch(LaunchAgentRequest {
                    model: ModelName::parse("opus"),
                    ..named("k-1", "lead")
                })
                .await;
            let launched = f
                .launch(LaunchAgentRequest {
                    launcher: LauncherName::parse("gateway"),
                    ..named("k-1", "lead")
                })
                .await;
            let conflict = Err(AgentError::Idempotency("k-1".to_owned()));
            assert_eq!(
                [renamed, moded, modelled, launched],
                [
                    conflict.clone(),
                    conflict.clone(),
                    conflict.clone(),
                    conflict
                ]
            );
        });
    }

    #[test]
    fn refuses_a_launch_under_a_key_another_request_used_as_a_conflict_quoting_none_of_it() {
        let f = setup();
        runtime()
            .block_on(f.store.run(|s| {
                s.write(|w| {
                    w.answered(
                        "k-1",
                        r#"{"body":"s3cret"}"#,
                        &serde_json::json!({ "messageId": "msg_1" }),
                    )
                })
            }))
            .unwrap()
            .unwrap();
        let launched = runtime().block_on(f.launch(request("k-1")));
        assert!(!format!("{launched:?}").contains("s3cret"), "{launched:?}");
        assert_eq!(launched, Err(AgentError::Idempotency("k-1".to_owned())));
        assert_eq!(f.types(), Vec::<String>::new());
    }

    #[test]
    fn records_the_agent_before_starting_it_then_its_terminal_on_its_harness_session_still_starting()
     {
        let f = setup();
        let answer = runtime().block_on(f.launch(request("k-1"))).unwrap();
        assert_eq!(
            f.types(),
            ["environment.registered", "agent.launched", "agent.running"]
        );
        assert_eq!(answer.event_ids.len(), 2);
        assert_eq!(f.state(&answer.agent_id).as_deref(), Some("starting"));
        let launched = f.last("agent.launched");
        let environment = launched["environmentId"].as_str().unwrap().to_owned();
        assert_eq!(
            [
                &launched["project"],
                &launched["cwd"],
                &launched["terminalId"],
                &launched["runtime"],
            ],
            [
                &serde_json::json!(""),
                &serde_json::json!(format!("{}/repo", f.home)),
                &serde_json::json!(answer.terminal_id.as_ref().unwrap().as_str()),
                &serde_json::json!("holder"),
            ]
        );
        let running = f.last("agent.running");
        assert_eq!(
            running["externalRef"],
            serde_json::json!({
                "environmentId": environment, "kind": "claude-session", "id": STUB_SESSION
            })
        );
        assert_eq!(running["runtimeRef"]["runtime"], "holder");
        assert_eq!(running["harnessName"], "repo-agent-1");
        let spec = f.spec(&answer);
        assert_eq!(
            spec.kind,
            Kind::Agent {
                agent_id: answer.agent_id.clone(),
                harness_session: Some(format!(
                    r#"{{"kind":"claude-session","id":"{STUB_SESSION}","environmentId":"{environment}"}}"#
                )),
            }
        );
    }

    #[test]
    fn shows_an_agent_at_the_effort_its_harness_said_it_started_at_and_none_where_it_said_none() {
        let shown = [
            StubHarness::new(pull()).on_model("gpt-5.5"),
            StubHarness::new(pull()),
        ]
        .map(|stub| {
            let f = stubbed(&stub);
            let answer = runtime().block_on(f.launch(request("k-1"))).unwrap();
            f.effort_of(&answer.agent_id)
        });
        assert_eq!(shown, [Some("high".to_owned()), None]);
    }

    #[test]
    fn shows_an_agent_on_the_model_its_harness_said_it_started_on_and_none_where_it_said_none() {
        let shown = [
            StubHarness::new(pull()).on_model("gpt-5.5"),
            StubHarness::new(pull()),
        ]
        .map(|stub| {
            let f = stubbed(&stub);
            let answer = runtime().block_on(f.launch(request("k-1"))).unwrap();
            f.model_of(&answer.agent_id)
        });
        assert_eq!(shown, [Some("gpt-5.5".to_owned()), None]);
    }

    #[test]
    fn starts_the_harnesss_tui_with_bazhens_variables_beside_its_own_in_the_directory_asked() {
        let f = setup();
        let answer = runtime().block_on(f.launch(request("k-1"))).unwrap();
        let spec = f.spec(&answer);
        let file = spec.env["BAZHEN_AGENT_AUTH_FILE"].clone();
        assert_eq!(
            (
                spec.argv.clone(),
                spec.cwd.clone(),
                spec.env.keys().map(String::as_str).collect::<Vec<_>>()
            ),
            (
                STUB_ARGV.map(str::to_owned).to_vec(),
                format!("{}/repo", f.home),
                vec![
                    "BAZHEN_AGENT_AUTH_FILE",
                    "BAZHEN_AGENT_ID",
                    "BAZHEN_SOCKET",
                    "STUB_HOME"
                ]
            )
        );
        assert_eq!(
            [
                &spec.env["BAZHEN_AGENT_ID"],
                &spec.env["BAZHEN_SOCKET"],
                &spec.env["STUB_HOME"]
            ],
            [answer.agent_id.as_str(), "/run/b.sock", "/stub"]
        );
        // The start's token is kept: its file is the one the agent reads, and its hash proves it.
        let token = std::fs::read_to_string(&file).unwrap();
        let reader = f.store.reader().unwrap();
        assert_eq!(
            reader
                .reads()
                .agent_token_hash(answer.agent_id.as_str())
                .unwrap(),
            Some(crate::tokens::hash_of(token.trim_end()))
        );
        assert!(file.starts_with(&f.run.join("agents").to_string_lossy().into_owned()));
    }

    #[test]
    fn starts_each_agent_through_the_login_shell_when_there_is_one() {
        let start = |shell: &str| {
            let f = setup_with(Setup {
                login_shell: Some(shell.to_owned()),
                ..Setup::default()
            });
            let answer = runtime().block_on(f.launch(request("k-1"))).unwrap();
            f.spec(&answer).argv
        };
        let argv = |words: &[&str]| words.iter().map(|&w| w.to_owned()).collect::<Vec<_>>();
        assert_eq!(
            [start("/usr/bin/fish"), start("/bin/zsh")],
            [
                argv(&[
                    "/usr/bin/fish",
                    "-l",
                    "-i",
                    "-c",
                    "exec $argv",
                    "stub-tui",
                    "--fresh"
                ]),
                argv(&[
                    "/bin/zsh",
                    "-l",
                    "-i",
                    "-c",
                    "exec \"$@\"",
                    "sh",
                    "stub-tui",
                    "--fresh"
                ]),
            ]
        );
    }

    #[test]
    fn hands_the_harness_the_look_of_terminals_and_records_the_one_its_tui_started_in() {
        let stub = StubHarness::new(pull());
        let f = stubbed(&stub);
        f.looks(TuiTheme::Light);
        let answer = runtime().block_on(f.launch(request("k-1"))).unwrap();
        assert_eq!(
            stub.launches.lock().unwrap()[0].theme,
            Some(TuiTheme::Light)
        );
        assert_eq!(f.last("agent.running")["theme"], "dark");
        assert_eq!(f.spec(&answer).theme, Some(TuiTheme::Dark));
    }

    #[test]
    fn draws_an_agent_still_starting_in_the_theme_chosen_meanwhile() {
        let stub = StubHarness::new(pull());
        let f = stubbed(&stub);
        let shells = f.shells();
        let held = crate::terminals::fake::Held::shut();
        f.fake.set(|state| state.hold_creates = Some(held.clone()));
        let light = bazhen_protocol::theme::ChooseThemeRequest {
            idempotency_key: "t-1".to_owned(),
            theme: bazhen_protocol::theme::Theme::Light,
        };
        runtime().block_on(async {
            let (answer, chosen) = tokio::join!(f.launch(request("k-1")), async {
                held.reached().await;
                tokio::join!(shells.choose_theme(&light), async {
                    let reader = f.store.reader().unwrap();
                    while reader.reads().themed().unwrap().look != TuiTheme::Light {
                        tokio::task::yield_now().await;
                    }
                    held.go.add_permits(1);
                })
                .0
            });
            let answer = answer.unwrap();
            assert_eq!(chosen.unwrap().kept, vec![]);
            let drawn = async {
                while f.spec(&answer).theme != Some(TuiTheme::Light) {
                    tokio::task::yield_now().await;
                }
            };
            let _ = tokio::time::timeout(std::time::Duration::from_secs(5), drawn).await;
            assert_eq!(f.spec(&answer).theme, Some(TuiTheme::Light));
        });
    }

    #[test]
    fn draws_a_running_agent_in_the_theme_chosen_before_the_choice_is_answered() {
        let stub = StubHarness::new(pull());
        let f = stubbed(&stub);
        let light = bazhen_protocol::theme::ChooseThemeRequest {
            idempotency_key: "t-1".to_owned(),
            theme: bazhen_protocol::theme::Theme::Light,
        };
        runtime().block_on(async {
            let answer = f.launch(request("k-1")).await.unwrap();
            let before = f.spec(&answer).theme;
            let chosen = f.shells().choose_theme(&light).await;
            assert_eq!(chosen.unwrap().kept, vec![]);
            assert_eq!(
                (before, f.spec(&answer).theme),
                (Some(TuiTheme::Dark), Some(TuiTheme::Light))
            );
            assert_eq!(f.last("terminal.theme_changed")["theme"], "light");
        });
    }

    #[test]
    fn starts_the_agent_with_the_compaction_window_the_request_names_and_keeps_it_for_later_starts()
    {
        let stub = StubHarness::new(pull());
        let f = stubbed(&stub);
        runtime()
            .block_on(f.launch(LaunchAgentRequest {
                compact_window_tokens: Some(200_000),
                ..request("k-1")
            }))
            .unwrap();
        assert_eq!(
            stub.launches.lock().unwrap()[0].compact_window_tokens,
            Some(200_000)
        );
        assert_eq!(f.last("agent.launched")["compactWindowTokens"], 200_000);
    }

    #[test]
    fn starts_and_records_an_agent_whose_launch_names_no_compaction_window_with_the_owners() {
        let stub = StubHarness::new(pull());
        let f = setup_with(Setup {
            harnesses: stub.served_as(HarnessId::ClaudeCode),
            shorten_at: Some(400_000),
            ..Setup::default()
        });
        let started = [None, Some(200_000)].map(|compact_window_tokens| {
            let key = format!("k-{compact_window_tokens:?}");
            let launch = LaunchAgentRequest {
                compact_window_tokens,
                ..request(&key)
            };
            runtime().block_on(f.launch(launch)).unwrap();
            let recorded = f.last("agent.launched")["compactWindowTokens"].as_u64();
            let launches = stub.launches.lock().unwrap();
            (launches.last().unwrap().compact_window_tokens, recorded)
        });
        assert_eq!(
            started,
            [
                (Some(400_000), Some(400_000)),
                (Some(200_000), Some(200_000))
            ]
        );
    }

    #[test]
    fn starts_the_agent_with_the_model_and_mode_the_request_names_and_records_them() {
        let stub = StubHarness::new(pull());
        let f = stubbed(&stub);
        runtime()
            .block_on(f.launch(LaunchAgentRequest {
                model: ModelName::parse("opus"),
                permission_mode: Some(PermissionMode::Plan),
                ..request("k-1")
            }))
            .unwrap();
        let asked = stub
            .launches
            .lock()
            .unwrap()
            .first()
            .map(|asked| (asked.model.clone(), asked.permission_mode));
        assert_eq!(
            asked,
            Some((ModelName::parse("opus"), Some(PermissionMode::Plan)))
        );
        let launched = f.last("agent.launched");
        assert_eq!(
            (&launched["model"], &launched["permissionMode"]),
            (&serde_json::json!("opus"), &serde_json::json!("plan"))
        );
        runtime().block_on(f.launch(request("k-2"))).unwrap();
        let launched = f.last("agent.launched");
        assert_eq!(
            (launched.get("model"), launched.get("permissionMode")),
            (None, None)
        );
    }

    /// A stub whose `opus` takes low and high, and whose `haiku` takes no effort.
    fn thinking() -> StubHarness {
        StubHarness::new(pull()).offering(Ok(stub_models(&[
            ("opus", &["low", "high"]),
            ("haiku", &[]),
        ])))
    }

    fn at_effort(key: &str, model: Option<&str>, effort: &str) -> LaunchAgentRequest {
        LaunchAgentRequest {
            model: model.and_then(ModelName::parse),
            effort: Effort::parse(effort),
            ..request(key)
        }
    }

    #[test]
    fn starts_the_agent_at_the_effort_the_request_names_and_records_it() {
        let stub = thinking();
        let f = stubbed(&stub);
        let mut recorded = Vec::new();
        for (key, model) in [("k-1", Some("opus")), ("k-2", None), ("k-3", Some("other"))] {
            runtime()
                .block_on(f.launch(at_effort(key, model, "high")))
                .unwrap();
            recorded.push(f.last("agent.launched")["effort"].clone());
        }
        runtime().block_on(f.launch(request("k-4"))).unwrap();
        recorded.push(f.last("agent.launched")["effort"].clone());
        let asked: Vec<_> = stub
            .launches
            .lock()
            .unwrap()
            .iter()
            .map(|asked| asked.effort.clone())
            .collect();
        let high = Effort::parse("high");
        assert_eq!(asked, [high.clone(), high.clone(), high, None]);
        let null = serde_json::Value::Null;
        assert_eq!(
            recorded,
            ["high".into(), "high".into(), "high".into(), null],
            "for a model it lists, for none and for a name it doesn't list"
        );
    }

    #[test]
    fn refuses_an_effort_the_model_doesnt_take_or_that_cant_be_checked_recording_no_agent() {
        let refused = |stub: &StubHarness, model: Option<&str>, effort: &str| {
            let f = stubbed(stub);
            let launched = runtime().block_on(f.launch(at_effort("k-1", model, effort)));
            assert_eq!(f.last_of("agent.launched"), None, "{model:?} {effort}");
            launched.unwrap_err()
        };
        let invalid = |why: &str| AgentError::Invalid(why.to_owned());
        let takes = "it takes low, high";
        assert_eq!(
            [
                refused(&thinking(), Some("opus"), "max"),
                refused(&thinking(), Some("haiku"), "high"),
                refused(&thinking(), None, "max"),
                refused(&thinking(), Some("other"), "max"),
                refused(
                    &StubHarness::new(pull()).offering(Ok(Vec::new())),
                    None,
                    "high"
                ),
            ],
            [
                invalid(&format!("claude-code's opus has no effort max: {takes}")),
                invalid("claude-code's haiku takes no effort"),
                invalid(&format!("claude-code has no effort max: {takes}")),
                invalid(&format!("claude-code has no effort max: {takes}")),
                invalid("claude-code takes no effort"),
            ]
        );
        let why = bazhen_harness::LaunchError::Unavailable("it is signed out".to_owned());
        let mute = StubHarness::new(pull()).offering(Err(why));
        assert_eq!(
            refused(&mute, Some("opus"), "high"),
            AgentError::Unavailable(
                "no agent was started, as its effort can't be checked: it is signed out".to_owned()
            )
        );
        let paired = thinking().pairing_efforts("name the model too");
        assert_eq!(
            refused(&paired, None, "high"),
            invalid("name the model too")
        );
    }

    #[test]
    fn hands_a_launcher_an_effort_as_it_is_without_asking_for_its_models() {
        let stub = StubHarness::new(pull()).silent_of_models();
        let f = behind_gateway(&stub);
        let launch = LaunchAgentRequest {
            effort: Effort::parse("max"),
            ..through_gateway("k-1")
        };
        runtime().block_on(f.launch(launch)).unwrap();
        let asked = stub.launches.lock().unwrap();
        assert_eq!(
            asked.first().map(|asked| asked.effort.clone()),
            Some(Effort::parse("max"))
        );
    }

    /// Agents on `stub`, new ones through `gateway` on `big` at `high`.
    fn behind_gateway_on_big(stub: &StubHarness) -> Fixture {
        setup_with(Setup {
            harnesses: stub.served_as(HarnessId::ClaudeCode),
            launchers: gateway(&["wrapper", "claude"]).on(Some("big"), Some("high")),
            ..Setup::default()
        })
    }

    #[test]
    fn starts_on_the_launcher_s_model_and_effort_unless_the_launch_names_its_own() {
        let stub = StubHarness::new(pull());
        let f = behind_gateway_on_big(&stub);
        let started = |key: &str, model: Option<&str>, effort: Option<&str>| {
            let asked = LaunchAgentRequest {
                model: model.and_then(ModelName::parse),
                effort: effort.and_then(Effort::parse),
                ..through_gateway(key)
            };
            let answer = runtime().block_on(f.launch(asked)).unwrap();
            let asked = stub.launches.lock().unwrap().last().unwrap().clone();
            let reader = f.store.reader().unwrap();
            let id = answer.agent_id.as_str();
            let kept = reader.reads().agent_launch(id).unwrap().unwrap();
            let on = (answer.model, answer.effort);
            assert_eq!(
                (asked.model, asked.effort),
                on,
                "what its harness was asked"
            );
            assert_eq!((kept.model, kept.effort), on, "what a restart goes by");
            on
        };
        let on = |model, effort| (ModelName::parse(model), Effort::parse(effort));
        assert_eq!(
            [
                started("k-1", None, None),
                started("k-2", None, Some("low")),
                started("k-3", Some("big"), None),
                started("k-4", Some("small"), None),
                started("k-5", Some("small"), Some("low")),
            ],
            [
                on("big", "high"),
                on("big", "low"),
                on("big", "high"),
                (ModelName::parse("small"), None),
                on("small", "low"),
            ]
        );
    }

    #[test]
    fn a_past_session_goes_on_with_neither_model_nor_effort_of_its_launcher() {
        let stub = StubHarness::new(pull()).with_past(vec![past(PAST)]);
        let f = behind_gateway_on_big(&stub);
        let asked = LaunchAgentRequest {
            launcher: LauncherName::parse("gateway"),
            launcher_digest: Some(gateway_digest(&["wrapper", "claude"])),
            ..on_past("k-1", PAST)
        };
        let answer = runtime().block_on(f.launch(asked)).unwrap();
        let launched = f.last("agent.launched");
        assert_eq!(
            (answer.model, launched.get("model"), launched.get("effort")),
            (None, None, None)
        );
    }

    /// Has `config.toml` name `model` and `effort` for new sessions of Claude Code from now on.
    pub(crate) fn name_defaults(f: &Fixture, model: &str, effort: &str) {
        f.agents.deps.live.replace(InForce {
            launchers: gateway(&["wrapper", "claude"]),
            harnesses: vec![HarnessDefaults {
                harness: HarnessId::ClaudeCode,
                model: ModelName::parse(model),
                effort: Effort::parse(effort),
                models: Vec::new(),
            }],
            ..InForce::default()
        });
    }

    #[test]
    fn starts_every_new_session_on_the_model_and_effort_config_names_for_its_harness() {
        let stub = thinking().with_past(vec![past(PAST)]);
        let f = stubbed(&stub);
        name_defaults(&f, "opus", "high");
        let asked = |key: &str, model: &str, effort: &str| LaunchAgentRequest {
            model: ModelName::parse(model),
            effort: Effort::parse(effort),
            ..request(key)
        };
        let on = |answer: LaunchAgentResponse| {
            let reader = f.store.reader().unwrap();
            let kept = reader.reads().agent_launch(answer.agent_id.as_str());
            let kept = kept.unwrap().unwrap();
            let on = (answer.model, answer.effort);
            assert_eq!((kept.model, kept.effort), on, "what a restart goes by");
            assert!(!answer.effort_unchecked);
            [on.0.map(|m| m.to_string()), on.1.map(|e| e.to_string())]
                .map(Option::unwrap_or_default)
        };
        let run = |req| on(runtime().block_on(f.launch(req)).unwrap());
        let first = runtime().block_on(f.launch(asked("k-1", "", ""))).unwrap();
        let by = first.agent_id.clone();
        let by_agent = runtime().block_on(f.agents.launch_by(&asked("k-2", "", ""), &by));
        let started = [
            on(first),
            on(by_agent.unwrap()),
            run(asked("k-3", "", "low")),
            run(asked("k-4", "claude-opus-5-6[1m]", "")),
            run(through_gateway("k-5")),
        ];
        let asked = stub.launches.lock().unwrap().clone();
        let asked = asked.into_iter().map(|asked| {
            [
                asked.model.map(|m| m.to_string()),
                asked.effort.map(|e| e.to_string()),
            ]
            .map(Option::unwrap_or_default)
        });
        assert_eq!(
            asked.collect::<Vec<_>>(),
            started,
            "what the harness was asked"
        );
        assert_eq!(
            started,
            [
                ["opus", "high"],
                ["opus", "high"],
                ["opus", "low"],
                ["claude-opus-5-6[1m]", ""],
                ["", ""]
            ]
        );
        assert_eq!(run(on_past("k-6", PAST)), ["", ""], "a session has its own");
    }

    #[test]
    fn refuses_a_default_effort_the_model_doesnt_take_saying_where_it_is_from() {
        let f = stubbed(&thinking());
        name_defaults(&f, "haiku", "high");
        let refused = runtime().block_on(f.launch(request("k-1"))).unwrap_err();
        let why = "claude-code's haiku takes no effort. The effort is from [harnesses.claude-code] \
                   in config.toml.";
        assert_eq!(refused, AgentError::Invalid(why.to_owned()));
        assert_eq!(f.last_of("agent.launched"), None);
    }

    #[test]
    fn starts_on_a_default_effort_that_cant_be_checked_and_says_so_also_to_a_repeat() {
        let stub = StubHarness::new(pull()).signed_out();
        let f = stubbed(&stub);
        name_defaults(&f, "opus", "high");
        let twice = [(); 2].map(|()| runtime().block_on(f.launch(request("k-1"))).unwrap());
        let said = twice.map(|answer| (answer.effort, answer.effort_unchecked));
        let high = Effort::parse("high");
        assert_eq!(said, [(high.clone(), true), (high.clone(), true)]);
        let asked = stub.launches.lock().unwrap();
        let asked: Vec<_> = asked.iter().map(|asked| asked.effort.clone()).collect();
        assert_eq!(asked, [high]);
        let own = at_effort("k-2", Some("opus"), "high");
        let own = runtime().block_on(f.launch(own));
        assert!(matches!(own, Err(AgentError::Unavailable(_))), "{own:?}");
    }

    #[test]
    fn a_launch_goes_by_the_settings_applied_and_starts_no_changed_launcher_unseen() {
        let stub = StubHarness::new(pull());
        let f = behind_gateway(&stub);
        let digest = |command: &[&str]| Some(gateway_digest(command));
        runtime()
            .block_on(f.launch(through_gateway("k-1")))
            .unwrap();
        f.agents.deps.live.replace(InForce {
            launchers: gateway(&["moved", "claude"]),
            shorten_at: Some(400_000),
            ..InForce::default()
        });
        let unseen = LaunchAgentRequest {
            launcher_digest: None,
            ..through_gateway("k-2")
        };
        let as_before = through_gateway("k-3");
        let before = f.events().len();
        for launch in [unseen, as_before] {
            let refused = runtime().block_on(f.launch(launch));
            assert!(
                matches!(refused, Err(AgentError::LauncherChanged(_))),
                "{refused:?}"
            );
        }
        assert_eq!(f.events().len(), before, "nothing recorded");
        let seen = LaunchAgentRequest {
            launcher_digest: digest(&["moved", "claude"]),
            ..through_gateway("k-4")
        };
        runtime().block_on(f.launch(seen)).unwrap();
        let launches = stub.launches.lock().unwrap();
        let last = launches.last().unwrap();
        assert_eq!(
            (
                launches.len(),
                last.launcher.as_ref().unwrap().command.join(" "),
                last.compact_window_tokens
            ),
            (2, "moved claude".to_owned(), Some(400_000))
        );
    }

    /// Agents on `stub`, `gateway` in their `config.toml` starting it as `wrapper claude`.
    pub(crate) fn behind_gateway(stub: &StubHarness) -> Fixture {
        setup_with(Setup {
            harnesses: stub.served_as(HarnessId::ClaudeCode),
            launchers: gateway(&["wrapper", "claude"]),
            ..Setup::default()
        })
    }

    pub(crate) fn gateway(command: &[&str]) -> Launchers {
        Launchers::one("gateway", HarnessId::ClaudeCode, command)
    }

    pub(crate) fn through_gateway(key: &str) -> LaunchAgentRequest {
        LaunchAgentRequest {
            launcher: LauncherName::parse("gateway"),
            launcher_digest: Some(gateway_digest(&["wrapper", "claude"])),
            ..request(key)
        }
    }

    /// What a person is shown of `gateway` when it runs `command`.
    pub(crate) fn gateway_digest(command: &[&str]) -> String {
        let listed = gateway(command).listed(&BTreeMap::new());
        listed.launchers[0].digest.clone().unwrap()
    }

    #[test]
    fn a_person_starts_a_launcher_only_as_they_were_shown_it_or_have_started_it() {
        let f = behind_gateway(&StubHarness::new(pull()));
        let asked = |key: &str, digest: Option<String>| LaunchAgentRequest {
            launcher_digest: digest,
            ..through_gateway(key)
        };
        let shown = |command: &[&str]| Some(gateway_digest(command));
        let refused = |command: &str| {
            Err(AgentError::LauncherChanged(format!(
                "nothing was started: the launcher gateway runs `{command}` now, which isn't what \
                 you were shown. Start it again if that should run"
            )))
        };
        runtime().block_on(async {
            let before = f.events().len();
            for (key, digest) in [("k-1", None), ("k-2", shown(&["another"]))] {
                let launched = f.launch(asked(key, digest)).await;
                assert_eq!(launched, refused("wrapper claude"));
            }
            assert_eq!(f.events().len(), before, "nothing recorded");
            f.launch(asked("k-2", shown(&["wrapper", "claude"])))
                .await
                .unwrap();
            f.launch(asked("k-3", None)).await.unwrap();

            let changed = f
                .agents
                .restarted_naming(true, gateway(&["moved", "claude"]));
            let before = f.events().len();
            for (key, digest) in [("k-4", None), ("k-5", shown(&["wrapper", "claude"]))] {
                let launched = changed.launch(&asked(key, digest)).await;
                assert_eq!(launched, refused("moved claude"));
            }
            assert_eq!(f.events().len(), before, "nothing recorded");
        });
    }

    #[test]
    fn starts_an_agent_through_the_launcher_named_and_records_what_the_person_started() {
        let stub = StubHarness::new(pull());
        let f = behind_gateway(&stub);
        let agent = runtime()
            .block_on(f.launch(through_gateway("k-1")))
            .unwrap()
            .agent_id;
        let asked = stub
            .launches
            .lock()
            .unwrap()
            .last()
            .unwrap()
            .launcher
            .clone();
        assert_eq!(asked.unwrap().command, ["wrapper", "claude"]);
        let launched = f.last("agent.launched");
        assert_eq!(launched["launcher"], "gateway");
        let digest = launched["launcherDigest"].as_str().unwrap().to_owned();
        let reader = f.store.reader().unwrap();
        let reads = reader.reads();
        assert!(reads.person_started_launcher(&digest).unwrap());
        assert_eq!(
            f.agents
                .in_force()
                .launchers
                .started(|name, digest| reads.launcher_started(name, digest))
                .unwrap(),
            [(
                LauncherName::parse("gateway").unwrap(),
                LauncherStarted::Yes
            )]
            .into()
        );
        assert_eq!(
            reads
                .agent_launch(agent.as_str())
                .unwrap()
                .unwrap()
                .launcher,
            LauncherName::parse("gateway")
        );
        runtime().block_on(f.launch(request("k-2"))).unwrap();
        let launched = f.last("agent.launched");
        assert_eq!(
            (launched.get("launcher"), launched.get("launcherDigest")),
            (None, None)
        );
        assert_eq!(stub.launches.lock().unwrap().last().unwrap().launcher, None);
    }

    #[test]
    fn refuses_a_launcher_that_cant_start_the_harness_with_nothing_recorded() {
        let f = setup_with(Setup {
            harnesses: StubHarness::new(pull()).served_as(HarnessId::ClaudeCode),
            launchers: Launchers::one("gateway", HarnessId::Codex, &["wrapper"]),
            ..Setup::default()
        });
        let refused = [
            LaunchAgentRequest {
                launcher: LauncherName::parse("gone"),
                ..request("k-1")
            },
            through_gateway("k-2"),
        ]
        .map(|asked| runtime().block_on(f.launch(asked)).unwrap_err());
        assert_eq!(f.types(), Vec::<String>::new());
        let [gone, other] = refused;
        assert_eq!(
            gone,
            AgentError::Invalid(
                "config.toml names no launcher gone: add it there, then run `bazhen config apply`"
                    .to_owned()
            )
        );
        assert_eq!(
            other,
            AgentError::Invalid("the launcher gateway starts codex, not claude-code".to_owned())
        );
    }

    /// The list it would be looked up in is the harness's own server's.
    #[test]
    fn refuses_a_past_session_through_a_launcher_with_a_server_of_its_own_recording_nothing() {
        let server = ServerId::of(HarnessId::Codex, LauncherName::parse("gateway"));
        let f = setup_with(Setup {
            harnesses: production_for_test().and(server, codex_through_for_test("gateway")),
            launchers: Launchers::one("gateway", HarnessId::Codex, &["wrapper"]),
            ..Setup::default()
        });
        let asked = LaunchAgentRequest {
            harness: HarnessId::Codex,
            session: PastSessionId::parse("019a8f40-0000-7000-8000-000000000003"),
            ..through_gateway("k-1")
        };
        let refused = runtime().block_on(f.launch(asked)).unwrap_err();
        assert_eq!(
            (refused, f.types()),
            (
                AgentError::Invalid(
                    "a past session can't be picked up through the launcher gateway, whose codex \
                     keeps sessions of its own: launch it without the launcher, or through it \
                     without a session"
                        .to_owned()
                ),
                Vec::<String>::new()
            )
        );
    }

    #[test]
    fn keeps_that_an_agent_launched_on_no_instructions_was_told_nothing() {
        let f = setup();
        let told = |key: &str, instructions| {
            let asked = LaunchAgentRequest {
                instructions,
                ..request(key)
            };
            let agent = runtime().block_on(f.launch(asked)).unwrap().agent_id;
            let reads = f.store.reader().unwrap();
            reads.reads().told_words(agent.as_str()).unwrap()
        };
        assert_eq!(
            [
                told("k-1", None),
                told("k-2", Some(LaunchInstructions::None))
            ],
            [true, false]
        );
    }

    #[test]
    fn an_agent_launches_through_a_launcher_no_person_has_started_which_counts_for_no_person() {
        let f = behind_gateway(&StubHarness::new(pull()));
        runtime().block_on(async {
            let by = f.launch(request("k-1")).await.unwrap().agent_id;
            f.agents
                .launch_as(&through_gateway("k-2"), Some(&by))
                .await
                .unwrap();
            let launched = f.last("agent.launched");
            assert_eq!(
                (&launched["launcher"], launched.get("launcherDigest")),
                (&serde_json::json!("gateway"), None)
            );
            let unseen = LaunchAgentRequest {
                launcher_digest: None,
                ..through_gateway("k-3")
            };
            let theirs = f.launch(unseen).await;
            assert!(
                matches!(theirs, Err(AgentError::LauncherChanged(_))),
                "a person is still shown it first: {theirs:?}"
            );
        });
    }

    fn uninstructed(key: &str) -> LaunchAgentRequest {
        LaunchAgentRequest {
            instructions: Some(LaunchInstructions::None),
            ..request(key)
        }
    }

    #[test]
    fn starts_an_agent_asked_for_with_no_instructions_on_none_and_any_other_on_the_default() {
        let stub = StubHarness::new(pull());
        let f = setup_with(Setup {
            harnesses: stub.served_as(HarnessId::ClaudeCode),
            told: crate::promised::Told::new(|_| "the default".to_owned()),
            ..Setup::default()
        });
        for asked in [uninstructed("k-1"), request("k-2")] {
            runtime().block_on(f.launch(asked)).unwrap();
        }
        let started: Vec<_> = stub
            .launches
            .lock()
            .unwrap()
            .iter()
            .map(|l| (l.instructions.clone(), l.instructions_file.is_some()))
            .collect();
        assert_eq!(
            started,
            [(None, false), (Some("the default".to_owned()), true)]
        );
    }

    #[test]
    fn starts_a_plain_agent_on_the_words_for_one_and_keeps_that_it_was_told_none_of_the_others() {
        let stub = StubHarness::new(pull());
        let told = crate::promised::Told::new(|_| "the default".to_owned());
        let f = setup_with(Setup {
            harnesses: stub.served_as(HarnessId::ClaudeCode),
            told: told.and_plain(|| "a few words".to_owned().into()),
            ..Setup::default()
        });
        let agent = runtime().block_on(f.launch(uninstructed("k-1"))).unwrap();
        let started = stub.launches.lock().unwrap()[0].instructions.clone();
        let reads = f.store.reader().unwrap();
        let told_words = reads.reads().told_words(agent.agent_id.as_str()).unwrap();
        assert_eq!(
            (started, told_words),
            (Some("a few words".to_owned()), false)
        );
    }

    #[test]
    fn refuses_a_launch_key_repeated_with_other_instructions_and_replays_the_same_ones() {
        let stub = StubHarness::new(pull());
        let f = stubbed(&stub);
        let first = runtime().block_on(f.launch(uninstructed("k-1"))).unwrap();
        assert_eq!(
            [uninstructed("k-1"), request("k-1")].map(|asked| runtime().block_on(f.launch(asked))),
            [Ok(first), Err(AgentError::Idempotency("k-1".to_owned()))]
        );
    }

    const PAST: &str = "4b8a3c21-6f0e-4d2a-9c7b-1e5f0a2d3c4b";

    fn past(id: &str) -> bazhen_harness::PastSession {
        bazhen_harness::PastSession {
            id: id.to_owned(),
            title: Some("Fix the login".to_owned()),
            updated_at: "2026-12-01T09:30:00.000Z".to_owned(),
        }
    }

    fn on_past(key: &str, id: &str) -> LaunchAgentRequest {
        LaunchAgentRequest {
            session: PastSessionId::parse(id),
            ..request(key)
        }
    }

    #[test]
    fn starts_an_agent_on_a_copy_of_a_past_session_its_folder_lists_bound_to_the_copy() {
        let stub = StubHarness::new(pull()).with_past(vec![past(PAST)]);
        let f = stubbed(&stub);
        runtime().block_on(f.launch(on_past("k-1", PAST))).unwrap();
        let forked: Vec<String> = stub
            .forks
            .lock()
            .unwrap()
            .iter()
            .map(|(_, s)| s.clone())
            .collect();
        assert_eq!(forked, [PAST]);
        assert!(stub.launches.lock().unwrap().is_empty());
        assert_eq!(
            *stub.pasts_asked.lock().unwrap(),
            [format!("{}/repo", f.home)]
        );
        assert_eq!(f.last("agent.running")["externalRef"]["id"], STUB_FORKED);
    }

    #[test]
    fn refuses_a_launch_on_a_session_its_folder_doesnt_list_starting_and_recording_nothing() {
        let other = "019a8f3c-5b7e-7d21-9f4a-0c1e2d3b4a52";
        let stub = StubHarness::new(pull()).with_past(vec![past(other)]);
        let f = stubbed(&stub);
        let refused = runtime().block_on(f.launch(on_past("k-1", PAST)));
        assert!(
            matches!(&refused, Err(AgentError::NoSession(why)) if why.contains(PAST)),
            "{refused:?}"
        );
        assert!(stub.forks.lock().unwrap().is_empty());
        assert!(stub.launches.lock().unwrap().is_empty());
        assert_eq!(f.last_of("agent.launched"), None);
    }

    #[test]
    fn refuses_a_repeat_of_a_launchs_key_naming_another_past_session_or_none() {
        let other = "019a8f3c-5b7e-7d21-9f4a-0c1e2d3b4a52";
        let stub = StubHarness::new(pull()).with_past(vec![past(PAST), past(other)]);
        let f = stubbed(&stub);
        runtime().block_on(async {
            f.launch(on_past("k-1", PAST)).await.unwrap();
            let conflict = Err(AgentError::Idempotency("k-1".to_owned()));
            assert_eq!(f.launch(on_past("k-1", other)).await, conflict);
            assert_eq!(f.launch(request("k-1")).await, conflict);
        });
    }

    #[test]
    fn lists_a_folders_past_sessions_with_the_agent_that_holds_each() {
        let stub = StubHarness::new(pull()).with_past(vec![past(PAST), past(STUB_FORKED)]);
        let f = stubbed(&stub);
        runtime().block_on(async {
            let launched = f.launch(on_past("k-1", PAST)).await.unwrap();
            let listed = f
                .agents
                .past_sessions(HarnessId::ClaudeCode, "~/repo")
                .await
                .unwrap();
            let held: Vec<_> = listed
                .iter()
                .map(|p| (p.id.as_str().to_owned(), p.held_by.clone()))
                .collect();
            assert_eq!(
                held,
                [
                    (PAST.to_owned(), None),
                    (STUB_FORKED.to_owned(), Some(launched.agent_id))
                ]
            );
            assert_eq!(listed[0].title.as_deref(), Some("Fix the login"));
        });
    }

    #[test]
    fn launches_once_for_a_repeated_key_answering_from_the_first_though_its_directory_has_gone() {
        let stub = StubHarness::new(pull());
        let f = stubbed(&stub);
        runtime().block_on(async {
            let first = f.launch(request("k-1")).await.unwrap();
            std::fs::remove_dir(format!("{}/repo", f.home)).unwrap();
            let again = f.launch(request("k-1")).await.unwrap();
            assert_eq!(again, first);
        });
        assert_eq!(stub.launches.lock().unwrap().len(), 1);
        assert_eq!(f.types().len(), 3);
    }

    #[test]
    fn refuses_a_harness_the_environment_cant_run_before_recording_anything() {
        // A daemon serving Claude Code alone, as production serves every harness there is.
        let f = setup_with(Setup {
            harnesses: StubHarness::new(pull()).served_as(HarnessId::ClaudeCode),
            ..Setup::default()
        });
        let refused = runtime().block_on(f.launch(LaunchAgentRequest {
            harness: HarnessId::Codex,
            ..request("k-1")
        }));
        assert_eq!(
            refused,
            Err(AgentError::Unsupported(
                "this environment cannot run codex".to_owned()
            ))
        );
        assert_eq!(f.types(), Vec::<String>::new());
    }

    #[test]
    fn starts_claude_code_on_a_session_it_names_reading_its_prompt_from_the_file() {
        let f = setup_with(Setup {
            harnesses: production_for_test(),
            ..Setup::default()
        });
        let answer = runtime().block_on(f.launch(request("k-1"))).unwrap();
        let argv = f.spec(&answer).argv;
        let prompt = f
            .run
            .join(format!("prompts/{}.md", answer.agent_id.as_str()));
        let after = |flag: &str| {
            argv.iter()
                .position(|a| a == flag)
                .and_then(|i| argv.get(i + 1))
                .cloned()
        };
        assert_eq!(
            (
                argv.first().cloned(),
                after("--session-id"),
                after("--append-system-prompt-file")
            ),
            (
                Some("claude".to_owned()),
                Some("session-1".to_owned()),
                Some(prompt.to_string_lossy().into_owned())
            )
        );
        assert_eq!(f.last("agent.running")["externalRef"]["id"], "session-1");
    }

    /// What a launch by a person, and by an agent, is refused with where there is no hook client.
    fn refused_for(no_hook: NoHook) -> [Option<AgentError>; 2] {
        let f = setup_with(Setup {
            no_hook: Some(no_hook),
            ..Setup::default()
        });
        let agent = AgentId::parse("agent_0190c3b2a1d47a3b8c1d2e3f4a5b6c7d").unwrap();
        let refused = [None, Some(&agent)].map(|by| {
            let asked = request("k-1");
            runtime().block_on(f.agents.launch_as(&asked, by)).err()
        });
        assert_eq!(f.types(), Vec::<String>::new());
        refused
    }

    #[test]
    fn refuses_every_launch_while_no_hook_client_is_built_recording_nothing() {
        let why = "this daemon can't launch agents: bazhen-hook, which they report through, isn't \
                   built. Build it with make build-hook, then start the daemon again";
        let refused = Some(AgentError::Unavailable(why.to_owned()));
        assert_eq!(refused_for(NoHook::Unbuilt), [refused.clone(), refused]);
    }

    #[test]
    fn says_of_an_install_without_its_hook_client_to_install_again_and_to_an_agent_to_ask() {
        let gone = NoHook::Gone("/opt/bazhen/bazhen-hook".into());
        let why = "this daemon can't launch agents: /opt/bazhen/bazhen-hook isn't there, so this \
                   install of Bazhen is broken";
        assert_eq!(
            refused_for(gone),
            [
                format!("{why}: install Bazhen again"),
                format!("{why}. Only the person can mend that: ask them."),
            ]
            .map(|why| Some(AgentError::Unavailable(why)))
        );
    }

    #[test]
    fn records_a_refused_launch_as_failed_saying_why_secrets_taken_out_and_the_same_to_a_repeat() {
        let stub = StubHarness::refusing(LaunchError::Refused(
            "no such model; api_key = s3cr3t".to_owned(),
        ));
        let f = stubbed(&stub);
        let (first, again, agent) = runtime().block_on(async {
            let first = f.launch(request("k-1")).await;
            let again = f.launch(request("k-1")).await;
            let agent = f.last("agent.launched");
            (first, again, agent)
        });
        let id = f.events()[1].0.clone();
        assert_eq!(id, "agent.launched");
        let Err(AgentError::LaunchFailed { agent: failed, why }) = first else {
            panic!("launched: {first:?}");
        };
        assert_eq!(why, "no such model; api_key = [redacted]");
        assert_eq!(
            again,
            Err(AgentError::LaunchFailed {
                agent: failed.clone(),
                why: "an earlier attempt failed: no such model; api_key = [redacted]".to_owned(),
            })
        );
        assert_eq!(
            f.types(),
            ["environment.registered", "agent.launched", "agent.failed"]
        );
        assert_eq!(
            f.last("agent.failed"),
            serde_json::json!({"reason": "launch_rejected", "detail": "no such model; api_key = [redacted]"})
        );
        assert!(agent["terminalId"].is_string());
        assert_eq!(stub.launches.lock().unwrap().len(), 1);
        assert_eq!(f.prompts(), Vec::<String>::new());
        // Its token, which nothing started with, is gone too.
        assert_eq!(std::fs::read_dir(f.run.join("agents")).unwrap().count(), 0);
    }

    #[test]
    fn logs_a_refused_launch_with_its_agent_and_the_failure_secrets_taken_out() {
        let said = crate::testing::Said::default();
        let _logging = said.logging();
        let stub = StubHarness::refusing(LaunchError::Refused(
            "no such model; api_key = s3cr3t".to_owned(),
        ));
        let f = stubbed(&stub);
        let launched = runtime().block_on(f.launch(request("k-1")));
        let Err(AgentError::LaunchFailed { agent, .. }) = launched else {
            panic!("launched: {launched:?}");
        };
        let logged = said.text();
        assert!(!logged.contains("s3cr3t"), "{logged}");
        assert_eq!(
            said.times(&format!(
                "agent {agent} failed to launch: no such model; api_key = [redacted]"
            )),
            1,
            "{logged}"
        );
    }

    /// How the words begin that a start gets when its program can't be found.
    pub(crate) const UNFOUND: &str = "Bazhen can't find Claude Code: ";
    /// How they end for a person, and for an agent.
    pub(crate) const RESTART_IT: &str =
        "restart Bazhen there: `bazhen restart`. Agents and shells keep running.";
    pub(crate) const ASK_THEM: &str = "Only the person can do that: ask them.";

    /// A `PATH` of one folder, which holds a `wrapper` that runs, and no `claude`.
    pub(crate) fn no_claude() -> (TempDir, crate::env::Env) {
        use std::os::unix::fs::PermissionsExt as _;
        let bin = TempDir::new("no-claude");
        let wrapper = bin.path().join("wrapper");
        std::fs::write(&wrapper, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o755)).unwrap();
        let env = [("PATH".into(), bin.path().as_os_str().to_owned())].into();
        (bin, env)
    }

    #[test]
    fn starts_nothing_where_its_program_is_missing_and_leaves_a_launcher_to_fail_itself() {
        let (_bin, env) = no_claude();
        let why = |stub: &StubHarness, terminal: Option<TerminalError>, launch| {
            let f = setup_with(Setup {
                harnesses: stub.served_as(HarnessId::ClaudeCode),
                launchers: gateway(&["wrapper", "claude"]).on_path(),
                ..Setup::default()
            });
            f.agents.in_force().launchers.look_in(&env);
            f.fake.set(|state| state.creates_refused = terminal);
            let Err(AgentError::LaunchFailed { why, .. }) = runtime().block_on(f.launch(launch))
            else {
                panic!("launched");
            };
            let why = why.split_inclusive(": ").next().unwrap().to_owned();
            (why, stub.launches.lock().unwrap().len())
        };
        let works = StubHarness::new(pull());
        let down = StubHarness::refusing(LaunchError::Unavailable("no server".to_owned()));
        let refuses = StubHarness::refusing(LaunchError::Refused("no such model".to_owned()));
        let other = || Some(TerminalError::Other("no holder".to_owned()));
        assert_eq!(
            [
                why(&works, other(), request("k-1")),
                why(&down, None, request("k-1")),
                why(&refuses, None, request("k-1")),
                why(&works, other(), through_gateway("k-1")),
                why(&down, None, through_gateway("k-1")),
            ],
            [
                (UNFOUND, 0),
                (UNFOUND, 0),
                (UNFOUND, 0),
                ("no holder", 1),
                ("no server", 1),
            ]
            .map(|(why, asked)| (why.to_owned(), asked))
        );
    }

    #[test]
    fn tells_an_agent_whose_start_finds_no_program_to_ask_the_person_and_keeps_that() {
        let (_bin, env) = no_claude();
        let told = |by_agent: bool| {
            let f = stubbed(&StubHarness::new(pull()));
            let by = by_agent.then(|| f.launched_by(None, "k-1"));
            f.agents.in_force().launchers.look_in(&env);
            let refused = runtime().block_on(f.agents.launch_as(&request("k-2"), by.as_ref()));
            let Err(AgentError::LaunchFailed { why, .. }) = refused else {
                panic!("launched");
            };
            let kept = f.last("agent.failed")["detail"]
                .as_str()
                .unwrap()
                .to_owned();
            [why, kept].map(|said| [RESTART_IT, ASK_THEM].map(|end| said.ends_with(end)))
        };
        assert_eq!(
            [told(false), told(true)],
            [
                [[true, false], [false, true]],
                [[false, true], [false, true]],
            ]
        );
    }

    /// Which program of Bazhen's own a harness says isn't there, and how what is said of it ends for
    /// a person.
    pub(crate) const MISSING: &str = "/state/cli/bazhen isn't there";
    pub(crate) const START_IT: &str =
        "or install Bazhen again where that doesn't help. Agents and shells keep running.";

    #[test]
    fn tells_an_agent_whose_start_lacks_a_program_of_bazhens_to_ask_the_person_and_keeps_that() {
        let told = |by_agent: bool| {
            let missing = StubHarness::refusing(LaunchError::Missing(MISSING.to_owned()));
            let f = setup_with(Setup {
                harnesses: Harnesses::new(vec![
                    (HarnessId::ClaudeCode, Box::new(StubHarness::new(pull()))),
                    (HarnessId::Opencode, Box::new(missing)),
                ]),
                ..Setup::default()
            });
            let by = by_agent.then(|| f.launched_by(None, "k-1"));
            let asked = LaunchAgentRequest {
                harness: HarnessId::Opencode,
                ..request("k-2")
            };
            let refused = runtime().block_on(f.agents.launch_as(&asked, by.as_ref()));
            let Err(AgentError::LaunchFailed { why, .. }) = refused else {
                panic!("launched: {refused:?}");
            };
            let kept = f.last("agent.failed")["detail"]
                .as_str()
                .unwrap()
                .to_owned();
            [why, kept].map(|said| {
                assert!(said.starts_with(MISSING), "{said}");
                [START_IT, ASK_THEM].map(|end| said.ends_with(end))
            })
        };
        assert_eq!(
            [told(false), told(true)],
            [
                [[true, false], [false, true]],
                [[false, true], [false, true]],
            ]
        );
    }

    #[test]
    fn records_a_launch_the_runtime_refused_as_failed_and_gives_its_slot_back() {
        let f = setup_with(Setup {
            max: 1,
            ..Setup::default()
        });
        f.fake
            .set(|state| state.creates_refused = Some(crate::terminals::fake::refused()));
        let failed = runtime().block_on(f.launch(request("k-1")));
        assert!(
            matches!(failed, Err(AgentError::LaunchFailed { .. })),
            "{failed:?}"
        );
        assert_eq!(f.last("agent.failed")["reason"], "launch_rejected");
        assert_eq!(f.prompts(), Vec::<String>::new());
        f.fake.set(|state| state.creates_refused = None);
        assert!(runtime().block_on(f.launch(request("k-2"))).is_ok());
    }

    /// A daemon that dies mid-launch leaves its key's record saying nothing failed; the agent's
    /// own state says it did, once reconciliation settles it.
    #[test]
    fn answers_a_repeat_of_an_agent_recorded_failed_since_with_its_failure() {
        let f = stubbed(&StubHarness::refusing(LaunchError::Unavailable(
            "socket gone".to_owned(),
        )));
        let failed = runtime().block_on(f.launch(request("k-1")));
        let Err(AgentError::LaunchFailed { agent, .. }) = failed else {
            panic!("launched: {failed:?}");
        };
        let record = |failed: bool| {
            runtime().block_on(f.store.run(move |store| {
                store.write(|w| -> Result<(), OnceError> {
                    let mut kept: serde_json::Value = w.recall("k-1")?.unwrap();
                    kept["failed"] = serde_json::Value::Bool(failed);
                    w.remember("k-1", &kept)
                })
            }))
        };
        record(false).unwrap().unwrap();
        let again = runtime().block_on(f.launch(request("k-1")));
        assert_eq!(
            again,
            Err(AgentError::LaunchFailed {
                agent,
                why: "an earlier attempt failed: socket gone".to_owned(),
            })
        );
    }

    #[test]
    fn refuses_a_launch_past_the_budget_starting_and_recording_nothing() {
        let stub = StubHarness::new(pull());
        let f = setup_with(Setup {
            harnesses: stub.served_as(HarnessId::ClaudeCode),
            max: 1,
            ..Setup::default()
        });
        runtime().block_on(f.launch(request("k-1"))).unwrap();
        let before = f.types();
        let refused = runtime().block_on(f.launch(request("k-2")));
        assert!(matches!(refused, Err(AgentError::Limit(_))), "{refused:?}");
        assert_eq!(f.types(), before);
        assert_eq!(stub.launches.lock().unwrap().len(), 1);
        assert_eq!(f.prompts().len(), 1);
    }

    /// Agents whose layer gives each the folder of its project under `served`.
    pub(crate) fn given_folders(stub: &StubHarness, served: &Path) -> Fixture {
        let layer = crate::layer::Layer {
            folder: Some(|served, project| served.join("of").join(project)),
            ..crate::layer::Layer::named("work")
        };
        setup_with(Setup {
            harnesses: stub.served_as(HarnessId::ClaudeCode),
            folders: crate::layer::folders(&[layer], served, Path::new("/none"), true).unwrap(),
            told: crate::promised::Told::new(|_| "Your folder: {{folder}}".to_owned()),
            ..Setup::default()
        })
    }

    /// What each agent `stub` started was told, and what its file says.
    fn told_and_filed(stub: &StubHarness) -> Vec<(String, String)> {
        let launches = stub.launches.lock().unwrap();
        let read = |launch: &LaunchRequest| {
            let file = launch.instructions_file.clone().unwrap();
            let told = launch.instructions.clone().unwrap();
            (told, std::fs::read_to_string(file).unwrap())
        };
        launches.iter().map(read).collect()
    }

    #[test]
    fn tells_an_agent_its_project_s_folder_where_its_prompt_or_the_default_names_it() {
        let (stub, served) = (StubHarness::new(pull()), TempDir::new("served"));
        let f = given_folders(&stub, served.path());
        let asked = |key| LaunchAgentRequest {
            project: Some(NameOrNone::Name("larkspur".to_owned())),
            ..request(key)
        };
        runtime().block_on(f.launch(asked("k-1"))).unwrap();
        let given = Given {
            prompt: "Write in {{folder}}, only {{folder}}.".into(),
            labels: BTreeMap::new(),
            by_person: true,
            worktree: Worktree::Folder,
        };
        let nothing = |_: &bazhen_store::Writer<'_>, _: &AgentId| Ok::<(), Infallible>(());
        runtime()
            .block_on(
                f.agents
                    .launch_given(&asked("k-2"), given, None, unnamed(nothing)),
            )
            .unwrap();
        let folder = served.path().canonicalize().unwrap().join("of/larkspur");
        let folder = folder.display();
        assert_eq!(
            told_and_filed(&stub),
            [
                format!("Your folder: {folder}"),
                format!("Write in {folder}, only {folder}."),
            ]
            .map(|text| (text.clone(), text))
        );
    }

    #[test]
    fn tells_an_agent_the_name_its_launch_gives_it_and_keeps_and_hashes_that() {
        let stub = StubHarness::new(pull());
        let f = stubbed(&stub);
        let asked = |key, name: Option<&str>| LaunchAgentRequest {
            name: name.map(|name| AgentName::parse(name).unwrap()),
            ..request(key)
        };
        for (key, asked_name, named) in [
            ("k-1", Some("ada"), None),
            ("k-2", None, None),
            ("k-3", None, Some("T-1")),
        ] {
            let given = Given {
                prompt: "You are {{name}}.".into(),
                labels: BTreeMap::new(),
                by_person: true,
                worktree: Worktree::Folder,
            };
            let naming = move |_: &bazhen_store::Writer<'_>, _: &str| {
                Ok::<_, Infallible>(Naming {
                    name: named.and_then(|name| AgentName::parse(name).ok()),
                    worktree: false,
                    also: |_: &bazhen_store::Writer<'_>, _: &AgentId| Ok::<(), Infallible>(()),
                })
            };
            let asked = asked(key, asked_name);
            let launch = f.agents.launch_given(&asked, given, None, naming);
            let id = runtime().block_on(launch).unwrap().answer.agent_id;
            let launched = f.last("agent.launched");
            let text = format!("You are {}.", launched["name"].as_str().unwrap());
            let reader = f.store.reader().unwrap();
            let kept = reader.reads().given_prompt(id.as_str()).unwrap();
            assert_eq!(kept.as_ref(), Some(&text));
            assert_eq!(launched["promptHash"], crate::tokens::hash_of(&text));
            assert_eq!(told_and_filed(&stub).pop(), Some((text.clone(), text)));
        }
        let told: Vec<_> = told_and_filed(&stub)
            .into_iter()
            .map(|(told, _)| told)
            .collect();
        assert_eq!([&told[0], &told[2]], ["You are ada.", "You are T-1."]);
    }

    #[test]
    fn tells_an_agent_that_goes_without_a_folder_that_it_has_none() {
        let (stub, served) = (StubHarness::new(pull()), TempDir::new("served"));
        std::fs::write(served.path().join("of"), "a file").unwrap();
        let f = given_folders(&stub, served.path());
        runtime().block_on(f.launch(request("k-1"))).unwrap();
        let text = "Your folder: none, it couldn't be given".to_owned();
        assert_eq!(told_and_filed(&stub), [(text.clone(), text)]);
    }

    #[test]
    fn starts_each_agent_with_its_project_s_folder_which_it_makes() {
        let (stub, served) = (StubHarness::new(pull()), TempDir::new("served"));
        let f = given_folders(&stub, served.path());
        let served = served.path().canonicalize().unwrap();
        for (key, project) in [
            ("k-1", NameOrNone::Name("larkspur".to_owned())),
            ("k-2", NameOrNone::None),
        ] {
            let asked = LaunchAgentRequest {
                project: Some(project),
                ..request(key)
            };
            runtime().block_on(f.launch(asked)).unwrap();
        }
        let given: Vec<_> = stub
            .launches
            .lock()
            .unwrap()
            .iter()
            .map(|launch| PathBuf::from(launch.folder.clone().unwrap()))
            .collect();
        assert_eq!(given, [served.join("of/larkspur"), served.join("of")]);
        assert!(given.iter().all(|folder| folder.is_dir()));
    }

    #[test]
    fn starts_an_agent_without_its_folder_where_a_part_is_a_link_and_makes_nothing_there() {
        let (stub, served) = (StubHarness::new(pull()), TempDir::new("served"));
        let beside = TempDir::new("beside");
        std::os::unix::fs::symlink(beside.path(), served.path().join("of")).unwrap();
        let f = given_folders(&stub, served.path());
        runtime().block_on(f.launch(request("k-1"))).unwrap();
        assert_eq!(stub.launches.lock().unwrap()[0].folder, None);
        assert_eq!(std::fs::read_dir(beside.path()).unwrap().count(), 0);
    }

    #[test]
    fn starts_an_agent_without_its_folder_where_that_can_t_be_made() {
        let (stub, served) = (StubHarness::new(pull()), TempDir::new("served"));
        std::fs::write(served.path().join("of"), "a file").unwrap();
        let f = given_folders(&stub, served.path());
        runtime().block_on(f.launch(request("k-1"))).unwrap();
        assert_eq!(stub.launches.lock().unwrap()[0].folder, None);
    }

    #[test]
    fn starts_the_agent_with_what_it_is_told_from_a_private_file_and_keeps_it_for_its_restarts() {
        let stub = StubHarness::new(pull());
        let f = stubbed(&stub);
        let answer = runtime().block_on(f.launch(request("k-1"))).unwrap();
        let expected = "fleet";
        let launched = stub.launches.lock().unwrap()[0].clone();
        let file = launched.instructions_file.clone().unwrap();
        assert_eq!(
            (
                launched.instructions.as_deref(),
                std::fs::read_to_string(&file).unwrap(),
                launched.instructions_changed
            ),
            (Some(expected), expected.to_owned(), false)
        );
        assert_eq!(
            file,
            f.run
                .join(format!("prompts/{}.md", answer.agent_id.as_str()))
                .to_string_lossy()
        );
        let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(
            [mode(Path::new(&file)), mode(&f.run.join("prompts"))],
            [0o600, 0o700]
        );
        assert_eq!(
            f.last("agent.launched")["promptHash"],
            crate::tokens::hash_of(expected)
        );
        let kept = f
            .store
            .reader()
            .unwrap()
            .reads()
            .given_prompt(answer.agent_id.as_str())
            .unwrap();
        assert_eq!(kept.as_deref(), Some(expected));
    }

    #[test]
    fn refuses_a_directory_that_isnt_one_starting_and_recording_nothing() {
        let f = setup();
        let refused = runtime().block_on(f.launch(LaunchAgentRequest {
            cwd: "~/nowhere".to_owned(),
            ..request("k-1")
        }));
        assert_eq!(
            refused,
            Err(AgentError::Invalid("~/nowhere does not exist".to_owned()))
        );
        assert_eq!(f.types(), Vec::<String>::new());
    }

    #[test]
    fn refuses_a_launch_whose_prompt_cant_be_written_recording_and_starting_nothing() {
        let stub = StubHarness::new(pull());
        let f = stubbed(&stub);
        std::fs::create_dir_all(&f.run).unwrap();
        std::fs::write(f.run.join("prompts"), "not a directory").unwrap();
        let refused = runtime().block_on(f.launch(request("k-1")));
        assert!(
            matches!(&refused, Err(AgentError::Internal(why)) if why.contains("prompt can't be written")),
            "{refused:?}"
        );
        assert_eq!(f.types(), Vec::<String>::new());
        assert_eq!(stub.launches.lock().unwrap().len(), 0);
    }

    /// The project and name of each agent launched, in order.
    fn placed(f: &Fixture) -> Vec<(String, String)> {
        let text = |p: &serde_json::Value, field: &str| p[field].as_str().unwrap().to_owned();
        f.events()
            .into_iter()
            .filter(|(kind, _)| kind == "agent.launched")
            .map(|(_, p)| (text(&p, "project"), text(&p, "name")))
            .collect()
    }

    fn in_project(name: &str, key: &str) -> LaunchAgentRequest {
        LaunchAgentRequest {
            project: Some(NameOrNone::Name(name.to_owned())),
            ..request(key)
        }
    }

    /// Says what it is told of a start as the project, and refuses one that asks for "unknown".
    const TELLING: crate::layer::Layer = crate::layer::Layer {
        project: Some(|_, start| {
            let asked = match start.asked {
                Some(NameOrNone::Name(name)) if name == "unknown" => {
                    return Ok(Err("no project is named unknown".to_owned()));
                }
                Some(NameOrNone::Name(name)) => name.as_str(),
                Some(NameOrNone::None) => "none",
                None => "unsaid",
            };
            let by = start.by.map_or("a person", |_| "an agent");
            Ok(Ok(format!("{asked} by {by} in {}", folder_name(start.cwd))))
        }),
        ..crate::layer::Layer::named("work")
    };

    fn placing() -> Fixture {
        const SEGMENTS: &[bazhen_store::Segment] = &[TELLING.segment()];
        setup_with(Setup {
            layers: SEGMENTS,
            placing: &[TELLING],
            ..Setup::default()
        })
    }

    #[test]
    fn is_in_the_project_its_launch_names_or_in_none_where_no_layer_knows_projects() {
        let f = setup();
        runtime().block_on(async {
            f.launch(LaunchAgentRequest {
                cwd: "~/repo/".to_owned(),
                ..request("k-1")
            })
            .await
            .unwrap();
            f.launch(in_project("bazhen", "k-2")).await.unwrap();
        });
        assert_eq!(
            placed(&f),
            [("", "repo-agent-1"), ("bazhen", "bazhen-1")]
                .map(|(project, name)| (project.to_owned(), name.to_owned()))
        );
        assert_eq!(
            [
                folder_name("/"),
                folder_name("a/b//"),
                folder_name("~"),
                folder_name("x")
            ],
            ["", "b", "~", "x"]
        );
    }

    #[test]
    fn is_in_the_project_the_layer_says_told_what_was_asked_who_starts_it_and_where() {
        let f = placing();
        let previewed = runtime().block_on(async {
            let by = f.launch(request("k-1")).await.unwrap().agent_id;
            f.launch(in_project("lark", "k-2")).await.unwrap();
            let none = LaunchAgentRequest {
                project: Some(NameOrNone::None),
                ..request("k-3")
            };
            f.agents.launch_as(&none, Some(&by)).await.unwrap();
            f.agents
                .default_name(DefaultAgentNameRequest {
                    cwd: "~/repo".to_owned(),
                    project: None,
                })
                .await
                .unwrap()
        });
        let projects: Vec<_> = placed(&f).into_iter().map(|(project, _)| project).collect();
        assert_eq!(
            projects,
            [
                "unsaid by a person in repo",
                "lark by a person in repo",
                "none by an agent in repo"
            ]
        );
        assert_eq!(previewed.project, projects[0]);
    }

    #[test]
    fn records_nothing_for_a_launch_whose_project_the_layer_refuses_and_leaves_its_key_unused() {
        let f = placing();
        let before = f.types();
        let refused = runtime().block_on(f.launch(in_project("unknown", "k-1")));
        assert_eq!(
            refused,
            Err(AgentError::Invalid(
                "no project is named unknown".to_owned()
            ))
        );
        assert_eq!(f.types(), before);
        runtime()
            .block_on(f.launch(in_project("lark", "k-1")))
            .unwrap();
        assert_eq!(placed(&f).len(), 1);
    }

    #[test]
    fn answers_a_launch_repeated_that_a_daemon_before_projects_were_the_layers_recorded() {
        let f = placing();
        let kept = || {
            runtime()
                .block_on(f.store.run(|store| store.write(|w| w.recall("k-1"))))
                .unwrap()
                .unwrap()
                .unwrap()
        };
        let first = runtime().block_on(f.launch(request("k-1"))).unwrap();
        // The folder's name, as that daemon kept it, where the agent's own project is another.
        assert_eq!(kept()["request"]["project"], "repo");
        assert_eq!(runtime().block_on(f.launch(request("k-1"))).unwrap(), first);
        assert_eq!(placed(&f).len(), 1);
    }

    #[test]
    fn records_no_project_for_a_launch_that_asks_for_none_and_names_it_by_its_folder() {
        let f = setup();
        let none = |key: &str| LaunchAgentRequest {
            project: Some(NameOrNone::None),
            ..request(key)
        };
        let previewed = runtime()
            .block_on(f.agents.default_name(DefaultAgentNameRequest {
                cwd: "~/repo".to_owned(),
                project: Some(NameOrNone::None),
            }))
            .unwrap();
        runtime().block_on(async {
            f.launch(none("k-1")).await.unwrap();
            f.launch(request("k-2")).await.unwrap();
            f.launch(none("k-3")).await.unwrap();
        });
        let launched: Vec<_> = f
            .events()
            .into_iter()
            .filter(|(kind, _)| kind == "agent.launched")
            .map(|(_, p)| (p["project"].clone(), p["name"].clone()))
            .collect();
        assert_eq!(
            (previewed.project.as_str(), previewed.name.as_str()),
            ("", "repo-agent-1")
        );
        assert_eq!(
            launched,
            [
                ("", "repo-agent-1"),
                ("", "repo-agent-2"),
                ("", "repo-agent-3")
            ]
            .map(|(project, name)| (serde_json::json!(project), serde_json::json!(name)))
        );
    }

    #[test]
    fn never_gives_a_number_again_to_an_agent_in_no_project_once_its_name_is_free() {
        let f = setup();
        let next = runtime().block_on(async {
            f.launch(LaunchAgentRequest {
                project: Some(NameOrNone::None),
                ..request("k-1")
            })
            .await
            .unwrap();
            f.store
                .run(|store| {
                    store.write(|w| {
                        w.connection()
                            .execute("UPDATE agent_sessions SET name = 'moved'", ())
                    })
                })
                .await
                .unwrap()
                .unwrap();
            f.agents
                .default_name(DefaultAgentNameRequest {
                    cwd: "~/repo".to_owned(),
                    project: Some(NameOrNone::None),
                })
                .await
                .unwrap()
        });
        assert_eq!(next.name, "repo-agent-2");
    }

    #[test]
    fn answers_a_repeated_launch_in_no_project_and_refuses_its_key_for_one_in_the_folders() {
        let f = setup();
        let none = || LaunchAgentRequest {
            project: Some(NameOrNone::None),
            ..request("k-1")
        };
        let (first, again, other) = runtime().block_on(async {
            (
                f.launch(none()).await.unwrap(),
                f.launch(none()).await.unwrap(),
                f.launch(request("k-1")).await,
            )
        });
        assert_eq!(first, again);
        assert!(
            matches!(other, Err(AgentError::Idempotency(_))),
            "{other:?}"
        );
    }

    #[test]
    fn previews_the_name_and_project_a_launch_asking_for_no_name_then_takes() {
        let f = setup();
        let preview = |cwd: &str, project: Option<&str>| {
            let req = DefaultAgentNameRequest {
                cwd: cwd.to_owned(),
                project: project.map(|name| NameOrNone::Name(name.to_owned())),
            };
            let answer = runtime().block_on(f.agents.default_name(req)).unwrap();
            (answer.name, answer.project)
        };
        let owned = |name: &str, project: &str| (name.to_owned(), project.to_owned());
        let first = preview("~/repo/", None);
        runtime().block_on(f.launch(request("k-1"))).unwrap();
        let after_a_launch = preview("~/repo", None);
        runtime()
            .block_on(f.launch(named("k-2", "repo-agent-2")))
            .unwrap();
        let past_a_live_name = preview("~/repo", None);
        let asked_for_a_project = preview("~/repo", Some("bazhen"));
        let launched: Vec<_> = f
            .events()
            .into_iter()
            .filter(|(kind, _)| kind == "agent.launched")
            .map(|(_, p)| p["name"].clone())
            .collect();
        assert_eq!(
            [first, after_a_launch, past_a_live_name, asked_for_a_project],
            [
                owned("repo-agent-1", ""),
                owned("repo-agent-2", ""),
                owned("repo-agent-3", ""),
                owned("bazhen-1", "bazhen"),
            ]
        );
        assert_eq!(launched, ["repo-agent-1", "repo-agent-2"]);
    }

    #[test]
    fn refuses_a_default_name_for_a_folder_a_launch_would_refuse_and_records_nothing() {
        let f = setup();
        for cwd in ["~/no-such-folder", "repo"] {
            let previewed = runtime().block_on(f.agents.default_name(DefaultAgentNameRequest {
                cwd: cwd.to_owned(),
                project: None,
            }));
            let launched = runtime().block_on(f.launch(LaunchAgentRequest {
                cwd: cwd.to_owned(),
                ..request(cwd)
            }));
            assert!(
                matches!(&previewed, Err(AgentError::Invalid(_))),
                "{cwd}: {previewed:?}"
            );
            assert_eq!(previewed.err(), launched.err(), "{cwd}");
        }
        assert!(!f.types().iter().any(|kind| kind.starts_with("agent.")));
    }

    /// The stub, served as each harness in turn, for each way mail reaches it, is launched the
    /// same way every time: nothing in the daemon names a harness, and only the stub's own argv
    /// starts.
    #[test]
    fn launches_the_stub_the_same_way_whichever_harness_it_is_served_as() {
        let runs: Vec<_> = HarnessId::ALL
            .into_iter()
            .flat_map(|id| {
                [Delivery::Pull, Delivery::Push, Delivery::None].map(move |delivery| (id, delivery))
            })
            .map(|(id, delivery)| {
                let stub = StubHarness::new(bazhen_harness::Capabilities { delivery, ..pull() });
                let f = setup_with(Setup {
                    harnesses: stub.served_as(id),
                    ..Setup::default()
                });
                let answer = runtime()
                    .block_on(f.launch(LaunchAgentRequest {
                        harness: id,
                        ..request("k-1")
                    }))
                    .unwrap();
                let spec = f.spec(&answer);
                let calls: Vec<_> = stub
                    .launches
                    .lock()
                    .unwrap()
                    .iter()
                    .map(|l| {
                        let cwd = l.cwd.strip_prefix(&f.home).map(str::to_owned);
                        (cwd, l.name.clone(), l.instructions.clone())
                    })
                    .collect();
                (
                    answer.event_ids.len(),
                    f.types(),
                    spec.argv,
                    spec.env.into_keys().collect::<Vec<_>>(),
                    calls,
                    f.last("agent.running")["externalRef"]["id"].clone(),
                )
            })
            .collect();
        assert_eq!(runs[0].2, STUB_ARGV.map(str::to_owned).to_vec());
        assert!(runs.iter().all(|run| *run == runs[0]), "{runs:#?}");
    }

    #[test]
    fn forgets_when_a_refused_create_returned_once_its_terminal_is_proved_unstarted() {
        let f = setup_with(Setup::default());
        f.fake().set(|state| {
            state.creates_refused = Some(crate::terminals::fake::refused());
            state.hello_margin = std::time::Duration::from_secs(3600);
        });
        assert!(runtime().block_on(f.launch(request("k-1"))).is_err());
        let terminal = {
            let refused = f.agents.refused.lock().unwrap();
            refused.keys().next().unwrap().clone()
        };
        let anchored = |f: &Fixture| f.agents.refused.lock().unwrap().contains_key(&terminal);
        let early = (
            runtime().block_on(f.agents.unstarted(&terminal)),
            anchored(&f),
        );
        f.fake()
            .set(|state| state.hello_margin = std::time::Duration::ZERO);
        let late = (
            runtime().block_on(f.agents.unstarted(&terminal)),
            anchored(&f),
        );
        assert_eq!((early, late), ((false, true), (true, false)));
    }

    /// The login shells `agents.shell = "login"` hands the TUI's argv to as arguments. Every leg
    /// that runs this test has each on its PATH: the test image and Linux CI from apt, macOS CI
    /// with fish and a newer bash from brew, and zsh and sh its own.
    const LOGIN_SHELLS: [&str; 4] = ["fish", "bash", "zsh", "sh"];

    /// `name` as found on this test's PATH; a leg without it fails here rather than skipping it.
    fn on_path(name: &str) -> String {
        std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
            .map(|dir| dir.join(name))
            .find(|path| path.is_file())
            .unwrap_or_else(|| panic!("no {name} on PATH, which every leg running this test has"))
            .to_string_lossy()
            .into_owned()
    }

    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn hands_a_login_shell_every_argument_exactly_quotes_backslashes_and_dollars_included() {
        bazhen_test_signal::require_sandbox().unwrap();
        let hostile = [
            "it's",
            "say \"hi\"",
            "a\\b",
            "$HOME",
            "x;y",
            "#{pane_id}",
            "* ?",
            "--",
            "",
        ];
        let home = TempDir::new("login-shell");
        let printed = LOGIN_SHELLS.map(|shell| {
            let argv = login_argv(
                &on_path(shell),
                ["printf", "<%s>\\n"]
                    .into_iter()
                    .chain(hostile)
                    .map(str::to_owned)
                    .collect(),
            );
            let out = std::process::Command::new(&argv[0])
                .args(&argv[1..])
                .env_clear()
                .env("PATH", std::env::var_os("PATH").unwrap_or_default())
                .env("HOME", home.path())
                .stdin(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .output()
                .unwrap();
            (shell, String::from_utf8_lossy(&out.stdout).into_owned())
        });
        let expected = hostile.map(|arg| ["<", arg, ">\n"].concat()).concat();
        assert_eq!(printed, LOGIN_SHELLS.map(|shell| (shell, expected.clone())));
    }
}
