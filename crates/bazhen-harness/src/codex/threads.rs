//! Codex's threads: those a TUI starts, the one a terminal title names, and the config a thread
//! is given.

use super::signals::is_not_loaded;
use super::wire::{field, nullish_bool, nullish_string, string};
use crate::js::Js;
use crate::past::title;
use crate::text::iso_of_unix_seconds;
use crate::{PAST_SESSIONS_MAX, PastSession};
use bazhen_protocol::agents::PermissionMode;
use bazhen_protocol::ids::AgentId;
use bazhen_protocol::text::trim;
use bazhen_protocol::tools::{AGENT_TOOL_TIMEOUT_S, tools_for};
use std::fmt::Write as _;

/// A started or listed thread's id, when it is one a human could be shown: not one Codex makes to
/// write a title, which is ephemeral.
fn shown(thread: &Js) -> Option<&str> {
    let id = string(thread, "id")?;
    let ephemeral = nullish_bool(thread, "ephemeral").ok()?;
    let source = nullish_string(thread, "threadSource").ok()?;
    (ephemeral != Some(true) && source != Some("thread_title")).then_some(id)
}

/// A new thread's id, from `thread/started`, as a TUI's `/new` or `/fork` makes; none for a title
/// thread or any other notification.
pub(super) fn read_thread_started(method: &str, params: &Js) -> Option<String> {
    if method != "thread/started" {
        return None;
    }
    shown(field(params, "thread")?).map(str::to_owned)
}

/// One page of a `thread/list` answer.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct ThreadPage {
    /// The shown threads, newest first as the server sorts them.
    pub(super) threads: Vec<String>,
    /// The next page's cursor; none when this is the last, or an answer it can't read.
    pub(super) next_cursor: Option<String>,
}

pub(super) fn read_thread_list(result: &Js) -> ThreadPage {
    let page = || {
        let Some(Js::Array(data)) = field(result, "data") else {
            return None;
        };
        let next_cursor = nullish_string(result, "nextCursor").ok()?;
        Some(ThreadPage {
            threads: data
                .iter()
                .filter_map(|t| shown(t).map(str::to_owned))
                .collect(),
            next_cursor: next_cursor.map(str::to_owned),
        })
    };
    page().unwrap_or_default()
}

/// The threads of one page of a `thread/list` answer that the server has loaded.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct LoadedPage {
    pub(super) threads: Vec<String>,
    pub(super) next_cursor: Option<String>,
}

pub(super) fn read_loaded(result: &Js) -> LoadedPage {
    let Some(Js::Array(data)) = field(result, "data") else {
        return LoadedPage::default();
    };
    LoadedPage {
        threads: data
            .iter()
            .filter(|thread| !is_not_loaded(field(thread, "status")))
            .filter_map(|thread| string(thread, "id").map(str::to_owned))
            .collect(),
        next_cursor: string(result, "nextCursor").map(str::to_owned),
    }
}

/// The shown threads of a `thread/list` answer that ran in the folder `cwd`, as its past
/// conversations, with each one's name for its title; none for an answer it can't read. A thread
/// another folder ran is never listed, whatever the server's filter let through.
pub(super) fn read_past_threads(result: &Js, cwd: &str) -> Vec<PastSession> {
    let Some(Js::Array(data)) = field(result, "data") else {
        return Vec::new();
    };
    data.iter()
        .filter(|thread| field(thread, "cwd").and_then(Js::as_str) == Some(cwd))
        .filter_map(|thread| {
            let id = shown(thread)?;
            let updated_at = field(thread, "updatedAt")
                .and_then(Js::as_number)
                .and_then(iso_of_unix_seconds)?;
            Some(PastSession {
                id: id.to_owned(),
                title: nullish_string(thread, "name").ok()?.and_then(title),
                updated_at,
            })
        })
        .take(PAST_SESSIONS_MAX)
        .collect()
}

/// The ids among `ids` that start with `prefix`, each once, in the order they came.
pub(super) fn matching<'a>(prefix: &str, ids: impl IntoIterator<Item = &'a str>) -> Vec<&'a str> {
    let mut out: Vec<&str> = Vec::new();
    for id in ids {
        if id.starts_with(prefix) && !out.contains(&id) {
            out.push(id);
        }
    }
    out
}

/// The thread id a TUI's terminal title names, as the prefix every id it could be starts with:
/// the id whole, or cut short with `...` or `…`. None for a title that isn't one, as the user's
/// own title config makes (foundation-design §5.8).
pub(super) fn title_prefix(title: &str) -> Option<&str> {
    let title = trim(title);
    let (head, rest) = title.split_at_checked(9)?;
    let (hex, dash) = head.split_at_checked(8)?;
    if dash != "-" || !hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
        return None;
    }
    let run = rest
        .bytes()
        .take_while(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f' | b'-'))
        .count();
    let (tail, cut) = rest.split_at_checked(run)?;
    ((20..=27).contains(&tail.len()) && matches!(cut, "" | "..." | "…"))
        .then(|| title.get(..9 + run))
        .flatten()
}

