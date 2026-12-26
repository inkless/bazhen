//! A Codex agent launched from a preset.

use std::fs;

use bazhen_holder_proto::body::Signal;
use bazhen_protocol::agents::{ActivityValue, AgentState};
use bazhen_testkit::fake_responses::FakeResponses;
use serde_json::{Value, json};

use crate::support::{CODEX_BANNER, Daemon, Res, UP, wait_within};

/// Whether any request the model has had says `text`.
fn sent(model: &FakeResponses, text: &str) -> bool {
    model.requests().iter().any(|r| r.contains(text))
}

/// The first turn the model was sent that carries `prompt`. Codex's side requests carrying it
/// offer no tools, so they aren't turns.
fn turn(model: &FakeResponses, prompt: &str) -> Option<String> {
    model.requests().into_iter().find(|r| {
        let tools = serde_json::from_str::<Value>(r)
            .ok()
            .and_then(|r| Some(r.get("tools")?.as_array()?.len()));
        r.contains(prompt) && tools.is_some_and(|n| n > 0)
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn is_still_sent_its_roles_prompt_once_its_thread_is_compacted() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeResponses::start().unwrap();
    let daemon = Daemon::codex_on(&model, "").unwrap();
    let run = || -> Res<_> {
        let launched = daemon.launch_codex("codex-compacted", Some("reviewer"))?;
        let thread = daemon
            .shown_agent(launched.agent_id.as_str())?
            .external_ref
            .ok_or("no thread bound")?
            .id;
        let said = |prompt: &str| -> Res<(bool, bool)> {
            daemon.prompt(&launched, prompt)?;
            let mut sent = None;
            wait_within(&format!("the turn of {prompt:?}"), UP, || {
                sent = turn(&model, prompt);
                Ok(sent.is_some())
            })?;
            let sent = sent.unwrap_or_default();
            // A compaction keeps what the user said and drops what the model answered.
            Ok((
                sent.contains("## You were started as: Reviewer"),
                sent.contains("echo: before it"),
            ))
        };
        let first = said("before it")?;
        let second = said("still before")?;
        daemon.doing_becomes(launched.agent_id.as_str(), ActivityValue::Idle, UP)?;
        let asked = model.requests().len();
        daemon.codex_request("thread/compact/start", &json!({ "threadId": thread }))?;
        wait_within("the compaction asked of the model", UP, || {
            Ok(model.requests().len() > asked)
        })?;
        daemon.doing_becomes(launched.agent_id.as_str(), ActivityValue::Idle, UP)?;
        Ok((first, second, said("after it")?))
    };
    assert_eq!(
        daemon.explained(run()).unwrap(),
        ((true, false), (true, true), (true, false)),
        "whether each turn was sent the preset's prompt, and the first turn's answer, which only \
         the compaction before the last takes away"
    );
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
        wait_within("the preset's prompt sent to the model", UP, || {
            Ok(sent(&model, "## You were started as: Reviewer"))
        })?;
        let presets = daemon.home.join("config/presets");
        fs::create_dir_all(&presets)?;
        fs::write(
            presets.join("reviewer.md"),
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
