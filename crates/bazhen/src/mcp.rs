//! `bazhen mcp`: a Codex thread's agent verbs as MCP tools, served on stdin and stdout. Codex's
//! sandbox refuses the daemon's socket, so Bazhen gives each thread it starts this server, which
//! Codex runs outside the sandbox. The sandbox gains nothing: the server makes the calls the CLI
//! makes for an agent's verbs, and nothing else.
//!
//! Each tool is one verb of `AGENT_TOOLS`. Its arguments become the verb's own command line, given
//! as they are and never parsed, so a value that reads like an option stays text. A start's `dir` says
//! where the new agent works, as a person's does; no other argument names a file, a directory or another daemon. The verb runs as the CLI runs it, and the tool's
//! answer is what the CLI would print. The server calls as the Codex thread the call names, as a
//! command in that thread does, and serves one thread only: its agent's, whose id Bazhen gives it.
//! It writes nothing but its answers once it has started.

use std::io::{self, BufRead, Write};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;

use bazhen_client::Caller;
use bazhen_protocol::agents::{CallerResponse, PermissionMode};
use bazhen_protocol::ids::{AgentId, kind};
use bazhen_protocol::short_ids::Named;
use bazhen_protocol::tools::{AGENT_TOOL_WAIT_MAX_S, AgentTool, tools_for};
use serde_json::{Map, Value, json};

use crate::args::Parsed;
use crate::call::{CALL, Daemon, Failed};
use crate::out::Out;
use crate::{Exit, Handler, dispatch, paths, route, waits};
use Kind::{Flag, Folder, Seconds, Task, Text, Texts};

pub(crate) const MCP_USAGE: &str = "usage:
  bazhen mcp [--permission-mode ask|auto|acceptEdits|plan|readOnly]
mcp serves a Codex thread's agent verbs as MCP tools on stdin and stdout, the tools its
permission mode offers: ask, auto, acceptEdits and no mode offer every agent verb; plan and
readOnly only those that change nothing. Bazhen starts it for each Codex thread, with BAZHEN_SOCKET
and BAZHEN_AGENT_ID set.";

/// The most bytes one message may take, its newline left out. A message holds what a tool is
/// given, as the text of a message to send, which the daemon caps well under this.
const MESSAGE_MAX: usize = 4 << 20;

/// The most tool calls running at once: a wait holds one for minutes, and the calls of one
/// thread are its model's, which makes a few at a time.
const CALLS_MAX: usize = 16;

/// The protocol versions this server speaks.
const VERSIONS: [&str; 3] = ["2024-11-05", "2025-03-26", NEWEST];
const NEWEST: &str = "2025-06-18";
/// This server's own, as `initialize` says it.
const VERSION: &str = env!("CARGO_PKG_VERSION");

/// One message a client sent.
#[derive(Clone, PartialEq)]
pub enum Message {
    /// A request, answered under its id.
    Request {
        id: Value,
        method: String,
        params: Value,
    },
    /// A notification, which nothing answers.
    Notification,
}

/// A message that can't be answered as asked, with the id to refuse it under.
#[derive(Clone, PartialEq)]
pub enum Unread {
    /// Not JSON, or JSON that is no JSON-RPC message: refused under no id.
    NotJson,
    /// A message with an id but no method this server could run.
    NotRequest { id: Value },
    /// A JSON array, a batch of messages, which this server doesn't take: refused under no id.
    Batch,
}

/// A message's arguments hold what the model wrote: they show only how long they are.
impl std::fmt::Debug for Message {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Request { id, method, params } => f
                .debug_struct("Request")
                .field("id", &id.to_string().len())
                .field("method", method)
                .field("params", &params.to_string().len())
                .finish(),
            Self::Notification => f.write_str("Notification"),
        }
    }
}

/// An id is the client's to choose: it shows only how long it is.
impl std::fmt::Debug for Unread {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotJson => f.write_str("NotJson"),
            Self::Batch => f.write_str("Batch"),
            Self::NotRequest { id } => f
                .debug_struct("NotRequest")
                .field("id", &id.to_string().len())
                .finish(),
        }
    }
}

/// The message `line` holds, one JSON-RPC message without its newline.
///
/// # Errors
///
/// `Unread` when `line` is no JSON-RPC request or notification.
pub fn message(line: &[u8]) -> Result<Message, Unread> {
    let value = bazhen_json::from_slice(line).map_err(|_| Unread::NotJson)?;
    let mut object = match value {
        Value::Object(object) => object,
        Value::Array(_) => return Err(Unread::Batch),
        _ => return Err(Unread::NotJson),
    };
    let id = match object.remove("id") {
        None => None,
        Some(id @ (Value::String(_) | Value::Number(_))) => Some(id),
        Some(_) => return Err(Unread::NotJson),
    };
    let Some(Value::String(method)) = object.remove("method") else {
        return Err(id.map_or(Unread::NotJson, |id| Unread::NotRequest { id }));
    };
    let Some(id) = id else {
        return Ok(Message::Notification);
    };
    let params = object.remove("params").unwrap_or(Value::Null);
    if object.get("jsonrpc") != Some(&json!("2.0")) {
        return Err(Unread::NotRequest { id });
    }
    Ok(Message::Request { id, method, params })
}

/// What a tool's argument is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Text,
    /// A list of texts, each of which gives the option once more.
    Texts,
    /// A task's id, which the verb puts in the path it calls.
    Task,
    Flag,
    /// A folder's full path, as the server's own folder is not the agent's to go by.
    Folder,
    /// Whole seconds a wait may take, at most `AGENT_TOOL_WAIT_MAX_S`.
    Seconds,
}

/// Where an argument goes on the verb's command line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place {
    /// A word after the verb's, in the order the tool lists them.
    Word,
    /// The option of the argument's name.
    Option,
}

#[derive(Debug, Clone, Copy)]
struct Param {
    name: &'static str,
    kind: Kind,
    place: Place,
    required: bool,
    about: &'static str,
}

const fn word(name: &'static str, kind: Kind, required: bool, about: &'static str) -> Param {
    Param {
        name,
        kind,
        place: Place::Word,
        required,
        about,
    }
}

const fn option(name: &'static str, kind: Kind, required: bool, about: &'static str) -> Param {
    Param {
        name,
        kind,
        place: Place::Option,
        required,
        about,
    }
}

const AGENT: &str = "an agent's name or id";
const PRESET: &str = "the launched agent's preset, one bazhen presets lists; none unless given";
const LAUNCH: &str = "the harness of the new agent, or the launcher in config.toml to start it \
                      through, as bazhen agents launch takes it";
const LAUNCHER: &str = "the launcher in config.toml to start it through, with or without launch";
const EFFORT: &str = "how hard the model thinks, one of the words its harness has for it, as high";
const MODEL: &str = "the model to start it on, as its harness names it";
const WORKTREE: &str = "give the agent a git worktree of its own, whatever its project says";
const NO_WORKTREE: &str = "start the agent in the folder itself, not in a git worktree";
const IN: &str = "the task whose worktree the agent starts in, as to review its work; without dir";
const DIR: &str = "the full path of the folder the agent starts in, any there is; unless given, yours, or for a \
     task of a project yours isn't part of, that project's";
