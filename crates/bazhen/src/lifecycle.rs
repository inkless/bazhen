//! The verbs that run an agent's life: launch one, close it, start it again, and signal it. Each
//! is one call to the daemon, which decides whether the caller may make it and whether the agent
//! is in a state that takes it.

use std::io::{self, IsTerminal as _};
use std::thread::sleep;
use std::time::Duration;

use bazhen_protocol::agents::{
    Agent, AgentCommandResponse, AgentState, CallerResponse, CloseAgentRequest, EFFORT_UNCHECKED,
    HarnessId, LaunchAgentRequest, LaunchAgentResponse, LauncherStarted, LaunchersResponse,
    ListedLauncher, PastSessionsResponse, PermissionMode, RelaunchAgentRequest,
    RemoteSessionsResponse, RemoteStart, RespawnAgentRequest, RestartAgentRequest, Signal,
    SignalAgentRequest, StartDetail, StateSnapshot, typed,
};
use bazhen_protocol::ids::AgentId;
use bazhen_protocol::names::{
    Effort, LauncherName, ModelName, NameOrNone, PAST_SESSION_ID_RULE, PastSessionId, Preset,
};
use bazhen_protocol::shells::Shell;
use serde::Serialize;

use crate::args::Parsed;
use crate::call::{CALL, Daemon, Failed, START, closes_within};
use crate::connect::{connect, or_connect};
use crate::fmt::{encode_uri_component, printable};
use crate::out::Out;
use crate::target::without_at;
use crate::tasks::{Step, Stop, agent_ref, effort, key, model, need, new_name, start_dir, usage};
use crate::{AGENTS_USAGE, Exit};

/// How long the command a launcher runs is shown at a terminal before its first start.
const TO_READ: Duration = Duration::from_secs(3);

/// The options each verb takes beside `--json`; `--home` and `--port` are every verb's.
fn options(verb: &str) -> &'static [&'static str] {
    match verb {
        "launch" => &[
            "dir",
            "name",
            "project",
            "as",
            "compact-window",
            "model",
            "effort",
            "permission-mode",
            "session",
        ],
        "sessions" => &["dir", "search"],
        "close" => &["confirm-busy", "force"],
        "restart" => &["confirm-busy"],
        "relaunch" => &["fresh"],
        _ => &[],
    }
}

/// Runs the lifecycle verb the command line names, and says how it went.
pub(crate) fn run(p: &Parsed, daemon: &Daemon, out: &mut Out) -> Result<Exit, Failed> {
    match verb(p, daemon, out) {
        Ok(Said::Done(text)) => answer(Ok(text), AGENTS_USAGE, out),
        Ok(Said::Starting {
            json: Some(json), ..
        }) => {
            out.line(&json);
            Ok(Exit::TimedOut)
        }
        Ok(Said::Starting { json: None, said }) => {
            out.err(&said);
            Ok(Exit::TimedOut)
        }
        Err(stop) => answer(Err(stop), AGENTS_USAGE, out),
    }
}

/// What a verb has to say: its answer, or that the agent it starts is starting still, or may
/// yet start, once its call ended unanswered, which exits as a wait that ran out does.
enum Said {
    Done(String),
    /// `said` for the person, or `json` with `--json`.
    Starting {
        said: String,
        json: Option<String>,
    },
}

impl Said {
    /// The agent starting still, `starting` saying what its start is doing if it is known.
    fn starting(
        label: &str,
        id: &str,
        starting: Option<&StartDetail>,
        json: Option<String>,
    ) -> Self {
        let doing = starting.map_or_else(String::new, |s| format!(", {}", printable(&s.doing)));
        Self::Starting {
            said: format!(
                "{label} is starting still{doing}: bazhen agents wait {id} running waits for it"
            ),
            json,
        }
    }
}

