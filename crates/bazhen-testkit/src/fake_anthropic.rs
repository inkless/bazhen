//! A stand-in for the Anthropic Messages API, so the real Claude Code can take turns in a test
//! without an account. Each reply is picked by a marker in the latest user text:
//!
//! - `[[fake:bash:<command>]]`: a Bash tool call running `<command>`, then `done` once it has run.
//! - `[[fake:background:<command>]]`: the same call, leaving `<command>` running in the background.
//! - `[[fake:slow:<ms>]]`: a short text reply, sent `<ms>` milliseconds late.
//! - `[[fake:agent]]`: an Agent tool call that starts a background subagent, whose own reply comes
//!   8 s late, so it outlives the turn that started it.
//! - `[[fake:agent:<command>]]`: the same, of a subagent whose reply is a Bash tool call running
//!   `<command>`.
//! - `[[fake:error]]`: an API error Claude Code doesn't retry, ending the turn in `StopFailure`.
//! - `[[fake:ask]]`: an `AskUserQuestion` tool call, one question with two choices.
//! - `[[fake:send:<to>:<text>]]`: a `SendMessage` of `<text>` to the session named `<to>`, after the
//!   `ToolSearch` that loads it, as Claude Code defers the tool.
//! - `[[fake:says:<text>]]` in the system prompt instead: `<text>`, whatever the user says.
//! - Anything else: a short text reply.
//!
//! With `[[fake:holds:<tokens>]]` beside any of these, the reply says its request held that many
//! tokens, rather than 10.
//!
//! Every Messages request is kept, so a test can check what the model was sent.

use std::sync::Mutex;

use serde_json::{Value, json};

use crate::Error;
use crate::fake_http::{Reply, Server, held, keep, markers, next_id};

/// The question `[[fake:ask]]` asks.
pub const FAKE_QUESTION: &str = "Which database should it use?";

/// What the subagent `[[fake:agent]]` starts is asked to do: answer, slowly.
pub const SUBAGENT_PROMPT: &str = "A background task. [[fake:slow:8000]]";

/// How long a connection may send nothing before the fake drops it.
/// The fake, serving on a free loopback port until it is dropped.
#[derive(Debug)]
pub struct FakeAnthropic {
    server: Server,
}

impl FakeAnthropic {
    /// Starts the fake on a free loopback port.
    ///
    /// # Errors
    ///
    /// When no loopback port can be bound.
    pub fn start() -> Result<Self, Error> {
        Ok(Self {
            server: Server::start("the fake Anthropic API", reply_to)?,
        })
    }

    /// Its base URL, for Claude Code's `ANTHROPIC_BASE_URL`.
    pub fn url(&self) -> &str {
        self.server.url()
    }

    /// The body of every Messages request so far, in the order they came.
    pub fn requests(&self) -> Vec<String> {
        self.server.requests()
    }
}

/// The reply to a request for `path` with `body`, keeping the body of each Messages request.
fn reply_to(path: &str, body: &[u8], requests: &Mutex<Vec<String>>) -> Reply {
    if path.ends_with("/v1/messages/count_tokens") {
        return Reply::json("200 OK", &json!({ "input_tokens": 100 }));
    }
    if !path.ends_with("/v1/messages") {
        return Reply::json("404 Not Found", &json!({}));
    }
    let text = String::from_utf8_lossy(body).into_owned();
    keep(requests, &text);
    let request = if text.is_empty() {
        Ok(json!({}))
    } else {
        serde_json::from_str::<Value>(&text)
    };
    let Ok(request) = request else {
        return api_error("the body is not JSON");
    };
    let latest = latest_user(&request);
    if text_of(latest).contains("[[fake:error]]") {
        return api_error("fake error");
    }
    let held = held(&text_of(latest)).unwrap_or(10);
    let reply = if request.get("stream").and_then(Value::as_bool) == Some(true) {
        streamed(&request, &answer(&request), held)
    } else {
        whole(&request, &answer(&request), held)
    };
    reply.slowed_by(&text_of(latest))
}

/// An error the API sends for a request it refuses, which Claude Code doesn't retry.
fn api_error(message: &str) -> Reply {
    Reply::json(
        "400 Bad Request",
        &json!({ "type": "error", "error": { "type": "invalid_request_error", "message": message } }),
    )
}