const FROM: &str = "the task whose commit the agent's new worktree starts from; main unless given";
const TIMEOUT: &str = "how long to wait, in whole seconds; 60 unless given";

/// A tool's description, its arguments, and the words after them that its verb always takes.
struct Spec {
    about: &'static str,
    params: &'static [Param],
    after: &'static [&'static str],
}

/// Each tool's name, description and arguments, and the words after them its verb always takes:
/// each verb's own arguments, less what names a file.
const SPECS: [(&str, &str, &[Param], &[&str]); 22] = [
    (
        "agents_list",
        "List the agents Bazhen runs, or with on, those open on another computer.",
        &[
            option("on", Text, false, "the other computer's name"),
            option("json", Flag, false, "print them as JSON"),
        ],
        &[],
    ),
    ("agents_whoami", "Say which agent you are.", &[], &[]),
    (
        "agents_rename",
        "Rename an agent.",
        &[
            word("agent", Text, true, AGENT),
            word("name", Text, true, "the agent's new name"),
        ],
        &[],
    ),
    (
        "agents_notes",
        "Show the folder an agent keeps its own notes in, or with folder, set it, yours too. No \
             file is moved.",
        &[
            word("agent", Text, true, AGENT),
            word(
                "folder",
                Text,
                false,
                "a project, then a folder in it, as notes/printer-setup, which need not be there",
            ),
            option(
                "none",
                Flag,
                false,
                "go back to the folder its preset names, or to none",
            ),
        ],
        &[],
    ),
    (
        "agents_send",
        "Send an agent a message. With wait, wait until it has the message; with reply, wait \
             for its reply.",
        &[
            word("agent", Text, true, AGENT),
            word("text", Text, true, "the message"),
            option(
                "on",
                Text,
                false,
                "the other computer the agent is on, where it isn't on this one",
            ),
            option("wait", Flag, false, "wait until the agent has the message"),
            option("reply", Flag, false, "wait for the agent's reply"),
            option("timeout", Seconds, false, TIMEOUT),
            option("json", Flag, false, "print the reply's wait as JSON"),
        ],
        &[],
    ),
    (
        "agents_wait",
        "Wait for an agent to reach a state: a lifecycle state, ended, ready or idle.",
        &[
            word("agent", Text, true, AGENT),
            word("until", Text, true, "the state to wait for"),
            option("timeout", Seconds, false, TIMEOUT),
            option("json", Flag, false, "print the daemon's whole answer"),
        ],
        &[],
    ),
    (
        "agents_close",
        "Close an agent, once its work is finished and you have checked it: its conversation \
             ends, the task and its notes stay. One with a program running in its shells is the \
             human's to close.",
        &[word("agent", Text, true, AGENT)],
        &[],
    ),
    (
        "tasks_list",
        "List your open tasks, or with all, every open task. With find, list the tasks of anyone, \
             finished ones too, that have those words.",
        &[
            option("all", Flag, false, "list every open task"),
            option(
                "find",
                Text,
                false,
                "words the task's title or id has, in any order",
            ),
        ],
        &[],
    ),
    (
        "tasks_show",
        "Show a task.",
        &[word("task", Task, true, "the task's id")],
        &[],
    ),
    (
        "tasks_create",
        "Create a task, and with launch, start a new agent on it, in a git worktree of its \
             own unless the project has them off. Bazhen names the agent by the task's short id.",
        &[
            option("title", Text, true, "the task's title"),
            option("brief", Text, true, "what the task is"),
            option("parent", Text, false, "the parent task's id"),
            option("launch", Text, false, LAUNCH),
            option("launcher", Text, false, LAUNCHER),
            option("model", Text, false, MODEL),
            option("effort", Text, false, EFFORT),
            option("as", Text, false, PRESET),
            option("dir", Folder, false, DIR),
            option("worktree", Flag, false, WORKTREE),
            option("no-worktree", Flag, false, NO_WORKTREE),
            option("in", Task, false, IN),
            option("from", Task, false, FROM),
        ],
        &[],
    ),
    (
        "tasks_start",
        "Start a new agent on an open task nobody is on, in a git worktree of its own unless the \
             project has them off. Bazhen names the agent by the task's short id.",
        &[
            word("task", Task, true, "the task's id"),
            option("launch", Text, false, LAUNCH),
            option("launcher", Text, false, LAUNCHER),
            option("model", Text, false, MODEL),
            option("effort", Text, false, EFFORT),
            option("as", Text, false, PRESET),
            option("dir", Folder, false, DIR),
            option("worktree", Flag, false, WORKTREE),
            option("no-worktree", Flag, false, NO_WORKTREE),
            option("in", Task, false, IN),
            option("from", Task, false, FROM),
        ],
        &[],
    ),
    (
        "tasks_done",
        "Mark a task done: the one you are assigned unless one is given.",
        &[
            word("task", Task, false, "the task's id"),
            option("note", Text, false, "a note on how it ended"),
            option(
                "cascade",
                Flag,
                false,
                "cancel its open subtasks too; without it they stay open",
            ),
        ],
        &[],
    ),
    (
        "tasks_cancel",
        "Cancel a task.",
        &[
            word("task", Task, true, "the task's id"),
            option("note", Text, false, "a note on why"),
            option(
                "cascade",
                Flag,
                false,
                "cancel its open subtasks too; without it they stay open",
            ),
        ],
        &[],
    ),
    (
        "tasks_reopen",
        "Open a done or cancelled task again, and give it back to its agent if that one is still there and on no other task.",
        &[
            word("task", Task, true, "the task's id"),
            option("note", Text, false, "what to change"),
        ],
        &[],
    ),
    (
        "tasks_set",
        "Say which tasks a task waits for, in place of those said before, or put it off. It holds \
             nothing back: the task can still be given to an agent.",
        &[
            word("task", Task, true, "the task's id"),
            option(
                "waits-on",
                Text,
                false,
                "the ids of the tasks it waits for, with commas between them, or none",
            ),
            option("later", Flag, false, "put it off"),
            option("now", Flag, false, "take it up again"),
        ],
        &[],
    ),
    (
        "tasks_link",
        "Put an address on a task, such as a pull request's, with a name and labels people see \
             beside it; or take it off. Nobody is told of them.",
        &[
            word("task", Task, true, "the task's id"),
            word("address", Text, true, "an http or https address"),
            option("name", Text, false, "what it is called, as #12"),
            option(
                "labels",
                Text,
                false,
                "all its labels from now on, commas between them, or none: each a few words, then \
                     if you like a colon and neutral, accent, positive, caution, attention or danger",
            ),
            option("remove", Flag, false, "take it off the task"),
        ],
        &[],
    ),
    (
        "tasks_note",
        "Add a note to a task: the one you are assigned unless one is given.",
        &[
            word("task", Task, false, "the task's id"),
            word("text", Text, true, "the note"),
        ],
        &[],
    ),
    (
        "tasks_wait",
        "Wait for a task to be done.",
        &[
            word("task", Task, true, "the task's id"),
            option("timeout", Seconds, false, TIMEOUT),
            option("json", Flag, false, "print the daemon's whole answer"),
        ],
        &["done"],
    ),
    (
        "inbox_escalate",
        "Ask the human one thing; the answer reaches you as a message. Two decisions are two \
         questions, unless one hangs on the other. To ask another agent, send it a message.",
        &[
            word(
                "question",
                Text,
                true,
                "the first line is the question alone, clear by itself, in at most 120 characters, an \
             address in it counted; below it, after a line break, only what they need to decide, \
             in short lines or a list, and what you recommend; at most 500 characters in all; the \
             rest goes in a file of your task's folder, or your project's, by its whole path or its \
             address, which is a link there",
            ),
            option(
                "option",
                Texts,
                false,
                "two to four answers the human can pick, each short, with what it means after a colon, \
             as Not yet: I ask again on Monday; end the one you recommend with (recommended); they \
             can always answer in their own words",
            ),
            option(
                "page",
                Text,
                false,
                "in place of option, for several decisions that belong together: the whole path of an .html \
             file in your task's folder, or your project's, that asks them; an element with \
             data-decision=\"the question\" asks, and two to six after it, each with \
             data-option=\"the answer: what it means\", are its answers, written as for option; the human \
             answers on the page",
            ),
        ],
        &[],
    ),
    (
        "inbox_withdraw",
        "Take back a question you asked the human that is still open.",
        &[word(
            "question",
            Text,
            true,
            "its id, as inbox_escalate gave it",
        )],
        &[],
    ),
    (
        "presets_list",
        "List the presets an agent can have.",
        &[],
        &[],
    ),
    (
        "terminals_screen",
        "Read what an agent's screen shows now, as text, as when it seems to hang.",
        &[word("agent", Text, true, AGENT)],
        &[],
    ),
];

