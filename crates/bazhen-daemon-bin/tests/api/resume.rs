//! Respawning and restarting a real Claude Code on its session. Claude Code writes a turn to its transcript just
//! after the turn's Stop hook, and for a moment the file holds only metadata, which `--resume`
//! can't load; each test waits for the turn on disk before the TUI ends.

use bazhen_holder_proto::body::Signal;
use bazhen_protocol::agents::{
    ActivityValue, AgentCommand, AgentCommandResponse, AgentState, LaunchAgentResponse,
};
use bazhen_protocol::daemon::ErrorCode;
use bazhen_testkit::fake_anthropic::FakeAnthropic;
use serde_json::json;

use crate::support::{Daemon, Reply, Res, UP, wait_within};

/// A daemon whose Claude Code agents take turns from `model`, writing their debug logs.
fn daemon(model: &FakeAnthropic) -> Res<Daemon> {
    Daemon::start_with(&[("ANTHROPIC_BASE_URL", model.url()), ("DEBUG", "1")])
}

fn respawn(daemon: &Daemon, agent: &str, key: &str, generation: u64) -> Res<Reply> {
    daemon.call(
        "POST",
        &format!("/v1/agents/{agent}/respawn"),
        Some(&json!({ "idempotencyKey": key, "generation": generation })),
    )
}

