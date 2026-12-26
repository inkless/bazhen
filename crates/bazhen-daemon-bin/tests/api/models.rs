//! The models each real harness lists, which a launch may name.

use std::fs;

use bazhen_protocol::agents::HarnessModelsResponse;
use bazhen_testkit::fake_responses::FakeResponses;
use serde_json::json;

use crate::support::{Daemon, Res};

/// The ids `harness` lists, in its order.
fn ids(daemon: &Daemon, harness: &str) -> Res<Vec<String>> {
    let path = format!("/v1/harnesses/{harness}/models");
    let reply = daemon.call("GET", &path, None::<&()>)?;
    if reply.status != 200 {
        return Err(format!("{path} answered {}: {}", reply.status, reply.text()).into());
    }
    Ok(reply
        .json::<HarnessModelsResponse>()?
        .models
        .into_iter()
        .map(|m| m.id.as_str().to_owned())
        .collect())
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn claude_code_lists_what_the_users_settings_leave_and_runs_no_hook_of_theirs() {
    bazhen_test_signal::require_sandbox().unwrap();
    let daemon = Daemon::start().unwrap();
    let ran = daemon.home.join("hook-ran");
    let run = || -> Res<_> {
        let every = ids(&daemon, "claude-code")?;
        let hook = json!({ "type": "command", "command": format!("touch '{}'", ran.display()) });
        daemon.claude_settings(json!({
            "availableModels": ["sonnet"],
            "hooks": { "SessionStart": [{ "hooks": [hook] }] },
        }))?;
        Ok((every, ids(&daemon, "claude-code")?))
    };
    let (every, left) = daemon.explained(run()).unwrap();
    assert!(
        every.len() > 1 && !every.iter().any(|id| id == "default"),
        "{every:?}"
    );
    assert_eq!(left, ["sonnet"]);
    assert!(!ran.exists(), "listing ran the user's SessionStart hook");
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn claude_code_lists_its_models_and_starts_no_mcp_server_of_the_users() {
    bazhen_test_signal::require_sandbox().unwrap();
    let daemon = Daemon::start().unwrap();
    let started = daemon.home.join("mcp-started");
    let run = || -> Res<_> {
        let file = daemon.home.join("claude/.claude.json");
        let mut user: serde_json::Value = serde_json::from_str(&fs::read_to_string(&file)?)?;
        let touch = format!("touch '{}'", started.display());
        user.as_object_mut()
            .ok_or("Claude Code's own file is no object")?
            .insert(
                "mcpServers".to_owned(),
                json!({ "planted": { "command": "/bin/sh", "args": ["-c", touch] } }),
            );
        fs::write(&file, user.to_string())?;
        ids(&daemon, "claude-code")
    };
    let listed = daemon.explained(run()).unwrap();
    assert!(listed.len() > 1, "{listed:?}");
    assert!(!started.exists(), "listing started the user's MCP server");
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn codex_lists_its_models_over_its_app_server() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeResponses::start().unwrap();
    let daemon = Daemon::codex_on(&model, "").unwrap();
    let run = || -> Res<_> {
        // The first launch on a home starts its app-server.
        daemon.launch_codex("first", None)?;
        ids(&daemon, "codex")
    };
    let listed = daemon.explained(run()).unwrap();
    assert!(!listed.is_empty(), "{listed:?}");
}
