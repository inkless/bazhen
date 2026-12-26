//! A stand-in for the Responses API, so the real Codex TUI can take turns in a test without
//! an account. Each reply is picked by the latest user text:
//!
//! - `[[fake:shell:<command>]]`: a call to the shell tool Codex offers, running `<command>` outside
//!   the sandbox, which raises an approval request; then `done` once it has run. Several make as
//!   many calls in one reply, whose requests are open together. A request that
//!   offers no shell tool, as Codex's own side requests carrying the prompt don't, gets a text
//!   reply, never a call it would refuse.
//! - `[[fake:sandboxed:<command>]]`: the same call, running `<command>` in the sandbox the
//!   thread's mode gives it.
//! - `[[fake:subagent:<command>]]`: a call that starts a subagent of Codex's, which runs `<command>`
//!   in the sandbox; then `done`, the subagent's turn going on.
//! - `[[fake:patch:<file> ...]]`: a call to `apply_patch` through the shell tool, in the sandbox,
//!   that adds each `<file>`; then `done`.
//! - `[[fake:slow:<ms>]]`: the reply, sent `<ms>` milliseconds late.
//! - `[[fake:ask]]`: a `request_user_input` call, one question with two choices; then `done`.
//! - `[[fake:mcp:<tool>]]`: a call of the MCP tool `<tool>` with no arguments, inside its server's
//!   namespace when Codex offers it in one; then `done`. A request that offers no such tool gets a
//!   text reply naming the tools it did. `[[fake:mcp:<tool> <arguments>]]` gives it arguments, a
//!   JSON object with no `]` in it; anything else there gets a text reply saying so.
//! - Anything else: a short text reply echoing it.
//!
//! With `[[fake:holds:<tokens>]]` beside any of these, the reply says the context holds that many
//! tokens after it, rather than 15.
//!
//! Every Responses request is kept, so a test can check what the model was sent.

use std::sync::Mutex;

use serde_json::{Value, json};

use crate::Error;
use crate::fake_http::{Reply, Server, held, keep, markers, next_id};

/// The question `[[fake:ask]]` asks.
pub const FAKE_QUESTION: &str = "Which branch should it work on?";

/// Codex's shell tools, in the order the fake prefers them.
const SHELL_TOOLS: [&str; 3] = ["shell_command", "exec_command", "shell"];

/// The fake, serving on a free loopback port until it is dropped.
#[derive(Debug)]
pub struct FakeResponses {
    server: Server,
}

impl FakeResponses {
    /// Starts the fake on a free loopback port.
    ///
    /// # Errors
    ///
    /// When no loopback port can be bound.
    pub fn start() -> Result<Self, Error> {
        Ok(Self {
            server: Server::start("the fake Responses API", reply_to)?,
        })
    }

    /// Its base URL, for a Codex model provider's `base_url` less its `/v1`.
    pub fn url(&self) -> &str {
        self.server.url()
    }

    /// The body of every Responses request so far, in the order they came.
    pub fn requests(&self) -> Vec<String> {
        self.server.requests()
    }
}

/// The reply to a request for `path` with `body`, keeping the body of each Responses request.
fn reply_to(path: &str, body: &[u8], requests: &Mutex<Vec<String>>) -> Reply {
    if !path.ends_with("/responses") {
        return Reply::json("404 Not Found", &json!({}));
    }
    let text = String::from_utf8_lossy(body).into_owned();
    keep(requests, &text);
    let Ok(request) = serde_json::from_str::<Value>(&text) else {
        return Reply::json(
            "400 Bad Request",
            &json!({ "error": "the body is not JSON" }),
        );
    };
    let items = request
        .get("input")
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice);
    let (since, user) = items
        .iter()
        .enumerate()
        .rfind(|(_, i)| i.get("role").and_then(Value::as_str) == Some("user"))
        .map_or_else(Default::default, |(at, i)| (at, text_of(i)));
    let shells = markers(&user, "shell");
    // Codex may put items of its own after a call's output.
    let output = if items
        .iter()
        .skip(since)
        .any(|i| i.get("type").and_then(Value::as_str) == Some("function_call_output"))
    {
        message("done")
    } else if !shells.is_empty() {
        let call = |command: &&str| shell_call(request.get("tools"), command, true);
        shells.iter().flat_map(call).collect()
    } else if let Some(command) = markers(&user, "sandboxed").first() {
        shell_call(request.get("tools"), command, false)
    } else if let Some(command) = markers(&user, "subagent").first() {
        let task = json!({ "message": format!("[[fake:sandboxed:{command}]]") });
        mcp_call(request.get("tools"), "spawn_agent", &task)
    } else if let Some(files) = markers(&user, "patch").first() {
        shell_call(request.get("tools"), &patch(files), false)
    } else if user.contains("[[fake:ask]]") {
        ask_call()
    } else if let Some(call) = markers(&user, "mcp").first() {
        let (tool, arguments) = call.split_once(' ').unwrap_or((call, "{}"));
        match serde_json::from_str(arguments) {
            Ok(arguments @ Value::Object(_)) => mcp_call(request.get("tools"), tool, &arguments),
            _ => message(&format!("the arguments of {tool} are no JSON object")),
        }
    } else {
        let tail: String = {
            let chars: Vec<char> = user.chars().collect();
            chars
                .get(chars.len().saturating_sub(80)..)
                .unwrap_or_default()
                .iter()
                .collect()
        };
        message(&format!("echo: {tail}"))
    };
    respond(&output, held(&user).unwrap_or(15)).slowed_by(&user)
}

