//! The verbs agents and humans run on tasks and on each other: each is a daemon call built from the
//! command line, and its answer printed as plain lines. A command line that doesn't say what to
//! do is refused before anything is sent, with why.

use std::io::Read;
use std::path::Path;
use std::time::Duration;

use bazhen_client::read_regular;

use bazhen_protocol::agents::{
    AgentCommandResponse, CallerResponse, HarnessId, ListedLauncher, RenameAgentRequest,
    StateSnapshot,
};
use bazhen_protocol::computers::{Computer, ComputersResponse};
use bazhen_protocol::daemon::HealthResponse;
use bazhen_protocol::ids::AssignmentId;
use bazhen_protocol::ids::{AgentId, MessageId, TaskId, is_id, kind};
use bazhen_protocol::mail::{
    AwayHeld, AwayMail, DismissAttentionRequest, DismissAttentionResponse, MESSAGE_WAIT_MAX_MS,
    MailboxState, MessageCondition, SendMessageRequest, SendMessageResponse, WaitMessagesRequest,
    WaitMessagesResponse,
};
use bazhen_protocol::mail_events::{AwayRefused, AwayState};
use bazhen_protocol::names::{
    AgentName, AgentRef, ComputerName, EFFORT_RULE, Effort, LAUNCHER_NAME_RULE, LauncherName,
    MODEL_NAME_RULE, ModelName, Preset,
};
use bazhen_protocol::presets::PresetsResponse;
use bazhen_protocol::short_ids::{Named, ShortId, called};
use bazhen_protocol::skills::{SkillResponse, SkillsResponse};
use bazhen_protocol::tasks::{
    AddTaskNoteRequest, CreateTaskRequest, CreateTaskResponse, EscalateRequest, EscalateResponse,
    FinishTaskRequest, Launch, LinkLabel, TaskCommandResponse, TaskDetail, TaskOutcome,
};
use bazhen_protocol::text::task_note_text;
use bazhen_protocol::views::{Tone, ViewResponse};
use serde::{Deserialize, Serialize};

use crate::args::Parsed;
use crate::call::{CALL, Daemon, Failed, START, WAIT_MARGIN};
use crate::fmt::{encode_uri_component, printable, uuid};
use crate::lifecycle;
use crate::out::Out;
use crate::printers::{
    active_for, found_tasks, list_agents, list_agents_on, list_presets, list_tasks,
    other_computers, show_task, task_shown, whoami,
};
use crate::skills;
use crate::target::without_at;
use crate::waits;
use crate::{Exit, answers};
use bazhen_client::paths::normalize;

/// `POST /v1/agents/:id/notes-folder`, a message of the work layer, which this client can't build, so
/// it is written here as it goes on the wire.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SetNotesFolder<'a> {
    idempotency_key: String,
    folder: Option<&'a str>,
}

/// The folder an agent has for its own notes, as that route answers.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct NotesFolder {
    folder: Option<String>,
    path: Option<String>,
    set: bool,
}

impl NotesFolder {
    fn said(&self, agent: &str) -> String {
        let Some(folder) = &self.folder else {
            return format!("{agent} has no folder for its own notes");
        };
        let from = if self.set {
            ""
        } else {
            ", which its preset names"
        };
        let folder = printable(folder);
        let path = self.path.as_deref().map(printable);
        let path = path.map_or_default(|path| format!("\n{path}"));
        format!("{agent} keeps its own notes in {folder}{from}{path}")
    }
}

/// Why a task verb stopped before it was done.
#[derive(Debug)]
pub(crate) enum Stop {
    /// The command line doesn't say what to do; the message says why.
    Usage(String),
    /// The verb runs only somewhere else, as whoami inside an agent; the message says where.
    NotHere(String),
    /// A file the command line names can't be read.
    Unreadable(String),
    /// The daemon's state says the command can't be made, as for an agent it doesn't have.
    Refused(String),
    /// What was asked for stands, and the daemon has yet to finish it.
    Unfinished(String),
    Call(Failed),
}

impl From<Failed> for Stop {
    fn from(f: Failed) -> Self {
        Self::Call(f)
    }
}

pub(crate) type Step<T> = Result<T, Stop>;

/// `stop`, saying of a call the daemon refused only what the daemon said.
fn in_its_words(stop: Stop) -> Stop {
    match stop {
        Stop::Call(Failed::Rejected(rejection)) => match rejection.said() {
            Some(said) => Stop::Refused(said),
            None => Stop::Call(Failed::Rejected(rejection)),
        },
        stop => stop,
    }
}

pub(crate) fn usage<T>(message: impl Into<String>) -> Step<T> {
    Err(Stop::Usage(message.into()))
}

/// What a verb prints, none when it printed its own already, and how it exits.
struct Answer {
    text: Option<String>,
    exit: Exit,
}

impl From<String> for Answer {
    fn from(text: String) -> Self {
        Self {
            text: Some(text),
            exit: Exit::Done,
        }
    }
}

/// A launch for a task the daemon goes on with though neither call came back.
fn starting_still(harness: HarnessId) -> String {
    format!(
        "starting a new {} agent, under way still: bazhen agents lists it as it starts, and \
         bazhen tasks lists its task",
        harness.as_str()
    )
}

/// The options `agents send` takes beside its text; `--home` and `--port` are
/// every verb's, and `run` refuses `--json` but with `agents send --reply`.
const SEND_OPTIONS: [&str; 8] = [
    "file", "wait", "reply", "timeout", "json", "home", "port", "on",
];
/// How long `agents send --on` waits for the other computer to have the message, so that a mistake
/// shows at once, as it does on one computer.
const ARRIVES_WITHIN_MS: u64 = 5000;
/// The options `tasks create` takes. `--name` is among them for [`Verb::launch`] to say why a task's
/// agent has none.
const CREATE_OPTIONS: [&str; 18] = [
    "title",
    "brief",
    "brief-file",
    "project",
    "parent",
    "launch",
    "launcher",
    "model",
    "effort",
    "dir",
    "as",
    "worktree",
    "no-worktree",
    "in",
    "from",
    "name",
    "home",
    "port",
];
/// The options a note and a question take beside their text.
const TEXT_OPTIONS: [&str; 2] = ["home", "port"];
const DEFAULT_WAIT_S: u64 = 60;
const CREATE: &str = "/v1/tasks";

/// How a verb exits whose launch the daemon goes on with.
const UNDER_WAY: Answer = Answer {
    text: None,
    exit: Exit::TimedOut,
};

/// `done`, with the agent launched for it.
fn started(done: &str, on: Option<String>) -> String {
    on.map_or_else(|| done.to_owned(), |agent| format!("{done} on {agent}"))
}