/// What the model answers.
#[derive(Debug, PartialEq)]
enum Answer {
    Tool { name: &'static str, input: Value },
    Text(String),
}

/// The answer to `request`: a tool call for a fresh `bash`, `send`, `ask` or `agent` marker, else
/// text, which is `done` once a tool has run.
fn answer(request: &Value) -> Answer {
    if let Some(text) = markers(&text_of(request.get("system")), "says").pop() {
        return Answer::Text(text.to_owned());
    }
    let users: Vec<&Value> = messages(request)
        .filter(|m| m.get("role").and_then(Value::as_str) == Some("user"))
        .collect();
    let latest = text_of(latest_user(request));
    let continuing = latest_user(request)
        .and_then(Value::as_array)
        .is_some_and(|blocks| blocks.iter().any(|b| type_of(b) == "tool_result"));
    let said = users
        .iter()
        .map(|m| text_of(m.get("content")))
        .collect::<Vec<_>>()
        .join("\n");
    if let Some(command) = markers(&said, "bash").last()
        && !continuing
        && latest.contains(&format!("[[fake:bash:{command}]]"))
    {
        let input = json!({ "command": command, "description": "test command" });
        return Answer::Tool {
            name: "Bash",
            input,
        };
    }
    if let Some(command) = markers(&latest, "background").last()
        && !continuing
    {
        let input = json!({
            "command": command,
            "description": "test command",
            "run_in_background": true,
        });
        return Answer::Tool {
            name: "Bash",
            input,
        };
    }
    let send = markers(&said, "send")
        .into_iter()
        .filter_map(|arg| arg.split_once(':'))
        .rfind(|(to, text)| !to.is_empty() && !text.is_empty());
    if let Some((to, text)) = send {
        if !continuing && latest.contains(&format!("[[fake:send:{to}:{text}]]")) {
            let input = json!({ "query": "select:SendMessage", "max_results": 1 });
            return Answer::Tool {
                name: "ToolSearch",
                input,
            };
        }
        if continuing && last_tool_called(request) == Some("ToolSearch") {
            let input = json!({ "to": to, "summary": "A test message", "message": text });
            return Answer::Tool {
                name: "SendMessage",
                input,
            };
        }
    }
    if !continuing && latest.contains("[[fake:ask]]") {
        let question = json!({
            "question": FAKE_QUESTION,
            "header": "Database",
            "multiSelect": false,
            "options": [
                { "label": "Postgres", "description": "A server" },
                { "label": "SQLite", "description": "A file" },
            ],
        });
        let input = json!({ "questions": [question] });
        return Answer::Tool {
            name: "AskUserQuestion",
            input,
        };
    }
    let runs = markers(&latest, "agent").pop();
    let subagents = if latest.contains("[[fake:agent]]") {
        Some(SUBAGENT_PROMPT.to_owned())
    } else {
        runs.map(|command| format!("A background task. [[fake:bash:{command}]]"))
    };
    if let Some(prompt) = subagents.filter(|_| !continuing) {
        let input = json!({
            "description": "Background task",
            "prompt": prompt,
            "subagent_type": "general-purpose",
        });
        return Answer::Tool {
            name: "Agent",
            input,
        };
    }
    Answer::Text(if continuing { "done" } else { "ok" }.to_owned())
}

fn messages(request: &Value) -> impl DoubleEndedIterator<Item = &Value> {
    request
        .get("messages")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
}

/// The content of the latest user turn.
fn latest_user(request: &Value) -> Option<&Value> {
    messages(request)
        .rev()
        .find(|m| m.get("role").and_then(Value::as_str) == Some("user"))
        .and_then(|m| m.get("content"))
}

/// The tool the model called last in the request's conversation, if any.
fn last_tool_called(request: &Value) -> Option<&str> {
    messages(request)
        .rev()
        .find(|m| m.get("role").and_then(Value::as_str) == Some("assistant"))?
        .get("content")?
        .as_array()?
        .iter()
        .find(|b| type_of(b) == "tool_use")?
        .get("name")?
        .as_str()
}

fn type_of(block: &Value) -> &str {
    block
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or_default()
}

/// The text of a turn's content: a string, or its text blocks and what its tool results hold.
fn text_of(content: Option<&Value>) -> String {
    match content {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Array(blocks)) => blocks
            .iter()
            .map(|b| {
                if type_of(b) == "text" {
                    b.get("text")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_owned()
                } else {
                    text_of(b.get("content"))
                }
            })
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

fn stop_reason(answer: &Answer) -> &'static str {
    match answer {
        Answer::Tool { .. } => "tool_use",
        Answer::Text(_) => "end_turn",
    }
}

/// `answer` as one JSON message, for a request that asked for no stream.
fn whole(request: &Value, answer: &Answer, held: u64) -> Reply {
    let content = match answer {
        Answer::Tool { name, input } => {
            json!([{ "type": "tool_use", "id": next_id("toolu"), "name": name, "input": input }])
        }
        Answer::Text(text) => json!([{ "type": "text", "text": text }]),
    };
    Reply::json(
        "200 OK",
        &json!({
            "id": next_id("msg"),
            "type": "message",
            "role": "assistant",
            "model": request.get("model").cloned().unwrap_or_else(|| json!("fake")),
            "content": content,
            "stop_reason": stop_reason(answer),
            "stop_sequence": null,
            "usage": { "input_tokens": held, "output_tokens": 5 },
        }),
    )
}

/// `answer` as the stream of events the API sends: one content block, its input or text in one
/// delta.
fn streamed(request: &Value, answer: &Answer, held: u64) -> Reply {
    let (block, delta) = match answer {
        Answer::Tool { name, input } => (
            json!({ "type": "tool_use", "id": next_id("toolu"), "name": name, "input": {} }),
            json!({ "type": "input_json_delta", "partial_json": input.to_string() }),
        ),
        Answer::Text(text) => (
            json!({ "type": "text", "text": "" }),
            json!({ "type": "text_delta", "text": text }),
        ),
    };
    let events = [
        json!({
            "type": "message_start",
            "message": {
                "id": next_id("msg"),
                "type": "message",
                "role": "assistant",
                "model": request.get("model").cloned().unwrap_or_else(|| json!("fake")),
                "content": [],
                "stop_reason": null,
                "stop_sequence": null,
                "usage": { "input_tokens": held, "output_tokens": 1 },
            },
        }),
        json!({ "type": "content_block_start", "index": 0, "content_block": block }),
        json!({ "type": "content_block_delta", "index": 0, "delta": delta }),
        json!({ "type": "content_block_stop", "index": 0 }),
        json!({
            "type": "message_delta",
            "delta": { "stop_reason": stop_reason(answer), "stop_sequence": null },
            "usage": { "output_tokens": 5 },
        }),
        json!({ "type": "message_stop" }),
    ];
    Reply::events(&events)
}

#[cfg(test)]
mod tests {
    use std::io::{Read as _, Write as _};
    use std::net::TcpStream;
    use std::time::Duration;