/// Prints what a verb answered, or why it stopped, with `usage_text` under a usage mistake.
pub(crate) fn answer(step: Step<String>, usage_text: &str, out: &mut Out) -> Result<Exit, Failed> {
    match step {
        Ok(text) => {
            out.line(&text);
            Ok(Exit::Done)
        }
        Err(Stop::Usage(message)) => {
            out.err(&format!("{message}\n{usage_text}"));
            Ok(Exit::Usage)
        }
        Err(Stop::NotHere(message)) => {
            out.err(&message);
            Ok(Exit::Usage)
        }
        Err(Stop::Unreadable(message) | Stop::Refused(message)) => {
            out.err(&message);
            Ok(Exit::Failed)
        }
        Err(Stop::Unfinished(message)) => {
            out.err(&message);
            Ok(Exit::TimedOut)
        }
        Err(Stop::Call(failed)) => Err(failed),
    }
}

/// A command on an agent that runs, as the command line gives it.
#[derive(Debug, Clone, Copy)]
enum Command {
    Close { force: bool, confirm_busy: bool },
    Respawn,
    Restart { confirm_busy: bool },
    Relaunch { fresh: bool },
    Signal(Signal),
}

impl Command {
    fn parse(p: &Parsed, name: &str) -> Step<Self> {
        Ok(match name {
            "close" => Self::Close {
                force: p.has("force"),
                confirm_busy: p.has("confirm-busy"),
            },
            "respawn" => Self::Respawn,
            "restart" => Self::Restart {
                confirm_busy: p.has("confirm-busy"),
            },
            "relaunch" => Self::Relaunch {
                fresh: p.has("fresh"),
            },
            "signal" => Self::Signal(signal_named(need(p.word(2), "the signal")?)?),
            other => return usage(format!("unknown verb {other}")),
        })
    }

    /// Whether the command starts the agent's harness, which the daemon answers once it is set up.
    fn starts(self) -> bool {
        matches!(
            self,
            Self::Respawn | Self::Restart { .. } | Self::Relaunch { .. }
        )
    }

    /// How long the command may take on the agent `id`: a close ends its shells too.
    fn within(self, state: &StateSnapshot, id: &AgentId) -> Duration {
        match self {
            Self::Close { .. } => closes_within(1 + open_beside(state, id)),
            _ if self.starts() => START,
            _ => CALL,
        }
    }

    /// Sends the command for the agent `id`, at `generation`, as `idempotency_key`, a start with
    /// the digest of the launcher the person was shown.
    fn send(
        self,
        daemon: &Daemon,
        id: &str,
        generation: u64,
        idempotency_key: String,
        launcher_digest: Option<String>,
        within: Duration,
    ) -> Step<AgentCommandResponse> {
        let path = |action: &str| format!("/v1/agents/{}/{action}", encode_uri_component(id));
        let sent = match self {
            Self::Close {
                force,
                confirm_busy,
            } => daemon.post(
                &path("close"),
                &CloseAgentRequest {
                    idempotency_key,
                    generation,
                    force: force.then_some(true),
                    keep_shells: None,
                    confirm_busy: confirm_busy.then_some(true),
                    confirmed_busy: None,
                },
                within,
            ),
            Self::Respawn => daemon.post(
                &path("respawn"),
                &RespawnAgentRequest {
                    idempotency_key,
                    generation,
                    launcher_digest,
                },
                within,
            ),
            Self::Restart { confirm_busy } => daemon.post(
                &path("restart"),
                &RestartAgentRequest {
                    idempotency_key,
                    generation,
                    launcher_digest,
                    confirm_busy: confirm_busy.then_some(true),
                },
                within,
            ),
            Self::Relaunch { fresh } => daemon.post(
                &path("relaunch"),
                &RelaunchAgentRequest {
                    idempotency_key,
                    generation,
                    fresh: fresh.then_some(true),
                    launcher_digest,
                },
                within,
            ),
            Self::Signal(signal) => daemon.post(
                &path("signal"),
                &SignalAgentRequest {
                    idempotency_key,
                    generation,
                    signal,
                },
                within,
            ),
        };
        Ok(sent?)
    }

    /// What the command did, said of the agent `label`.
    fn done(self, label: &str) -> String {
        match self {
            Self::Close { .. } => format!("closed {label}"),
            Self::Respawn => format!("respawned {label}"),
            Self::Restart { .. } => format!("restarted {label}"),
            Self::Relaunch { .. } => format!("relaunched {label}"),
            Self::Signal(signal) => format!("sent {} to {label}", signal.as_str()),
        }
    }
}

