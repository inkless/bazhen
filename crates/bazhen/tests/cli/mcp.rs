//! `bazhen mcp`: a Codex thread's agent verbs as MCP tools on stdin and stdout. It serves one
//! agent's thread, calls as that thread and nothing else, and answers each tool with what the CLI
//! prints for the verb.

use std::fs;
use std::thread;
use std::time::{Duration, Instant};

use bazhen::bazhen_protocol::agents::{self, PermissionMode};
use bazhen::bazhen_protocol::tools::{AGENT_TOOLS, tools_for};
use bazhen::bazhen_protocol::{computers, daemon, mail};
use serde_json::{Value, json};

use crate::support::fixtures::{AGENT, MSG, OTHER, TASK, agent, health, snapshot};
use crate::support::{FakeDaemon, Ran, Received, Res, Running, Scene};

const THREAD: &str = "01a1e0f0-593e-7ae1-9d31-769db26227fc";
const ANOTHER_THREAD: &str = "01a1e0f0-0000-7ae1-9d31-769db26227fc";
const TOKEN: &str = "tttttttttttttttttttttttttttttttttttttttttt_";

fn initialize() -> Value {
    json!({
        "jsonrpc": "2.0", "id": 0, "method": "initialize",
        "params": { "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "codex", "version": "0" } },
    })
}

fn listing(id: u32) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "method": "tools/list" })
}

fn call(id: u32, thread: Option<&str>, tool: &str, arguments: &Value) -> Value {
    let params = match thread {
        Some(thread) => json!({
            "name": tool,
            "arguments": arguments,
            "_meta": { "threadId": thread, "sessionId": thread },
        }),
        None => json!({ "name": tool, "arguments": arguments }),
    };
    json!({ "jsonrpc": "2.0", "id": id, "method": "tools/call", "params": params })
}

/// What `bazhen mcp` answered, by id, and how it ran.
struct Served {
    ran: Ran,
    answers: Vec<Value>,
}

impl Served {
    fn answer(&self, id: u32) -> Res<&Value> {
        self.answers
            .iter()
            .find(|a| a.get("id") == Some(&json!(id)))
            .ok_or_else(|| format!("no answer to {id}: {:?}", self.answers).into())
    }

    /// The text a tool call answered with, and whether it is an error.
    fn tool(&self, id: u32) -> Res<(String, bool)> {
        let answer = self.answer(id)?;
        let text = answer
            .pointer("/result/content/0/text")
            .and_then(Value::as_str)
            .ok_or_else(|| format!("{id} answered no text: {answer}"))?;
        let error = answer.pointer("/result/isError") == Some(&json!(true));
        Ok((text.to_owned(), error))
    }
}

/// `bazhen mcp` left running as the agent `AGENT` on the scene's socket, in `mode`, with `env`
/// over that, its stdin open.
fn start(s: &Scene, mode: Option<&str>, env: &[(&str, &str)]) -> Res<Running> {
    let socket = s.socket.display().to_string();
    let mut all = vec![
        ("BAZHEN_SOCKET", socket.as_str()),
        ("BAZHEN_AGENT_ID", AGENT),
    ];
    all.extend_from_slice(env);
    let mut args = vec!["mcp"];
    if let Some(mode) = mode {
        args.extend(["--permission-mode", mode]);
    }
    s.start_fed(&args, &all)
}

fn lines(requests: &[Value]) -> String {
    requests.iter().map(|r| r.to_string() + "\n").collect()
}

/// What `bazhen mcp` answered `requests`, as `start` leaves it running: its stdin closes once it
/// has answered each, as Codex's stays open while it waits on a call.
fn serve(s: &Scene, mode: Option<&str>, requests: &[Value], env: &[(&str, &str)]) -> Res<Served> {
    let mut server = start(s, mode, env)?;
    server.feed(&lines(requests))?;
    server.printed_lines(requests.iter().filter(|r| r.get("id").is_some()).count())?;
    answered(server.ended()?)
}

