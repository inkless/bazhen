//! A stand-in for the Anthropic Messages API, so the real Claude Code can take turns in a test
//! without an account. Each reply is picked by a marker in the latest user text:
//!
//! - `[[fake:bash:<command>]]`: a Bash tool call running `<command>`, then `done` once it has run.
//! - `[[fake:slow:<ms>]]`: a short text reply, sent `<ms>` milliseconds late.
//! - `[[fake:agent]]`: an Agent tool call that starts a background subagent, whose own reply comes
//!   8 s late, so it outlives the turn that started it.
//! - `[[fake:error]]`: an API error Claude Code doesn't retry, ending the turn in `StopFailure`.
//! - `[[fake:ask]]`: an `AskUserQuestion` tool call, one question with two choices.
//! - `[[fake:send:<to>:<text>]]`: a `SendMessage` of `<text>` to the session named `<to>`, after the
//!   `ToolSearch` that loads it, as Claude Code defers the tool.
//! - Anything else: a short text reply.
//!
//! Every Messages request is kept, so a test can check what the model was sent.

use std::fmt::Write as _;
use std::io::{self, Read as _, Write as _};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use bazhen_client::framing::{self, Framing, Limits};
use serde_json::{Value, json};

use crate::Error;

/// The question `[[fake:ask]]` asks.
pub const FAKE_QUESTION: &str = "Which database should it use?";

/// What the subagent `[[fake:agent]]` starts is asked to do: answer, slowly.
pub const SUBAGENT_PROMPT: &str = "A background task. [[fake:slow:8000]]";

/// How long a connection may send nothing before the fake drops it.
const IDLE: Duration = Duration::from_secs(60);

/// The fake, serving on a free loopback port until it is dropped.
#[derive(Debug)]
pub struct FakeAnthropic {
    url: String,
    address: SocketAddr,
    requests: Arc<Mutex<Vec<String>>>,
    stopping: Arc<AtomicBool>,
    accepting: Option<JoinHandle<()>>,
}

impl FakeAnthropic {
    /// Starts the fake on a free loopback port.
    ///
    /// # Errors
    ///
    /// When no loopback port can be bound.
    pub fn start() -> Result<Self, Error> {
        let listener = TcpListener::bind("127.0.0.1:0")
            .map_err(Error::io("binding the fake Anthropic API"))?;
        let address = listener
            .local_addr()
            .map_err(Error::io("the fake Anthropic API's address"))?;
        let requests = Arc::new(Mutex::new(Vec::new()));
        let stopping = Arc::new(AtomicBool::new(false));
        let accepting = {
            let (requests, stopping) = (Arc::clone(&requests), Arc::clone(&stopping));
            thread::spawn(move || accept(&listener, &requests, &stopping))
        };
        Ok(Self {
            url: format!("http://{address}"),
            address,
            requests,
            stopping,
            accepting: Some(accepting),
        })
    }

    /// Its base URL, for Claude Code's `ANTHROPIC_BASE_URL`.
    pub fn url(&self) -> &str {
        &self.url
    }