fn verb(p: &Parsed, daemon: &Daemon, out: &mut Out) -> Step<Said> {
    let name = p.word(0).unwrap_or_default();
    let own = options(name);
    if let Some(other) = p
        .given()
        .find(|o| !own.contains(o) && !["json", "home", "port"].contains(o))
    {
        return usage(format!("agents {name} takes no --{other}"));
    }
    let words = if name == "signal" { 3 } else { 2 };
    if let Some(extra) = p.word(words) {
        return usage(format!("agents {name} takes no {extra}"));
    }
    if name == "launch" {
        return launch(p, daemon, out);
    }
    if name == "sessions" {
        return sessions(p, daemon, out);
    }
    if name == "connect" {
        return connect(p, daemon, out).map(Said::Done);
    }
    let json = p.has("json");
    let given = agent_ref(p.word(1), "the agent")?;
    let command = Command::parse(p, name)?;
    let state: StateSnapshot = daemon.get("/v1/state", CALL)?;
    let agent = find(&state, given.as_str())?;
    let label = label(agent);
    let Some(generation) = agent.generation else {
        return Err(Stop::Refused(format!("{label} has no terminal yet")));
    };
    let id = agent.id.as_str();
    let idempotency_key = key()?;
    let through = match &agent.launcher {
        Some(name) if command.starts() && by_person(daemon)? => listed_as(daemon, name),
        _ => None,
    };
    if let Some(launcher) = &through {
        show_first(launcher, out);
    }
    let digest = through.and_then(|launcher| launcher.digest);
    let r = match command.send(
        daemon,
        id,
        generation,
        idempotency_key.clone(),
        digest.clone(),
        command.within(&state, &agent.id),
    ) {
        Err(Stop::Call(Failed::NotRunning)) if command.starts() => {
            let sent = (id, generation, idempotency_key, digest);
            return unanswered(daemon, command, sent, json);
        }
        Err(Stop::Call(Failed::NotRunning)) if matches!(command, Command::Close { .. }) => {
            let r = close_unanswered(daemon, command, id, generation, idempotency_key)?;
            return said(command, agent, &r, json);
        }
        sent => sent.map_err(|stop| match command {
            Command::Close { confirm_busy, .. } => {
                how_to_close_busy(still_closing(stop), confirm_busy)
            }
            Command::Restart { confirm_busy } => confirming_busy(
                stop,
                confirm_busy,
                "restart it with --confirm-busy to stop what it is doing",
            ),
            _ => stop,
        })?,
    };
    said(command, agent, &r, json)
}

/// What `command` answered `r`, said of `agent`.
fn said(command: Command, agent: &Agent, r: &AgentCommandResponse, json: bool) -> Step<Said> {
    let label = label(agent);
    Ok(Said::Done(if json {
        pretty(r)?
    } else if r.event_ids.is_empty() {
        format!("{label}: nothing to do")
    } else {
        command.done(&label)
    }))
}

/// Whether the daemon takes this command's calls to be a person's, not an agent's.
pub(crate) fn by_person(daemon: &Daemon) -> Step<bool> {
    let caller: CallerResponse = daemon.get("/v1/caller", CALL)?;
    Ok(caller.agent_id.is_none())
}

/// The launcher `name` as the daemon lists it; none when the list can't be read or doesn't name
/// it, which the start itself will say.
fn listed_as(daemon: &Daemon, name: &LauncherName) -> Option<ListedLauncher> {
    let listed: LaunchersResponse = daemon.get("/v1/launchers", CALL).ok()?;
    listed.launchers.into_iter().find(|l| l.name == *name)
}

/// Shows what a person's first start through `launcher` as it is now is about to run, before it
/// runs, and at a terminal leaves them time to stop it: the daemon starts it even if they stop
/// waiting. One that can't be used runs nothing, which the start itself will say.
pub(crate) fn show_first(launcher: &ListedLauncher, out: &mut Out) {
    let connects = launcher
        .connect
        .as_ref()
        .map_or_else(String::new, |connect| {
            format!(" Connecting would run {}.", printable(&typed(connect)))
        });
    show_first_of(launcher, &launcher.command, &connects, out);
}

