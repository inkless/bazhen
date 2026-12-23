//! A Codex agent after the daemon is killed with -9 and started again.

use bazhen_protocol::agents::{ExternalRefKind, LaunchAgentResponse};
use bazhen_testkit::fake_responses::FakeResponses;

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
