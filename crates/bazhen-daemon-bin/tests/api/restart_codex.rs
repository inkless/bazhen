//! A Codex agent after the daemon is killed with -9 and started again.

use bazhen_protocol::agents::{ExternalRefKind, LaunchAgentResponse};
use bazhen_protocol::views::ViewResponse;
use bazhen_testkit::fake_responses::FakeResponses;
use serde_json::{Value, json};

use crate::support::{Daemon, Res, UP, shows_thread, terminal, wait_within};

/// The agent's session kind and id, as the daemon has it bound.
fn bound(
    daemon: &Daemon,
    launched: &LaunchAgentResponse,
) -> Res<Option<(ExternalRefKind, String)>> {
    Ok(daemon
        .shown_agent(launched.agent_id.as_str())?
        .external_ref
        .map(|r| (r.kind, r.id)))
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn still_runs_a_codex_agent_on_its_thread_after_a_crash_and_launches_another_on_the_app_server() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeResponses::start().unwrap();
    let mut daemon = Daemon::codex_on(&model, "").unwrap();
    let run = |daemon: &mut Daemon| -> Res<_> {
        let launched = daemon.launch_codex("codex", None)?;
        let agent = launched.agent_id.to_string();
        let (_, thread) = bound(daemon, &launched)?.ok_or("no thread bound")?;
        daemon.crash()?;
        daemon.restart()?;
        daemon.agent_running(&agent)?;
        daemon.prompt(&launched, "still there, codex?")?;
        daemon.agent_shows(&launched, "echo: still there, codex?")?;
        // The TUI titles its terminal with the thread it shows, so the turn was on the one from
        // before.
        let terminal = terminal(&launched)?;
        wait_within("the TUI titled with its thread", UP, || {
            Ok(shows_thread(&daemon.title(&terminal)?, &thread))
        })?;
        let after = bound(daemon, &launched)?;
        // A new agent reaches the app-server through a new connection.
        let again = daemon.launch_codex("codex-after-restart", None)?;
        daemon.agent_running(again.agent_id.as_str())?;
        Ok((after, thread, bound(daemon, &again)?.map(|(kind, _)| kind)))
    };
    let result = run(&mut daemon);
    let (after, thread, again) = daemon.explained(result).unwrap();
    assert_eq!(
        (after, again),
        (
            Some((ExternalRefKind::CodexThread, thread)),
            Some(ExternalRefKind::CodexThread)
        ),
        "running on its thread after the restart, with a turn there, and another launched"
    );
}

/// How full the agent's row in the list of agents says its context is, in percent.
fn listed_percent(daemon: &Daemon, agent: &str) -> Res<Option<f64>> {
    let read: ViewResponse = daemon
        .call("GET", "/v1/views/agents", None::<&()>)?
        .json()?;
    let body = serde_json::to_value(read.body)?;
    let rows = body.pointer("/lists/agents").and_then(Value::as_array);
    let row = rows
        .into_iter()
        .flatten()
        .find(|row| row.get("id").and_then(Value::as_str) == Some(agent))
        .ok_or("the agent isn't listed")?;
    Ok(row.get("contextUsedPercent").and_then(Value::as_f64))
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn lists_a_codex_agent_as_full_as_its_turn_left_it_and_still_after_the_daemon_restarts() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeResponses::start().unwrap();
    let mut daemon = Daemon::codex_on(&model, "").unwrap();
    let run = |daemon: &mut Daemon| -> Res<_> {
        let launched = daemon.launch_codex("codex", None)?;
        let agent = launched.agent_id.as_str();
        let before = listed_percent(daemon, agent)?;
        daemon.prompt(&launched, "fill up [[fake:holds:40000]]")?;
        wait_within("its row to say how full it is", UP, || {
            Ok(listed_percent(daemon, agent)?.is_some_and(|percent| percent > 0.0))
        })?;
        let window = daemon
            .shown_agent(agent)?
            .usage
            .and_then(|usage| usage.context_window_tokens)
            .ok_or("no window")?;
        let after = listed_percent(daemon, agent)?;
        daemon.crash()?;
        daemon.restart()?;
        daemon.agent_running(agent)?;
        let share = (4_000_000 + window / 2) / window;
        Ok((before, share, after, listed_percent(daemon, agent)?))
    };
    let result = run(&mut daemon);
    let (before, share, after, restarted) = daemon.explained(result).unwrap();
    let share = u32::try_from(share).ok().map(f64::from);
    assert_eq!((before, after, restarted), (None, share, share));
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn shows_a_codex_agent_on_its_threads_model_from_its_launch_and_after_a_move_and_a_restart() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeResponses::start().unwrap();
    let mut daemon = Daemon::codex_on(&model, "").unwrap();
    let run = |daemon: &mut Daemon| -> Res<_> {
        let launched = daemon.launch_codex("codex", None)?;
        let agent = launched.agent_id.as_str();
        let shown = |daemon: &Daemon| -> Res<Option<String>> {
            Ok(daemon
                .shown_agent(agent)?
                .usage
                .and_then(|usage| usage.model))
        };
        let first = shown(daemon)?;
        let (_, thread) = bound(daemon, &launched)?.ok_or("no thread bound")?;
        // From a client of its own, so the daemon has only Codex's word for it.
        let moved = json!({ "threadId": thread, "model": "other-model" });
        daemon.codex_request("thread/settings/update", &moved)?;
        wait_within("another model than its launch's", UP, || {
            Ok(shown(daemon)? != first)
        })?;
        let second = shown(daemon)?;
        daemon.crash()?;
        // Moved while no daemon hears of it, so only its thread's resume can say so.
        let moved = json!({ "threadId": thread, "model": "third-model" });
        daemon.codex_request("thread/settings/update", &moved)?;
        daemon.restart()?;
        daemon.agent_running(agent)?;
        wait_within("another model than before the restart", UP, || {
            Ok(shown(daemon)? != second)
        })?;
        let third = shown(daemon)?;
        Ok([first, second, third])
    };
    let result = run(&mut daemon);
    let models = daemon.explained(result).unwrap();
    assert_eq!(
        models.each_ref().map(Option::as_deref),
        [Some("fake-model"), Some("other-model"), Some("third-model")]
    );
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn answers_a_codex_agents_tool_through_the_same_helper_after_a_crash() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeResponses::start().unwrap();
    let mut daemon = Daemon::codex_on(&model, "").unwrap();
    let run = |daemon: &mut Daemon| -> Res<_> {
        let launched = daemon.launch_codex("codex", None)?;
        let agent = launched.agent_id.as_str();
        let known = |said: &str| said.contains(agent) && said.contains("launched by");
        let (first, _) = daemon.called(&model, &launched, "agents_whoami")?;
        let before = daemon.mcp_helper(agent)?;
        daemon.crash()?;
        daemon.restart()?;
        daemon.agent_running(agent)?;
        let (again, _) = daemon.called(&model, &launched, "agents_whoami")?;
        let same = daemon.mcp_helper(agent)? == before;
        Ok((known(&first), known(&again), same, again))
    };
    let result = run(&mut daemon);
    let (first, again, same, output) = daemon.explained(result).unwrap();
    assert_eq!(
        (first, again, same),
        (true, true, true),
        "(known before the crash, known after it, by the helper from before): {output}"
    );
}