/// The same of `command`, which is one of the launcher's, and then `more`.
pub(crate) fn show_first_of(
    launcher: &ListedLauncher,
    command: &[String],
    more: &str,
    out: &mut Out,
) {
    if launcher.problem.is_some() {
        return;
    }
    let runs = printable(&typed(command));
    match launcher.started {
        LauncherStarted::Yes => return,
        LauncherStarted::No => out.err(&format!("This runs {runs}.{more}")),
        LauncherStarted::Changed => out.err(&format!(
            "The launcher {} has changed since you last started it. It now runs {runs}.{more}",
            launcher.name
        )),
    }
    if io::stderr().is_terminal() {
        out.err(&format!(
            "Starting in {} seconds: Ctrl-C stops it.",
            TO_READ.as_secs()
        ));
        sleep(TO_READ);
    }
}

/// How many shells beside the agent `id` a close of it ends too.
fn open_beside(state: &StateSnapshot, id: &AgentId) -> usize {
    let beside = |s: &&Shell| s.linked_agent_id.as_ref() == Some(id) && !s.state.ended();
    state.shells.iter().filter(beside).count()
}

/// What a close whose call ended unanswered came to, sent for the agent `id` at `generation`: the
/// first answer, asked for again by its key, once the agent and its shells are closed. Until then
/// it says where the close stands, which the daemon goes on with whether or not its caller waits.
fn close_unanswered(
    daemon: &Daemon,
    command: Command,
    id: &str,
    generation: u64,
    idempotency_key: String,
) -> Step<AgentCommandResponse> {
    let state: StateSnapshot = daemon.get("/v1/state", CALL)?;
    let agent = find(&state, id)?;
    let label = label(agent);
    Err(Stop::Unfinished(match agent.state {
        AgentState::Closed if open_beside(&state, &agent.id) == 0 => {
            return command.send(daemon, id, generation, idempotency_key, None, CALL);
        }
        AgentState::Closed => format!(
            "{label} is closed, but not all its shells yet. Bazhen finishes that by itself once \
             their terminals answer."
        ),
        AgentState::Closing => closing_still(&label, "agents", id),
        _ => close_not_begun(&label, "agents"),
    }))
}

/// What is said of a close that the daemon has recorded and not finished: `noun` are what `id` is
/// one of, as the command line names them.
pub(crate) fn closing_still(label: &str, noun: &str, id: &str) -> String {
    format!(
        "{label} is still closing. Bazhen finishes the close by itself once the terminal answers. \
         To wait for it: bazhen {noun} wait {id} ended"
    )
}

/// What is said of a close the daemon hasn't answered, and nothing shows it began.
pub(crate) fn close_not_begun(label: &str, noun: &str) -> String {
    format!(
        "Bazhen hasn't answered yet, and may still close {label}. bazhen {noun} shows where it \
         stands."
    )
}

/// Where a start whose call ended unanswered left the agent `id`, sent at `generation`: the
/// daemon runs a command to its end whether or not its caller waits.
fn unanswered(
    daemon: &Daemon,
    command: Command,
    (id, generation, idempotency_key, digest): (&str, u64, String, Option<String>),
    json: bool,
) -> Step<Said> {
    let state: StateSnapshot = daemon.get("/v1/state", CALL)?;
    let agent = find(&state, id)?;
    let label = label(agent);
    if agent.start_requested_at.is_some() {
        let json = json.then(|| pretty(agent)).transpose()?;
        return Ok(Said::starting(&label, id, agent.starting.as_ref(), json));
    }
    // Sent again with its key, a command that took is answered as it was, and one that didn't
    // is refused, as the agent has moved on. At the generation it was sent at, a start that
    // failed records no key and would run again, and one queued behind the agent's turn may yet
    // run: neither is sent again, nor called failed.
    if agent.generation.is_some_and(|g| g > generation) {
        let r = command.send(daemon, id, generation, idempotency_key, digest, START)?;
        return said(command, agent, &r, json);
    }
    let asked = match command {
        Command::Relaunch { .. } => "relaunch",
        Command::Restart { .. } => "restart",
        Command::Close { .. } | Command::Respawn | Command::Signal(_) => "respawn",
    };
    Ok(Said::Starting {
        said: format!(
            "{label}: the daemon hasn't answered the {asked}, and may still start the agent: \
             bazhen agents shows where it stands"
        ),
        json: json.then(|| pretty(agent)).transpose()?,
    })
}

