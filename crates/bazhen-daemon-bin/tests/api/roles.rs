//! An agent launched from a preset, and what the human is shown of what it is told.

use bazhen_protocol::presets::{FilledIn, StartTextsResponse, TextPiece};
use bazhen_protocol::told::{AgentToldResponse, TodaysText, ToldOf};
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
        (json!({ "preset": "reviewer" }), false)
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
    let lead = json!({ "preset": "lead" });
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

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn shows_the_human_alone_what_an_agent_of_each_preset_starts_with() -> Res<()> {
    bazhen_test_signal::require_sandbox()?;
    let daemon = Daemon::start()?;
    let path = "/v1/presets/texts";
    let shown = daemon.call("GET", path, None::<&()>)?;
    let texts: StartTextsResponse = shown.json()?;
    let keys: Vec<_> = texts.presets.iter().map(|p| p.key.as_str()).collect();
    assert_eq!(
        (shown.status, keys),
        (200, vec!["lead", "worker", "reviewer"])
    );
    let folder = TextPiece::Filled {
        with: FilledIn::Folder,
    };
    assert!(texts.shared.contains(&folder), "{:?}", texts.shared);
    let launched = daemon.launch_agent("asks")?;
    let token = daemon.token_of(&launched.agent_id.to_string())?;
    let as_agent = [("bazhen-agent-token", token.as_str())];
    let refused = daemon.call_with("GET", path, &as_agent, None::<&()>)?;
    assert_eq!(refused.status, 403, "{}", refused.text());
    Ok(())
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn shows_the_human_alone_the_text_an_agent_was_given_at_its_launch() -> Res<()> {
    bazhen_test_signal::require_sandbox()?;
    let daemon = Daemon::start()?;
    let agent = daemon.launch_agent("told")?.agent_id.to_string();
    let path = format!("/v1/agents/{agent}/told");
    let shown = daemon.call("GET", &path, None::<&()>)?;
    let AgentToldResponse::Told {
        parts,
        today,
        minimal,
    } = shown.json()?
    else {
        return Err(shown.text().into());
    };
    let of: Vec<_> = parts.iter().map(|part| part.of).collect();
    assert_eq!(
        (shown.status, of, today, minimal),
        (200, vec![ToldOf::Shared], TodaysText::Same, false)
    );
    let token = daemon.token_of(&agent)?;
    let as_agent = [("bazhen-agent-token", token.as_str())];
    let refused = daemon.call_with("GET", &path, &as_agent, None::<&()>)?;
    assert_eq!(refused.status, 403, "{}", refused.text());
    Ok(())
}