    use bazhen_client::framing::{self, Limits};

    use super::*;

    fn user(content: &Value) -> Value {
        json!({ "role": "user", "content": content })
    }

    fn tool_result() -> Value {
        user(&json!([{ "type": "tool_result", "tool_use_id": "toolu_1", "content": "ran" }]))
    }

    fn called(name: &str) -> Value {
        json!({ "role": "assistant", "content": [{ "type": "tool_use", "id": "toolu_1", "name": name, "input": {} }] })
    }

    /// The tool `messages` gets called, if any, and the text it gets otherwise.
    fn answered(messages: &[Value]) -> (Option<&'static str>, Value) {
        match answer(&json!({ "messages": messages })) {
            Answer::Tool { name, input } => (Some(name), input),
            Answer::Text(text) => (None, json!(text)),
        }
    }

    #[test]
    fn answers_as_its_system_prompt_says_whatever_the_user_asks() {
        let system = json!([{ "type": "text", "text": "Rules. [[fake:says:yes\nit reads]]" }]);
        let asked = json!({ "system": system, "messages": [user(&json!("[[fake:bash:ls]]"))] });
        assert_eq!(answer(&asked), Answer::Text("yes\nit reads".to_owned()));
    }

    #[test]
    fn answers_each_fresh_marker_with_its_tool_and_anything_else_with_text() {
        let cases = [
            (vec![user(&json!("hi"))], (None, json!("ok"))),
            (
                vec![user(&json!("hi")), called("Bash"), tool_result()],
                (None, json!("done")),
            ),
            (
                vec![user(
                    &json!([{ "type": "text", "text": "run [[fake:bash:echo hi]]" }]),
                )],
                (
                    Some("Bash"),
                    json!({ "command": "echo hi", "description": "test command" }),
                ),
            ),
            (
                vec![
                    user(&json!("[[fake:bash:echo hi]]")),
                    called("Bash"),
                    tool_result(),
                ],
                (None, json!("done")),
            ),
            (
                vec![user(&json!("[[fake:background:sleep 9]]"))],
                (
                    Some("Bash"),
                    json!({
                        "command": "sleep 9",
                        "description": "test command",
                        "run_in_background": true,
                    }),
                ),
            ),
            (
                vec![
                    user(&json!("[[fake:bash:echo hi]]")),
                    called("Bash"),
                    tool_result(),
                    user(&json!("again")),
                ],
                (None, json!("ok")),
            ),
            (
                vec![user(&json!("[[fake:send:peer:hello there]]"))],
                (
                    Some("ToolSearch"),
                    json!({ "query": "select:SendMessage", "max_results": 1 }),
                ),
            ),
            (
                vec![
                    user(&json!("[[fake:send:peer:hello there]]")),
                    called("ToolSearch"),
                    tool_result(),
                ],
                (
                    Some("SendMessage"),
                    json!({ "to": "peer", "summary": "A test message", "message": "hello there" }),
                ),
            ),
            (
                vec![
                    user(&json!("[[fake:send:peer:hello]]")),
                    called("SendMessage"),
                    tool_result(),
                ],
                (None, json!("done")),
            ),
            (
                vec![user(&json!("[[fake:agent]]"))],
                (
                    Some("Agent"),
                    json!({
                        "description": "Background task",
                        "prompt": SUBAGENT_PROMPT,
                        "subagent_type": "general-purpose",
                    }),
                ),
            ),
            (
                vec![user(&json!("[[fake:agent:echo hi]]"))],
                (
                    Some("Agent"),
                    json!({
                        "description": "Background task",
                        "prompt": "A background task. [[fake:bash:echo hi]]",
                        "subagent_type": "general-purpose",
                    }),
                ),
            ),
        ];
        for (messages, expected) in cases {
            assert_eq!(answered(&messages), expected, "{messages:?}");
        }
        let (asked, input) = answered(&[user(&json!("[[fake:ask]]"))]);
        assert_eq!(
            (asked, input.pointer("/questions/0/question")),
            (Some("AskUserQuestion"), Some(&json!(FAKE_QUESTION)))
        );
    }

