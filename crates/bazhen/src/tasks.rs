//! The verbs agents and humans run on tasks and on each other: each is a daemon call built from the
//! command line, and its answer printed as plain lines. A command line that doesn't say what to
//! do is refused before anything is sent, with why.

use std::io::Read;
use std::path::Path;
use std::time::Duration;

use bazhen_client::Regular;

use bazhen_protocol::agents::{
    AgentCommandResponse, CallerResponse, HarnessId, RenameAgentRequest, StateSnapshot,
};
use bazhen_protocol::ids::{AssignmentId, MessageId, is_id, kind};
use bazhen_protocol::mail::{
    MESSAGE_WAIT_MAX_MS, MailboxState, SendMessageRequest, SendMessageResponse,
    WaitMessagesRequest, WaitMessagesResponse,
};
use bazhen_protocol::names::{AgentName, AgentRef, LAUNCHER_NAME_RULE, LauncherName, Role};
use bazhen_protocol::roles::RolesResponse;
use bazhen_protocol::short_ids::Named;
use bazhen_protocol::tasks::{
    AddTaskNoteRequest, AssignTaskRequest, AssignTaskResponse, BroadcastMessageRequest,
    BroadcastMessageResponse, CreateTaskRequest, CreateTaskResponse, DelegateTaskRequest,
    EscalateRequest, EscalateResponse, FinishTaskRequest, Grant, Launch, TaskCommandResponse,
    TaskDetail, TaskOutcome, UnassignTaskRequest,
};
use bazhen_protocol::text::task_note_text;
use serde::{Deserialize, Serialize};

use crate::Exit;
use crate::args::Parsed;
use crate::call::{ANOTHER_BUILD, CALL, Daemon, Failed, START, WAIT_MARGIN};
use crate::confine::{Outside, beneath};
use crate::fmt::{encode_uri_component, printable, uuid};
use crate::out::Out;
use crate::printers::{
    active_for, fleet, list_agents, list_roles, list_tasks, show_task, task_shown, whoami,
};
use crate::waits;
use bazhen_client::paths::normalize;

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
    Call(Failed),
}

impl From<Failed> for Stop {
    fn from(f: Failed) -> Self {
        Self::Call(f)
    }
}

pub(crate) type Step<T> = Result<T, Stop>;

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

const DELEGATE: &str = "/v1/tasks/delegate";

/// A delegation to a new agent the daemon goes on with though neither call came back.
fn delegating_still(harness: HarnessId, name: Option<&str>) -> String {
    let watch = name.map_or_else(
        || "bazhen agents lists the agent as it starts".to_owned(),
        |name| {
            format!(
                "bazhen agents wait {} running waits for it",
                printable(name)
            )
        },
    );
    format!(
        "delegating to a new {} agent, under way still: {watch}, and bazhen tasks lists the task",
        harness.as_str()
    )
}

/// The options `agents send` and `tasks send` take beside their text; `--home` and `--port` are
/// every verb's, and `run` refuses `--json` but with `agents send --reply`.
const SEND_OPTIONS: [&str; 7] = ["file", "wait", "reply", "timeout", "json", "home", "port"];
const NOTE_OPTIONS: [&str; 3] = ["handoff", "home", "port"];
const ANSWER_OPTIONS: [&str; 2] = ["home", "port"];
const PASS_OPTIONS: [&str; 2] = ["home", "port"];
const DEFAULT_WAIT_S: u64 = 60;

/// A finished task to open again. The message and its answer are the work layer's, which this
/// client can't build, so each is written here as it goes on the wire.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Reopen {
    idempotency_key: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    agent_id: Option<AgentRef>,
    #[serde(skip_serializing_if = "Option::is_none")]
    note: Option<String>,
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

/// An answer to a question another agent asked, the work layer's message as [`Reopen`] is.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Answering {
    idempotency_key: String,
    body: String,
}