/// A finished task to open again. The message and its answer are the work layer's, which this
/// client can't build, so each is written here as it goes on the wire.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Reopen {
    idempotency_key: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    note: Option<String>,
}

/// An open task to start on a new agent, the work layer's message as [`Reopen`] is.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Starting {
    idempotency_key: String,
    #[serde(flatten)]
    launch: Launch,
}

/// What a task waits for and whether it is put off, the work layer's message as [`Reopen`] is.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Setting {
    idempotency_key: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    waits_on: Option<Vec<Named<kind::Task>>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    put_off: Option<bool>,
}

/// A link on a task and what is said of it, the work layer's message as [`Reopen`] is.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Linking<'a> {
    idempotency_key: String,
    address: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    labels: Option<Vec<LinkLabel>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    remove: Option<bool>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Reopened {
    /// None when the task is open with nobody on it.
    assignment_id: Option<AssignmentId>,
    preset: Option<Preset>,
}

/// A page of the tasks some words find, the work layer's message as [`Reopen`] is.
#[derive(Deserialize)]
pub(crate) struct Found {
    pub(crate) tasks: Vec<FoundTask>,
    pub(crate) count: u64,
}

/// A task found, by where it stands.
#[derive(Deserialize)]
#[serde(
    tag = "stands",
    content = "task",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub(crate) enum FoundTask {
    Held {
        #[serde(flatten)]
        named: FoundName,
        holders: Vec<Holder>,
        holder_count: u64,
    },
    Available(FoundName),
    PutOff(FoundName),
    Finished {
        #[serde(flatten)]
        named: FoundName,
        outcome: TaskOutcome,
        finished_at: Option<String>,
    },
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct FoundName {
    pub(crate) id: TaskId,
    pub(crate) short_id: Option<ShortId>,
    pub(crate) title: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Holder {
    pub(crate) agent_id: AgentId,
    pub(crate) preset: Option<Preset>,
}

/// Runs the verb the command line names, and says how it went, with `usage_text` under a usage
/// mistake.
pub(crate) fn run(
    p: &Parsed,
    daemon: &Daemon,
    now_ms: i64,
    usage_text: &str,
    out: &mut Out,
) -> Result<Exit, Failed> {
    let verb = Verb { p, daemon, now_ms };
    match verb.run(out) {
        Ok(answer) => {
            if let Some(text) = &answer.text {
                out.line(text);
            }
            Ok(answer.exit)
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

struct Verb<'a> {
    p: &'a Parsed,
    daemon: &'a Daemon,
    now_ms: i64,
}

/// The one task the asking agent is assigned.
pub(crate) fn own_task(p: &Parsed, daemon: &Daemon) -> Step<String> {
    let now_ms = 0;
    Verb { p, daemon, now_ms }.own_task()
}

/// `value`, refused as missing when absent or empty.
pub(crate) fn need<'v>(value: Option<&'v str>, what: &str) -> Step<&'v str> {
    match value {
        Some(v) if !v.is_empty() => Ok(v),
        _ => usage(format!("missing {what}")),
    }
}

/// `--launcher`, a name `config.toml` may give one.
fn launcher(given: &str) -> Step<LauncherName> {
    LauncherName::parse(given).map_or_else(
        || {
            usage(format!(
                "--launcher: {LAUNCHER_NAME_RULE}, not {}",
                printable(given)
            ))
        },
        Ok,
    )
}

/// The effort `--effort` names.
pub(crate) fn effort(given: &str) -> Step<Effort> {
    Effort::parse(given).map_or_else(
        || usage(format!("--effort: {EFFORT_RULE}, not {}", printable(given))),
        Ok,
    )
}

/// The model `--model` names.
pub(crate) fn model(given: &str) -> Step<ModelName> {
    ModelName::parse(given).map_or_else(
        || {
            usage(format!(
                "--model: {MODEL_NAME_RULE}, not {}",
                printable(given)
            ))
        },
        Ok,
    )
}

/// An agent the command line names, by its name, with an `@` or not, or its id.
pub(crate) fn agent_ref(value: Option<&str>, what: &str) -> Step<AgentRef> {
    let given = need(value, what)?;
    AgentRef::parse(without_at(given))
        .or_else(|_| usage(format!("not an agent's name or id: {given}")))
}

/// A name the command line gives an agent, less an `@` before it, checked before the daemon is
/// asked.
pub(crate) fn new_name(value: &str) -> Step<AgentName> {
    AgentName::parse(without_at(value)).or_else(|e| usage(e.to_string()))
}

pub(crate) fn key() -> Step<String> {
    uuid().map_err(|e| Stop::Unreadable(format!("can't read the system's random source: {e}")))
}

/// The tasks `--waits-on` names, none for `none`.
fn waits_on(given: &str) -> Step<Vec<Named<kind::Task>>> {
    if given == "none" {
        return Ok(Vec::new());
    }
    let ids: Option<Vec<_>> = given.split(',').map(|id| Named::parse(id.trim())).collect();
    ids.map_or_else(
        || {
            usage(format!(
                "--waits-on takes tasks' ids, with commas between them, or none, not {}",
                printable(given)
            ))
        },
        Ok,
    )
}

/// The most of a file a brief or a message is read from: past any the daemon takes, so a file
/// it would refuse is still sent for it to say why, but never a device without an end.
const FILE_MAX: u64 = 1 << 20;

/// Where a message to another computer stands, in words, and how a sender waiting for it to be read
/// exits. A message with nothing in its way is no mistake of a sender's that doesn't wait.
fn stands(m: &AwayMail) -> (String, Exit) {
    let (id, to, on) = (&m.id, &m.to, m.on.as_str());
    match m.state {
        AwayState::Waiting if m.connected => (format!("{id} is on its way to {on}"), Exit::Queued),
        AwayState::Waiting => {
            let why = m.held.unwrap_or(AwayHeld::Unreachable).why(&m.on);
            (format!("{id} waits here: {why}"), Exit::Queued)
        }
        AwayState::Arrived => (format!("{id} is with {to} on {on}"), Exit::Queued),
        AwayState::Read | AwayState::Delivered => {
            (format!("{id} was read by {to} on {on}"), Exit::Done)
        }
        AwayState::Refused => {
            let why = m
                .refused
                .unwrap_or(AwayRefused::Other)
                .why(to.as_str(), &m.on);
            let given_up = m.refused.is_some_and(AwayRefused::given_up);
            let end = if given_up {
                "was given up"
            } else {
                "wasn't taken"
            };
            (format!("{id} {end}: {why}"), Exit::Bounced)
        }
        AwayState::Gone => (format!("{id} to {to} on {on} bounced"), Exit::Bounced),
    }
}

/// Where a message stands for a sender waiting on it: landed, bounced, or still on its way.
fn exit_for(state: MailboxState) -> Exit {
    if state == MailboxState::Undeliverable {
        Exit::Bounced
    } else if state.settled() {
        Exit::Done
    } else {
        Exit::Queued
    }
}

impl Verb<'_> {
    fn word(&self, n: usize) -> Option<&str> {
        self.p.word(n)
    }

    fn value(&self, name: &str) -> Option<&str> {
        self.p.value(name)
    }

    fn has(&self, name: &str) -> bool {
        self.p.has(name)
    }

    fn state(&self) -> Step<StateSnapshot> {
        Ok(self.daemon.get("/v1/state", CALL)?)
    }

    /// The agent this command runs inside, as the daemon takes its calls to be that agent's. The
    /// environment can't say: a process the daemon attributes to an agent may carry no agent
    /// variable, and a Codex command's `BAZHEN_AGENT_ID` may be another agent's.
    fn me(&self) -> Step<Option<String>> {
        let r: CallerResponse = self.daemon.get("/v1/caller", CALL)?;
        Ok(r.agent_id.map(|id| id.to_string()))
    }

    /// Whether `agent` names `me`, by its id or by the name `state` gives it. Not that it does
    /// when the state can't be read: the daemon takes the send either way.
    fn names(agent: &AgentRef, me: &str, state: impl FnOnce() -> Option<StateSnapshot>) -> bool {
        if is_id("agent", agent.as_str()) {
            return agent.as_str() == me;
        }
        // By its own entry: an agent that ended may have held the name before.
        state().is_some_and(|state| {
            state
                .agents
                .iter()
                .any(|a| a.id.as_str() == me && a.name.eq_ignore_ascii_case(agent.as_str()))
        })
    }

    /// The computer `--on` names, if it names one.
    fn computer(&self) -> Step<Option<ComputerName>> {
        let Some(given) = self.value("on") else {
            return Ok(None);
        };
        ComputerName::parse(given)
            .map(Some)
            .or_else(|_| usage(format!("--on is a computer's name, not {given}")))
    }

    fn computers(&self) -> Step<Vec<Computer>> {
        let r: ComputersResponse = self.daemon.get("/v1/computers", CALL)?;
        Ok(r.computers)
    }

    /// The agents open on the computer `on`.
    fn list_on(&self, on: &ComputerName) -> Step<Answer> {
        let computers = self.computers()?;
        let Some(computer) = computers.iter().find(|c| c.name.is(on)) else {
            let on = on.as_str();
            let known: Vec<&str> = computers.iter().map(|c| c.name.as_str()).collect();
            return Err(Stop::Refused(if known.is_empty() {
                format!("no computer {on}: no other computer is connected to this one")
            } else {
                format!("no computer {on}. Known: {}", known.join(", "))
            }));
        };
        let on = computer.name.as_str();
        let Some(agents) = &computer.agents else {
            return Err(Stop::Refused(if computer.connected {
                format!("{on} is connected, but hasn't said yet who is open there")
            } else {
                format!("{on} can't be reached, so who is open there isn't known")
            }));
        };
        if self.has("json") {
            return Ok(lifecycle::pretty(&answers::agents_there(agents))?.into());
        }
        Ok(list_agents_on(&computer.name, agents).into())
    }

    /// The preset `--as` names, if it names one.
    fn preset(&self) -> Step<Option<Preset>> {
        let Some(given) = self.value("as") else {
            return Ok(None);
        };
        Preset::parse(given).map_or_else(
            || {
                usage(format!(
                    "--as is a preset bazhen presets lists, not {given}"
                ))
            },
            |preset| Ok(Some(preset)),
        )
    }

    /// The text of a file a brief or a message comes from: a regular file, or `/dev/stdin`, each
    /// at most `FILE_MAX` bytes. A FIFO, a device or anything else is refused, so `/dev/zero`
    /// can't run the CLI out of memory, nor a FIFO with no writer hold it for ever.
    fn read_file(path: &str) -> Step<String> {
        let unread = |why: String| Stop::Unreadable(format!("can't read {path}: {why}"));
        if path == "/dev/stdin" {
            let mut bytes = Vec::new();
            std::io::stdin()
                .lock()
                .take(FILE_MAX + 1)
                .read_to_end(&mut bytes)
                .map_err(|e| unread(e.to_string()))?;
            if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > FILE_MAX {
                return Err(unread(format!("more than {FILE_MAX} bytes")));
            }
            return Ok(String::from_utf8_lossy(&bytes).into_owned());
        }
        let bytes = read_regular(Path::new(path), FILE_MAX).map_err(|e| unread(e.to_string()))?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }

    /// A brief, given as text or by a file, never both.
    fn brief(&self) -> Step<String> {
        if self.has("brief") && self.has("brief-file") {
            return usage("give --brief or --brief-file, not both");
        }
        match self.value("brief-file") {
            Some(file) => Self::read_file(file),
            None => Ok(need(self.value("brief"), "--brief")?.to_owned()),
        }
    }

    /// Text given as words, refused when an option took some of it out unseen.
    fn words(&self, given: &[&str], allowed: &[&str]) -> Step<String> {
        let taken: Vec<&str> = self.p.given().filter(|o| !allowed.contains(o)).collect();
        if !taken.is_empty() {
            return usage(format!(
                "put the text in quotes: it holds --{}",
                taken.join(", --")
            ));
        }
        Ok(given.join(" "))
    }

    fn run(&self, out: &mut Out) -> Step<Answer> {
        let name = self.word(0).unwrap_or_default();
        let sub = self.word(1);
        let sets = name == "tasks" && sub == Some("set");
        let links = name == "tasks" && sub == Some("link");
        let starts = name == "tasks" && matches!(sub, Some("create" | "start"));
        let sends = name == "send";
        let lists = matches!(
            (name, sub),
            ("agents", _) | ("tasks", None | Some("list" | "show"))
        );
        if !sends && self.has("file") {
            return usage("--file is for agents send; a brief takes --brief-file");
        }
        for (option, allowed, owner) in [
            ("wait", sends, "agents send"),
            ("reply", sends, "agents send"),
            ("timeout", sends, "agents send"),
            (
                "json",
                lists || name == "list" || (sends && self.has("reply")),
                "agents list, agents send --reply, inbox list, tasks list and tasks show",
            ),
            ("force", false, "agents close and shells close"),
            (
                "confirm-busy",
                false,
                "agents close, agents restart and shells close",
            ),
            ("fresh", false, "agents relaunch"),
            (
                "launch",
                name != "tasks" || matches!(sub, Some("create" | "start" | "note")),
                "tasks create and tasks start",
            ),
            ("launcher", starts, "tasks create and tasks start"),
            (
                "model",
                starts,
                "agents launch, tasks create and tasks start",
            ),
            (
                "effort",
                starts,
                "agents launch, tasks create and tasks start",
            ),
            ("worktree", starts, "tasks create and tasks start"),
            ("no-worktree", starts, "tasks create and tasks start"),
            ("in", starts, "tasks create and tasks start"),
            ("from", starts, "tasks create and tasks start"),
            ("waits-on", sets, "tasks set"),
            ("later", sets, "tasks set"),
            ("now", sets, "tasks set"),
            ("labels", links, "tasks link"),
            ("remove", links, "tasks link"),
            ("none", name == "notes", "agents notes"),
        ] {
            if self.has(option) && !allowed {
                return usage(format!("--{option} is for {owner}"));
            }
        }
        let (verb, words) = match (name, sub) {
            ("agents" | "presets" | "skills" | "tasks", Some("list")) => {
                (format!("{name} list"), 2)
            }
            ("skills", Some(_)) => ("skills with a name".to_owned(), 2),
            ("agents" | "presets", _) => (name.to_owned(), 1),
            ("whoami", _) => ("agents whoami".to_owned(), 1),
            ("notes", _) => ("agents notes".to_owned(), 3),
            ("list", _) => ("inbox list".to_owned(), 1),
            _ => (String::new(), usize::MAX),
        };
        if let Some(extra) = self.word(words) {
            return usage(format!("{verb} takes no {extra}"));
        }
        match name {
            "agents" => self.agents(),
            "presets" => {
                let r: PresetsResponse = self.daemon.get("/v1/presets", CALL)?;
                Ok(list_presets(&r).into())
            }
            "skills" => self.skills(sub),
            "whoami" => {
                let Some(me) = self.me()? else {
                    return Err(Stop::NotHere(
                        "agents whoami runs inside an agent Bazhen launched".to_owned(),
                    ));
                };
                let s = self.state()?;
                whoami(&s, &me)
                    .map(Answer::from)
                    .or_else(|e| usage(format!("the daemon has no agent {}", e.0)))
            }
            "rename" => self.rename(),
            "notes" => self.notes(),
            "escalate" => self.escalate(),
            "withdraw" => self.withdraw(),
            "list" => self.needs(),
            "send" => self.send(out),
            _ => self.task(out),
        }
    }

    /// The agents that are open: those here, or on the computer `--on` names.
    fn agents(&self) -> Step<Answer> {
        if let Some(on) = self.computer()? {
            return self.list_on(&on);
        }
        let s = self.state()?;
        if self.has("json") {
            return Ok(lifecycle::pretty(&answers::agents(&s))?.into());
        }
        let mut text = list_agents(&s, self.now_ms);
        // A daemon that can't say which there are, as one of an older build, has none.
        let others = self.computers().ok();
        if let Some(others) = others.and_then(|c| other_computers(&c)) {
            text = format!("{text}\n{others}");
        }
        Ok(text.into())
    }

    /// The person's skills, or the one named.
    fn skills(&self, named: Option<&str>) -> Step<Answer> {
        let Some(name) = named.filter(|name| *name != "list") else {
            let r: SkillsResponse = self.daemon.get("/v1/skills", CALL)?;
            return Ok(skills::listed(&r).into());
        };
        let route = format!("/v1/skills/{}", encode_uri_component(name));
        let skill: SkillResponse = self.daemon.get(&route, CALL)?;
        Ok(skills::shown(&skill).into())
    }

    fn rename(&self) -> Step<Answer> {
        let agent = agent_ref(self.word(1), "the agent to rename")?;
        let to = new_name(need(self.word(2), "the new name")?)?;
        let r: AgentCommandResponse = self.daemon.post(
            &format!("/v1/agents/{}/rename", encode_uri_component(agent.as_str())),
            &RenameAgentRequest {
                idempotency_key: key()?,
                name: to.clone(),
            },
            CALL,
        )?;
        Ok(if r.event_ids.is_empty() {
            format!("{agent} is already named {to}")
        } else {
            format!("renamed {agent} to {to}")
        }
        .into())
    }

    /// Shows the folder an agent keeps its own notes in, or sets it.
    fn notes(&self) -> Step<Answer> {
        let agent = agent_ref(self.word(1), "the agent whose notes folder it is")?;
        let route = format!(
            "/v1/agents/{}/notes-folder",
            encode_uri_component(agent.as_str())
        );
        let folder = self.word(2);
        if folder.is_some() && self.has("none") {
            return usage("agents notes takes a folder or --none, not both");
        }
        let has: NotesFolder = if folder.is_some() || self.has("none") {
            let folder = folder.map(|given| need(Some(given), "the folder"));
            let req = SetNotesFolder {
                idempotency_key: key()?,
                folder: folder.transpose()?,
            };
            self.daemon.post(&route, &req, CALL)?
        } else {
            self.daemon.get(&route, CALL)?
        };
        Ok(has.said(agent.as_str()).into())
    }

    fn escalate(&self) -> Step<Answer> {
        let takes = |o: &&str| ["option", "page"].contains(o) || TEXT_OPTIONS.contains(o);
        if let Some(other) = self.p.given().find(|o| !takes(o)) {
            return usage(format!(
                "inbox escalate takes no --{other}, only the question and --option or --page; put a \
                 question that holds it in quotes"
            ));
        }
        let summary = self.p.words_from(1).join(" ");
        let summary = need(Some(&summary), "what to ask the human")?.to_owned();
        let page = self.p.value("page").map(whole_path);
        let r: EscalateResponse = self.daemon.post(
            "/v1/escalations",
            &EscalateRequest {
                idempotency_key: key()?,
                summary,
                options: self
                    .p
                    .values("option")
                    .into_iter()
                    .map(str::to_owned)
                    .collect(),
                page,
            },
            CALL,
        )?;
        let id = r.attention_id;
        Ok(format!("escalated as {id}; the human answers in the inbox").into())
    }

    /// What is open in Needs you, for a script. The daemon gives an agent no such list.
    fn needs(&self) -> Step<Answer> {
        if !self.has("json") {
            return usage("inbox list is for a script: add --json");
        }
        let view: ViewResponse = match self.daemon.get("/v1/views/needs_you", CALL) {
            Err(Failed::Rejected(rejection)) if rejection.status == 403 => {
                return Err(Stop::Refused(
                    "an agent can't read Needs you: the list is the human's".to_owned(),
                ));
            }
            read => read?,
        };
        let open = view.body.lists().get("open").map_or(&[][..], Vec::as_slice);
        let count = view.body.fields().get("openCount");
        let count = count.and_then(serde_json::Value::as_u64);
        let state = self.state()?;
        let health: HealthResponse = self.daemon.get("/v1/health", CALL)?;
        let needs = answers::needs(open, count, &state, health.page.as_deref());
        Ok(lifecycle::pretty(&needs)?.into())
    }

    fn withdraw(&self) -> Step<Answer> {
        let question = need(self.word(1), "the question's id, as escalate printed it")?;
        let other = self.p.given().find(|o| !TEXT_OPTIONS.contains(o));
        let other = other.map(|o| format!("--{o}"));
        if let Some(extra) = other.as_deref().or(self.word(2)) {
            return usage(format!(
                "inbox withdraw takes no {extra}, only the question's id"
            ));
        }
        let _: DismissAttentionResponse = self.daemon.post(
            &format!(
                "/v1/escalations/{}/withdraw",
                encode_uri_component(question)
            ),
            &DismissAttentionRequest {
                idempotency_key: key()?,
            },
            CALL,
        )?;
        Ok(format!("took back {question}").into())
    }

    /// The milliseconds `--wait` waits, from `--timeout`; none without `--wait`.
    fn wait_ms(&self) -> Step<Option<u64>> {
        let timeout = self.value("timeout");
        if !self.has("wait") {
            if self.has("timeout") {
                return usage("--timeout is how long --wait waits; give --wait too");
            }
            return Ok(None);
        }
        let Some(given) = timeout else {
            return Ok(Some(DEFAULT_WAIT_S * 1000));
        };
        let ms = (!given.is_empty() && given.bytes().all(|b| b.is_ascii_digit()))
            .then(|| given.parse::<u64>().ok())
            .flatten()
            .and_then(|s| s.checked_mul(1000))
            .filter(|&ms| ms <= MESSAGE_WAIT_MAX_MS);
        ms.map_or_else(
            || {
                usage(format!(
                    "--timeout is whole seconds, at most {}, not {given}",
                    MESSAGE_WAIT_MAX_MS / 1000
                ))
            },
            |ms| Ok(Some(ms)),
        )
    }

    /// The text of a message: its words, or the file `--file` names, never both.
    fn body(&self, words: &[&str]) -> Step<String> {
        let text = self.words(words, &SEND_OPTIONS)?;
        if !text.is_empty() && self.has("file") {
            return usage("give the text or --file, not both");
        }
        match self.value("file") {
            Some(file) => Self::read_file(file),
            None => Ok(need(Some(&text), "the text to send")?.to_owned()),
        }
    }

    fn send(&self, out: &mut Out) -> Step<Answer> {
        if self.has("task") {
            return usage(
                "agents send takes no --task: name the agent on it, which bazhen tasks show gives; \
                 to send text that holds --task, put it in quotes",
            );
        }
        let agent = agent_ref(self.word(1), "the agent to send to")?;
        if self.has("reply") {
            return self.send_for_reply(&agent, out);
        }
        let on = self.computer()?;
        let body = self.body(&self.p.words_from(2))?;
        let wait = self.wait_ms()?;
        // One of the same name on another computer is somebody else.
        if wait.is_some()
            && on.is_none()
            && let Ok(Some(me)) = self.me()
            && Self::names(&agent, &me, || self.state().ok())
        {
            return usage(
                "you can't --wait on a message to yourself: it reaches you as your turn goes on, \
                 which waiting holds up; send it without --wait",
            );
        }
        let request = SendMessageRequest {
            idempotency_key: key()?,
            body,
            on: on.clone(),
        };
        let sent = self.daemon.post(
            &format!(
                "/v1/agents/{}/messages",
                encode_uri_component(agent.as_str())
            ),
            &request,
            CALL,
        );
        let r: SendMessageResponse = sent.map_err(|failed| in_its_words(failed.into()))?;
        if let Some(on) = on {
            return self.sent_on(&r.message_id, &agent, &on, wait, out);
        }
        match wait {
            None => Ok(format!("sent {} to {agent}", r.message_id).into()),
            Some(ms) => self.wait_for(&r.message_id, &agent, ms, out),
        }
    }

    /// Sends, then waits for the agent's reply. Only an agent can be replied to, so the human is
    /// refused before anything is sent. `--timeout` holds every call.
    fn send_for_reply(&self, agent: &AgentRef, out: &mut Out) -> Step<Answer> {
        if self.has("wait") {
            return usage(
                "give --wait or --reply, not both: a reply comes after the message arrives",
            );
        }
        let deadline = waits::Deadline::start(waits::timeout(self.p)?);
        let timed_out = |out: &mut Out| Answer {
            text: None,
            exit: waits::unanswered(deadline, out),
        };
        let body = self.body(&self.p.words_from(2))?;
        let Some(caller) = waits::in_time::<CallerResponse>(
            deadline,
            self.daemon.get("/v1/caller", deadline.left()),
        )?
        else {
            return Ok(timed_out(out));
        };
        let Some(me) = caller.agent_id else {
            return Err(Stop::NotHere(
                "agents send --reply runs inside an agent Bazhen launched: only an agent can be \
                 replied to"
                    .to_owned(),
            ));
        };
        let state = || waits::read_state(self.daemon, deadline).ok().flatten();
        let on = self.computer()?;
        if on.is_none() && Self::names(agent, me.as_str(), state) {
            return usage(
                "you can't wait for a --reply to a message to yourself: only you could give it; \
                 send it without --reply",
            );
        }
        let sent = self.daemon.post(
            &format!(
                "/v1/agents/{}/messages",
                encode_uri_component(agent.as_str())
            ),
            &SendMessageRequest {
                idempotency_key: key()?,
                body,
                on: on.clone(),
            },
            deadline.left(),
        );
        let sent = waits::in_time::<SendMessageResponse>(deadline, sent).map_err(in_its_words)?;
        let Some(r) = sent else {
            return Ok(timed_out(out));
        };
        let on = on.map_or_else(String::new, |on| format!(" on {}", on.as_str()));
        out.err(&format!(
            "sent {} to {agent}{on}\nwaiting up to {} s for a reply",
            r.message_id,
            deadline.timeout().as_secs()
        ));
        let exit = waits::reply(self.daemon, r.message_id, deadline, self.has("json"), out)?;
        Ok(Answer { text: None, exit })
    }

    /// Says what was sent, waits on it, then prints its state and exits as it stands. What was
    /// sent is said before the wait, so a sender whose wait fails still knows what went, and
    /// resends nothing.
    fn wait_for(&self, id: &MessageId, to: &AgentRef, ms: u64, out: &mut Out) -> Step<Answer> {
        out.err(&format!("sent {id} to {to}\nwaiting up to {} s", ms / 1000));
        let r: WaitMessagesResponse = self.daemon.post(
            "/v1/messages/wait",
            &WaitMessagesRequest {
                message_ids: vec![id.clone()],
                timeout_ms: ms,
                until: None,
            },
            Duration::from_millis(ms) + WAIT_MARGIN,
        )?;
        let Some(m) = r.messages.first() else {
            return Err(Stop::Refused(format!("the daemon has no message {id}")));
        };
        Ok(Answer {
            text: Some(format!("{id} to {to}: {}", m.state.as_str())),
            exit: exit_for(m.state),
        })
    }

    /// Says where the message `id`, kept for `to` on another computer, is: once that has it or a
    /// moment has passed, or with `wait`, once it is read or that many milliseconds have. With
    /// `wait` it exits as the message stands then, without it only as one that bounced.
    fn sent_on(
        &self,
        id: &MessageId,
        to: &AgentRef,
        on: &ComputerName,
        wait: Option<u64>,
        out: &mut Out,
    ) -> Step<Answer> {
        let sent = format!("sent {id} to {to} on {}", on.as_str());
        if let Some(ms) = wait {
            out.err(&format!("{sent}\nwaiting up to {} s", ms / 1000));
        }
        let ms = wait.unwrap_or(ARRIVES_WITHIN_MS);
        let until = if wait.is_some() {
            MessageCondition::Settled
        } else {
            MessageCondition::Arrived
        };
        let answer = self.daemon.post::<WaitMessagesResponse>(
            "/v1/messages/wait",
            &WaitMessagesRequest {
                message_ids: vec![id.clone()],
                timeout_ms: ms,
                until: Some(until),
            },
            Duration::from_millis(ms) + WAIT_MARGIN,
        );
        let r = match answer {
            Ok(r) => r,
            // It is kept all the same, and a sender told of a failure would send it again.
            Err(_) if wait.is_none() => return Ok(sent.into()),
            Err(failed) => return Err(failed.into()),
        };
        let Some(m) = r.away.first() else {
            return Err(Stop::Refused(format!("the daemon has no message {id}")));
        };
        let (text, exit) = stands(m);
        let exit = match exit {
            Exit::Queued if wait.is_none() => Exit::Done,
            exit => exit,
        };
        Ok(Answer {
            text: Some(text),
            exit,
        })
    }

    /// The new agent `--launch` asks for, none without it. Unless `--dir` says where it starts, the
    /// daemon settles that from its task's project and from where a person runs the command, or an
    /// agent's own directory, which it knows. A person's starts through a launcher only as they were
    /// shown it.
    fn launch(&self, out: &mut Out) -> Step<Option<Launch>> {
        if self.has("name") {
            return usage(
                "--name is not for a task's agent: Bazhen names it by the task's short id",
            );
        }
        let on = self.value("launch");
        let launcher = self.value("launcher").map(launcher).transpose()?;
        if on.is_none() && launcher.is_none() {
            let its = [
                "dir",
                "model",
                "effort",
                "as",
                "worktree",
                "no-worktree",
                "in",
                "from",
            ];
            return match its.iter().find(|o| self.has(o)) {
                Some(option) => usage(format!(
                    "--{option} is for the agent --launch starts; give --launch too"
                )),
                None => Ok(None),
            };
        }
        let worktrees = ["worktree", "no-worktree", "in", "from"];
        let said: Vec<_> = worktrees.iter().filter(|o| self.has(o)).collect();
        if let [one, other, ..] = said[..] {
            return usage(format!("give one of --{one} and --{other}"));
        }
        if self.has("in") && self.has("dir") {
            return usage("--in starts the agent in that task's worktree, so it takes no --dir");
        }
        let (worktree_of, worktree_from) = (self.other_task("in")?, self.other_task("from")?);
        let preset = self.preset()?;
        let model = self.value("model").map(model).transpose()?;
        let effort = self.value("effort").map(effort).transpose()?;
        // Another build's daemon could make the task and drop the launch, or its launcher.
        if !self.daemon.is_this_build()? {
            return Err(Stop::Refused(self.daemon.another_build.to_owned()));
        }
        let (harness, through) = self.started_on(on, launcher.as_ref())?;
        let person = self.me()?.is_none();
        let cwd = self.value("dir").map(start_dir);
        let here = person && cwd.is_none() && !self.has("in");
        let shown = through.as_ref().filter(|_| person);
        // A task on another computer is refused, so its launcher is about to run nothing.
        if let Some(launcher) = shown.filter(|launcher| !launcher.remote) {
            lifecycle::show_first(launcher, out);
        }
        Ok(Some(Launch {
            harness,
            preset,
            cwd,
            started_from: here.then(|| start_dir(".")),
            launcher_digest: shown.and_then(|launcher| launcher.digest.clone()),
            launcher: through.map(|launcher| launcher.name),
            model,
            effort,
            worktree: self
                .has("worktree")
                .then_some(true)
                .or_else(|| self.has("no-worktree").then_some(false)),
            worktree_of,
            worktree_from,
        }))
    }

    /// The harness the new agent runs, and the launcher it starts through, if any: what `--launch`
    /// names, `on`, or the one `--launcher` does. Given both, `on` is that launcher's harness.
    fn started_on(
        &self,
        on: Option<&str>,
        launcher: Option<&LauncherName>,
    ) -> Step<(HarnessId, Option<ListedLauncher>)> {
        let Some(name) = launcher else {
            return lifecycle::started_on(need(on, "the harness")?, self.daemon);
        };
        let asked = on.map(|on| {
            HarnessId::parse(on).map_or_else(
                || {
                    usage(format!(
                        "with --launcher, --launch is {}, not {}",
                        lifecycle::harnesses(),
                        printable(on)
                    ))
                },
                Ok,
            )
        });
        let asked = asked.transpose()?;
        let (harness, found) = lifecycle::through(self.daemon, name)?;
        if let Some(asked) = asked.filter(|asked| *asked != harness) {
            return usage(format!(
                "the launcher {name} starts {}, not {}",
                harness.as_str(),
                asked.as_str()
            ));
        }
        Ok((harness, Some(found)))
    }

    /// The task that `option` names, if it is given.
    fn other_task(&self, option: &str) -> Step<Option<Named<kind::Task>>> {
        let Some(given) = self.value(option) else {
            return Ok(None);
        };
        match Named::parse(given) {
            Some(task) => Ok(Some(task)),
            None => usage(format!("--{option} is a task, not {}", printable(given))),
        }
    }

    /// Sends a request that launches an agent, or none when the launch is under way still. The
    /// daemon answers once the launch settles, and launches whether or not its caller waits. Asked
    /// again with its key, it waits on that launch and launches once.
    fn launched<T: Serialize>(
        &self,
        route: &str,
        request: &T,
        harness: HarnessId,
        out: &mut Out,
    ) -> Step<Option<CreateTaskResponse>> {
        let sent = match self.daemon.post(route, request, START) {
            Err(Failed::NotRunning) => self.daemon.post(route, request, START),
            sent => sent,
        };
        match sent {
            Err(Failed::NotRunning) if self.daemon.answers()? => {
                out.err(&starting_still(harness));
                Ok(None)
            }
            sent => Ok(Some(sent?)),
        }
    }

    /// The agent `id` by the name the daemon gave it, and its id; its id alone when the state
    /// can't be read, as the launch is done either way.
    fn called(&self, id: &AgentId) -> String {
        let name = self.state().ok().and_then(|s| {
            let agent = s.agents.into_iter().find(|a| a.id == *id)?;
            Some(printable(&agent.name))
        });
        name.map_or_else(|| id.to_string(), |name| format!("{name} ({id})"))
    }

    fn start(&self, out: &mut Out) -> Step<Answer> {
        let task = need(self.word(2), "the task")?;
        if let Some(extra) = self.word(3) {
            return usage(format!(
                "tasks start takes no {}: it launches a new agent, by --launch <harness or \
                 launcher>",
                printable(extra)
            ));
        }
        let Some(launch) = self.launch(out)? else {
            return usage("missing --launch, the harness of the agent to start, or a launcher");
        };
        let harness = launch.harness;
        let request = Starting {
            idempotency_key: key()?,
            launch,
        };
        let route = format!("/v1/tasks/{}/start", encode_uri_component(task));
        Ok(match self.launched(&route, &request, harness, out)? {
            Some(r) => self.started("started", &r).into(),
            None => UNDER_WAY,
        })
    }

    /// What was `done` to the task, the project it was made in, the agent on it, and what there is to
    /// say of its folder.
    fn started(&self, done: &str, r: &CreateTaskResponse) -> String {
        let within = match r.project.as_deref() {
            None => String::new(),
            Some("") => " in no project".to_owned(),
            Some(project) => format!(" in {}", printable(project)),
        };
        let done = started(&format!("{done} {}{within}", made(r)), self.on(r));
        let runs = lifecycle::on_model(r.model.as_ref(), r.effort.as_ref());
        let done = if runs.is_empty() {
            done
        } else {
            format!("{done}, which runs{runs}")
        };
        match &r.notice {
            Some(notice) => format!("{done}\n{}", printable(notice)),
            None => done,
        }
    }

    /// The agent an answer says was launched, by name.
    fn on(&self, r: &CreateTaskResponse) -> Option<String> {
        r.agent_id.as_ref().map(|id| self.called(id))
    }

    fn task(&self, out: &mut Out) -> Step<Answer> {
        match self.word(1) {
            Some("show") => {
                let id = need(self.word(2), "the task")?;
                let d: TaskDetail = self.daemon.get(&format!("/v1/tasks/{id}"), CALL)?;
                let s = self.state()?;
                if self.has("json") {
                    return Ok(lifecycle::pretty(&answers::shown_task(&d, &s))?.into());
                }
                Ok(show_task(&d, &s).into())
            }
            Some("create") => self.create(out),
            Some("start") => self.start(out),
            Some(done @ ("done" | "cancel")) => {
                let outcome = if done == "done" {
                    TaskOutcome::Done
                } else {
                    TaskOutcome::Cancelled
                };
                match self.word(2) {
                    Some(task) => self.finish(task, outcome),
                    None if outcome == TaskOutcome::Cancelled => usage("missing the task"),
                    None => {
                        let task = self.own_task()?;
                        self.finish(&task, outcome)
                    }
                }
            }
            Some("reopen") => self.reopen(),
            Some("set") => self.set(),
            Some("link") => self.link(),
            Some("note") => self.note(),
            _ if self.value("find").is_some() => self.find(),
            _ => {
                let me = if self.has("all") { None } else { self.me()? };
                let s = self.state()?;
                if self.has("json") {
                    return Ok(lifecycle::pretty(&answers::tasks(&s, me.as_deref()))?.into());
                }
                Ok(list_tasks(&s, me.as_deref()).into())
            }
        }
    }

    fn find(&self) -> Step<Answer> {
        if self.has("json") {
            return usage("--json doesn't go with --find");
        }
        let words = need(self.value("find"), "the words to find")?;
        let found: Found = self.daemon.get(
            &format!("/v1/tasks?find={}", encode_uri_component(words)),
            CALL,
        )?;
        let held = found
            .tasks
            .iter()
            .any(|t| matches!(t, FoundTask::Held { .. }));
        let state = held.then(|| self.state()).transpose()?;
        Ok(found_tasks(&found, state.as_ref()).into())
    }

    fn create(&self, out: &mut Out) -> Step<Answer> {
        if let Some(other) = self.p.given().find(|o| !CREATE_OPTIONS.contains(o)) {
            return usage(format!("tasks create takes no --{other}"));
        }
        if let Some(extra) = self.word(2) {
            return usage(format!("tasks create takes no {}", printable(extra)));
        }
        let title = need(self.value("title"), "--title")?.to_owned();
        let brief = self.brief()?;
        let project = match self.value("project") {
            Some(name) => Some(need(Some(name), "the project's name")?.to_owned()),
            None => None,
        };
        let launch = self.launch(out)?;
        // Another build's daemon could make the task and drop its project.
        if project.is_some() && launch.is_none() && !self.daemon.is_this_build()? {
            return Err(Stop::Refused(self.daemon.another_build.to_owned()));
        }
        let harness = launch.as_ref().map(|l| l.harness);
        // The daemon knows whether a person asks, for whom alone the folder counts.
        let placed = project.is_some() || self.has("parent") || launch.is_some();
        let request = CreateTaskRequest {
            idempotency_key: key()?,
            title,
            brief,
            parent_task_id: self.value("parent").map(str::to_owned),
            launch,
            project,
            cwd: (!placed).then(|| start_dir(".")),
        };
        let r: Step<Option<CreateTaskResponse>> = match harness {
            None => self
                .daemon
                .post(CREATE, &request, CALL)
                .map(Some)
                .map_err(Stop::from),
            Some(harness) => self.launched(CREATE, &request, harness, out),
        };
        let r = r.map_err(in_its_words)?;
        Ok(match r {
            Some(r) => self.started("created", &r).into(),
            None => UNDER_WAY,
        })
    }

    fn finish(&self, task: &str, outcome: TaskOutcome) -> Step<Answer> {
        let r: TaskCommandResponse = self.daemon.post(
            &format!("/v1/tasks/{task}/finish"),
            &FinishTaskRequest {
                idempotency_key: key()?,
                outcome,
                note: self.value("note").map(str::to_owned),
                cascade: self.has("cascade").then_some(true),
            },
            CALL,
        )?;
        let open = r.open_below_count.map_or_else(String::new, |open| {
            let tasks = if open == 1 { "task" } else { "tasks" };
            format!("; {open} {tasks} under it still open")
        });
        Ok(format!("{task} {}{open}", outcome.as_str()).into())
    }

    fn reopen(&self) -> Step<Answer> {
        let task = need(self.word(2), "the task")?;
        let note = match self.value("note") {
            None => None,
            Some(note) => Some(task_note_text(note).or_else(|e| usage(e.to_string()))?),
        };
        let r: Reopened = self.daemon.post(
            &format!("/v1/tasks/{task}/reopen"),
            &Reopen {
                idempotency_key: key()?,
                note,
            },
            CALL,
        )?;
        Ok(match (r.assignment_id, r.preset) {
            (Some(_), preset) => {
                let held = preset.map_or_else(String::new, |preset| format!(" as its {preset}"));
                format!("{task} is open again, and its agent has it back{held}")
            }
            (None, _) => format!(
                "{task} is open again with nobody on it: bazhen tasks start {task} --launch \
                 <harness or launcher> starts a new agent on it"
            ),
        }
        .into())
    }

    fn set(&self) -> Step<Answer> {
        let task = need(self.word(2), "the task")?;
        let waits_on = self.value("waits-on").map(waits_on).transpose()?;
        let put_off = match (self.has("later"), self.has("now")) {
            (true, true) => return usage("give --later or --now, not both"),
            (false, false) => None,
            (later, _) => Some(later),
        };
        let mut said = Vec::new();
        if let Some(on) = &waits_on {
            let on: Vec<String> = on.iter().map(Named::to_string).collect();
            said.push(if on.is_empty() {
                format!("{task} waits for no task")
            } else {
                format!("{task} waits for {}", on.join(", "))
            });
        }
        match put_off {
            Some(true) => said.push(format!("{task} is put off")),
            Some(false) => said.push(format!("{task} is no longer put off")),
            None => {}
        }
        if said.is_empty() {
            return usage("give --waits-on, --later or --now");
        }
        let _: TaskCommandResponse = self.daemon.post(
            &format!("/v1/tasks/{task}/set"),
            &Setting {
                idempotency_key: key()?,
                waits_on,
                put_off,
            },
            CALL,
        )?;
        Ok(said.join("\n").into())
    }

    fn link(&self) -> Step<Answer> {
        let task = need(self.word(2), "the task")?;
        let address = need(self.word(3), "the address")?;
        let (name, labels) = (self.value("name"), self.value("labels").map(labels_of));
        let remove = self.has("remove");
        if remove && (name.is_some() || labels.is_some()) {
            return usage("--remove takes the link off: give nothing else with it");
        }
        let _: TaskCommandResponse = self.daemon.post(
            &format!("/v1/tasks/{task}/link"),
            &Linking {
                idempotency_key: key()?,
                address,
                name,
                labels,
                remove: remove.then_some(true),
            },
            CALL,
        )?;
        let verb = if remove { "no longer links" } else { "links" };
        Ok(format!("{task} {verb} {}", printable(address)).into())
    }

    /// The one task the asking agent is assigned, read from the state.
    fn own_task(&self) -> Step<String> {
        let Some(me) = self.me()? else {
            return usage("missing the task (outside an agent, name it)");
        };
        let s = self.state()?;
        let mine = active_for(&s, &me);
        match mine.as_slice() {
            [only] => Ok(task_shown(&s, &only.task_id)),
            [] => usage("you are assigned no task"),
            several => {
                let ids: Vec<String> = several.iter().map(|a| task_shown(&s, &a.task_id)).collect();
                usage(format!("name one of {}", ids.join(", ")))
            }
        }
    }

    fn note(&self) -> Step<Answer> {
        let first = self.word(2);
        let named = first.filter(|f| Named::<kind::Task>::parse(f).is_some());
        let words = if named.is_some() {
            self.p.words_from(3)
        } else {
            self.p.words_from(2)
        };
        let text = self.words(&words, &TEXT_OPTIONS)?;
        let text = need(Some(&text), "the note's text")?;
        let text = task_note_text(text).or_else(|e| usage(e.to_string()))?;
        let task = match named {
            Some(task) => task.to_owned(),
            None => self.own_task()?,
        };
        let _: TaskCommandResponse = self.daemon.post(
            &format!("/v1/tasks/{task}/notes"),
            &AddTaskNoteRequest {
                idempotency_key: key()?,
                text,
            },
            CALL,
        )?;
        Ok(format!("noted on {task}").into())
    }
}

/// The task `r` made or started, by its short id, or the long one of a task without.
fn made(r: &CreateTaskResponse) -> String {
    called(r.short_id.as_ref(), &r.task_id)
}

/// The directory a new agent starts in: one under the daemon user's home as given, for the daemon
/// to expand, and any other made absolute from where the command runs.
pub(crate) fn start_dir(dir: &str) -> String {
    if dir.starts_with('~') {
        dir.to_owned()
    } else {
        resolve(dir)
    }
}

/// Where `file` really is, through any link, as the daemon knows its folders; for one that isn't there,
/// where it would be, for the daemon to say so.
fn whole_path(file: &str) -> String {
    let real = std::fs::canonicalize(file).ok();
    let real = real.and_then(|real| real.into_os_string().into_string().ok());
    real.unwrap_or_else(|| resolve(file))
}

/// `dir` from where the command runs, as Node's `path.resolve` makes it absolute.
fn resolve(dir: &str) -> String {
    if dir.starts_with('/') {
        return normalize(dir);
    }
    let cwd = std::env::current_dir()
        .map_or_else(|_| "/".to_owned(), |c| c.to_string_lossy().into_owned());
    normalize(&format!("{cwd}/{dir}"))
}

/// The labels `list` names, commas between them, or none for `none`: each its words, then `:` and
/// its tone if that is one of the app's. The daemon holds each to the rules.
fn labels_of(list: &str) -> Vec<LinkLabel> {
    if list == "none" {
        return Vec::new();
    }
    let label = |given: &str| {
        let toned = given.rsplit_once(':').and_then(|(text, tone)| {
            let tone = serde_json::from_value(tone.trim().into()).ok()?;
            Some((text, tone))
        });
        let (text, tone) = toned.unwrap_or((given, Tone::Neutral));
        LinkLabel {
            text: text.trim().to_owned(),
            tone,
        }
    };
    list.split(',').map(label).collect()
}
