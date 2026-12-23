//! An agent launched in a role.

use bazhen_protocol::daemon::ErrorCode;
use bazhen_protocol::names::Role;
use bazhen_testkit::fake_anthropic::FakeAnthropic;
use serde_json::json;

use crate::support::{BANNER, Daemon, Res, UP, wait_within};

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn is_sent_its_roles_prompt_by_claude_code_which_read_it_from_its_file() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeAnthropic::start().unwrap();
    let daemon = Daemon::start_with(&[("ANTHROPIC_BASE_URL", model.url())]).unwrap();
    let launched = daemon
        .launch_agent_with(json!({ "idempotencyKey": "reviewer", "role": "reviewer" }))
        .unwrap();
    // Once the TUI is up, so the model is sent its system prompt.
    daemon.agent_shows(&launched, BANNER).unwrap();
    daemon.prompt(&launched, "hello reviewer").unwrap();
    wait_within("the role's prompt sent to the model", UP, || {
        Ok(model
            .requests()
            .iter()
            .any(|r| r.contains("## Your role: Reviewer")))
    })
    .unwrap();
    let shown = daemon.shown_agent(&launched.agent_id.to_string()).unwrap();
    assert_eq!(
        (shown.role, shown.prompt_changed),
        (Role::parse("reviewer"), false)
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn is_refused_a_role_that_needs_a_project_in_none_and_launched_in_its_folders() -> Res<()> {
    bazhen_test_signal::require_sandbox()?;
    let daemon = Daemon::start()?;
    let ask = json!({
        "idempotencyKey": "alone",
        "harness": "claude-code",
        "cwd": daemon.work(),
        "project": { "none": true },
    });
    let refused = daemon.call("POST", "/v1/roles/lead/agents", Some(&ask))?;
    let none_started = daemon.state()?.agents.is_empty();
    let lead = daemon.launch_agent_with(json!({ "idempotencyKey": "lead", "role": "lead" }))?;
    let shown = daemon.shown_agent(&lead.agent_id.to_string())?;
    let folder = daemon.work().rsplit('/').next().map(str::to_owned);
    assert_eq!(
        (refused.status, refused.error()?.error, none_started),
        (409, ErrorCode::NeedUnmet, true)
    );
    assert_eq!(
        (shown.role, Some(shown.project)),
        (Role::parse("lead"), folder)
    );
    Ok(())
}