    #[test]
    fn refuses_an_error_marker_and_delays_a_slow_one_and_keeps_each_messages_request() {
        let requests = Mutex::new(Vec::new());
        let body = |text: &str| json!({ "messages": [user(&json!(text))] }).to_string();
        let failed = reply_to("/v1/messages", body("[[fake:error]]").as_bytes(), &requests);
        let slow = reply_to(
            "/v1/messages",
            body("[[fake:slow:250]]").as_bytes(),
            &requests,
        );
        let signed = reply_to(
            "/v1/messages",
            body("[[fake:slow:+5]]").as_bytes(),
            &requests,
        );
        let garbled = reply_to("/v1/messages", b"{not json", &requests);
        let counted = reply_to("/v1/messages/count_tokens", b"{}", &requests);
        let unknown = reply_to("/v1/models", b"", &requests);
        assert_eq!(
            [
                failed.status,
                slow.status,
                garbled.status,
                counted.status,
                unknown.status
            ],
            [
                "400 Bad Request",
                "200 OK",
                "400 Bad Request",
                "200 OK",
                "404 Not Found"
            ]
        );
        let error: Value = serde_json::from_str(&failed.body).unwrap();
        assert_eq!(
            error.pointer("/error/type"),
            Some(&json!("invalid_request_error"))
        );
        assert_eq!(
            [slow.delay, signed.delay],
            [Duration::from_millis(250), Duration::ZERO]
        );
        assert_eq!(
            *requests.lock().unwrap(),
            [
                body("[[fake:error]]"),
                body("[[fake:slow:250]]"),
                body("[[fake:slow:+5]]"),
                "{not json".to_owned()
            ]
        );
    }

