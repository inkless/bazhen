//! A stand-in for a Chat Completions API, so the real opencode can take turns in a test without an
//! account. Each reply is picked by the latest user text:
//!
//! - `[[fake:bash:<command>]]`: a call to opencode's shell tool running `<command>`, then `done`
//!   once it has run. A request that offers no such tool, as opencode's own for a title doesn't,
//!   gets a text reply.
//! - `[[fake:slow:<ms>]]`: the reply, sent `<ms>` milliseconds late.
//! - Anything else: a short text reply.
//!
//! Every request is kept, so a test can check what the model was sent.

use std::fmt::Write as _;
use std::sync::Mutex;

use serde_json::{Value, json};

use crate::Error;
use crate::fake_http::{Reply, Server, keep, markers, next_id};

/// The names opencode has given its shell tool.
const SHELL_TOOLS: [&str; 2] = ["shell", "bash"];

/// The fake, serving on a free loopback port until it is dropped.
#[derive(Debug)]
pub struct FakeChat {
    server: Server,
}

impl FakeChat {
    /// Starts the fake on a free loopback port.
    ///
    /// # Errors
    ///
    /// When no loopback port can be bound.
    pub fn start() -> Result<Self, Error> {
        Ok(Self {
            server: Server::start("the fake Chat Completions API", reply_to)?,
        })
    }

    /// Its base URL, for a provider's `baseURL` less its `/v1`.
    pub fn url(&self) -> &str {
        self.server.url()
    }

    /// The body of every request so far, in the order they came.
    pub fn requests(&self) -> Vec<String> {
        self.server.requests()
    }
}

/// The reply to a request for `path` with `body`, keeping the body of each completion's request.
fn reply_to(path: &str, body: &[u8], requests: &Mutex<Vec<String>>) -> Reply {
    if !path.ends_with("/chat/completions") {
        return Reply::json("404 Not Found", &json!({}));
    }
    let text = String::from_utf8_lossy(body).into_owned();
    keep(requests, &text);
    let Ok(request) = serde_json::from_str::<Value>(&text) else {
        return Reply::json(
            "400 Bad Request",
            &json!({ "error": { "message": "the body is not JSON" } }),
        );
    };
    let messages = list(&request, "messages");
    let role = |m: &Value| m.get("role").and_then(Value::as_str) == Some("user");
    let user = messages
        .iter()
        .rfind(|m| role(m))
        .map_or_else(String::new, text_of);
    let is_asked = messages.last().is_some_and(role);
    let shell = list(&request, "tools")
        .iter()
        .filter_map(|tool| tool.pointer("/function/name")?.as_str())
        .find(|name| SHELL_TOOLS.contains(name));
    let (delta, finish) = match (markers(&user, "bash").last(), shell) {
        (Some(command), Some(shell)) if is_asked => (shell_call(shell, command), "tool_calls"),
        (Some(_), Some(_)) => (says("done"), "stop"),
        _ => (says("ok"), "stop"),
    };
    stream(&[
        json!({ "choices": [{ "index": 0, "delta": delta, "finish_reason": null }] }),
        json!({ "choices": [{ "index": 0, "delta": {}, "finish_reason": finish }] }),
        json!({
            "choices": [],
            "usage": { "prompt_tokens": 10, "completion_tokens": 5, "total_tokens": 15 },
        }),
    ])
    .slowed_by(&user)
}

fn list<'a>(of: &'a Value, field: &str) -> &'a [Value] {
    of.get(field)
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

/// A message's text, whether its content is a string or a list of parts.
fn text_of(message: &Value) -> String {
    match message.get("content") {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Array(parts)) => parts
            .iter()
            .filter_map(|part| part.get("text")?.as_str())
            .collect(),
        _ => String::new(),
    }
}

fn says(text: &str) -> Value {
    json!({ "role": "assistant", "content": text })
}

fn shell_call(tool: &str, command: &str) -> Value {
    let arguments = json!({ "command": command, "description": "test command" }).to_string();
    json!({
        "role": "assistant",
        "tool_calls": [{
            "index": 0,
            "id": next_id("call"),
            "type": "function",
            "function": { "name": tool, "arguments": arguments },
        }],
    })
}

/// `chunks` as one completion's stream.
fn stream(chunks: &[Value]) -> Reply {
    let id = next_id("chatcmpl");
    let mut body = String::new();
    for chunk in chunks {
        let mut chunk = chunk.clone();
        if let Some(fields) = chunk.as_object_mut() {
            fields.insert("id".to_owned(), json!(id));
            fields.insert("object".to_owned(), json!("chat.completion.chunk"));
            fields.insert("created".to_owned(), json!(1));
            fields.insert("model".to_owned(), json!("fake"));
        }
        // Writing to a String never fails.
        let _ = write!(body, "data: {chunk}\n\n");
    }
    body.push_str("data: [DONE]\n\n");
    Reply {
        status: "200 OK",
        content_type: "text/event-stream",
        body,
        delay: std::time::Duration::ZERO,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked(messages: &Value, tools: &Value) -> String {
        let body = json!({ "messages": messages, "tools": tools }).to_string();
        reply_to("/v1/chat/completions", body.as_bytes(), &Mutex::default()).body
    }

    #[test]
    fn calls_the_shell_tool_it_is_offered_once_for_a_command_and_else_answers_in_words() {
        let tools = json!([{ "type": "function", "function": { "name": "shell" } }]);
        let user =
            json!({ "role": "user", "content": [{ "type": "text", "text": "[[fake:bash:ls]]" }] });
        let called = asked(&json!([user]), &tools);
        assert!(
            called.contains(r#""name":"shell""#) && called.contains(r#"\"command\":\"ls\""#),
            "{called}"
        );
        let ran = json!([user, { "role": "tool", "content": "a file" }]);
        assert!(asked(&ran, &tools).contains(r#""content":"done""#));
        assert!(asked(&json!([user]), &json!([])).contains(r#""content":"ok""#));
    }
}
