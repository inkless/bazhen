//! Codex launched in a folder it hasn't been told to trust. Started as `codex resume --remote`, it
//! asks nothing and comes up, where Claude Code stops at its trust question (`readiness.rs`).

use std::fs;

use bazhen_protocol::mail::AttentionKind;
use bazhen_testkit::fake_responses::FakeResponses;
use serde_json::json;

use crate::support::{CODEX_BANNER, Daemon, Res, UP, terminal};

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn comes_up_in_a_folder_it_was_never_told_to_trust_asking_nothing_and_telling_the_human_nothing() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeResponses::start().unwrap();
    // The daemon tells the human of an agent that hasn't come up by its deadline, which here is
    // as long as a cold Codex may take to come up on a loaded runner.
    let config = format!("[agents]\nstart_deadline_seconds = {}\n", UP.as_secs());
    let daemon = Daemon::codex_on(&model, &config).unwrap();
    // Beside the work directory, which no harness has been told to trust.
    let elsewhere = daemon.home.join("codex-elsewhere");
    fs::create_dir(&elsewhere).unwrap();
    let run = || -> Res<_> {
        // Bazhen starts the thread and the TUI joins it on the app-server, where Codex asks
        // nothing.
        let launched = daemon.launch_agent_with(json!({
            "idempotencyKey": "untrusted-codex",
            "harness": "codex",
            "cwd": elsewhere,
        }))?;
        daemon.agent_shows(&launched, CODEX_BANNER)?;
        // Running, it has come up: no item can be opened about this start from here on, so any
        // the state lists, closed or open, told the human it was late.
        daemon.agent_running(launched.agent_id.as_str())?;
        let stuck = daemon
            .state()?
            .attention
            .into_iter()
            .filter(|a| a.agent_id == launched.agent_id && a.kind == AttentionKind::StuckStarting)
            .count();
        let screen = daemon.screen(&terminal(&launched)?)?;
        Ok((screen.to_lowercase().contains("trust"), stuck))
    };
    assert_eq!(
        daemon.explained(run()).unwrap(),
        (false, 0),
        "up and running by its deadline, with no trust question and nothing said to the human"
    );
}