/// Tool `name`'s description and arguments.
fn spec(name: &str) -> Option<Spec> {
    SPECS
        .iter()
        .find(|(n, ..)| *n == name)
        .map(|&(_, about, params, after)| Spec {
            about,
            params,
            after,
        })
}

/// The tools of the read row that change something: they ask a question and take it back, so a
/// thread that may only read can still ask.
const READ_ROW_WRITERS: [&str; 2] = ["inbox_escalate", "inbox_withdraw"];

/// `tool` as `tools/list` gives it.
fn listed(tool: &AgentTool) -> Value {
    let spec = spec(tool.name).unwrap_or(Spec {
        about: "",
        params: &[],
        after: &[],
    });
    let properties: Map<String, Value> = spec
        .params
        .iter()
        .map(|p| {
            let schema = match p.kind {
                Kind::Flag => json!({ "type": "boolean", "description": p.about }),
                Kind::Seconds => json!({
                    "type": "integer",
                    "minimum": 1,
                    "maximum": AGENT_TOOL_WAIT_MAX_S,
                    "description": p.about,
                }),
                Kind::Text | Kind::Task | Kind::Folder => {
                    json!({ "type": "string", "description": p.about })
                }
                Kind::Texts => json!({
                    "type": "array",
                    "items": { "type": "string" },
                    "description": p.about,
                }),
            };
            (p.name.to_owned(), schema)
        })
        .collect();
    let required: Vec<&str> = spec
        .params
        .iter()
        .filter(|p| p.required)
        .map(|p| p.name)
        .collect();
    json!({
        "name": tool.name,
        "description": spec.about,
        "annotations": { "readOnlyHint": tool.read_only && !READ_ROW_WRITERS.contains(&tool.name) },
        "inputSchema": {
            "type": "object",
            "properties": properties,
            "required": required,
            "additionalProperties": false,
        },
    })
}

/// The command line `arguments` say for `tool`; why not, as the tool's answer, when they don't
/// fit its arguments.
fn command(tool: &AgentTool, arguments: &Value) -> Result<Parsed, String> {
    let spec = spec(tool.name).ok_or_else(|| format!("no tool {}", tool.name))?;
    let given = match arguments {
        Value::Null => Map::new(),
        Value::Object(given) => given.clone(),
        _ => return Err(format!("{}'s arguments are an object", tool.name)),
    };
    if let Some(unknown) = given
        .keys()
        .find(|k| !spec.params.iter().any(|p| p.name == k.as_str()))
    {
        let now = if unknown == "role" {
            ": roles are presets now, so name one with as"
        } else {
            ""
        };
        return Err(format!("{} takes no argument {unknown}{now}", tool.name));
    }
    let mut words: Vec<String> = tool.verb.split(' ').map(str::to_owned).collect();
    let mut options = Vec::new();
    for p in spec.params {
        let Some(value) = given.get(p.name).filter(|v| !v.is_null()) else {
            if p.required {
                return Err(format!("{} needs {}", tool.name, p.name));
            }
            continue;
        };
        match argument(p, value).map_err(|why| format!("{}: {why}", p.name))? {
            Given::Text(text) if p.place == Place::Word => words.push(text),
            Given::Text(text) => options.push((p.name, Some(text))),
            Given::Texts(texts) => {
                options.extend(texts.into_iter().map(|text| (p.name, Some(text))));
            }
            Given::On => options.push((p.name, None)),
            Given::Off => {}
        }
    }
    words.extend(spec.after.iter().map(|&w| w.to_owned()));
    Ok(Parsed::given_as(words, options))
}

/// What an argument puts on the command line.
enum Given {
    Text(String),
    /// An option given once for each.
    Texts(Vec<String>),
    /// A switch, given.
    On,
    /// A switch left off, which is not given at all.
    Off,
}

/// `value` as what its command line takes.
fn argument(p: &Param, value: &Value) -> Result<Given, String> {
    match p.kind {
        Kind::Flag => match value {
            Value::Bool(true) => Ok(Given::On),
            Value::Bool(false) => Ok(Given::Off),
            _ => Err("is true or false".to_owned()),
        },
        Kind::Seconds => value
            .as_u64()
            .filter(|s| (1..=AGENT_TOOL_WAIT_MAX_S).contains(s))
            .map(|s| Given::Text(s.to_string()))
            .ok_or_else(|| format!("is whole seconds from 1 to {AGENT_TOOL_WAIT_MAX_S}")),
        Kind::Text => text(value).map(Given::Text),
        Kind::Texts => value
            .as_array()
            .ok_or_else(|| "is a list of texts".to_owned())?
            .iter()
            .map(text)
            .collect::<Result<_, _>>()
            .map(Given::Texts),
        Kind::Folder => {
            let given = text(value)?;
            if given.starts_with('/') || given.starts_with('~') {
                Ok(Given::Text(given))
            } else {
                Err(format!("is a folder's full path, not {given}"))
            }
        }
        Kind::Task => {
            let given = text(value)?;
            if Named::<kind::Task>::parse(&given).is_some() {
                Ok(Given::Text(given))
            } else {
                Err(format!("is a task's id, not {given}"))
            }
        }
    }
}