/// The answers `ran` printed.
fn answered(ran: Ran) -> Res<Served> {
    let answers = ran
        .stdout
        .lines()
        .map(serde_json::from_str)
        .collect::<Result<_, _>>()?;
    Ok(Served { ran, answers })
}

/// A server whose client has gone ends at once, though a call it took still waits on the daemon:
/// Codex closes the server's stdin as it is done with the thread, and nothing waits on the answer.
#[test]
fn ends_as_its_input_closes_though_a_call_still_waits() -> Res<()> {
    let s = Scene::new()?;
    bound(&s, AGENT)?;
    s.daemon.hang("GET /v1/state");
    let mut server = start(&s, Some("ask"), &[])?;
    server.feed(&lines(&[
        initialize(),
        call(1, Some(THREAD), "agents_whoami", &json!({})),
    ]))?;
    s.daemon.until("the call to reach the daemon", |d| {
        !d.calls("GET /v1/state").is_empty()
    })?;
    server.close_input();
    let deadline = Instant::now() + Duration::from_secs(5);
    while server.still_running()? && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(10));
    }
    assert!(
        !server.still_running()?,
        "the server outlived its input, waiting on its call"
    );
    let ran = server.ended()?;
    assert_eq!((ran.code, ran.stdout.lines().count()), (0, 1), "{ran:?}");
    Ok(())
}

/// The daemon takes thread `THREAD` for `agent`, as `/v1/caller` says, in a state where `AGENT`
/// runs on it.
fn bound(s: &Scene, agent_id: &str) -> Res<()> {
    bind(&s.daemon, agent_id)
}

/// As `bound`, on `daemon`.
fn bind(daemon: &FakeDaemon, agent_id: &str) -> Res<()> {
    daemon.takes(Some(agent_id))?;
    daemon.answer::<agents::StateSnapshot>(
        "GET /v1/state",
        snapshot(json!({ "agents": [
            agent(AGENT, "dev-27", json!({ "externalRef": { "environmentId": "env_0190c3b2a1d47a3b8c1d2e3f4a5b6c7d", "kind": "codex-thread", "id": THREAD } })),
            agent(OTHER, "starter-1", json!({})),
        ] })),
    )?;
    Ok(())
}

#[test]
fn offers_each_mode_exactly_its_row_of_the_tool_table() -> Res<()> {
    let s = Scene::new()?;
    for (mode, row) in [
        (Some("ask"), Some(PermissionMode::Ask)),
        (Some("auto"), Some(PermissionMode::Auto)),
        (Some("readOnly"), Some(PermissionMode::ReadOnly)),
        (None, None),
    ] {
        let served = serve(&s, mode, &[initialize(), listing(1)], &[])?;
        let offered: Vec<&str> = served
            .answer(1)?
            .pointer("/result/tools")
            .and_then(Value::as_array)
            .ok_or("no tools")?
            .iter()
            .filter_map(|t| t.get("name").and_then(Value::as_str))
            .collect();
        let row: Vec<&str> = tools_for(row).map(|t| t.name).collect();
        assert_eq!(offered, row, "{mode:?}");
        assert_eq!(
            served.answer(0)?.pointer("/result/protocolVersion"),
            Some(&json!("2025-06-18"))
        );
    }
    assert!(s.daemon.routes().is_empty(), "{:?}", s.daemon.routes());
    Ok(())
}

#[test]
fn a_read_only_thread_cant_call_a_tool_its_row_leaves_out() -> Res<()> {
    let s = Scene::new()?;
    bound(&s, AGENT)?;
    let served = serve(
        &s,
        Some("readOnly"),
        &[call(
            1,
            Some(THREAD),
            "agents_send",
            &json!({ "agent": OTHER, "text": "hi" }),
        )],
        &[],
    )?;
    assert_eq!(
        served.tool(1)?,
        ("no tool agents_send here".to_owned(), true)
    );
    assert!(s.daemon.routes().is_empty(), "{:?}", s.daemon.routes());
    assert!(AGENT_TOOLS.iter().any(|t| t.name == "agents_send"));
    Ok(())
}