/// `agents sessions`: the past sessions on the harness of the folder `--dir` names, else where
/// it runs, newest first.
fn sessions(p: &Parsed, daemon: &Daemon, out: &mut Out) -> Step<Said> {
    let (harness, launcher) = started_on(need(p.word(1), "the harness")?, daemon)?;
    if let Some(launcher) = &launcher {
        return sessions_through(launcher, p, daemon, out);
    }
    if p.has("search") {
        return usage("agents sessions takes --search only with a launcher".to_owned());
    }
    let cwd = start_dir(p.value("dir").unwrap_or("."));
    let path = format!(
        "/v1/harnesses/{}/sessions?cwd={}",
        harness.as_str(),
        encode_uri_component(&cwd)
    );
    let listed: PastSessionsResponse = daemon.get(&path, CALL)?;
    if p.has("json") {
        return Ok(Said::Done(pretty(&listed)?));
    }
    if listed.sessions.is_empty() {
        return Ok(Said::Done(format!(
            "no past sessions on {} in {}",
            harness.as_str(),
            printable(&cwd)
        )));
    }
    let lines: Vec<String> = listed
        .sessions
        .iter()
        .map(|s| {
            let held = s
                .held_by
                .as_ref()
                .map_or_else(|| "-".to_owned(), ToString::to_string);
            let title = s.title.as_deref().map_or_else(String::new, printable);
            format!("{}  {}  {held}  {title}", s.id.as_str(), s.updated_at)
                .trim_end()
                .to_owned()
        })
        .collect();
    Ok(Said::Done(lines.join("\n")))
}

/// `agents sessions <launcher>`: the sessions on that launcher's own computer, newest first. The
/// daemon runs its command to ask, so a person is shown it first, as before a start.
fn sessions_through(
    launcher: &ListedLauncher,
    p: &Parsed,
    daemon: &Daemon,
    out: &mut Out,
) -> Step<Said> {
    if p.has("dir") {
        return usage("agents sessions takes --dir only with a harness".to_owned());
    }
    let search = p.value("search").map(|words| ("search", words));
    let shown = launcher.digest.as_deref().filter(|_| launcher.remote);
    let shown = match shown {
        Some(digest) if by_person(daemon)? => Some(("digest", digest)),
        _ => None,
    };
    if shown.is_some() {
        show_first(launcher, out);
    }
    let query: Vec<String> = [search, shown]
        .into_iter()
        .flatten()
        .map(|(name, value)| format!("{name}={}", encode_uri_component(value)))
        .collect();
    let mark = if query.is_empty() { "" } else { "?" };
    let path = format!(
        "/v1/launchers/{}/sessions{mark}{}",
        launcher.name,
        query.join("&")
    );
    let listed: Result<RemoteSessionsResponse, _> = daemon.get(&path, START);
    let listed = listed.map_err(|failed| or_connect(failed, launcher, shown.is_some()))?;
    if p.has("json") {
        return Ok(Said::Done(pretty(&listed)?));
    }
    if listed.sessions.is_empty() {
        let such = if search.is_some() { "such " } else { "" };
        return Ok(Said::Done(format!(
            "no {such}sessions on {}",
            launcher.name
        )));
    }
    let lines: Vec<String> = listed
        .sessions
        .iter()
        .map(|s| {
            let doing = if s.working { "working" } else { "idle" };
            let held = s.held_by.as_ref().map_or("-", |id| id.as_str());
            let (folder, title) = (printable(&s.folder), printable(&s.title));
            format!(
                "{}  {}  {doing}  {folder}  {held}  {title}",
                s.id, s.updated_at
            )
            .trim_end()
            .to_owned()
        })
        .collect();
    Ok(Said::Done(lines.join("\n")))
}

/// The harness the launcher `name` starts, and the launcher as the daemon's `config.toml` gives it,
/// refused when it can't be used.
pub(crate) fn through(daemon: &Daemon, name: &LauncherName) -> Step<(HarnessId, ListedLauncher)> {
    look_up(daemon, name, || format!("no launcher is named {name}"))
}