/// One `-c` setting's value: a number is written bare, as Codex refuses a string where its config
/// takes an integer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Setting {
    Text(String),
    Number(u64),
    Flag(bool),
    List(Vec<String>),
    /// Tools a server's thread runs without asking: a table of each one's `approval_mode`.
    Approved(Vec<&'static str>),
}

/// What a thread loaded with Bazhen's daemon at `socket` is given. Codex keeps a thread's config
/// from the client that loaded it, so the daemon sends it on the threads it loads and the TUI on
/// those it loads itself. The server's own environment is whatever started it, which an agent's
/// tool call can be, so the thread sets the agent's id and token file empty, which the CLI and the
/// daemon read as none. Not `exclude`: a list in a thread's config replaces the user's.
pub(super) fn thread_config(socket: &str) -> Vec<(&'static str, Setting)> {
    vec![
        (
            "shell_environment_policy.set.BAZHEN_SOCKET",
            Setting::Text(socket.to_owned()),
        ),
        (
            "shell_environment_policy.set.BAZHEN_AGENT_ID",
            Setting::Text(String::new()),
        ),
        (
            "shell_environment_policy.set.BAZHEN_AGENT_AUTH_FILE",
            Setting::Text(String::new()),
        ),
    ]
}

/// How long Codex waits for a thread's `bazhen mcp` to start: it reads no file and asks the daemon
/// nothing until its first call.
const SERVER_START_S: u64 = 30;

/// What a thread's config names that server.
pub(super) const TOOL_SERVER: &str = "bazhen";

/// The MCP server a thread of `agent` runs its verbs through: `cli`, as `bazhen mcp`, reaching the
/// daemon at `socket`. Codex runs it outside the thread's sandbox, which refuses the socket, and
/// filters its environment, so the server is given both. The thread is offered the tools `mode`
/// allows, and runs them without asking, as a Claude Code agent runs these verbs: the daemon
/// decides what each caller may do with them. A wait runs until the longest a tool may wait, and
/// a margin for its reply. A server the user's own config names `bazhen` is merged under these,
/// so each of its settings that could switch the server off, narrow its tools or move it is set
/// here too; a `url` there can't be, and Codex refuses the thread's config over it.
pub(super) fn tools_config(
    socket: &str,
    cli: &str,
    agent: &AgentId,
    mode: Option<PermissionMode>,
) -> Vec<(&'static str, Setting)> {
    let tools: Vec<&'static str> = tools_for(mode).map(|tool| tool.name).collect();
    let mut args = vec!["mcp".to_owned()];
    if let Some(mode) = mode {
        args.extend(["--permission-mode".to_owned(), mode.as_str().to_owned()]);
    }
    vec![
        ("mcp_servers.bazhen.command", Setting::Text(cli.to_owned())),
        ("mcp_servers.bazhen.args", Setting::List(args)),
        (
            "mcp_servers.bazhen.env.BAZHEN_SOCKET",
            Setting::Text(socket.to_owned()),
        ),
        (
            "mcp_servers.bazhen.env.BAZHEN_AGENT_ID",
            Setting::Text(agent.as_str().to_owned()),
        ),
        (
            "mcp_servers.bazhen.enabled_tools",
            Setting::List(tools.iter().map(|&tool| tool.to_owned()).collect()),
        ),
        ("mcp_servers.bazhen.tools", Setting::Approved(tools)),
        (
            "mcp_servers.bazhen.tool_timeout_sec",
            Setting::Number(AGENT_TOOL_TIMEOUT_S),
        ),
        ("mcp_servers.bazhen.enabled", Setting::Flag(true)),
        ("mcp_servers.bazhen.required", Setting::Flag(false)),
        (
            "mcp_servers.bazhen.disabled_tools",
            Setting::List(Vec::new()),
        ),
        ("mcp_servers.bazhen.env_vars", Setting::List(Vec::new())),
        ("mcp_servers.bazhen.cwd", Setting::Text("/".to_owned())),
        (
            "mcp_servers.bazhen.startup_timeout_sec",
            Setting::Number(SERVER_START_S),
        ),
    ]
}

/// What a thread is given so it compacts at `tokens`; nothing, to leave Codex's own setting.
pub(super) fn compact_config(tokens: Option<u64>) -> Vec<(&'static str, Setting)> {
    tokens
        .map(|tokens| ("model_auto_compact_token_limit", Setting::Number(tokens)))
        .into_iter()
        .collect()
}

/// `value` as a TOML basic string. Codex reads a `-c` value as TOML and, when that fails, takes the
/// raw text with spaces and quotes trimmed from its ends, so a path left unescaped reaches the
/// thread as some other path, with no error.
pub(super) fn toml_string(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for c in value.chars() {
        match c {
            '"' | '\\' => {
                out.push('\\');
                out.push(c);
            }
            '\0'..='\u{1f}' | '\u{7f}' => {
                // Writing to a String can't fail.
                let _ = write!(out, "\\u{:04x}", u32::from(c));
            }
            _ => out.push(c),
        }
    }
    out.push('"');
    out
}