/// A tool answers with what the CLI prints for its verb in the same thread, and calls only as
/// that thread, naming the agent it must be: no agent id or token, though the server's
/// environment holds both.
#[test]
fn answers_as_the_cli_does_calling_as_the_thread_held_to_its_agent() -> Res<()> {
    let s = Scene::new()?;
    bound(&s, AGENT)?;
    let token = s.dir.join("token");
    fs::write(&token, TOKEN)?;
    let token = token.display().to_string();
    let env = [("BAZHEN_AGENT_AUTH_FILE", token.as_str())];
    let served = serve(
        &s,
        Some("ask"),
        &[
            initialize(),
            call(1, Some(THREAD), "agents_whoami", &json!({})),
        ],
        &env,
    )?;
    let from = s.daemon.received().len();
    let cli = s.bazhen_with(
        &["agents", "whoami"],
        &[("CODEX_THREAD_ID", THREAD), ("BAZHEN_AGENT_ID", "")],
    )?;
    assert_eq!(served.tool(1)?, (cli.stdout.trim_end().to_owned(), false));
    assert_eq!(cli.code, 0);
    let headers = |request: &Received| {
        [
            "bazhen-codex-thread",
            "bazhen-thread-agent",
            "bazhen-agent-id",
            "bazhen-agent-token",
        ]
        .map(|name| request.header(name))
    };
    let received = s.daemon.received();
    let (from_server, from_cli) = received.split_at(from);
    assert!(!from_server.is_empty() && !from_cli.is_empty());
    for request in from_server {
        assert_eq!(
            headers(request),
            [Some(THREAD.to_owned()), Some(AGENT.to_owned()), None, None]
        );
    }
    for request in from_cli {
        assert_eq!(headers(request)[..2], [Some(THREAD.to_owned()), None]);
    }
    assert_eq!(served.ran.stderr, "");
    Ok(())
}

#[test]
fn closes_an_agent_as_the_thread_that_asked_with_no_option() -> Res<()> {
    let s = Scene::new()?;
    s.daemon.takes(Some(AGENT))?;
    s.daemon.answer::<agents::StateSnapshot>(
        "GET /v1/state",
        snapshot(json!({ "agents": [agent(OTHER, "dev-1", json!({ "generation": 3 }))] })),
    )?;
    let close = format!("POST /v1/agents/{OTHER}/close");
    s.daemon.answer::<agents::AgentCommandResponse>(
        &close,
        json!({ "agentId": OTHER, "eventIds": [7] }),
    )?;
    let arguments = json!({ "agent": "dev-1" });
    let served = serve(
        &s,
        Some("ask"),
        &[call(1, Some(THREAD), "agents_close", &arguments)],
        &[],
    )?;
    assert_eq!(served.tool(1)?, (format!("closed dev-1 ({OTHER})"), false));
    let calls = s.daemon.calls(&close);
    let sent: Vec<_> = calls
        .iter()
        .map(|call| {
            let body = call.body.as_ref().and_then(Value::as_object);
            let fields: Vec<&str> =
                body.map_or_else(Vec::new, |body| body.keys().map(String::as_str).collect());
            (call.header("bazhen-codex-thread"), fields)
        })
        .collect();
    assert_eq!(
        sent,
        [(
            Some(THREAD.to_owned()),
            vec!["generation", "idempotencyKey"]
        )]
    );
    Ok(())
}

#[test]
fn a_refused_verb_answers_with_what_the_cli_prints_as_an_error() -> Res<()> {
    let s = Scene::new()?;
    bound(&s, AGENT)?;
    let served = serve(
        &s,
        Some("ask"),
        &[call(
            1,
            Some(THREAD),
            "agents_rename",
            &json!({ "agent": OTHER, "name": "no spaces" }),
        )],
        &[],
    )?;
    let cli = s.bazhen_with(
        &["agents", "rename", OTHER, "no spaces"],
        &[("CODEX_THREAD_ID", THREAD)],
    )?;
    assert_eq!(cli.code, 2);
    assert_eq!(served.tool(1)?, (cli.stderr.trim_end().to_owned(), true));
    Ok(())
}