/// As [`through`], refused as `unknown` says, with the launchers there are, when none has the name.
fn look_up(
    daemon: &Daemon,
    name: &LauncherName,
    unknown: impl FnOnce() -> String,
) -> Step<(HarnessId, ListedLauncher)> {
    let listed: LaunchersResponse = daemon.get("/v1/launchers", CALL)?;
    let Some(found) = listed.launchers.iter().find(|l| l.name == *name) else {
        return usage(format!("{}, and {}", unknown(), launchers_named(&listed)));
    };
    match found.harness {
        Some(harness) => Ok((harness, found.clone())),
        None => usage(unusable(found)),
    }
}

/// Why a launcher `config.toml` names can't be used.
fn unusable(launcher: &ListedLauncher) -> String {
    format!(
        "the launcher {} in config.toml can't be used: {}",
        launcher.name,
        launcher
            .problem
            .as_deref()
            .map_or_else(String::new, printable)
    )
}

/// The launchers there are, for one who named none of them.
fn launchers_named(listed: &LaunchersResponse) -> String {
    let named: Vec<&str> = listed.launchers.iter().map(|l| l.name.as_str()).collect();
    if named.is_empty() {
        "config.toml names no launcher".to_owned()
    } else {
        format!("the launchers in config.toml are {}", named.join(", "))
    }
}

/// What `given` starts an agent on: a harness by its own name, or the one a launcher in the daemon's
/// `config.toml` starts, through it.
pub(crate) fn started_on(
    given: &str,
    daemon: &Daemon,
) -> Step<(HarnessId, Option<ListedLauncher>)> {
    if let Some(harness) = HarnessId::parse(given) {
        return Ok((harness, None));
    }
    let unknown = || format!("the harness is {}, not {}", harnesses(), printable(given));
    let Some(name) = LauncherName::parse(given) else {
        return usage(unknown());
    };
    let (harness, launcher) = look_up(daemon, &name, unknown)?;
    Ok((harness, Some(launcher)))
}

/// The harnesses there are, for one who named none of them.
pub(crate) fn harnesses() -> String {
    HarnessId::ALL.map(HarnessId::as_str).join(" or ")
}