fn text(value: &Value) -> Result<String, String> {
    value
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| "is text".to_owned())
}

/// What a tool call answers when no daemon answers on `socket`. The agent can't point its server at
/// another socket, as a person at a shell can, so it hears only that the daemon is down.
fn daemon_down(socket: &paths::Socket) -> String {
    format!(
        "the Bazhen daemon isn't running on {}; this tool works again once it is",
        socket.path
    )
}

/// The server: the daemon it calls, the agent it serves, the tools its mode offers, and the
/// thread it serves once one has called.
struct Server {
    socket: paths::Socket,
    agent: AgentId,
    tools: Vec<&'static AgentTool>,
    thread: Mutex<Option<String>>,
}

/// Starts serving on stdin and stdout, until stdin ends. A call still running then is left
/// unanswered: Codex closes the server's stdin as it is done with the thread, and none waits on it.
pub(crate) fn serve(p: &Parsed, socket: &paths::Socket, out: &mut Out) -> Exit {
    let agent = std::env::var("BAZHEN_AGENT_ID").ok();
    let server = match Server::new(p, socket, agent.as_deref()) {
        Ok(server) => server,
        Err(why) => {
            out.err(&format!("{why}\n{MCP_USAGE}"));
            return Exit::Usage;
        }
    };
    let answers: Arc<Mutex<dyn Write + Send>> = Arc::new(Mutex::new(io::stdout()));
    server.run(&mut io::stdin().lock(), &answers);
    Exit::Done
}

impl Server {
    /// The server `p` asks for on the daemon at `socket`, for the agent `agent` names. What `p` may
    /// hold is only ever added to: Codex starts the server of a thread again with the arguments
    /// the daemon gave when it loaded the thread, which may have been an older one.
    fn new(p: &Parsed, socket: &paths::Socket, agent: Option<&str>) -> Result<Self, String> {
        if let Some(other) = p.given().find(|&o| o != "permission-mode") {
            return Err(format!("mcp takes no --{other}"));
        }
        let mode = match p.value("permission-mode") {
            None => None,
            Some(given) => Some(
                PermissionMode::parse(given)
                    .ok_or_else(|| format!("--permission-mode is a mode, not {given}"))?,
            ),
        };
        if !socket.from_env {
            return Err("mcp serves the daemon BAZHEN_SOCKET names, and none is set".to_owned());
        }
        let agent = agent.and_then(AgentId::parse).ok_or_else(|| {
            "mcp serves the agent BAZHEN_AGENT_ID names, and none is set".to_owned()
        })?;
        Ok(Self {
            socket: socket.clone(),
            agent,
            tools: tools_for(mode).collect(),
            thread: Mutex::new(None),
        })
    }

    fn run(self, input: &mut impl BufRead, answers: &Arc<Mutex<dyn Write + Send>>) {
        let server = Arc::new(self);
        let running = Arc::new(AtomicUsize::new(0));
        while let Ok(Some(line)) = next_line(input) {
            if line
                .as_ref()
                .is_ok_and(|line| line.iter().all(u8::is_ascii_whitespace))
            {
                continue;
            }
            let answer = match line.map(|line| message(&line)) {
                Err(TooLong) | Ok(Err(Unread::NotJson)) => {
                    Some(failure(&Value::Null, -32700, "not a JSON-RPC message"))
                }
                Ok(Err(Unread::NotRequest { id })) => {
                    Some(failure(&id, -32600, "not a JSON-RPC request"))
                }
                Ok(Err(Unread::Batch)) => Some(failure(
                    &Value::Null,
                    -32600,
                    "a batch isn't taken: send each message on a line of its own",
                )),
                // notifications/cancelled among them: a call already running runs on, and its
                // answer still goes, which the client that cancelled it ignores.
                Ok(Ok(Message::Notification)) => None,
                Ok(Ok(Message::Request { id, method, params })) => match method.as_str() {
                    "initialize" => Some(success(&id, &initialized(&params))),
                    "ping" => Some(success(&id, &json!({}))),
                    "tools/list" => {
                        let tools: Vec<Value> = server.tools.iter().map(|t| listed(t)).collect();
                        Some(success(&id, &json!({ "tools": tools })))
                    }
                    "tools/call" => server.call(id, &params, &running, answers),
                    _ => Some(failure(&id, -32601, "no such method")),
                },
            };
            if let Some(answer) = answer {
                say(answers, &answer);
            }
        }
    }

    /// Answers a tool call: at once when it is refused, else from a thread of its own once its
    /// verb has run, so a wait doesn't hold the calls after it. The thread it names is checked
    /// here, in the order the calls came.
    fn call(
        self: &Arc<Self>,
        id: Value,
        params: &Value,
        running: &Arc<AtomicUsize>,
        answers: &Arc<Mutex<dyn Write + Send>>,
    ) -> Option<Value> {
        let name = params.get("name").and_then(Value::as_str).unwrap_or("");
        let Some(tool) = self.tools.iter().find(|t| t.name == name).copied() else {
            let now = if name == "roles_list" {
                ": roles are presets now, so call presets_list"
            } else {
                ""
            };
            return Some(success(&id, &refused(&format!("no tool {name} here{now}"))));
        };
        let thread = match self.thread_of(params.get("_meta")) {
            Ok(thread) => thread,
            Err(why) => return Some(success(&id, &refused(&why))),
        };
        let parsed = match command(tool, params.get("arguments").unwrap_or(&Value::Null)) {
            Ok(parsed) => parsed,
            Err(why) => return Some(success(&id, &refused(&why))),
        };
        if running.fetch_add(1, Ordering::SeqCst) >= CALLS_MAX {
            running.fetch_sub(1, Ordering::SeqCst);
            return Some(success(
                &id,
                &refused(&format!("{CALLS_MAX} tool calls are running already")),
            ));
        }
        let server = Arc::clone(self);
        let slot = Slot {
            id,
            running: Arc::clone(running),
            answers: Arc::clone(answers),
            answered: false,
        };
        thread::spawn(move || {
            let result = server.ran(&parsed, &thread);
            slot.answer(&result);
        });
        None
    }

    /// The thread a call names in its `_meta`, if it is the one this server serves. The first
    /// call's is asked of the daemon, and served from then on only if it is this server's agent's.
    fn thread_of(&self, meta: Option<&Value>) -> Result<String, String> {
        let Some(named) = meta.and_then(|m| m.get("threadId")).and_then(Value::as_str) else {
            return Err("the tool call names no Codex thread".to_owned());
        };
        let mut served = self.thread.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(served) = served.as_ref() {
            return if served == named {
                Ok(named.to_owned())
            } else {
                Err(format!(
                    "this server serves Codex thread {served}, not {named}"
                ))
            };
        }
        let daemon = Daemon::as_caller(&self.socket.path, self.caller(named));
        let caller: CallerResponse = daemon.get("/v1/caller", CALL).map_err(|f| match f {
            Failed::NotRunning => daemon_down(&self.socket),
            Failed::Refused(why) | Failed::NoRoute(why) | Failed::Unsendable(why) => why,
            Failed::Rejected(rejection) => rejection.to_string(),
        })?;
        match caller.agent_id {
            Some(agent) if agent == self.agent => {
                *served = Some(named.to_owned());
                Ok(named.to_owned())
            }
            Some(agent) => Err(format!(
                "Codex thread {named} is agent {agent}'s, not {}'s, which this server serves",
                self.agent
            )),
            None => Err(format!(
                "the daemon takes Codex thread {named} for no agent"
            )),
        }
    }