/// An agent's tools are of the build that started it, so after an update it is the agent that has
/// to start again: told to restart Bazhen, it would stop every other agent's daemon for nothing.
#[test]
fn tells_an_agent_whose_tools_are_another_builds_to_start_again_and_names_no_stop() -> Res<()> {
    let s = Scene::new()?;
    bound(&s, AGENT)?;
    s.daemon.answer::<daemon::HealthResponse>(
        "GET /v1/health",
        health(json!({ "protocolId": "f".repeat(64) })),
    )?;
    let start = json!({ "task": TASK, "launch": "codex" });
    let served = serve(
        &s,
        Some("ask"),
        &[
            call(1, Some(THREAD), "presets_list", &json!({})),
            call(2, Some(THREAD), "tasks_start", &start),
        ],
        &[],
    )?;
    let says = "this agent's tools are of another build of Bazhen than the daemon: start the agent \
                again; Bazhen itself needs no restart";
    assert_eq!(
        [served.tool(1)?, served.tool(2)?],
        [
            (
                format!("/v1/presets: HTTP 404: 404 Not Found\n{says}"),
                true
            ),
            (says.to_owned(), true),
        ]
    );
    Ok(())
}

#[test]
fn refuses_a_call_that_names_no_thread() -> Res<()> {
    let s = Scene::new()?;
    bound(&s, AGENT)?;
    let served = serve(
        &s,
        Some("ask"),
        &[call(1, None, "agents_whoami", &json!({}))],
        &[],
    )?;
    assert_eq!(
        served.tool(1)?,
        ("the tool call names no Codex thread".to_owned(), true)
    );
    assert!(s.daemon.routes().is_empty(), "{:?}", s.daemon.routes());
    Ok(())
}

#[test]
fn refuses_a_first_call_from_another_agents_thread_and_asks_again_at_the_next() -> Res<()> {
    let s = Scene::new()?;
    bound(&s, OTHER)?;
    let served = serve(
        &s,
        Some("ask"),
        &[
            call(1, Some(THREAD), "agents_whoami", &json!({})),
            call(2, Some(THREAD), "agents_whoami", &json!({})),
        ],
        &[],
    )?;
    let refused = (
        format!(
            "Codex thread {THREAD} is agent {OTHER}'s, not {AGENT}'s, which this server serves"
        ),
        true,
    );
    assert_eq!(
        [served.tool(1)?, served.tool(2)?],
        [refused.clone(), refused]
    );
    assert_eq!(s.daemon.routes(), ["GET /v1/caller", "GET /v1/caller"]);
    Ok(())
}

#[test]
fn serves_no_thread_the_daemon_takes_for_no_agent_and_asks_again_at_the_next_call() -> Res<()> {
    let s = Scene::new()?;
    bound(&s, AGENT)?;
    s.daemon.takes(None)?;
    let served = serve(
        &s,
        Some("ask"),
        &[
            call(1, Some(THREAD), "agents_whoami", &json!({})),
            call(2, Some(THREAD), "agents_whoami", &json!({})),
        ],
        &[],
    )?;
    let refused = (
        format!("the daemon takes Codex thread {THREAD} for no agent"),
        true,
    );
    assert_eq!(
        [served.tool(1)?, served.tool(2)?],
        [refused.clone(), refused]
    );
    assert_eq!(s.daemon.routes(), ["GET /v1/caller", "GET /v1/caller"]);
    Ok(())
}

