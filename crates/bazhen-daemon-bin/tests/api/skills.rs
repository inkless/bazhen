//! The person's skills in the real Claude Code and the real Codex: the model of an agent is told of
//! each there is as it starts, and of none where there is none.

use bazhen_protocol::agents::LaunchAgentResponse;
use bazhen_testkit::fake_anthropic::FakeAnthropic;
use bazhen_testkit::fake_responses::FakeResponses;
use serde_json::json;

use crate::support::{Daemon, Res, UP, wait_within};

const SKILL: &str = "release-note";

/// Whether the model is told of [`SKILL`], as `named`, by an agent started before there is one and by
/// one started after, and what `bazhen skills` says then. `launch` starts an agent, by its key, and
/// `requests` are all the model was sent.
fn told(
    daemon: &Daemon,
    named: &str,
    launch: impl Fn(&str) -> Res<LaunchAgentResponse>,
    requests: impl Fn() -> Vec<String>,
) -> Res<([bool; 2], String)> {
    let hears = |key: &str| -> Res<bool> {
        let launched = launch(key)?;
        let text = format!("Say {key}.");
        daemon.prompt(&launched, &text)?;
        let mut asked = Vec::new();
        wait_within(&format!("the model asked {text:?}"), UP, || {
            asked = requests();
            asked.retain(|request| request.contains(&text));
            Ok(!asked.is_empty())
        })?;
        Ok(asked.iter().any(|request| request.contains(named)))
    };
    let before = hears("one")?;
    daemon.write_skill(SKILL)?;
    let after = hears("two")?;
    Ok(([before, after], daemon.bazhen(&["skills"])?.stdout))
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn claude_code_tells_its_model_of_the_persons_skills_once_there_is_one() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeAnthropic::start().unwrap();
    let daemon = Daemon::start_with(&[("ANTHROPIC_BASE_URL", model.url())]).unwrap();
    let launch = |key: &str| {
        let launched = daemon.launch_agent_with(json!({ "idempotencyKey": key }))?;
        daemon.agent_running(launched.agent_id.as_str())?;
        Ok(launched)
    };
    let ran = told(&daemon, "bazhen:release-note", launch, || model.requests());
    let (heard, listed) = daemon.explained(ran).unwrap();
    assert_eq!(heard, [false, true]);
    assert!(listed.starts_with("release-note  Use when"), "{listed}");
    assert!(!listed.contains("not given"), "{listed}");
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn codex_tells_its_model_of_the_persons_skills_once_there_is_one() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeResponses::start().unwrap();
    let daemon = Daemon::codex_on(&model, "").unwrap();
    let launch = |key: &str| daemon.launch_codex(key, None);
    let run = || -> Res<_> {
        // Codex reads the skills as a plugin's. Its server syncs plugins from GitHub if they are on as
        // it starts, so they are turned on once an agent has it running.
        launch("first")?;
        daemon.edit_codex_config(|config| config.replace("plugins = false", "plugins = true"))?;
        let told = told(&daemon, SKILL, launch, || model.requests())?;
        let synced = daemon.codex_dir().join(".tmp/plugins.sync.lock").exists();
        Ok((told, synced))
    };
    let ((heard, listed), synced) = daemon.explained(run()).unwrap();
    assert_eq!((heard, synced), ([false, true], false), "{listed}");
    assert!(!listed.contains("not given"), "{listed}");
}
