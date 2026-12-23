//! What real agents spend, as the daemon counts it from what their harnesses report.

use bazhen_protocol::agents::{ActivityValue, LaunchAgentResponse};
use bazhen_testkit::fake_responses::FakeResponses;

use crate::support::{Daemon, Res, UP, terminal, wait_within};

/// The input and output tokens the test model server says each turn took.
const TURN: i64 = 15;

fn session(daemon: &Daemon, launched: &LaunchAgentResponse) -> Res<String> {
    let agent = daemon.shown_agent(launched.agent_id.as_str())?;
    Ok(agent.external_ref.ok_or("no session bound")?.id)
}

/// The tokens the session last reported in all.
fn reported(daemon: &Daemon, session: &str) -> Res<Option<i64>> {
    daemon.store_row(
        "SELECT input_tokens + output_tokens FROM session_totals WHERE session = ?1",
        session,
    )
}

/// The tokens counted to the agent, on whichever days.
fn counted(daemon: &Daemon, launched: &LaunchAgentResponse) -> Res<Option<i64>> {
    daemon.store_row(
        "SELECT sum(input_tokens + output_tokens) FROM agent_costs WHERE agent_id = ?1",
        launched.agent_id.as_str(),
    )
}

fn turn(
    daemon: &Daemon,
    model: &FakeResponses,
    launched: &LaunchAgentResponse,
    text: &str,
) -> Res<()> {
    daemon.prompt(launched, text)?;
    wait_within(&format!("the model asked {text:?}"), UP, || {
        Ok(model.requests().iter().any(|r| r.contains(text)))
    })?;
    daemon.agent_shows(launched, &format!("echo: {text}"))?;
    daemon.doing_becomes(launched.agent_id.as_str(), ActivityValue::Idle, UP)
}

// A thread `/clear` starts is bound once its first turn has saved it, so that turn may go
// uncounted; the thread's later ones never do.
#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn counts_a_codex_agents_tokens_through_a_daemon_restart_and_on_the_thread_a_clear_starts() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeResponses::start().unwrap();
    let mut daemon = Daemon::codex_on(&model, "").unwrap();
    let run = |daemon: &mut Daemon| -> Res<_> {
        let launched = daemon.launch_codex("codex", None)?;
        let before = session(daemon, &launched)?;
        turn(daemon, &model, &launched, "Say first.")?;
        daemon.crash()?;
        daemon.restart()?;
        turn(daemon, &model, &launched, "Say second.")?;
        wait_within("both turns reported", UP, || {
            Ok(reported(daemon, &before)? == Some(2 * TURN))
        })?;
        let first = counted(daemon, &launched)?;

        daemon.prompt(&launched, "/clear")?;
        daemon.on_another_thread(&terminal(&launched)?, &before)?;
        turn(daemon, &model, &launched, "Say third.")?;
        wait_within("the agent bound to the thread /clear started", UP, || {
            Ok(session(daemon, &launched)? != before)
        })?;
        let after = session(daemon, &launched)?;
        turn(daemon, &model, &launched, "Say fourth.")?;
        turn(daemon, &model, &launched, "Say fifth.")?;
        wait_within("the thread's three turns reported", UP, || {
            Ok(reported(daemon, &after)? == Some(3 * TURN))
        })?;
        Ok((first, counted(daemon, &launched)?))
    };
    let result = run(&mut daemon);
    let (first, all) = daemon.explained(result).unwrap();
    assert_eq!(first, Some(2 * TURN));
    assert!(all == Some(4 * TURN) || all == Some(5 * TURN), "{all:?}");
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn reads_a_claude_code_sessions_dollars_from_its_status_line() {
    bazhen_test_signal::require_sandbox().unwrap();
    let daemon = Daemon::start().unwrap();
    let run = || -> Res<_> {
        let launched = daemon.launch_up("claude")?;
        let session = session(&daemon, &launched)?;
        let mut total = None;
        wait_within("the session's first total", UP, || {
            total = daemon.store_row::<i64>(
                "SELECT usd_micros FROM session_totals WHERE session = ?1",
                &session,
            )?;
            Ok(total.is_some())
        })?;
        Ok(total)
    };
    assert_eq!(daemon.explained(run()).unwrap(), Some(0));
}