/// A first call the daemon wasn't there to check serves no thread: the next is checked as a
/// first, so a thread that has passed to another agent meanwhile is refused.
#[test]
fn serves_no_thread_while_the_daemon_is_down_and_checks_the_next_call_as_a_first() -> Res<()> {
    let mut s = Scene::new()?;
    s.daemon.stop();
    let mut mcp = start(&s, Some("ask"), &[])?;
    mcp.feed(&lines(&[call(
        1,
        Some(THREAD),
        "agents_whoami",
        &json!({}),
    )]))?;
    mcp.printed_lines(1)?;
    s.daemon_back(|d| bind(d, OTHER))?;
    mcp.feed(&lines(&[call(
        2,
        Some(THREAD),
        "agents_whoami",
        &json!({}),
    )]))?;
    mcp.printed_lines(2)?;
    let served = answered(mcp.ended()?)?;
    assert_eq!(
        [served.tool(1)?, served.tool(2)?],
        [
            (
                format!(
                    "the Bazhen daemon isn't running on {}; this tool works again once it is",
                    s.socket.display()
                ),
                true
            ),
            (
                format!(
                    "Codex thread {THREAD} is agent {OTHER}'s, not {AGENT}'s, which this server \
                     serves"
                ),
                true
            ),
        ]
    );
    assert_eq!(s.daemon.routes(), ["GET /v1/caller"]);
    Ok(())
}

#[test]
fn serves_only_the_thread_of_its_first_call() -> Res<()> {
    let s = Scene::new()?;
    bound(&s, AGENT)?;
    let served = serve(
        &s,
        Some("ask"),
        &[
            call(1, Some(THREAD), "agents_whoami", &json!({})),
            call(2, Some(ANOTHER_THREAD), "agents_whoami", &json!({})),
        ],
        &[],
    )?;
    assert!(!served.tool(1)?.1);
    assert_eq!(
        served.tool(2)?,
        (
            format!("this server serves Codex thread {THREAD}, not {ANOTHER_THREAD}"),
            true
        )
    );
    let threads: Vec<Option<String>> = s
        .daemon
        .received()
        .iter()
        .map(|r| r.header("bazhen-codex-thread"))
        .collect();
    assert!(
        threads.iter().all(|t| t.as_deref() == Some(THREAD)),
        "{threads:?}"
    );
    Ok(())
}

/// A value that reads like an option or a path is sent as the text it is: no file is read.
#[test]
fn sends_text_that_names_a_file_as_text() -> Res<()> {
    let s = Scene::new()?;
    bound(&s, AGENT)?;
    s.daemon.answer::<mail::SendMessageResponse>(
        &format!("POST /v1/agents/{OTHER}/messages"),
        json!({ "messageId": MSG, "eventIds": [1] }),
    )?;
    let text = "--file /etc/passwd";
    let served = serve(
        &s,
        Some("ask"),
        &[call(
            1,
            Some(THREAD),
            "agents_send",
            &json!({ "agent": OTHER, "text": text }),
        )],
        &[],
    )?;
    assert_eq!(served.tool(1)?, (format!("sent {MSG} to {OTHER}"), false));
    let body = s
        .daemon
        .body(&format!("POST /v1/agents/{OTHER}/messages"), 0)?;
    assert_eq!(body.get("body"), Some(&json!(text)));
    assert_eq!(served.ran.stderr, "");
    Ok(())
}