/// An input item's text, whether its content is a string or a list of parts.
fn text_of(item: &Value) -> String {
    match item.get("content") {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Array(parts)) => parts
            .iter()
            .filter_map(|p| p.get("text").and_then(Value::as_str))
            .collect(),
        _ => String::new(),
    }
}

/// One response's stream around the events of its one output item, as Codex reads a provider's,
/// after which the context holds `held` tokens.
fn respond(output: &[Value], held: u64) -> Reply {
    let id = next_id("resp");
    let mut events = vec![json!({
        "type": "response.created",
        "response": { "id": id, "status": "in_progress" },
    })];
    events.extend_from_slice(output);
    events.push(json!({
        "type": "response.completed",
        "response": {
            "id": id,
            "status": "completed",
            "usage": {
                "input_tokens": held.saturating_sub(5),
                "input_tokens_details": { "cached_tokens": 0 },
                "output_tokens": 5,
                "output_tokens_details": { "reasoning_tokens": 0 },
                "total_tokens": held,
            },
        },
    }));
    Reply::events(&events)
}

/// An assistant message of `text`, in one delta.
fn message(text: &str) -> Vec<Value> {
    let id = next_id("msg");
    let item = |status: &str, content: Value| json!({ "type": "message", "id": id, "role": "assistant", "status": status, "content": content });
    vec![
        json!({ "type": "response.output_item.added", "output_index": 0, "item": item("in_progress", json!([])) }),
        json!({
            "type": "response.output_text.delta",
            "item_id": id,
            "output_index": 0,
            "content_index": 0,
            "delta": text,
        }),
        json!({
            "type": "response.output_item.done",
            "output_index": 0,
            "item": item("completed", json!([{ "type": "output_text", "text": text, "annotations": [] }])),
        }),
    ]
}

/// A call to the tool `name` with `arguments`, added and done at once.
fn function_call(name: &str, arguments: &Value) -> Vec<Value> {
    let item = json!({
        "type": "function_call",
        "id": next_id("fc"),
        "call_id": next_id("call"),
        "name": name,
        "arguments": arguments.to_string(),
        "status": "completed",
    });
    vec![
        json!({ "type": "response.output_item.added", "output_index": 0, "item": item }),
        json!({ "type": "response.output_item.done", "output_index": 0, "item": item }),
    ]
}

/// A call to whichever shell tool Codex offered in `tools` to run `command`: `escalated`, outside
/// the sandbox, which under `approval_policy = "on-request"` raises an approval request, or else
/// in it. A text reply where it offered none.
fn shell_call(tools: Option<&Value>, command: &str, escalated: bool) -> Vec<Value> {
    let offered: Vec<&str> = tools
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|t| {
            t.get("name")
                .or_else(|| t.get("type"))
                .and_then(Value::as_str)
        })
        .collect();
    let Some(name) = SHELL_TOOLS.into_iter().find(|n| offered.contains(n)) else {
        return message("no shell tool offered");
    };
    let mut arguments = match name {
        "shell_command" => json!({ "command": command }),
        "exec_command" => json!({ "cmd": command }),
        _ => json!({ "command": ["bash", "-lc", command] }),
    };
    if let Some(arguments) = arguments.as_object_mut().filter(|_| escalated) {
        arguments.insert("sandbox_permissions".to_owned(), json!("require_escalated"));
        arguments.insert("justification".to_owned(), json!("the test asks"));
    }
    function_call(name, &arguments)
}

/// The command that adds each of `files`, by the `apply_patch` Codex takes out of a shell call.
fn patch(files: &str) -> String {
    let added: String = files
        .split_whitespace()
        .flat_map(|file| ["*** Add File: ", file, "\n+added\n"])
        .collect();
    format!("apply_patch <<'EOF'\n*** Begin Patch\n{added}*** End Patch\nEOF")
}