/// A question passed on, to the human where it names no agent, the work layer's message as
/// [`Reopen`] is.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Passing {
    idempotency_key: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    agent_id: Option<AgentRef>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Reopened {
    assignment_id: AssignmentId,
    role: Role,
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
        Err(Stop::Call(failed)) => Err(failed),
    }
}

struct Verb<'a> {
    p: &'a Parsed,
    daemon: &'a Daemon,
    now_ms: i64,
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

/// An agent the command line names, by name or id.
pub(crate) fn agent_ref(value: Option<&str>, what: &str) -> Step<AgentRef> {
    let given = need(value, what)?;
    AgentRef::parse(given).or_else(|_| usage(format!("not an agent's name or id: {given}")))
}

/// A name the command line gives an agent, checked before the daemon is asked.
pub(crate) fn new_name(value: &str) -> Step<AgentName> {
    AgentName::parse(value).or_else(|e| usage(e.to_string()))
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

/// The exit of several sends: any bounced, else any still on its way, else landed.
fn worst(exits: &[Exit]) -> Exit {
    if exits.contains(&Exit::Bounced) {
        Exit::Bounced
    } else if exits.contains(&Exit::Queued) {
        Exit::Queued
    } else {
        Exit::Done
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
        self.state_within(CALL)
    }

    fn state_within(&self, within: Duration) -> Step<StateSnapshot> {
        Ok(self.daemon.get("/v1/state", within)?)
    }

    /// The agent this command runs inside, as the daemon takes its calls to be that agent's. The
    /// environment can't say: a process the daemon attributes to an agent may carry no agent
    /// variable, and a Codex command's `BAZHEN_AGENT_ID` may be another agent's.
    fn me(&self) -> Step<Option<String>> {
        self.me_within(CALL)
    }

    fn me_within(&self, within: Duration) -> Step<Option<String>> {
        let r: CallerResponse = self.daemon.get("/v1/caller", within)?;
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

    /// The role `--role` names, else `fallback`.
    fn role(&self, fallback: &str) -> Step<Role> {
        let given = self.value("role");
        Role::parse(given.unwrap_or(fallback)).map_or_else(
            || {
                usage(format!(
                    "--role is a role bazhen roles lists, not {}",
                    given.unwrap_or("")
                ))
            },
            Ok,
        )
    }

    /// The text of a file a brief or a message comes from: a regular file, or `/dev/stdin`, each
    /// at most `FILE_MAX` bytes. A FIFO, a device or anything else is refused, so `/dev/zero`
    /// can't run the CLI out of memory, nor a FIFO with no writer hold it for ever.
    ///
    /// An agent's file is sent only from under the directory it was launched in: its harness
    /// may let it run a verb with a file without asking the human, so this is what keeps it from
    /// sending any file the user can read. Only the exact path `/dev/stdin` is exempt, since what
    /// feeds stdin is the shell's doing, which the harness judges. Whose call it is comes from
    /// the daemon, which knows an agent by its process tree as well as its environment; when the
    /// daemon can't say, nothing is sent. Its calls take what is left of `within`, when a
    /// deadline holds the command, else a call's usual time.
    fn read_file(&self, path: &str, within: Option<waits::Deadline>) -> Step<String> {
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
        let read = Regular::read(Path::new(path), FILE_MAX).map_err(|e| unread(e.to_string()))?;
        let bytes = match self.launched_in(within)? {
            None => read.into_bytes(),
            Some(root) => beneath(read, Path::new(&root)).map_err(|e| {
                let root = printable(&root);
                unread(match e {
                    Outside::Path => format!(
                        "an agent reads files only under the directory it was launched in, \
                         {root}; send other text in quotes or by --file /dev/stdin"
                    ),
                    Outside::Io(e) => format!("can't resolve it under {root}: {e}"),
                })
            })?,
        };
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }

    /// The directory the agent this command runs inside was launched in; none for the human.
    fn launched_in(&self, within: Option<waits::Deadline>) -> Step<Option<String>> {
        let left = || within.map_or(CALL, waits::Deadline::left);
        let Some(me) = self.me_within(left())? else {
            return Ok(None);
        };
        let s = self.state_within(left())?;
        s.agents
            .into_iter()
            .find(|a| a.id.as_str() == me)
            .map(|a| Some(a.cwd))
            .ok_or_else(|| Stop::Refused(format!("the daemon has no agent {me}")))
    }

    /// A brief, given as text or by a file, never both.
    fn brief(&self) -> Step<String> {
        if self.has("brief") && self.has("brief-file") {
            return usage("give --brief or --brief-file, not both");
        }
        match self.value("brief-file") {
            Some(file) => self.read_file(file, None),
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
        let sends = name == "send" || (name == "tasks" && sub == Some("send"));
        if !sends && self.has("file") {
            return usage("--file is for agents send and tasks send; a brief takes --brief-file");
        }
        for (option, allowed, owner) in [
            ("wait", sends, "agents send and tasks send"),
            ("reply", name == "send", "agents send"),
            ("timeout", sends, "agents send and tasks send"),
            (
                "json",
                name == "agents" || (name == "send" && self.has("reply")),
                "agents list and agents send --reply",
            ),
            ("force", false, "agents close and shells close"),
            ("confirm-busy", false, "agents close and shells close"),
            ("fresh", false, "agents relaunch"),
            (
                "to",
                name == "tasks" && sub == Some("reopen"),
                "tasks reopen",
            ),
            ("waits-on", sets, "tasks set"),
            ("later", sets, "tasks set"),
            ("now", sets, "tasks set"),
        ] {
            if self.has(option) && !allowed {
                return usage(format!("--{option} is for {owner}"));
            }
        }
        if self.has("handoff") && !(name == "tasks" && sub == Some("note")) {
            return usage("--handoff is for tasks note");
        }
        let (verb, words) = match (name, sub) {
            ("agents" | "roles" | "tasks", Some("list")) => (format!("{name} list"), 2),
            ("agents" | "roles", _) => (name.to_owned(), 1),
            ("whoami", _) => ("agents whoami".to_owned(), 1),
            _ => (String::new(), usize::MAX),
        };
        if let Some(extra) = self.word(words) {
            return usage(format!("{verb} takes no {extra}"));
        }
        match name {
            "agents" => {
                let s = self.state()?;
                if self.has("json") {
                    let agents = fleet(&s, self.now_ms);
                    let text = serde_json::to_string_pretty(&agents)
                        .map_err(|e| Stop::Unreadable(e.to_string()))?;
                    return Ok(text.into());
                }
                Ok(list_agents(&s, self.now_ms).into())
            }
            "roles" => {
                let r: RolesResponse = self.daemon.get("/v1/roles", CALL)?;
                Ok(list_roles(&r).into())
            }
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
            "escalate" => self.escalate(),
            "answer" => self.answer(),
            "pass" => self.pass(),
            "send" => self.send(out),
            "delegate" => self.delegate(out),
            _ => self.task(out),
        }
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

    fn escalate(&self) -> Step<Answer> {
        let summary = self.p.words_from(1).join(" ");
        let summary = need(Some(&summary), "what to ask the human")?.to_owned();
        let r: EscalateResponse = self.daemon.post(
            "/v1/escalations",
            &EscalateRequest {
                idempotency_key: key()?,
                summary,
                task_id: self.value("task").map(str::to_owned),
                name: self.value("name").map(str::to_owned),
            },
            CALL,
        )?;
        let id = r.attention_id;
        Ok(match (r.asked_agent_id, r.why) {
            (Some(agent), _) => {
                format!("asked {agent} as {id}; the human is asked last, unless an agent answers")
            }
            (None, Some(why)) => {
                format!("escalated as {id}; asked the human, as {}", printable(&why))
            }
            (None, None) => format!("escalated as {id}; the human answers in the inbox"),
        }
        .into())
    }

    fn answer(&self) -> Step<Answer> {
        let id = need(self.word(1), "the question to answer")?;
        let body = self.words(&self.p.words_from(2), &ANSWER_OPTIONS)?;
        let body = need(Some(&body), "your answer")?.to_owned();
        let _: TaskCommandResponse = self.daemon.post(
            &format!("/v1/escalations/{}/answer", encode_uri_component(id)),
            &Answering {
                idempotency_key: key()?,
                body,
            },
            CALL,
        )?;
        Ok(format!("answered {}", printable(id)).into())
    }

    fn pass(&self) -> Step<Answer> {
        // An option dropped unsaid would leave a reason given with it unread.
        if let Some(other) = self.p.given().find(|o| !PASS_OPTIONS.contains(o)) {
            return usage(format!("inbox pass takes no --{other}"));
        }
        let id = need(self.word(1), "the question to pass on")?;
        let to = need(
            self.word(2),
            "whom to pass it to: an agent, or me for the human",
        )?;
        if let Some(extra) = self.word(3) {
            return usage(format!("inbox pass takes no {extra}"));
        }
        // The word for the human before any agent's name, which are taken whatever their case.
        let agent_id = if to.eq_ignore_ascii_case("me") {
            None
        } else {
            Some(agent_ref(Some(to), "the agent")?)
        };
        let whom = agent_id
            .as_ref()
            .map_or_else(|| "the human".to_owned(), ToString::to_string);
        let _: TaskCommandResponse = self.daemon.post(
            &format!("/v1/escalations/{}/pass", encode_uri_component(id)),
            &Passing {
                idempotency_key: key()?,
                agent_id,
            },
            CALL,
        )?;
        Ok(format!("passed {} to {whom}", printable(id)).into())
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

    /// The text of a message: its words, or the file `--file` names, never both, read within
    /// what is left of `within` when a deadline holds the command.
    fn body(&self, words: &[&str], within: Option<waits::Deadline>) -> Step<String> {
        let text = self.words(words, &SEND_OPTIONS)?;
        if !text.is_empty() && self.has("file") {
            return usage("give the text or --file, not both");
        }
        match self.value("file") {
            Some(file) => self.read_file(file, within),
            None => Ok(need(Some(&text), "the text to send")?.to_owned()),
        }
    }

    fn send(&self, out: &mut Out) -> Step<Answer> {
        if self.has("task") {
            return usage(
                "agents send takes no --task: to send to a task's agents, use tasks send <task>; \
                 to send text that holds --task, put it in quotes",
            );
        }
        let agent = agent_ref(self.word(1), "the agent to send to")?;
        if self.has("reply") {
            return self.send_for_reply(&agent, out);
        }
        let body = self.body(&self.p.words_from(2), None)?;
        let wait = self.wait_ms()?;
        if wait.is_some()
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
        };
        let r: SendMessageResponse = self.daemon.post(
            &format!(
                "/v1/agents/{}/messages",
                encode_uri_component(agent.as_str())
            ),
            &request,
            CALL,
        )?;
        match wait {
            None => Ok(format!("sent {} to {agent}", r.message_id).into()),
            Some(ms) => {
                let name = agent.to_string();
                self.wait_for(
                    &[(r.message_id.clone(), name.clone())],
                    ms,
                    &[],
                    |_| name.clone(),
                    out,
                )
            }
        }
    }

    /// Sends, then waits for the agent's reply. Only an agent can be replied to, so the human is
    /// refused before anything is sent. `--timeout` holds every call, those that find whose call
    /// it is to read a file for among them.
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
        let body = match self.body(&self.p.words_from(2), Some(deadline)) {
            Err(Stop::Call(Failed::NotRunning)) if deadline.passed() => return Ok(timed_out(out)),
            body => body?,
        };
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
        if Self::names(agent, me.as_str(), state) {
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
            },
            deadline.left(),
        );
        let Some(r) = waits::in_time::<SendMessageResponse>(deadline, sent)? else {
            return Ok(timed_out(out));
        };
        out.err(&format!(
            "sent {} to {agent}\nwaiting up to {} s for a reply",
            r.message_id,
            deadline.timeout().as_secs()
        ));
        let exit = waits::reply(self.daemon, r.message_id, deadline, self.has("json"), out)?;
        Ok(Answer { text: None, exit })
    }

    fn task_send(&self, out: &mut Out) -> Step<Answer> {
        let task = need(self.word(2), "the task to send to")?;
        let body = self.body(&self.p.words_from(3), None)?;
        let wait = self.wait_ms()?;
        let r: BroadcastMessageResponse = self.daemon.post(
            &format!("/v1/tasks/{}/messages", encode_uri_component(task)),
            &BroadcastMessageRequest {
                idempotency_key: key()?,
                body,
            },
            CALL,
        )?;
        self.broadcast(&r, wait, out)
    }

    /// A task's broadcast: each message sent and each assignee skipped, waited on when asked. One
    /// that skipped anyone exits as bounced, so a script never takes it for having reached the
    /// whole task.
    fn broadcast(
        &self,
        r: &BroadcastMessageResponse,
        wait: Option<u64>,
        out: &mut Out,
    ) -> Step<Answer> {
        let skipped: Vec<String> = r
            .skipped
            .iter()
            .map(|s| format!("skipped {}: {}", s.agent_id, s.reason))
            .collect();
        let Some(ms) = wait else {
            let mut lines: Vec<String> = r
                .sent
                .iter()
                .map(|m| format!("sent {} to {}", m.message_id, m.agent_id))
                .collect();
            lines.extend(skipped.iter().cloned());
            let exit = if skipped.is_empty() {
                Exit::Done
            } else {
                Exit::Bounced
            };
            return Ok(Answer {
                text: Some(lines.join("\n")),
                exit,
            });
        };
        if r.sent.is_empty() {
            return Ok(Answer {
                text: Some(skipped.join("\n")),
                exit: Exit::Bounced,
            });
        }
        let sent: Vec<(MessageId, String)> = r
            .sent
            .iter()
            .map(|m| (m.message_id.clone(), m.agent_id.to_string()))
            .collect();
        self.wait_for(&sent, ms, &skipped, str::to_owned, out)
    }

    /// Says what was sent, waits on it, then prints each message's state after `skipped`, and
    /// exits as they stand. What was sent is said before the wait, so a sender whose wait fails
    /// still knows what went, and resends nothing.
    fn wait_for(
        &self,
        sent: &[(MessageId, String)],
        ms: u64,
        skipped: &[String],
        to: impl Fn(&str) -> String,
        out: &mut Out,
    ) -> Step<Answer> {
        let said: Vec<String> = sent
            .iter()
            .map(|(id, agent)| format!("sent {id} to {}", to(agent)))
            .collect();
        out.err(&format!(
            "{}\nwaiting up to {} s",
            said.join("\n"),
            ms / 1000
        ));
        let ids = sent.iter().map(|(id, _)| id.clone()).collect();
        let r: WaitMessagesResponse = self.daemon.post(
            "/v1/messages/wait",
            &WaitMessagesRequest {
                message_ids: ids,
                timeout_ms: ms,
            },
            Duration::from_millis(ms) + WAIT_MARGIN,
        )?;
        let mut lines: Vec<String> = skipped.to_vec();
        lines.extend(r.messages.iter().map(|m| {
            format!(
                "{} to {}: {}",
                m.id,
                to(m.agent_id.as_str()),
                m.state.as_str()
            )
        }));
        let mut exits: Vec<Exit> = skipped.iter().map(|_| Exit::Bounced).collect();
        exits.extend(r.messages.iter().map(|m| exit_for(m.state)));
        Ok(Answer {
            text: Some(lines.join("\n")),
            exit: worst(&exits),
        })
    }

    fn delegate(&self, out: &mut Out) -> Step<Answer> {
        let harness = self.value("launch");
        let sub = self.word(1);
        if harness.is_some() && sub.is_some() {
            return usage("name the agent to delegate to, or --launch one, not both");
        }
        if harness.is_none() && self.has("dir") {
            return usage("--dir is where a --launch agent starts; give --launch too");
        }
        if harness.is_none() && self.has("name") {
            return usage(
                "--name names a --launch agent; give --launch too, or bazhen agents rename one that runs",
            );
        }
        if harness.is_none() && self.has("launcher") {
            return usage("--launcher is what a --launch agent starts through; give --launch too");
        }
        let launched = match harness {
            None => None,
            Some(h) => Some(HarnessId::parse(h).map_or_else(
                || {
                    let all: Vec<&str> = HarnessId::ALL.iter().map(|h| h.as_str()).collect();
                    usage(format!("--launch is {}, not {h}", all.join(" or ")))
                },
                Ok,
            )?),
        };
        let (agent_id, launch) = match launched {
            None => (
                Some(agent_ref(
                    sub,
                    "the agent to delegate to, or --launch <harness>",
                )?),
                None,
            ),
            Some(harness) => {
                let cwd = self.value("dir").map(start_dir);
                let name = self.value("name").map(new_name).transpose()?;
                let through = self.value("launcher").map(launcher).transpose()?;
                // Another build's daemon could start the harness with no launcher.
                if through.is_some() && !self.daemon.is_this_build()? {
                    return Err(Stop::Refused(ANOTHER_BUILD.to_owned()));
                }
                (
                    None,
                    Some(Launch {
                        harness,
                        cwd,
                        name,
                        launcher: through,
                    }),
                )
            }
        };
        let role = self.role("worker")?;
        let title = need(self.value("title"), "--title")?.to_owned();
        let brief = self.brief()?;
        let request = DelegateTaskRequest {
            idempotency_key: key()?,
            from_task_id: self.value("task").map(str::to_owned),
            agent_id,
            launch,
            role,
            title,
            brief,
        };
        let r: CreateTaskResponse = match launched {
            None => self.daemon.post(DELEGATE, &request, CALL)?,
            Some(harness) => {
                // The daemon answers once the agent's launch settles, and launches whether or
                // not its caller waits. Asked again with its key, it waits on that launch and
                // delegates once.
                let sent = match self.daemon.post(DELEGATE, &request, START) {
                    Err(Failed::NotRunning) => self.daemon.post(DELEGATE, &request, START),
                    sent => sent,
                };
                match sent {
                    Err(Failed::NotRunning) if self.daemon.answers()? => {
                        out.err(&delegating_still(harness, self.value("name")));
                        return Ok(Answer {
                            text: None,
                            exit: Exit::TimedOut,
                        });
                    }
                    sent => sent?,
                }
            }
        };
        Ok(match launched {
            None => format!("delegated {} to {}", made(&r), sub.unwrap_or_default()),
            Some(h) => format!(
                "delegated {} to a new {} agent, as {}",
                made(&r),
                h.as_str(),
                r.assignment_id
                    .as_ref()
                    .map_or_else(|| "?".to_owned(), ToString::to_string)
            ),
        }
        .into())
    }

    fn task(&self, out: &mut Out) -> Step<Answer> {
        match self.word(1) {
            Some("show") => {
                let id = need(self.word(2), "the task")?;
                let d: TaskDetail = self.daemon.get(&format!("/v1/tasks/{id}"), CALL)?;
                let s = self.state()?;
                Ok(show_task(&d, &s).into())
            }
            Some("create") => self.create(),
            Some("assign") => {
                let task = need(self.word(2), "the task")?;
                let agent = agent_ref(self.word(3), "the agent")?;
                let role = self.role("worker")?;
                let r: AssignTaskResponse = self.daemon.post(
                    &format!("/v1/tasks/{task}/assign"),
                    &AssignTaskRequest {
                        idempotency_key: key()?,
                        agent_id: agent.clone(),
                        role,
                    },
                    CALL,
                )?;
                Ok(format!("assigned {agent} as {}", r.assignment_id).into())
            }
            Some("unassign") => {
                let task = need(self.word(2), "the task")?;
                let assignment = need(self.word(3), "the assignment")?;
                let _: TaskCommandResponse = self.daemon.post(
                    &format!("/v1/tasks/{task}/unassign"),
                    &UnassignTaskRequest {
                        idempotency_key: key()?,
                        assignment_id: assignment.to_owned(),
                    },
                    CALL,
                )?;
                Ok(format!("unassigned {assignment}").into())
            }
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
            Some("note") => self.note(),
            Some("send") => self.task_send(out),
            _ => {
                let me = if self.has("all") { None } else { self.me()? };
                let s = self.state()?;
                Ok(list_tasks(&s, me.as_deref()).into())
            }
        }
    }

    fn create(&self) -> Step<Answer> {
        let title = need(self.value("title"), "--title")?.to_owned();
        let brief = self.brief()?;
        let parent_task_id = self.value("parent").map(str::to_owned);
        let assign = match self.value("assign") {
            None => None,
            Some(agent) => Some(Grant {
                agent_id: agent_ref(Some(agent), "--assign")?,
                role: self.role("worker")?,
            }),
        };
        let r: CreateTaskResponse = self.daemon.post(
            "/v1/tasks",
            &CreateTaskRequest {
                idempotency_key: key()?,
                title,
                brief,
                parent_task_id,
                assign,
            },
            CALL,
        )?;
        Ok(match &r.assignment_id {
            None => format!("created {}", made(&r)),
            Some(a) => format!("created {}, assigned as {a}", made(&r)),
        }
        .into())
    }

    fn finish(&self, task: &str, outcome: TaskOutcome) -> Step<Answer> {
        let _: TaskCommandResponse = self.daemon.post(
            &format!("/v1/tasks/{task}/finish"),
            &FinishTaskRequest {
                idempotency_key: key()?,
                outcome,
                note: self.value("note").map(str::to_owned),
                cascade: self.has("cascade").then_some(true),
            },
            CALL,
        )?;
        Ok(format!("{task} {}", outcome.as_str()).into())
    }

    fn reopen(&self) -> Step<Answer> {
        let task = need(self.word(2), "the task")?;
        let agent_id = match self.value("to") {
            None => None,
            to => Some(agent_ref(to, "--to")?),
        };
        let note = match self.value("note") {
            None => None,
            Some(note) => Some(task_note_text(note).or_else(|e| usage(e.to_string()))?),
        };
        let r: Reopened = self.daemon.post(
            &format!("/v1/tasks/{task}/reopen"),
            &Reopen {
                idempotency_key: key()?,
                agent_id,
                note,
            },
            CALL,
        )?;
        Ok(format!(
            "{task} is open again, assigned as {} ({})",
            r.assignment_id, r.role
        )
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
        let text = self.words(&words, &NOTE_OPTIONS)?;
        let text = need(Some(&text), "the note's text")?;
        let text = task_note_text(text).or_else(|e| usage(e.to_string()))?;
        let handoff = self.has("handoff");
        let task = match named {
            Some(task) => task.to_owned(),
            None => self.own_task()?,
        };
        let _: TaskCommandResponse = self.daemon.post(
            &format!("/v1/tasks/{task}/notes"),
            &AddTaskNoteRequest {
                idempotency_key: key()?,
                text,
                handoff: handoff.then_some(true),
            },
            CALL,
        )?;
        let suffix = if handoff {
            ", as a handoff for whoever is assigned it next"
        } else {
            ""
        };
        Ok(format!("noted on {task}{suffix}").into())
    }
}

/// The task `r` made, by its short id, then its long one.
fn made(r: &CreateTaskResponse) -> String {
    r.short_id.as_ref().map_or_else(
        || r.task_id.to_string(),
        |short| format!("{short} ({})", r.task_id),
    )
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

/// `dir` from where the command runs, as Node's `path.resolve` makes it absolute.
fn resolve(dir: &str) -> String {
    if dir.starts_with('/') {
        return normalize(dir);
    }
    let cwd = std::env::current_dir()
        .map_or_else(|_| "/".to_owned(), |c| c.to_string_lossy().into_owned());
    normalize(&format!("{cwd}/{dir}"))
}