fn launch(p: &Parsed, daemon: &Daemon, out: &mut Out) -> Step<Said> {
    let (harness, launcher) = started_on(need(p.word(1), "the harness")?, daemon)?;
    let name = p.value("name").map(new_name).transpose()?;
    let preset = p
        .value("as")
        .map(|r| {
            Preset::parse(r).map_or_else(
                || usage(format!("--as is a preset bazhen presets lists, not {r}")),
                Ok,
            )
        })
        .transpose()?;
    let compact_window_tokens = p.value("compact-window").map(compact_window).transpose()?;
    let model = p.value("model").map(model).transpose()?;
    let effort = p.value("effort").map(effort).transpose()?;
    let permission_mode = p
        .value("permission-mode")
        .map(|m| permission_mode(harness, m))
        .transpose()?;
    let elsewhere = launcher.as_ref().is_some_and(|launcher| launcher.remote);
    // A folder or a session there: none of this computer says anything of one.
    let remote = RemoteStart {
        folder: p.value("dir").map(str::to_owned),
        session: p.value("session").map(str::to_owned),
    };
    let session = p.value("session").filter(|_| !elsewhere);
    let session = session.map(past_session).transpose()?;
    // What a launcher runs is shown to a person, never to an agent.
    let shown = match &launcher {
        Some(launcher) if by_person(daemon)? => Some(launcher),
        _ => None,
    };
    let request = LaunchAgentRequest {
        idempotency_key: key()?,
        harness,
        cwd: start_dir(p.value("dir").filter(|_| !elsewhere).unwrap_or(".")),
        project: p
            .value("project")
            .map(|name| NameOrNone::Name(name.to_owned())),
        cols: None,
        rows: None,
        name: name.clone(),
        compact_window_tokens,
        model,
        effort,
        permission_mode,
        session,
        instructions: None,
        launcher: launcher.as_ref().map(|l| l.name.clone()),
        launcher_digest: shown.and_then(|l| l.digest.clone()),
        remote: (elsewhere && remote != RemoteStart::default()).then_some(remote),
    };
    let in_none = elsewhere && shown.is_some() && request.project.is_none();
    if let Some(launcher) = shown {
        show_first(launcher, out);
    }
    // A launch from a preset is the work layer's, which words the preset's prompt.
    let route = preset.map_or_else(
        || "/v1/agents".to_owned(),
        |preset| format!("/v1/presets/{}/agents", preset.as_str()),
    );
    let (r, cut): (LaunchAgentResponse, bool) = match daemon.post(&route, &request, START) {
        Ok(r) => (r, false),
        // The daemon launches whether or not its caller waits. Asked again with its key, it
        // answers at once with how far the launch got, or why it failed, and never launches
        // a second agent.
        Err(Failed::NotRunning) => (daemon.post(&route, &request, START)?, true),
        Err(failed) => {
            return Err(match &launcher {
                Some(launcher) => or_connect(failed, launcher, shown.is_some()),
                None => failed.into(),
            });
        }
    };
    let label = match name {
        Some(name) => format!("{} ({})", printable(name.as_str()), r.agent_id),
        None => r.agent_id.to_string(),
    };
    let json = p.has("json").then(|| pretty(&r)).transpose()?;
    // Until its start settles, a launch's only event is `agent.launched`.
    if cut && r.event_ids.len() < 2 {
        let id = r.agent_id.as_str();
        // The launch's answer doesn't say what it is doing; a daemon that can't be asked leaves
        // it unsaid.
        let state: Option<StateSnapshot> = daemon.get("/v1/state", CALL).ok();
        let starting = state
            .as_ref()
            .and_then(|state| find(state, id).ok())
            .and_then(|agent| agent.starting.as_ref());
        return Ok(Said::starting(&label, id, starting, json));
    }
    Ok(Said::Done(json.unwrap_or_else(|| {
        let project = if in_none {
            ", in no project: --project puts one in a project"
        } else {
            ""
        };
        let own = p
            .has("session")
            .then(|| names_own(daemon, harness, launcher.as_ref()));
        let on = ran_on(&r, own.flatten().as_deref());
        let unchecked = if r.effort_unchecked {
            format!("\n{EFFORT_UNCHECKED}")
        } else {
            String::new()
        };
        format!("launched {label}{on}{project}{unchecked}")
    })))
}

/// Who names a model or an effort for the new sessions that a start through `launcher`, or else on
/// `harness` by itself, begins; none where nobody does.
fn names_own(
    daemon: &Daemon,
    harness: HarnessId,
    launcher: Option<&ListedLauncher>,
) -> Option<String> {
    if let Some(launcher) = launcher {
        let names = launcher.model.is_some() || launcher.effort.is_some();
        return names.then(|| format!("{} names", launcher.name));
    }
    let listed: LaunchersResponse = daemon.get("/v1/launchers", CALL).ok()?;
    let own = listed.harnesses.iter().find(|own| own.harness == harness)?;
    let names = own.model.is_some() || own.effort.is_some();
    names.then(|| format!("config.toml names for {}", harness.as_str()))
}

/// What the agent of `r` was started on, with that it isn't what `own` names where it went on with a
/// session: what that names is for new ones.
fn ran_on(r: &LaunchAgentResponse, own: Option<&str>) -> String {
    let on = on_model(r.model.as_ref(), r.effort.as_ref());
    let Some(names) = own else {
        return on;
    };
    let own = if on.is_empty() {
        " on the session's own model"
    } else {
        &on
    };
    format!("{own}: the model and effort {names} are for new sessions")
}

/// The words for the `model` and `effort` an agent was started on; empty for none.
pub(crate) fn on_model(model: Option<&ModelName>, effort: Option<&Effort>) -> String {
    let model = model.map(|model| format!(" on {}", model.as_str()));
    let effort = effort.map(|effort| format!(" at {} effort", effort.as_str()));
    model.unwrap_or_default() + &effort.unwrap_or_default()
}

/// `--session`, the id of a past session on this computer.
fn past_session(given: &str) -> Step<PastSessionId> {
    PastSessionId::parse(given).map_or_else(
        || {
            usage(format!(
                "--session: {PAST_SESSION_ID_RULE}, not {}",
                printable(given)
            ))
        },
        Ok,
    )
}