/// A call of the MCP tool `wanted` with `arguments`, as Codex offers it: alone, or inside the
/// namespace of its server, which the call then names. A message listing what was offered, when
/// it isn't.
fn mcp_call(tools: Option<&Value>, wanted: &str, arguments: &Value) -> Vec<Value> {
    let mut offered = Vec::new();
    let found = tools.and_then(|tools| find_tool(tools, None, wanted, &mut offered));
    let Some((name, namespace)) = found else {
        return message(&format!(
            "no tool {wanted} offered; saw {}",
            offered.join(",")
        ));
    };
    let mut call = function_call(&name, arguments);
    if let Some(namespace) = namespace {
        for event in &mut call {
            if let Some(item) = event.get_mut("item").and_then(Value::as_object_mut) {
                item.insert("namespace".to_owned(), json!(namespace));
            }
        }
    }
    call
}

/// The tool `wanted` in `tools`, by its name or one ending `__<wanted>`, with the namespace it is
/// in, noting in `offered` each name passed on the way.
fn find_tool(
    tools: &Value,
    namespace: Option<&str>,
    wanted: &str,
    offered: &mut Vec<String>,
) -> Option<(String, Option<String>)> {
    match tools {
        Value::Array(items) => items
            .iter()
            .find_map(|item| find_tool(item, namespace, wanted, offered)),
        Value::Object(fields) => {
            let name = fields.get("name").and_then(Value::as_str);
            let is_namespace = fields.get("type").and_then(Value::as_str) == Some("namespace");
            if let Some(name) = name {
                offered.push(namespace.map_or_else(|| name.to_owned(), |n| format!("{n}/{name}")));
                if !is_namespace && (name == wanted || name.ends_with(&format!("__{wanted}"))) {
                    return Some((name.to_owned(), namespace.map(str::to_owned)));
                }
            }
            let inner = if is_namespace { name } else { namespace };
            fields
                .values()
                .find_map(|value| find_tool(value, inner, wanted, offered))
        }
        _ => None,
    }
}

