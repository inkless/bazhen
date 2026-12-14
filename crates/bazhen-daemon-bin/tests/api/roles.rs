//! An agent launched in a role.

use bazhen_protocol::names::Role;
use bazhen_testkit::fake_anthropic::FakeAnthropic;
use serde_json::json;

use crate::support::{BANNER, Daemon, UP, wait_within};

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
