//! Protocol values for the fake daemon to answer with, as JSON. A route answering one reads it as
//! the protocol's type, so a fixture missing a field the protocol needs, or with one of the wrong
//! type, fails its test at once; a field the protocol doesn't know is dropped, as the daemon would.
//! Each builder takes `over`, an object whose fields replace the fixture's.

use bazhen::bazhen_protocol::id::protocol_id;
use serde_json::{Value, json};

pub(crate) const AGENT: &str = "agent_0190c3b2a1d47a3b8c1d2e3f4a5b6c7d";
pub(crate) const OTHER: &str = "agent_0190c3b2a1d47a3b8c1d2e3f4a5b6c8d";
pub(crate) const THIRD: &str = "agent_0190c3b2a1d47a3b8c1d2e3f4a5b6c9d";
pub(crate) const MSG: &str = "msg_0190c3b2a1d47a3b8c1d2e3f4a5b6c7d";
pub(crate) const MSG2: &str = "msg_0190c3b2a1d47a3b8c1d2e3f4a5b6c8d";
pub(crate) const TASK: &str = "task_0190c3b2a1d47a3b8c1d2e3f4a5b6c7d";
pub(crate) const TASK2: &str = "task_0190c3b2a1d47a3b8c1d2e3f4a5b6c8d";
const ENV: &str = "env_0190c3b2a1d47a3b8c1d2e3f4a5b6c7d";

/// An ISO time `seconds` before now, for ages the CLI counts to its own clock.
pub(crate) fn ago(seconds: i64) -> String {
    let then = jiff::Timestamp::now() - jiff::SignedDuration::from_secs(seconds);
    then.strftime("%Y-%m-%dT%H:%M:%S%.3fZ").to_string()
}

/// `base` with `over`'s fields in place of its own.
fn with(mut base: Value, over: Value) -> Value {
    if let (Value::Object(fields), Value::Object(over)) = (&mut base, over) {
        fields.extend(over);
    }
    base
}

pub(crate) fn task(id: &str, title: &str, over: Value) -> Value {
    with(
        json!({
            "id": id,
            "title": title,
            "state": "open",
            "createdBy": null,
            "parentTaskId": null,
        }),
        over,
    )
}

pub(crate) fn assigned(task_id: &str, agent_id: &str, over: Value) -> Value {
    let id = format!("asgn_{}", task_id.strip_prefix("task_").unwrap_or(task_id));
    with(
        json!({
            "id": id,
            "taskId": task_id,
            "agentId": agent_id,
            "preset": "worker",
            "state": "active",
            "endReason": null,
        }),
        over,
    )
}

pub(crate) fn agent(id: &str, name: &str, over: Value) -> Value {
    with(
        json!({
            "id": id,
            "name": name,
            "environmentId": ENV,
            "harness": "codex",
            "project": "bazhen",
            "cwd": "/work",
            "state": "running",
            "terminalId": null,
            "generation": null,
            "externalRef": null,
            "exit": null,
            "theme": "dark",
            "themes": ["dark"],
            "attachCommand": null,
            "commands": [],
            "resumable": false,
            "canOpenShell": false,
            "launchedBy": null,
            "launcher": null,
            "listening": false,
            "background": null,
            "headline": null,
            "needsRestart": null,
            "model": null,
            "effort": null,
            "compactWindowTokens": null,
            "permissionMode": null,
            "promptChanged": false,
            "remote": null,
            "labels": {},
            "startRequestedAt": null,
            "starting": null,
            "lastStartedAt": null,
        }),
        over,
    )
}

/// A shell of its own, running at its prompt in /work, unless `over` says otherwise.
pub(crate) fn shell(id: &str, over: Value) -> Value {
    with(
        json!({
            "id": id,
            "environmentId": ENV,
            "state": "running",
            "generation": 1,
            "cwd": "/work",
            "linkedAgentId": null,
            "name": null,
            "foreground": null,
            "theme": "dark",
            "attachCommand": format!("bazhen terminals attach {id}"),
            "commands": ["close", "rename"],
            "retypeable": false,
            "needsRestart": null,
            "openedAt": null,
            "lastCommand": null,
            "currentCwd": null,
            "failure": null,
            "started": true,
            "givesUpAt": null,
            "givenUp": false,
        }),
        over,
    )
}

pub(crate) fn snapshot(over: Value) -> Value {
    with(
        json!({
            "epoch": "e",
            "eventId": 1,
            "environments": [],
            "agents": [],
            "attention": [],
            "messages": [],
            "shells": [],
            "tasks": [],
            "assignments": [],
            "notices": [],
            "observed": [],
        }),
        over,
    )
}

pub(crate) fn detail(over: Value) -> Value {
    with(
        with(
            task(TASK, "t", json!({})),
            json!({ "brief": "b", "note": null, "assignments": [], "subtasks": [], "notes": [] }),
        ),
        over,
    )
}

/// What a daemon of another build than the CLI's says on attach.
pub(crate) const ANOTHER_BUILD: &str =
    "the daemon runs another build of Bazhen: restart it with `bazhen stop`, then `bazhen start`";

/// The daemon's health, as a daemon of this build gives it.
pub(crate) fn health(over: Value) -> Value {
    with(
        json!({
            "status": "ok",
            "appVersion": "0.1.0",
            "protocolId": protocol_id(),
            "runtimes": [{ "kind": "holder", "state": "healthy", "version": "holder/1.2" }],
        }),
        over,
    )
}

/// The protocol id as the CLI shows it, its first 12 characters.
pub(crate) fn short_id() -> &'static str {
    let id = protocol_id();
    id.get(..12).unwrap_or(id)
}

/// What the daemon runs with, as `/v1/daemon/doctor` says it.
pub(crate) fn doctor(over: Value) -> Value {
    with(
        json!({
            "appVersion": "0.1.0",
            "protocolId": protocol_id(),
            "runtimes": [{ "kind": "holder", "state": "healthy", "version": "holder/1.2" }],
            "hookClient": { "path": "/repo/target/release/bazhen-hook", "fallback": false },
            "config": { "path": "/home/u/.config/bazhen/config.toml", "found": true },
            "agents": { "shell": "direct", "loginShell": null },
            "env": {
                "capturedAt": "2026-11-16T12:00:00.000Z",
                "source": "start",
                "kept": 40,
                "removed": { "secrets": 2, "session": 1 },
            },
        }),
        over,
    )
}
