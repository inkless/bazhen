//! A Codex agent launched in a role.

use std::fs;

use bazhen_holder_proto::body::Signal;
use bazhen_protocol::agents::AgentState;
use bazhen_testkit::fake_responses::FakeResponses;
use serde_json::json;

use crate::support::{CODEX_BANNER, Daemon, Res, UP, wait_within};

/// Whether any request the model has had says `text`.
fn sent(model: &FakeResponses, text: &str) -> bool {
    model.requests().iter().any(|r| r.contains(text))
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn is_sent_its_roles_prompt_and_after_an_edit_and_a_respawn_keeps_the_one_it_was_launched_with() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeResponses::start().unwrap();
    let daemon = Daemon::codex_on(&model, "").unwrap();
    let run = || -> Res<_> {
        let launched = daemon.launch_codex("codex-reviewer", Some("reviewer"))?;
        let agent = launched.agent_id.to_string();
        // Once the TUI is up a turn sends the model the thread's first item.
        daemon.prompt(&launched, "hello reviewer")?;
        wait_within("the role's prompt sent to the model", UP, || {
            Ok(sent(&model, "## Your role: Reviewer"))
        })?;
        let roles = daemon.home.join("config/roles");
        fs::create_dir_all(&roles)?;
        fs::write(
            roles.join("reviewer.md"),
            "---\ntitle: Reviewer\n---\nReview it twice, and change nothing.\n",
        )?;
        let changed = daemon.shown_agent(&agent)?.prompt_changed;
        daemon.signal_agent(&agent, Signal::Sigkill)?;
        daemon.agent_becomes(&agent, AgentState::Exited)?;
        let generation = daemon.shown_agent(&agent)?.generation;
        let respawned = daemon.agent_verb(
            &agent,
            "respawn",
            "respawn",
            json!({ "generation": generation }),
        )?;
        daemon.agent_running(&agent)?;
        daemon.agent_shows(&launched, CODEX_BANNER)?;
        daemon.prompt(&launched, "hello again")?;
        wait_within("the turn after the respawn sent to the model", UP, || {
            Ok(sent(&model, "hello again"))
        })?;
        Ok((
            changed,
            respawned,
            sent(&model, "These replace the ones") || sent(&model, "Review it twice"),
        ))
    };
    assert_eq!(
        daemon.explained(run()).unwrap(),
        (false, 200, false),
        "shown no prompt changed after the edit, and told nothing new on its thread once \
         respawned: a restart files again the prompt it was launched with"
    );
}
