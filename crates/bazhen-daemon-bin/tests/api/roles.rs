//! An agent launched from a preset.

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
        .launch_agent_with(json!({ "idempotencyKey": "reviewer", "preset": "reviewer" }))
        .unwrap();
    // Once the TUI is up, so the model is sent its system prompt.
    daemon.agent_shows(&launched, BANNER).unwrap();
    daemon.prompt(&launched, "hello reviewer").unwrap();
    wait_within("the preset's prompt sent to the model", UP, || {
        Ok(model
            .requests()
            .iter()
            .any(|r| r.contains("## You were started as: Reviewer")))
    })
    .unwrap();
    let shown = daemon.shown_agent(&launched.agent_id.to_string()).unwrap();
    assert_eq!(
        (json!(shown.labels), shown.prompt_changed),
        (json!({ "role": "reviewer" }), false)
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn leads_in_its_folders_project_or_in_none_when_asked_for_none() -> Res<()> {
    bazhen_test_signal::require_sandbox()?;
    let daemon = Daemon::start()?;
    daemon.make_work_project("lark")?;
    let project_of = |ask| -> Res<_> {
        let launched = daemon.launch_agent_with(ask)?;
        let shown = daemon.shown_agent(&launched.agent_id.to_string())?;
        Ok((json!(shown.labels), shown.project))
    };
    let lead = json!({ "role": "lead" });
    assert_eq!(
        [
            project_of(json!({ "idempotencyKey": "in", "preset": "lead" }))?,
            project_of(json!({
                "idempotencyKey": "alone", "preset": "lead", "project": { "none": true },
            }))?,
        ],
        [(lead.clone(), "lark".to_owned()), (lead, String::new())]
    );
    Ok(())
}