/// A `request_user_input` call, Codex's tool for asking the human, with one question.
fn ask_call() -> Vec<Value> {
    let question = json!({
        "id": "branch",
        "header": "Branch",
        "question": FAKE_QUESTION,
        "options": [
            { "label": "main (Recommended)", "description": "The default branch" },
            { "label": "dev", "description": "Work in progress" },
        ],
    });
    function_call("request_user_input", &json!({ "questions": [question] }))
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    /// The output item a request with `input` and `tools` is answered with, and the delay.
    fn answered(input: &Value, tools: &Value) -> (Value, Duration) {
        let requests = Mutex::new(Vec::new());
        let body = json!({ "input": input, "tools": tools }).to_string();
        let reply = reply_to("/v1/responses", body.as_bytes(), &requests);
        assert_eq!(reply.status, "200 OK");
        let events: Vec<Value> = reply
            .body
            .split("\n\n")
            .filter_map(|e| e.split_once("data: "))
            .map(|(_, data)| serde_json::from_str(data).unwrap())
            .collect();
        let done = events
            .iter()
            .find(|e| e.get("type") == Some(&json!("response.output_item.done")))
            .and_then(|e| e.get("item"))
            .cloned()
            .unwrap();
        assert_eq!(
            [events.first(), events.last()].map(|e| e.and_then(|e| e.get("type")).cloned()),
            [
                Some(json!("response.created")),
                Some(json!("response.completed"))
            ]
        );
        (done, reply.delay)
    }

    fn user(text: &str) -> Value {
        json!({ "role": "user", "content": [{ "type": "input_text", "text": text }] })
    }

    fn arguments(item: &Value) -> Value {
        serde_json::from_str(item.get("arguments").and_then(Value::as_str).unwrap()).unwrap()
    }

    #[test]
    fn says_the_context_holds_the_tokens_a_holds_marker_names() {
        let held = |text: &str| {
            let body = json!({ "input": [user(text)] }).to_string();
            let reply = reply_to("/v1/responses", body.as_bytes(), &Mutex::default());
            [15, 40_000].map(|n| reply.body.contains(&format!("\"total_tokens\":{n}")))
        };
        assert_eq!(
            [held("hi"), held("hi [[fake:holds:40000]]")],
            [[true, false], [false, true]]
        );
    }

    #[test]
    fn calls_the_shell_tool_codex_offers_for_a_shell_marker_and_says_done_once_it_ran() {
        let shell = json!([user("[[fake:shell:touch x]]")]);
        let (call, _) = answered(
            &shell,
            &json!([{ "name": "exec_command" }, { "name": "shell" }]),
        );
        assert_eq!(
            (call.get("name"), arguments(&call)),
            (
                Some(&json!("exec_command")),
                json!({ "cmd": "touch x", "sandbox_permissions": "require_escalated", "justification": "the test asks" })
            )
        );
        let (offered_none, _) = answered(&shell, &json!([]));
        assert_eq!(
            offered_none.pointer("/content/0/text"),
            Some(&json!("no shell tool offered"))
        );
        let ran = json!([user("[[fake:shell:touch x]]"), { "type": "function_call_output", "output": "ok" }]);
        let (done, _) = answered(&ran, &json!([]));
        assert_eq!(done.pointer("/content/0/text"), Some(&json!("done")));
        let followed = json!([
            user("[[fake:shell:touch x]]"),
            { "type": "function_call_output", "output": "ok" },
            { "role": "developer", "content": "a note of Codex's" },
        ]);
        let (done, _) = answered(&followed, &json!([]));
        assert_eq!(done.pointer("/content/0/text"), Some(&json!("done")));
    }

    #[test]
    fn calls_the_shell_tool_in_the_sandbox_for_a_sandboxed_marker() {
        let (call, _) = answered(
            &json!([user("[[fake:sandboxed:touch x]]")]),
            &json!([{ "name": "exec_command" }]),
        );
        assert_eq!(
            (call.get("name"), arguments(&call)),
            (Some(&json!("exec_command")), json!({ "cmd": "touch x" }))
        );
    }

    #[test]
    fn starts_a_subagent_that_runs_the_command_a_subagent_marker_gives() {
        let (call, _) = answered(
            &json!([user("[[fake:subagent:touch x]]")]),
            &json!([{ "type": "namespace", "name": "agents", "tools": [{ "name": "spawn_agent" }] }]),
        );
        assert_eq!(
            (call.get("name"), call.get("namespace"), arguments(&call)),
            (
                Some(&json!("spawn_agent")),
                Some(&json!("agents")),
                json!({ "message": "[[fake:sandboxed:touch x]]" })
            )
        );
    }

    #[test]
    fn adds_each_file_a_patch_marker_names_in_one_patch() {
        let (call, _) = answered(
            &json!([user("[[fake:patch:a.txt b.txt]]")]),
            &json!([{ "name": "exec_command" }]),
        );
        let command = "apply_patch <<'EOF'\n*** Begin Patch\n*** Add File: a.txt\n+added\n\
                       *** Add File: b.txt\n+added\n*** End Patch\nEOF";
        assert_eq!(arguments(&call), json!({ "cmd": command }));
    }

    #[test]
    fn calls_an_mcp_tool_with_the_arguments_its_marker_gives_and_refuses_ones_that_are_no_object() {
        let tools = json!([{ "type": "namespace", "name": "mcp__bazhen", "tools": [{ "name": "agents_send" }] }]);
        let call = |marker: &str| answered(&json!([user(marker)]), &tools).0;
        let given = call(r#"[[fake:mcp:agents_send {"agent":"b","text":"hi there"}]]"#);
        assert_eq!(
            (given.get("name"), given.get("namespace"), arguments(&given)),
            (
                Some(&json!("agents_send")),
                Some(&json!("mcp__bazhen")),
                json!({ "agent": "b", "text": "hi there" })
            )
        );
        assert_eq!(arguments(&call("[[fake:mcp:agents_send]]")), json!({}));
        assert_eq!(
            call("[[fake:mcp:agents_send 7]]").pointer("/content/0/text"),
            Some(&json!("the arguments of agents_send are no JSON object"))
        );
    }

    #[test]
    fn asks_one_question_for_an_ask_marker_and_echoes_anything_else_late_if_slow() {
        let (ask, _) = answered(&json!([user("[[fake:ask]]")]), &json!([]));
        assert_eq!(
            (
                ask.get("name"),
                arguments(&ask).pointer("/questions/0/question")
            ),
            (
                Some(&json!("request_user_input")),
                Some(&json!(FAKE_QUESTION))
            )
        );
        let long = format!("{} tail", "x".repeat(100));
        let earlier = json!({ "role": "user", "content": "earlier" });
        let (echo, delay) = answered(
            &json!([earlier, { "role": "assistant", "content": "hi" }, user(&format!("[[fake:slow:30]] {long}"))]),
            &json!([]),
        );
        let text = echo
            .pointer("/content/0/text")
            .and_then(Value::as_str)
            .unwrap();
        assert_eq!(
            (
                text.strip_prefix("echo: ").map(|t| t.chars().count()),
                text.ends_with(" tail"),
                delay
            ),
            (Some(80), true, Duration::from_millis(30))
        );
    }

    #[test]
    fn keeps_each_responses_request_and_answers_others_not_found() {
        let requests = Mutex::new(Vec::new());
        let other = reply_to("/v1/models", b"", &requests);
        let garbled = reply_to("/v1/responses", b"{not json", &requests);
        assert_eq!(
            (
                other.status,
                garbled.status,
                requests.lock().unwrap().clone()
            ),
            (
                "404 Not Found",
                "400 Bad Request",
                vec!["{not json".to_owned()]
            )
        );
    }
}