    /// The caller a call of Codex thread `thread` is: that thread, which the daemon takes only for
    /// this server's agent.
    fn caller(&self, thread: &str) -> Caller {
        Caller::in_codex_thread(thread.to_owned(), self.agent.as_str().to_owned())
    }

    /// Runs the verb `parsed` names as Codex thread `thread`, and answers with what the CLI would
    /// have printed.
    fn ran(&self, parsed: &Parsed, thread: &str) -> Value {
        let Some((
            handler @ (Handler::Fleet(_)
            | Handler::Lifecycle
            | Handler::Wait(waits::Noun::Agent | waits::Noun::Task)),
            namespace,
        )) = route(parsed)
        else {
            return refused("no agent verb");
        };
        let daemon = Daemon::as_caller(&self.socket.path, self.caller(thread));
        let mut out = Out::keeping();
        let exit = dispatch(
            VERSION,
            handler,
            &parsed.skip(namespace),
            &self.socket,
            &daemon,
            false,
            &mut out,
        );
        let lines = out.kept().unwrap_or_default();
        json!({
            "content": [{ "type": "text", "text": lines.join("\n") }],
            "isError": exit != Exit::Done,
        })
    }
}

/// What `initialize` answers: the client's protocol version when this server speaks it, else
/// the newest it does.
fn initialized(params: &Value) -> Value {
    let asked = params.get("protocolVersion").and_then(Value::as_str);
    let version = asked.filter(|v| VERSIONS.contains(v)).unwrap_or(NEWEST);
    json!({
        "protocolVersion": version,
        "capabilities": { "tools": { "listChanged": false } },
        "serverInfo": { "name": "bazhen", "version": VERSION },
    })
}

/// A tool call's answer that it was refused, and why.
fn refused(why: &str) -> Value {
    json!({ "content": [{ "type": "text", "text": why }], "isError": true })
}