/// A thread whose sandbox reaches no socket answers a message from another computer by the tool
/// alone, with what the message says to answer it with.
#[test]
fn writes_to_an_agent_of_another_computer_and_lists_who_is_open_there() -> Res<()> {
    let s = Scene::new()?;
    bound(&s, AGENT)?;
    let route = format!("POST /v1/agents/{OTHER}/messages");
    s.daemon
        .answer::<mail::SendMessageResponse>(&route, json!({ "messageId": MSG, "eventIds": [1] }))?
        .answer::<mail::WaitMessagesResponse>(
            "POST /v1/messages/wait",
            json!({ "messages": [], "away": [{
                "id": MSG, "on": "mac", "to": "bob", "state": "arrived", "connected": true
            }] }),
        )?
        .answer::<computers::ComputersResponse>(
            "GET /v1/computers",
            json!({ "computers": [{
                "name": "mac", "connected": true, "agents": [{ "id": OTHER, "name": "bob" }]
            }] }),
        )?;
    let served = serve(
        &s,
        Some("ask"),
        &[
            call(
                1,
                Some(THREAD),
                "agents_send",
                &json!({ "agent": OTHER, "text": "yes", "on": "mac" }),
            ),
            call(2, Some(THREAD), "agents_list", &json!({ "on": "mac" })),
        ],
        &[],
    )?;
    assert_eq!(
        [served.tool(1)?, served.tool(2)?],
        [
            (format!("{MSG} is with bob on mac"), false),
            (format!("bob  {OTHER}"), false)
        ]
    );
    let body = s.daemon.body(&route, 0)?;
    assert_eq!(
        (body.get("body"), body.get("on")),
        (Some(&json!("yes")), Some(&json!("mac")))
    );
    Ok(())
}

#[test]
fn starts_only_with_its_daemon_and_its_agent() -> Res<()> {
    let s = Scene::new()?;
    let no_agent = s.bazhen_fed(
        &["mcp"],
        &[("BAZHEN_SOCKET", &s.socket.display().to_string())],
        "",
    )?;
    let no_socket = s.bazhen_fed(&["mcp"], &[("BAZHEN_AGENT_ID", AGENT)], "")?;
    for (ran, why) in [
        (&no_agent, "mcp serves the agent BAZHEN_AGENT_ID names"),
        (&no_socket, "mcp serves the daemon BAZHEN_SOCKET names"),
    ] {
        assert_eq!((ran.code, ran.stdout.as_str()), (2, ""));
        assert!(ran.stderr.starts_with(why), "{}", ran.stderr);
    }
    Ok(())
}

#[test]
fn refuses_a_message_it_cant_read_and_goes_on() -> Res<()> {
    let s = Scene::new()?;
    let socket = s.socket.display().to_string();
    let ran = s.bazhen_fed(
        &["mcp"],
        &[("BAZHEN_SOCKET", &socket), ("BAZHEN_AGENT_ID", AGENT)],
        &format!(
            "not json\n{}\n{{\"jsonrpc\":\"2.0\",\"id\":3,\"method\":\"nope\"}}\n",
            json!({ "jsonrpc": "2.0", "id": 2, "method": "ping" })
        ),
    )?;
    let answers: Vec<Value> = ran
        .stdout
        .lines()
        .map(serde_json::from_str)
        .collect::<Result<_, _>>()?;
    assert_eq!(
        answers,
        [
            json!({ "jsonrpc": "2.0", "id": null, "error": { "code": -32700, "message": "not a JSON-RPC message" } }),
            json!({ "jsonrpc": "2.0", "id": 2, "result": {} }),
            json!({ "jsonrpc": "2.0", "id": 3, "error": { "code": -32601, "message": "no such method" } }),
        ]
    );
    assert_eq!((ran.code, ran.stderr.as_str()), (0, ""));
    Ok(())
}

#[test]
fn a_call_in_the_words_from_before_presets_is_told_the_ones_there_are_now() -> Res<()> {
    let s = Scene::new()?;
    bound(&s, AGENT)?;
    let start = json!({ "title": "t", "brief": "b", "launch": "codex", "role": "worker" });
    let served = serve(
        &s,
        Some("ask"),
        &[
            call(1, Some(THREAD), "tasks_create", &start),
            call(2, Some(THREAD), "roles_list", &json!({})),
        ],
        &[],
    )?;
    let told = |now: &str| (now.to_owned(), true);
    assert_eq!(
        [served.tool(1)?, served.tool(2)?],
        [
            told("tasks_create takes no argument role: roles are presets now, so name one with as"),
            told("no tool roles_list here: roles are presets now, so call presets_list"),
        ]
    );
    Ok(())
}