    #[test]
    fn says_its_request_held_the_tokens_a_holds_marker_names_streamed_or_whole() {
        let held = |text: &str, stream: bool| {
            let body = json!({ "stream": stream, "messages": [user(&json!(text))] }).to_string();
            let reply = reply_to("/v1/messages", body.as_bytes(), &Mutex::default());
            [10, 40_000].map(|n| reply.body.contains(&format!("\"input_tokens\":{n},")))
        };
        let marked = "hi [[fake:holds:40000]]";
        assert_eq!(
            [held(marked, true), held(marked, false), held("hi", true)],
            [[false, true], [false, true], [true, false]]
        );
    }

    /// Sends `request`, raw, to `fake` and reads the whole reply, which must end where its head
    /// says, as an HTTP client would take it.
    fn exchange(fake: &FakeAnthropic, request: &str) -> String {
        let mut conn = TcpStream::connect(fake.server.address).unwrap();
        conn.set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        conn.write_all(request.as_bytes()).unwrap();
        let mut reply = String::new();
        conn.read_to_string(&mut reply).unwrap();
        let limits = Limits {
            head: 64 << 10,
            body: 64 << 20,
            chunked: false,
        };
        assert_eq!(
            framing::reply_end(reply.as_bytes(), limits),
            Some(reply.len()),
            "{reply}"
        );
        reply
    }

    #[test]
    fn streams_a_tool_call_as_the_api_does_and_answers_others_whole_however_their_body_comes() {
        let fake = FakeAnthropic::start().unwrap();
        let body =
            json!({ "model": "m", "stream": true, "messages": [user(&json!("[[fake:bash:ls]]"))] })
                .to_string();
        let streamed = exchange(
            &fake,
            &format!(
                "POST /v1/messages?beta=true HTTP/1.1\r\nHost: x\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            ),
        );
        let events: Vec<Value> = streamed
            .lines()
            .filter_map(|line| line.strip_prefix("data: "))
            .map(|data| serde_json::from_str(data).unwrap())
            .collect();
        assert_eq!(
            events.iter().map(type_of).collect::<Vec<_>>(),
            [
                "message_start",
                "content_block_start",
                "content_block_delta",
                "content_block_stop",
                "message_delta",
                "message_stop"
            ]
        );
        assert!(streamed.starts_with("HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\n"));
        let input = events[2]
            .pointer("/delta/partial_json")
            .and_then(Value::as_str)
            .unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(input).unwrap(),
            json!({ "command": "ls", "description": "test command" })
        );

        let body = json!({ "messages": [user(&json!("hi"))] }).to_string();
        let (first, second) = body.split_at(5);
        let whole = exchange(
            &fake,
            &format!(
                "POST /v1/messages HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n\
                 {:x}\r\n{first}\r\n{:x}\r\n{second}\r\n0\r\n\r\n",
                first.len(),
                second.len()
            ),
        );
        let message: Value = serde_json::from_str(whole.split("\r\n\r\n").nth(1).unwrap()).unwrap();
        assert_eq!(
            (
                message.pointer("/content/0/text"),
                message.pointer("/model")
            ),
            (Some(&json!("ok")), Some(&json!("fake")))
        );
        let body = json!({ "messages": [user(&json!("[[fake:agent]]"))] }).to_string();
        let called = exchange(
            &fake,
            &format!(
                "POST /v1/messages HTTP/1.1\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            ),
        );
        let message: Value =
            serde_json::from_str(called.split("\r\n\r\n").nth(1).unwrap()).unwrap();
        assert_eq!(
            (
                message.pointer("/content/0/name"),
                message.pointer("/stop_reason")
            ),
            (Some(&json!("Agent")), Some(&json!("tool_use")))
        );

        let bare = exchange(&fake, "POST /v1/messages HTTP/1.1\r\nHost: x\r\n\r\n");
        assert!(bare.contains("\"text\":\"ok\""), "{bare}");
        assert_eq!(fake.requests().len(), 4);
    }
}