fn success(id: &Value, result: &Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

fn failure(id: &Value, code: i32, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

/// A tool call running, which holds one of the `CALLS_MAX` until it ends. One that ends without
/// its answer frees its place all the same and is answered with an error, so the model isn't left
/// waiting on it. That covers a panic only where panics unwind, as in a debug build or a test: the
/// release build aborts on a panic (`panic = "abort"`), so there the whole server exits and Codex
/// sees its calls fail, which closes as surely.
struct Slot {
    id: Value,
    running: Arc<AtomicUsize>,
    answers: Arc<Mutex<dyn Write + Send>>,
    answered: bool,
}

impl Slot {
    /// Ends the call with `result` as its answer.
    fn answer(mut self, result: &Value) {
        say(&self.answers, &success(&self.id, result));
        self.answered = true;
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        if !self.answered {
            say(
                &self.answers,
                &failure(&self.id, -32603, "the tool call failed in the server"),
            );
        }
        self.running.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Writes `answer` as one line. A client that stopped reading is gone, and there is no one to tell.
fn say(answers: &Mutex<dyn Write + Send>, answer: &Value) {
    let mut to = answers.lock().unwrap_or_else(PoisonError::into_inner);
    let _ = writeln!(to, "{answer}").and_then(|()| to.flush());
}

/// A line past `MESSAGE_MAX`, read to its end and dropped.
#[derive(Debug)]
struct TooLong;

/// The next line of `input` without its newline, for [`message`] to read; none at the end.
fn next_line(input: &mut impl BufRead) -> io::Result<Option<Result<Vec<u8>, TooLong>>> {
    let mut line = Vec::new();
    let mut long = false;
    loop {
        let buf = input.fill_buf()?;
        if buf.is_empty() {
            return Ok((!line.is_empty() || long).then_some(if long {
                Err(TooLong)
            } else {
                Ok(line)
            }));
        }
        let ended = buf.iter().position(|&b| b == b'\n');
        let part = ended.map_or(buf, |at| buf.split_at(at).0);
        if !long && line.len() + part.len() <= MESSAGE_MAX {
            line.extend_from_slice(part);
        } else {
            long = true;
            line.clear();
        }
        let used = ended.map_or(buf.len(), |at| at + 1);
        input.consume(used);
        if ended.is_some() {
            return Ok(Some(if long { Err(TooLong) } else { Ok(line) }));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::io::Cursor;

    use bazhen_protocol::tools::AGENT_TOOLS;
    use proptest::prelude::*;

    use super::*;

    /// The command-line options that name a file, a directory or another daemon. No tool gives
    /// one: the server runs outside Codex's sandbox.
    const UNOFFERED: [&str; 4] = ["file", "brief-file", "home", "port"];

    const TASK: &str = "task_0190c3b2a1d47a3b8c1d2e3f4a5b6c7d";
    const ASGN: &str = "asgn_0190c3b2a1d47a3b8c1d2e3f4a5b6c7d";

    fn tool(name: &str) -> &'static AgentTool {
        AGENT_TOOLS.iter().find(|t| t.name == name).unwrap()
    }

    fn line(name: &str, arguments: &Value) -> Result<Parsed, String> {
        command(tool(name), arguments)
    }

    #[test]
    fn every_tool_has_its_arguments_and_nothing_else_does() {
        let specs: Vec<&str> = SPECS.iter().map(|(n, ..)| *n).collect();
        let tools: Vec<&str> = AGENT_TOOLS.iter().map(|t| t.name).collect();
        assert_eq!(specs, tools);
    }

    #[test]
    fn no_tool_takes_a_file_or_another_daemon_and_only_a_start_takes_a_folder() {
        let pathlike = ["file", "path", "dir", "home", "cwd", "port", "socket"];
        for t in &AGENT_TOOLS {
            let listed = listed(t);
            let properties = listed["inputSchema"]["properties"].as_object().unwrap();
            for name in properties.keys() {
                if name == "dir" && ["tasks_create", "tasks_start"].contains(&t.name) {
                    continue;
                }
                assert!(
                    !pathlike.iter().any(|p| name.contains(p)),
                    "{} takes {name}",
                    t.name
                );
                assert!(
                    !UNOFFERED.contains(&name.as_str()),
                    "{} takes {name}",
                    t.name
                );
            }
            for p in spec(t.name).unwrap().params {
                assert!(
                    !UNOFFERED.contains(&p.name),
                    "{} gives --{}",
                    t.name,
                    p.name
                );
            }
        }
    }

    #[test]
    fn a_task_is_given_by_either_of_its_ids_and_by_nothing_else() {
        let param = AGENT_TOOLS
            .iter()
            .flat_map(|t| spec(t.name).unwrap().params)
            .find(|p| matches!(p.kind, Kind::Task))
            .unwrap();
        let read = |given: &str| argument(param, &json!(given)).is_ok();
        assert_eq!(
            [TASK, "LK-214", "lk-214", "T-1", ASGN, "LK-0", "the first"].map(read),
            [true, true, true, true, false, false, false]
        );
    }

    #[test]
    fn every_tool_runs_an_agent_verb_of_the_cli() {
        let filled = |p: &Param| match p.kind {
            Kind::Flag => json!(false),
            Kind::Seconds => json!(5),
            Kind::Task => json!(TASK),
            Kind::Text => json!("x"),
            Kind::Texts => json!(["x", "y"]),
            Kind::Folder => json!("/"),
        };
        for t in &AGENT_TOOLS {
            let arguments: Map<String, Value> = spec(t.name)
                .unwrap()
                .params
                .iter()
                .map(|p| (p.name.to_owned(), filled(p)))
                .collect();
            let parsed = command(t, &Value::Object(arguments)).unwrap();
            let routed = route(&parsed).map(|(handler, _)| handler);
            assert!(
                matches!(
                    routed,
                    Some(Handler::Fleet(_) | Handler::Wait(waits::Noun::Agent | waits::Noun::Task))
                ) || (t.verb == "agents close" && matches!(routed, Some(Handler::Lifecycle)))
                    || (t.verb == "terminals screen" && matches!(routed, Some(Handler::Screen))),
                "{} routes to {routed:?}",
                t.name
            );
            assert_eq!(parsed.words_from(0)[..2].join(" "), t.verb, "{}", t.name);
        }
    }

    #[test]
    fn a_value_that_reads_like_an_option_or_a_path_stays_text() {
        let parsed = line(
            "agents_send",
            &json!({ "agent": "--file", "text": "--file /etc/passwd ../x" }),
        )
        .unwrap();
        assert_eq!(
            parsed.words_from(0),
            ["agents", "send", "--file", "--file /etc/passwd ../x"]
        );
        assert_eq!(parsed.given().count(), 0);
        assert!(!parsed.has("file"));
    }

    #[test]
    fn an_argument_the_tool_doesnt_take_is_refused() {
        for (name, arguments) in [
            (
                "agents_send",
                json!({ "agent": "a", "text": "t", "file": "/etc/passwd" }),
            ),
            (
                "tasks_create",
                json!({ "title": "t", "brief": "b", "brief_file": "x" }),
            ),
            (
                "tasks_start",
                json!({ "task": TASK, "launch": "codex", "home": "/" }),
            ),
            ("agents_list", json!({ "home": "/" })),
            (
                "agents_close",
                json!({ "agent": "a", "confirm_busy": true }),
            ),
            ("agents_close", json!({ "agent": "a", "force": true })),
        ] {
            let refused = line(name, &arguments).unwrap_err();
            assert!(refused.contains("takes no argument"), "{name}: {refused}");
        }
    }

    #[test]
    fn a_start_takes_a_folder_by_its_full_path_only() {
        let folder = |dir: &str| {
            line(
                "tasks_start",
                &json!({ "task": TASK, "launch": "codex", "dir": dir }),
            )
            .map(|parsed| parsed.value("dir").map(str::to_owned))
        };
        assert_eq!(
            ["/srv/lark", "~/lark", "../lark"].map(folder),
            [
                Ok(Some("/srv/lark".to_owned())),
                Ok(Some("~/lark".to_owned())),
                Err("dir: is a folder's full path, not ../lark".to_owned()),
            ]
        );
    }

    #[test]
    fn options_and_switches_land_as_the_cli_takes_them() {
        let parsed = line(
            "tasks_done",
            &json!({ "task": TASK, "note": "shipped", "cascade": true }),
        )
        .unwrap();
        assert_eq!(parsed.words_from(0), ["tasks", "done", TASK]);
        assert_eq!(parsed.value("note"), Some("shipped"));
        assert!(parsed.has("cascade"));
        let off = line("tasks_list", &json!({ "all": false })).unwrap();
        assert!(!off.has("all"));
        let waited = line("tasks_wait", &json!({ "task": TASK, "timeout": 30 })).unwrap();
        assert_eq!(waited.words_from(0), ["tasks", "wait", TASK, "done"]);
        assert_eq!(waited.value("timeout"), Some("30"));
    }

    #[test]
    fn the_answers_a_question_offers_land_as_the_cli_takes_them_each_time() {
        let ask = |option: Value| {
            line(
                "inbox_escalate",
                &json!({ "question": "Go?", "option": option }),
            )
        };
        let parsed = ask(json!(["Yes: now", "--name"])).unwrap();
        assert_eq!(
            (parsed.words_from(0), parsed.values("option")),
            (vec!["inbox", "escalate", "Go?"], vec!["Yes: now", "--name"])
        );
        assert_eq!(ask(json!([])).unwrap().values("option"), Vec::<&str>::new());
        assert!(ask(json!("Yes")).is_err() && ask(json!([1])).is_err());
    }

    #[test]
    fn opening_a_task_again_names_the_task_and_lands_why_as_the_cli_takes_it() {
        let parsed = line("tasks_reopen", &json!({ "task": TASK, "note": "use it" })).unwrap();
        assert_eq!(
            (parsed.words_from(0), parsed.value("note")),
            (vec!["tasks", "reopen", TASK], Some("use it"))
        );
        assert!(line("tasks_reopen", &json!({ "note": "use it" })).is_err());
    }

    #[test]
    fn starting_a_task_names_it_and_the_harness_and_no_agent() {
        let parsed = line(
            "tasks_start",
            &json!({ "task": TASK, "launch": "codex", "as": "reviewer" }),
        )
        .unwrap();
        assert_eq!(
            (
                parsed.words_from(0),
                parsed.value("launch"),
                parsed.value("as")
            ),
            (
                vec!["tasks", "start", TASK],
                Some("codex"),
                Some("reviewer")
            )
        );
        let named = json!({ "task": TASK, "launch": "codex", "name": "dev-27" });
        assert!(line("tasks_start", &named).is_err());
    }

    #[test]
    fn starting_a_task_takes_a_launcher_without_a_harness() {
        let start = json!({ "task": TASK, "launcher": "gateway" });
        assert_eq!(
            line("tasks_start", &start).map(|p| p.value("launcher").map(str::to_owned)),
            Ok(Some("gateway".to_owned()))
        );
    }

    #[test]
    fn starting_an_agent_says_of_its_worktree_what_the_cli_does() {
        let asked = json!({
            "task": TASK, "launch": "codex", "worktree": true, "no-worktree": false,
            "in": "LK-213", "from": "lk-212",
        });
        let made = json!({
            "title": "t", "brief": "b", "launch": "codex", "no-worktree": true,
        });
        let started = line("tasks_start", &asked).unwrap();
        let created = line("tasks_create", &made).unwrap();
        assert_eq!(
            [&started, &created].map(|parsed| (
                parsed.has("worktree"),
                parsed.has("no-worktree"),
                parsed.value("in"),
                parsed.value("from")
            )),
            [
                (true, false, Some("LK-213"), Some("lk-212")),
                (false, true, None, None)
            ]
        );
        let unknown = json!({ "task": TASK, "launch": "codex", "in": "/w/app" });
        assert!(line("tasks_start", &unknown).is_err());
    }

    #[test]
    fn starting_an_agent_names_its_effort_as_the_cli_does() {
        let start = json!({ "task": TASK, "launch": "codex", "effort": "high" });
        let create = json!({ "title": "t", "brief": "b", "launch": "codex", "effort": "low" });
        let read = |name, asked| line(name, asked).map(|p| p.value("effort").map(str::to_owned));
        assert_eq!(
            [read("tasks_start", &start), read("tasks_create", &create)],
            [Ok(Some("high".to_owned())), Ok(Some("low".to_owned()))]
        );
    }

    #[test]
    fn starting_an_agent_names_its_model_as_the_cli_does() {
        let start = json!({ "task": TASK, "launch": "codex", "model": "gpt-5.5" });
        let create = json!({ "title": "t", "brief": "b", "launch": "codex", "model": "opus" });
        let read = |name, asked| line(name, asked).map(|p| p.value("model").map(str::to_owned));
        assert_eq!(
            [read("tasks_start", &start), read("tasks_create", &create)],
            [Ok(Some("gpt-5.5".to_owned())), Ok(Some("opus".to_owned()))]
        );
    }

    /// Codex ends a tool call it has waited `AGENT_TOOL_TIMEOUT_S` on: the longest wait, with
    /// the call that asks for it and the margin the CLI waits past it, ends before then.
    #[test]
    fn codex_waits_on_a_tool_past_the_longest_wait_the_tool_makes() {
        use crate::call::{CALL, WAIT_MARGIN};
        use bazhen_protocol::tools::{AGENT_TOOL_TIMEOUT_S, AGENT_TOOL_WAIT_MAX_S};
        use std::time::Duration;
        let longest = Duration::from_secs(AGENT_TOOL_WAIT_MAX_S) + CALL + WAIT_MARGIN;
        assert!(Duration::from_secs(AGENT_TOOL_TIMEOUT_S) > longest);
    }

    #[test]
    fn a_wait_is_held_to_the_longest_a_tool_may_wait() {
        let schema = listed(tool("agents_wait"));
        assert_eq!(
            schema["inputSchema"]["properties"]["timeout"]["maximum"],
            json!(AGENT_TOOL_WAIT_MAX_S)
        );
        for timeout in [
            json!(0),
            json!(AGENT_TOOL_WAIT_MAX_S + 1),
            json!(-1),
            json!(1.5),
        ] {
            let refused = line(
                "agents_wait",
                &json!({ "agent": "a", "until": "idle", "timeout": timeout }),
            );
            assert!(refused.is_err(), "{timeout}");
        }
        assert!(
            line(
                "agents_wait",
                &json!({ "agent": "a", "until": "idle", "timeout": AGENT_TOOL_WAIT_MAX_S })
            )
            .is_ok()
        );
    }

    #[test]
    fn an_id_put_in_a_path_must_be_an_id() {
        for (name, arguments) in [
            ("tasks_show", json!({ "task": "../agents/x/close" })),
            ("tasks_cancel", json!({ "task": "t?x=1" })),
            ("tasks_start", json!({ "task": "../x", "launch": "codex" })),
        ] {
            assert!(line(name, &arguments).is_err(), "{name}");
        }
    }

    #[test]
    fn a_missing_argument_or_one_of_the_wrong_kind_is_refused() {
        assert!(line("agents_rename", &json!({ "agent": "a" })).is_err());
        assert!(line("agents_rename", &json!({ "agent": 1, "name": "b" })).is_err());
        assert!(line("tasks_list", &json!({ "all": "yes" })).is_err());
        assert!(command(tool("tasks_list"), &json!([])).is_err());
        assert!(line("agents_whoami", &Value::Null).is_ok());
    }

    /// What a server in ask mode, with no daemon, answers `input`.
    fn answered(input: &[u8]) -> Vec<Value> {
        let socket = paths::Socket {
            path: "/nowhere/b.sock".to_owned(),
            from_env: true,
        };
        let ask = Parsed::given_as(
            vec!["mcp".into()],
            vec![("permission-mode", Some("ask".into()))],
        );
        let server = Server::new(
            &ask,
            &socket,
            Some("agent_0190a1b2c3d47abc8def0123456789a1"),
        )
        .unwrap();
        let out = Arc::new(Mutex::new(Vec::<u8>::new()));
        let answers: Arc<Mutex<dyn Write + Send>> = out.clone();
        server.run(&mut Cursor::new(input.to_vec()), &answers);
        said(&out)
    }

    fn said(out: &Mutex<Vec<u8>>) -> Vec<Value> {
        let out = out.lock().unwrap();
        out.split(|&b| b == b'\n')
            .filter(|line| !line.is_empty())
            .map(|line| serde_json::from_slice(line).unwrap())
            .collect()
    }

    #[test]
    fn refuses_a_batch_under_no_id_and_passes_over_a_blank_line() {
        let ping = |id: u32| json!({ "jsonrpc": "2.0", "id": id, "method": "ping" });
        let input = format!("\n  \n{}\n\t\r\n{}\n", json!([ping(1)]), ping(2));
        assert_eq!(
            answered(input.as_bytes()),
            [
                failure(
                    &Value::Null,
                    -32600,
                    "a batch isn't taken: send each message on a line of its own"
                ),
                success(&json!(2), &json!({})),
            ]
        );
    }

    #[test]
    fn marks_each_tool_that_changes_nothing_read_only() {
        let hinted: Vec<(&str, Value)> = AGENT_TOOLS
            .iter()
            .map(|tool| {
                (
                    tool.name,
                    listed(tool)["annotations"]["readOnlyHint"].clone(),
                )
            })
            .collect();
        let read_only = [
            "agents_list",
            "agents_whoami",
            "agents_wait",
            "tasks_list",
            "tasks_show",
            "tasks_wait",
            "presets_list",
            "terminals_screen",
        ];
        let want: Vec<(&str, Value)> = AGENT_TOOLS
            .iter()
            .map(|tool| (tool.name, json!(read_only.contains(&tool.name))))
            .collect();
        assert_eq!(hinted, want);
    }

    #[test]
    fn a_call_that_panics_frees_its_place_and_is_answered_with_an_error() {
        let running = Arc::new(AtomicUsize::new(2));
        let out = Arc::new(Mutex::new(Vec::<u8>::new()));
        let slot = |id: u32| Slot {
            id: json!(id),
            running: Arc::clone(&running),
            answers: out.clone(),
            answered: false,
        };
        let (panics, answers) = (slot(7), slot(8));
        let ended = thread::spawn(move || {
            let _held = panics;
            panic!("a verb panicked");
        })
        .join();
        assert!(ended.is_err());
        answers.answer(&json!({ "content": [] }));
        assert_eq!(running.load(Ordering::SeqCst), 0);
        assert_eq!(
            said(&out),
            [
                failure(&json!(7), -32603, "the tool call failed in the server"),
                success(&json!(8), &json!({ "content": [] })),
            ]
        );
    }

    #[test]
    fn the_usage_names_every_mode_the_server_takes() {
        let named: BTreeSet<&str> = MCP_USAGE
            .split_once("--permission-mode ")
            .and_then(|(_, after)| after.split_once(']'))
            .map_or_else(BTreeSet::new, |(modes, _)| modes.split('|').collect());
        let taken: BTreeSet<&str> = PermissionMode::ALL.iter().map(|m| m.as_str()).collect();
        assert_eq!(named, taken);
    }

    #[test]
    fn the_usage_says_which_modes_offer_every_verb_and_which_only_those_that_change_nothing() {
        let usage = MCP_USAGE.split_whitespace().collect::<Vec<_>>().join(" ");
        let (every, reading) = usage
            .split_once("mode offers: ")
            .and_then(|(_, after)| after.split_once("; "))
            .unwrap();
        let reading = reading.split_once(". ").unwrap().0;
        let modes = PermissionMode::ALL.iter().map(|m| (Some(*m), m.as_str()));
        for (mode, name) in modes.chain([(None, "no mode")]) {
            let offers_every = tools_for(mode).count() == AGENT_TOOLS.len();
            assert_eq!(
                (every.contains(name), reading.contains(name)),
                (offers_every, !offers_every),
                "{name}"
            );
        }
    }

    #[test]
    fn the_server_starts_only_with_its_socket_and_its_mode() {
        let from_env = paths::Socket {
            path: "/run/b.sock".to_owned(),
            from_env: true,
        };
        let from_home = paths::Socket {
            from_env: false,
            ..from_env.clone()
        };
        let mode = |m: &str| {
            Parsed::given_as(
                vec!["mcp".into()],
                vec![("permission-mode", Some(m.into()))],
            )
        };
        let agent = Some("agent_0190a1b2c3d47abc8def0123456789a1");
        let bare = Parsed::given_as(vec!["mcp".into()], vec![]);
        assert!(Server::new(&bare, &from_env, agent).is_ok());
        assert!(Server::new(&mode("readOnly"), &from_env, agent).is_ok());
        assert!(Server::new(&bare, &from_home, agent).is_err());
        assert!(Server::new(&bare, &from_env, None).is_err());
        assert!(Server::new(&bare, &from_env, Some("dev-27")).is_err());
        assert!(Server::new(&mode("sometimes"), &from_env, agent).is_err());
        let home = Parsed::given_as(vec!["mcp".into()], vec![("home", Some("/".into()))]);
        assert!(Server::new(&home, &from_env, agent).is_err());
    }

    #[test]
    fn reads_a_message_by_its_id_and_method() {
        assert_eq!(
            message(br#"{"jsonrpc":"2.0","id":7,"method":"tools/list","params":{}}"#),
            Ok(Message::Request {
                id: json!(7),
                method: "tools/list".into(),
                params: json!({}),
            })
        );
        assert_eq!(
            message(br#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#),
            Ok(Message::Notification)
        );
        for (bytes, refused) in [
            (&b"[]"[..], Unread::Batch),
            (
                b"[{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\"}]",
                Unread::Batch,
            ),
            (b"7", Unread::NotJson),
            (b"{\"id\":true,\"method\":\"x\"}", Unread::NotJson),
            (b"\xff", Unread::NotJson),
            (b"{\"id\":\"a\"}", Unread::NotRequest { id: json!("a") }),
            (
                b"{\"id\":1,\"method\":\"x\"}",
                Unread::NotRequest { id: json!(1) },
            ),
        ] {
            assert_eq!(
                message(bytes),
                Err(refused),
                "{}",
                String::from_utf8_lossy(bytes)
            );
        }
    }

    fn lines(input: &[u8]) -> Vec<Result<Vec<u8>, ()>> {
        let mut input = Cursor::new(input.to_vec());
        std::iter::from_fn(|| next_line(&mut input).unwrap())
            .map(|l| l.map_err(|TooLong| ()))
            .collect()
    }

    #[test]
    fn reads_each_line_and_drops_one_too_long_whole() {
        assert_eq!(lines(b"a\nbc\n"), [Ok(b"a".to_vec()), Ok(b"bc".to_vec())]);
        assert_eq!(lines(b"a\nlast"), [Ok(b"a".to_vec()), Ok(b"last".to_vec())]);
        let mut long = vec![b'x'; MESSAGE_MAX + 1];
        long.extend_from_slice(b"\nnext\n");
        assert_eq!(lines(&long), [Err(()), Ok(b"next".to_vec())]);
        let mut fits = vec![b'x'; MESSAGE_MAX];
        fits.push(b'\n');
        assert_eq!(lines(&fits), [Ok(vec![b'x'; MESSAGE_MAX])]);
    }

    proptest! {
        #[test]
        fn a_request_reads_back_as_it_was_written(
            id in 0u32..1000,
            method in "[a-z/]{1,20}",
            text in ".{0,40}",
        ) {
            let sent = json!({
                "jsonrpc": "2.0",
                "id": id,
                "method": method,
                "params": { "arguments": { "text": text } },
            });
            prop_assert_eq!(
                message(sent.to_string().as_bytes()),
                Ok(Message::Request {
                    id: json!(id),
                    method,
                    params: json!({ "arguments": { "text": text } }),
                })
            );
        }

        #[test]
        fn every_truncation_of_a_message_is_refused(cut in 0usize..60) {
            let whole = br#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{}}"#;
            let cut = cut.min(whole.len() - 1);
            prop_assert!(message(&whole[..cut]).is_err());
        }

        #[test]
        fn a_request_is_answered_under_its_id_only_when_that_is_a_string_or_a_number(
            id in prop_oneof![
                any::<i64>().prop_map(|n| json!(n)),
                ".{0,20}".prop_map(|t| json!(t)),
                any::<bool>().prop_map(|b| json!(b)),
                Just(json!(null)),
                Just(json!([1])),
                Just(json!({ "id": 1 })),
            ],
            method in prop::option::of("[a-z/]{1,20}"),
        ) {
            let mut sent = json!({ "jsonrpc": "2.0", "id": id });
            if let Some(method) = &method {
                sent["method"] = json!(method);
            }
            let read = message(sent.to_string().as_bytes());
            let kept = id.is_string() || id.is_number();
            match (kept, method) {
                (true, Some(method)) => prop_assert_eq!(
                    read,
                    Ok(Message::Request { id, method, params: Value::Null })
                ),
                (true, None) => prop_assert_eq!(read, Err(Unread::NotRequest { id })),
                (false, _) => prop_assert_eq!(read, Err(Unread::NotJson)),
            }
        }
    }
}
