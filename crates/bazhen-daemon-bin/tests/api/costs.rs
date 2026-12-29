//! What real agents spend, as the daemon counts it from what their harnesses report.

use bazhen_protocol::agents::{ActivityValue, LaunchAgentResponse};
use bazhen_testkit::fake_responses::FakeResponses;
use bazhen_work::Spending;
use serde_json::Value;

use crate::support::{Daemon, Res, UP, terminal, wait_within};

/// The input and output tokens the test model server says each call took.
const CALL: i64 = 15;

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

/// The requests the model got on the thread. Codex's side requests name a thread of their own.
fn calls(model: &FakeResponses, thread: &str) -> Vec<String> {
    model
        .requests()
        .into_iter()
        .filter(|r| {
            serde_json::from_str::<Value>(r)
                .is_ok_and(|r| r.get("prompt_cache_key").and_then(Value::as_str) == Some(thread))
        })
        .collect()
}

/// The requests the model got on the thread, once its total holds each and no more can come. The
/// daemon hears Codex in order, so an agent idle after that total has ended the turn they were in.
fn settled(
    daemon: &Daemon,
    model: &FakeResponses,
    launched: &LaunchAgentResponse,
    thread: &str,
) -> Res<Vec<String>> {
    let mut asked = Vec::new();
    let mut total = None;
    wait_within("the agent idle and every call reported", UP, || {
        asked = calls(model, thread);
        total = reported(daemon, thread)?;
        Ok(total == Some(tokens(asked.len())?)
            && daemon.doing(launched.agent_id.as_str())? == Some(ActivityValue::Idle)
            && calls(model, thread).len() == asked.len())
    })
    .map_err(|e| {
        let asked = asked.len();
        format!("{e}: {asked} calls of {CALL} tokens on {thread}, which reported {total:?}")
    })?;
    Ok(asked)
}

fn tokens(calls: usize) -> Res<i64> {
    Ok(CALL * i64::try_from(calls)?)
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

// A thread `/clear` starts is bound once its first turn has saved it, so that turn's calls may go
// uncounted; the thread's later ones never do. A turn can take more than one call: instructions
// given to the thread while it runs have Codex ask the model again.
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
        settled(daemon, &model, &launched, &before)?;
        let first = counted(daemon, &launched)?;

        daemon.prompt(&launched, "/clear")?;
        daemon.on_another_thread(&terminal(&launched)?, &before)?;
        turn(daemon, &model, &launched, "Say third.")?;
        wait_within("the agent bound to the thread /clear started", UP, || {
            Ok(session(daemon, &launched)? != before)
        })?;
        let after = session(daemon, &launched)?;
        turn(daemon, &model, &launched, "Say fourth.")?;
        let fourth = settled(daemon, &model, &launched, &after)?;
        let by_fourth = counted(daemon, &launched)?;
        turn(daemon, &model, &launched, "Say fifth.")?;
        let fifth = settled(daemon, &model, &launched, &after)?;
        let early = fourth
            .iter()
            .take_while(|r| !r.contains("Say fourth."))
            .count();
        Ok((
            [first, by_fourth, counted(daemon, &launched)?],
            tokens(fourth.len() - early)?..=tokens(fourth.len())?,
            tokens(fifth.len() - fourth.len())?,
        ))
    };
    let result = run(&mut daemon);
    let ([first, by_fourth, all], cleared, last) = daemon.explained(result).unwrap();
    assert_eq!(first, Some(2 * CALL));
    let by_fourth = by_fourth.unwrap();
    assert!(
        cleared.contains(&(by_fourth - 2 * CALL)),
        "{by_fourth} counted by the fourth turn, not {cleared:?} above the first thread's"
    );
    assert_eq!(all, Some(by_fourth + last), "the thread's last turn");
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

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn answers_what_agents_spend_to_the_human_and_refuses_it_to_an_agent_which_is_told_to_ask() {
    bazhen_test_signal::require_sandbox().unwrap();
    let daemon = Daemon::start().unwrap();
    let (agent, _terminal) = daemon.program(&["sh", "-c", "exec sleep 600"]).unwrap();
    let path = "/v1/spending?days=7";
    let answered = daemon.call("GET", path, None::<&()>).unwrap();
    let token = daemon.token_of(&agent).unwrap();
    let as_agent = [("bazhen-agent-token", token.as_str())];
    let refused = daemon
        .call_with("GET", path, &as_agent, None::<&()>)
        .unwrap();
    let ran = daemon.as_agent(&agent, &["spending"]).unwrap();
    assert_eq!(answered.status, 200, "{}", answered.text());
    assert_eq!(answered.json::<Spending>().unwrap().days.len(), 7);
    assert_eq!(refused.status, 403, "{}", refused.text());
    let told = "What agents spend is for the person to see. Ask them.\n";
    assert_eq!((ran.code, ran.stdout.as_str()), (Some(1), ""));
    assert!(ran.stderr.ends_with(told), "{}", ran.stderr);
}