    /// The body of every Messages request so far, in the order they came.
    pub fn requests(&self) -> Vec<String> {
        self.requests
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

impl Drop for FakeAnthropic {
    /// Stops accepting connections; one already open is answered all the same.
    fn drop(&mut self) {
        self.stopping.store(true, Ordering::SeqCst);
        // Wakes the accept, which then sees it is stopping. One that can't be woken is left to
        // end with the process rather than waited on for ever.
        let woken = TcpStream::connect(self.address).is_ok();
        if let Some(accepting) = self.accepting.take()
            && woken
        {
            let _ = accepting.join();
        }
    }
}

fn accept(listener: &TcpListener, requests: &Arc<Mutex<Vec<String>>>, stopping: &AtomicBool) {
    for conn in listener.incoming() {
        if stopping.load(Ordering::SeqCst) {
            return;
        }
        match conn {
            Ok(conn) => {
                let requests = Arc::clone(requests);
                thread::spawn(move || serve(conn, &requests));
            }
            // Out of descriptors, say: let some close rather than spin.
            Err(_) => thread::sleep(Duration::from_millis(10)),
        }
    }
}

/// Answers the one request on `conn`, then hangs up: each reply says it closes the connection.
fn serve(mut conn: TcpStream, requests: &Mutex<Vec<String>>) -> io::Result<()> {
    conn.set_read_timeout(Some(IDLE))?;
    let Some((path, body)) = read_request(&mut conn)? else {
        return Ok(());
    };
    let reply = reply_to(&path, &body, requests);
    thread::sleep(reply.delay);
    // One write, so no part of the reply waits on the ACK of another.
    let whole = format!(
        "HTTP/1.1 {}\r\ncontent-type: {}\r\ncontent-length: {}\r\ncache-control: no-cache\r\n\
         connection: close\r\n\r\n{}",
        reply.status,
        reply.content_type,
        reply.body.len(),
        reply.body
    );
    conn.write_all(whole.as_bytes())?;
    conn.flush()
}

/// One HTTP/1.1 request's path, less its query, and its body, its chunks joined if it sent them;
/// `None` if the peer hung up before sending any. Where it ends, and what its head and body are, is
/// bazhen-client's framing's to say, as for the daemon's replies.
fn read_request(conn: &mut TcpStream) -> io::Result<Option<(String, Vec<u8>)>> {
    let limits = Limits {
        head: 64 << 10,
        body: 64 << 20,
        chunked: true,
    };
    let refused = |what: &str| io::Error::new(io::ErrorKind::InvalidData, what.to_owned());
    let mut framing = Framing::new(limits);
    let mut bytes = Vec::new();
    let mut chunk = vec![0; 64 << 10];
    let end = loop {
        if let Some(end) = framing.end_of(&bytes) {
            break end;
        }
        match conn.read(&mut chunk)? {
            0 if bytes.is_empty() => return Ok(None),
            0 => return Err(io::ErrorKind::UnexpectedEof.into()),
            n => bytes.extend_from_slice(chunk.get(..n).unwrap_or_default()),
        }
    };
    let request = bytes.get(..end).unwrap_or_default();
    let (head, _) = framing::split_head(request).ok_or_else(|| refused("no head"))?;
    if head.len() > limits.head {
        return Err(refused("a head over its limit"));
    }
    if framing::content_length(head).is_some_and(|n| n > limits.body) {
        return Err(refused("a body over its limit"));
    }
    let body = framing::body(request, limits).ok_or_else(|| refused("bad chunks"))?;
    let target = head.split(' ').nth(1).unwrap_or_default();
    let path = target.split('?').next().unwrap_or_default().to_owned();
    Ok(Some((path, body)))
}

/// What the fake sends back, and how long it waits first.
#[derive(Debug)]
struct Reply {
    status: &'static str,
    content_type: &'static str,
    body: String,
    delay: Duration,
}

impl Reply {
    fn json(status: &'static str, body: &Value) -> Self {
        Self {
            status,
            content_type: "application/json",
            body: body.to_string(),
            delay: Duration::ZERO,
        }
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
    requests
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push(text.clone());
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
    let mut reply = if request.get("stream").and_then(Value::as_bool) == Some(true) {
        streamed(&request, &answer(&request))
    } else {
        whole(&request, &answer(&request))
    };
    reply.delay = Duration::from_millis(
        markers(&text_of(latest), "slow")
            .into_iter()
            .find(|ms| ms.bytes().all(|b| b.is_ascii_digit()))
            .and_then(|ms| ms.parse().ok())
            .unwrap_or(0),
    );
    reply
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
    Text(&'static str),
}

/// The answer to `request`: a tool call for a fresh `bash`, `send`, `ask` or `agent` marker, else
/// text, which is `done` once a tool has run.
fn answer(request: &Value) -> Answer {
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
    if !continuing && latest.contains("[[fake:agent]]") {
        let input = json!({
            "description": "Background task",
            "prompt": SUBAGENT_PROMPT,
            "subagent_type": "general-purpose",
        });
        return Answer::Tool {
            name: "Agent",
            input,
        };
    }
    Answer::Text(if continuing { "done" } else { "ok" })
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

/// The argument of each `[[fake:<kind>:<argument>]]` in `text`, in order: an argument holds no
/// `]` and is never empty.
fn markers<'a>(text: &'a str, kind: &str) -> Vec<&'a str> {
    let opening = format!("[[fake:{kind}:");
    let mut found = Vec::new();
    let mut from = 0;
    // As a regex would: an opening inside a marker already found is part of its argument.
    while let Some(at) = text.get(from..).and_then(|rest| rest.find(&opening)) {
        let start = from + at + opening.len();
        let argument = text
            .get(start..)
            .and_then(|rest| rest.get(..rest.find(']')?))
            .filter(|argument| !argument.is_empty())
            .filter(|argument| {
                text.get(start + argument.len()..)
                    .is_some_and(|rest| rest.starts_with("]]"))
            });
        match argument {
            Some(argument) => {
                found.push(argument);
                from = start + argument.len() + 2;
            }
            None => from += at + 1,
        }
    }
    found
}

/// A fresh id for a message or a tool call.
fn next_id(prefix: &str) -> String {
    static IDS: AtomicU64 = AtomicU64::new(0);
    format!(
        "{prefix}_fake{:06}",
        IDS.fetch_add(1, Ordering::Relaxed) + 1
    )
}

fn stop_reason(answer: &Answer) -> &'static str {
    match answer {
        Answer::Tool { .. } => "tool_use",
        Answer::Text(_) => "end_turn",
    }
}

/// `answer` as one JSON message, for a request that asked for no stream.
fn whole(request: &Value, answer: &Answer) -> Reply {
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
            "usage": { "input_tokens": 10, "output_tokens": 5 },
        }),
    )
}

/// `answer` as the stream of events the API sends: one content block, its input or text in one
/// delta.
fn streamed(request: &Value, answer: &Answer) -> Reply {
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
                "usage": { "input_tokens": 10, "output_tokens": 1 },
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
    Reply {
        status: "200 OK",
        content_type: "text/event-stream",
        body: events.iter().fold(String::new(), |mut body, event| {
            let _ = write!(body, "event: {}\ndata: {event}\n\n", type_of(event));
            body
        }),
        delay: Duration::ZERO,
    }
}

#[cfg(test)]
mod tests {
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
    fn finds_markers_whose_argument_is_closed_and_not_empty_as_a_regex_would() {
        let text = "[[fake:bash:a]] [[fake:bash:]] [[fake:bash:b] c]] [[fake:bash:d]]";
        assert_eq!(markers(text, "bash"), ["a", "d"]);
        assert_eq!(
            markers("[[fake:bash:a [[fake:bash:b]]", "bash"),
            ["a [[fake:bash:b"]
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

    /// Sends `request`, raw, to `fake` and reads the whole reply, which must end where its head
    /// says, as an HTTP client would take it.
    fn exchange(fake: &FakeAnthropic, request: &str) -> String {
        let mut conn = TcpStream::connect(fake.address).unwrap();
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

    #[test]
    fn stops_accepting_once_dropped() {
        let fake = FakeAnthropic::start().unwrap();
        let address = fake.address;
        drop(fake);
        assert_eq!(
            TcpStream::connect(address).map_err(|e| e.kind()).err(),
            Some(io::ErrorKind::ConnectionRefused)
        );
    }
}