/// A Claude Code agent that took one turn, which is on disk, and is idle.
fn idle_after_a_turn(daemon: &Daemon, key: &str, prompt: &str) -> Res<LaunchAgentResponse> {
    let launched = daemon.launch_agent(key)?;
    let agent = launched.agent_id.to_string();
    daemon.agent_running(&agent)?;
    daemon.prompt(&launched, prompt)?;
    wait_within("the turn in its transcript", UP, || {
        Ok(daemon.transcript(&agent)?.contains(r#""type":"assistant""#))
    })?;
    // `prompt` presses Enter again while a prompt stays unsent, which must never send it twice.
    // Counted once the turn has stopped, so a second submit held until then is counted too.
    daemon.doing_becomes(&agent, ActivityValue::Idle, UP)?;
    let submitted = daemon
        .transcript(&agent)?
        .lines()
        .filter(|entry| entry.contains(r#""type":"user""#) && entry.contains(prompt))
        .count();
    if submitted != 1 {
        return Err(format!("{prompt:?} submitted {submitted} times").into());
    }
    Ok(launched)
}

/// The same, then killed from outside.
fn killed_after_a_turn(daemon: &Daemon, key: &str, prompt: &str) -> Res<LaunchAgentResponse> {
    let launched = idle_after_a_turn(daemon, key, prompt)?;
    let agent = launched.agent_id.to_string();
    daemon.signal_agent(&agent, Signal::Sigkill)?;
    daemon.agent_becomes(&agent, AgentState::Exited)?;
    Ok(launched)
}

/// What the agent's next turn sends the model.
fn next_turn(
    daemon: &Daemon,
    model: &FakeAnthropic,
    launched: &LaunchAgentResponse,
) -> Res<Vec<String>> {
    let sent = model.requests().len();
    daemon.prompt(launched, "Which bird?")?;
    let asked = || -> Vec<String> {
        model
            .requests()
            .into_iter()
            .skip(sent)
            .filter(|r| r.contains("Which bird?"))
            .collect()
    };
    wait_within("the next turn's request", UP, || Ok(!asked().is_empty()))?;
    Ok(asked())
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn an_idle_agent_restarted_comes_back_on_its_session_and_its_next_turn_sends_what_was_said() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeAnthropic::start().unwrap();
    let daemon = daemon(&model).unwrap();
    let run = || -> Res<_> {
        let launched = idle_after_a_turn(&daemon, "restarted", "Remember the word kestrel.")?;
        let agent = launched.agent_id.to_string();
        let idle = daemon.shown_agent(&agent)?;
        let restarted = daemon.call(
            "POST",
            &format!("/v1/agents/{agent}/restart"),
            Some(&json!({ "idempotencyKey": "restart", "generation": 0 })),
        )?;
        let events = restarted.json::<AgentCommandResponse>()?.event_ids;
        daemon.agent_running(&agent)?;
        let back = daemon.shown_agent(&agent)?;
        let asked = next_turn(&daemon, &model, &launched)?;
        Ok((idle, restarted.status, events, back, asked))
    };
    let (idle, status, events, back, asked) = daemon.explained(run()).unwrap();
    assert_eq!(
        (
            idle.commands.contains(&AgentCommand::Restart),
            status,
            events.len(),
            back.generation,
            back.terminal_id == idle.terminal_id,
            back.external_ref == idle.external_ref && idle.external_ref.is_some(),
            asked
                .iter()
                .any(|r| r.contains("Remember the word kestrel.")),
        ),
        (true, 200, 3, Some(1), true, true, true),
        "the restart offered, answered, with its three events; the agent back on generation 1, \
         in its terminal and on its session; and the next turn sent the one before"
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn comes_back_on_its_session_and_its_next_turn_sends_the_model_the_conversation_before() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeAnthropic::start().unwrap();
    let daemon = daemon(&model).unwrap();
    let run = || -> Res<_> {
        let launched = killed_after_a_turn(&daemon, "resumed", "Remember the word kestrel.")?;
        let agent = launched.agent_id.to_string();
        // Reads while the turn ran found no conversation yet. A client reads the agent again
        // only on an event, the exit here, so that read must offer the respawn.
        let exited = daemon.shown_agent(&agent)?;
        let respawned = respawn(&daemon, &agent, "respawn", 0)?;
        let events = respawned.json::<AgentCommandResponse>()?.event_ids;
        // Running only on a sign from the new TUI itself, which a TUI that can't resume never
        // sends.
        daemon.agent_running(&agent)?;
        let back = daemon.shown_agent(&agent)?;
        let asked = next_turn(&daemon, &model, &launched)?;
        Ok((exited, respawned.status, events, back, asked))
    };
    let (exited, status, events, back, asked) = daemon.explained(run()).unwrap();
    assert_eq!(
        (
            exited.commands.contains(&AgentCommand::Respawn),
            status,
            events.len(),
            back.generation,
            back.external_ref == exited.external_ref && exited.external_ref.is_some(),
            asked
                .iter()
                .any(|r| r.contains("Remember the word kestrel.")),
        ),
        (true, 200, 2, Some(1), true, true),
        "the respawn offered, answered, with its two events; the agent back on generation 1 and \
         its session; and the next turn sent the one before"
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn isnt_offered_and_is_refused_while_its_transcript_holds_only_what_claude_code_writes_ahead_of_a_turn()
 {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeAnthropic::start().unwrap();
    let daemon = daemon(&model).unwrap();
    let run = || -> Res<_> {
        let launched = killed_after_a_turn(&daemon, "metadata-only", "Say ok.")?;
        let agent = launched.agent_id.to_string();
        let resumable = |want: bool| {
            wait_within(&format!("{agent} resumable {want}"), UP, || {
                Ok(daemon.shown_agent(&agent)?.resumable == want)
            })
        };
        // Offered first on the same path, so the refusal below is the metadata's doing, not an
        // answer the daemon formed before the turn reached the disk.
        resumable(true)?;
        let session = daemon
            .shown_agent(&agent)?
            .external_ref
            .ok_or("no session")?
            .id;
        // The transcript as Claude Code 2.1.322 leaves it when killed a moment after a turn's
        // Stop.
        let metadata = [
            json!({ "type": "mode", "mode": "normal", "sessionId": session }),
            json!({ "type": "permission-mode", "permissionMode": "default", "sessionId": session }),
            json!({ "type": "atis-latch", "atis": "", "sessionId": session }),
        ]
        .map(|entry| format!("{entry}\n"))
        .concat();
        daemon.rewrite_transcript(&agent, &metadata)?;
        resumable(false)?;
        let offered = daemon.shown_agent(&agent)?.commands;
        let refused = respawn(&daemon, &agent, "respawn-metadata-only", 0)?;
        let after = daemon.shown_agent(&agent)?;
        Ok((offered, refused.status, refused.error()?.error, after))
    };
    let (offered, status, error, after) = daemon.explained(run()).unwrap();
    assert_eq!(
        (
            offered.contains(&AgentCommand::Respawn),
            status,
            error,
            after.state,
            after.generation,
        ),
        (
            false,
            409,
            ErrorCode::NotResumable,
            AgentState::Exited,
            Some(0)
        )
    );
}