/// `--permission-mode`, one of the modes `harness` takes.
fn permission_mode(harness: HarnessId, given: &str) -> Step<PermissionMode> {
    if let Some(mode) = PermissionMode::parse(given).filter(|m| m.fits(harness)) {
        return Ok(mode);
    }
    let fit: Vec<&str> = PermissionMode::ALL
        .into_iter()
        .filter(|m| m.fits(harness))
        .map(PermissionMode::as_str)
        .collect();
    usage(format!(
        "--permission-mode for {} is {}, not {}",
        harness.as_str(),
        fit.join(", "),
        printable(given)
    ))
}

/// The fewest and most tokens a compaction window may be: Claude Code takes no fewer.
const COMPACT_WINDOW: std::ops::RangeInclusive<u32> = 100_000..=10_000_000;

/// `--compact-window`, whole tokens within `COMPACT_WINDOW`.
fn compact_window(given: &str) -> Step<u32> {
    given
        .bytes()
        .all(|b| b.is_ascii_digit())
        .then(|| given.parse::<u32>().ok())
        .flatten()
        .filter(|n| COMPACT_WINDOW.contains(n))
        .map_or_else(
            || {
                usage(format!(
                    "--compact-window is whole tokens, {} to {}, not {given}",
                    COMPACT_WINDOW.start(),
                    COMPACT_WINDOW.end()
                ))
            },
            Ok,
        )
}

/// A close the daemon recorded but couldn't finish yet is no refusal: it says what the daemon says
/// of it, in its words alone.
pub(crate) fn still_closing(stop: Stop) -> Stop {
    match stop {
        Stop::Call(Failed::Rejected(rejection)) => match rejection.closing() {
            Some(said) => Stop::Unfinished(said),
            None => Stop::Call(Failed::Rejected(rejection)),
        },
        stop => stop,
    }
}

/// A close refused as `busy` names what runs; unless it `confirmed` that, say how to end it.
pub(crate) fn how_to_close_busy(stop: Stop, confirmed: bool) -> Stop {
    confirming_busy(
        stop,
        confirmed,
        "close again with --confirm-busy to end what runs",
    )
}

/// A command refused as `busy` says what it would end; unless it `confirmed` that, say `how`.
fn confirming_busy(stop: Stop, confirmed: bool, how: &str) -> Stop {
    match stop {
        Stop::Call(Failed::Rejected(rejection)) if !confirmed && rejection.busy() => {
            Stop::Refused(format!("{rejection}\n{how}"))
        }
        other => other,
    }
}

/// The signal `given` names, as `kill` takes one: with or without `SIG`, in either case.
fn signal_named(given: &str) -> Step<Signal> {
    Signal::ALL
        .into_iter()
        .find(|s| {
            let full = s.as_str();
            given.eq_ignore_ascii_case(full)
                || full
                    .strip_prefix("SIG")
                    .is_some_and(|short| given.eq_ignore_ascii_case(short))
        })
        .map_or_else(
            || usage(format!("the signal is INT, TERM, HUP or KILL, not {given}")),
            Ok,
        )
}

/// The agent `given` names: by its id, else by the name of one not ended, as a name an ended
/// agent had may be another's now. A name is matched as the daemon matches one, ignoring ASCII
/// case.
pub(crate) fn find<'s>(state: &'s StateSnapshot, given: &str) -> Step<&'s Agent> {
    let name = without_at(given);
    state
        .agents
        .iter()
        .find(|a| a.id.as_str() == given)
        .or_else(|| {
            state
                .agents
                .iter()
                .find(|a| a.name.eq_ignore_ascii_case(name) && !a.state.ended())
        })
        .ok_or_else(|| Stop::Refused(format!("the daemon has no agent {}", printable(given))))
}

/// An agent as the person knows it: its name and id, or its id alone when it has no name.
pub(crate) fn label(agent: &Agent) -> String {
    if agent.name.is_empty() {
        agent.id.to_string()
    } else {
        format!("{} ({})", printable(&agent.name), agent.id)
    }
}

pub(crate) fn pretty(value: &impl Serialize) -> Step<String> {
    serde_json::to_string_pretty(value).map_err(|e| Stop::Unreadable(e.to_string()))
}
