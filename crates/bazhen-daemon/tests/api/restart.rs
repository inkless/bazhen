//! Claude Code agents across a kill -9 of the daemon and its start again.

use std::thread;
use std::time::Duration;

use bazhen_protocol::agents::{ActivityValue, AgentState, LaunchAgentResponse};
use bazhen_protocol::mail::{MailboxState, SendMessageResponse};
use bazhen_protocol::stream::AttachmentMode;
use bazhen_testkit::fake_anthropic::FakeAnthropic;
use serde_json::json;

use crate::support::{BANNER, Daemon, Res, Size, UP, replay, terminal, wait_within};

/// The size the daemon gives every agent's terminal.
const SIZE: Size = Size {
    cols: 120,
    rows: 40,
};

/// A Claude Code agent, once its TUI is up.
fn launch(daemon: &Daemon, key: &str) -> Res<LaunchAgentResponse> {
    let launched = daemon.launch_agent(key)?;
    daemon.agent_shows(&launched, BANNER)?;
    Ok(launched)
}

/// The agent's activity as the state shows it: its value and detail.
fn activity(
    daemon: &Daemon,
    launched: &LaunchAgentResponse,
) -> Res<Option<(ActivityValue, Option<String>)>> {
    Ok(daemon
        .shown_agent(&launched.agent_id.to_string())?
        .activity
        .map(|a| (a.value, a.detail)))
}

/// The agent's activity's value.
fn activity_value(daemon: &Daemon, launched: &LaunchAgentResponse) -> Res<Option<ActivityValue>> {
    Ok(activity(daemon, launched)?.map(|a| a.0))
}

fn send(daemon: &Daemon, launched: &LaunchAgentResponse, key: &str, body: &str) -> Res<String> {
    let reply = daemon.call(
        "POST",
        &format!("/v1/agents/{}/messages", launched.agent_id),
        Some(&json!({ "idempotencyKey": key, "body": body })),
    )?;
    Ok(reply.json::<SendMessageResponse>()?.message_id.to_string())
}

/// Waits until the message is in `state`.
fn message_becomes(daemon: &Daemon, id: &str, state: MailboxState) -> Res<()> {
    wait_within(&format!("message {id} {state:?}"), UP, || {
        Ok(daemon
            .state()?
            .messages
            .into_iter()
            .any(|m| m.id.as_str() == id && m.state == state))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn reads_agents_unknown_until_a_turn_says_runs_the_one_whose_terminal_outlived_it_and_delivers_its_mail()
 {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeAnthropic::start().unwrap();
    let mut daemon =
        Daemon::start_with(&[("ANTHROPIC_BASE_URL", model.url()), ("DEBUG", "1")]).unwrap();
    let setup = || -> Res<_> {
        let survivor = launch(&daemon, "survivor")?;
        let victim = launch(&daemon, "victim")?;
        let quiet = launch(&daemon, "quiet")?;
        // Started, with no mail: idle, its SessionStart waiter held open across the kill.
        wait_within("the quiet agent idle", UP, || {
            Ok(activity_value(&daemon, &quiet)? == Some(ActivityValue::Idle))
        })?;
        // A message mid-turn when the daemon dies: seen, with the turn that would deliver it
        // still running.
        let held = send(
            &daemon,
            &survivor,
            "held",
            "[[fake:slow:15000]] Hold on to this.",
        )?;
        message_becomes(&daemon, &held, MailboxState::Seen)?;
        Ok((survivor, victim, quiet, held))
    };
    let (survivor, victim, quiet, held) = daemon.explained(setup()).unwrap();
    daemon.crash().unwrap();
    // While the daemon is down, one agent's terminal ends; the other's runs on.
    daemon.end_terminal(&terminal(&victim).unwrap()).unwrap();
    daemon.restart().unwrap();
    // Taken at once, while the held message's slow turn still runs.
    let after_restart = activity(&daemon, &survivor).unwrap();

    let run = || -> Res<_> {
        // The quiet agent's waiter retries each second: time to post its SessionStart again,
        // which must not read it idle.
        thread::sleep(Duration::from_secs(5));
        let quiet_after = activity_value(&daemon, &quiet)?;
        message_becomes(&daemon, &held, MailboxState::Delivered)?;
        wait_within("the survivor idle", UP, || {
            Ok(activity_value(&daemon, &survivor)? == Some(ActivityValue::Idle))
        })?;
        let state = daemon.state()?;
        let of = |launched: &LaunchAgentResponse| {
            state
                .agents
                .iter()
                .find(|a| a.id == launched.agent_id)
                .map(|a| (a.state, a.terminal_id.clone()))
        };
        let agents = (of(&survivor), of(&victim).map(|a| a.0));
        let view = daemon.view(&terminal(&survivor)?, AttachmentMode::Observe)?;
        // A snapshot styles each word apart: its text shows the banner only once rendered.
        view.wait_for("the agent's TUI in a new view", |seen| {
            replay(&seen.output, SIZE)
                .is_ok_and(|shown| shown.lines.iter().any(|l| l.contains(BANNER)))
        })?;
        view.close();
        let redelivered = model
            .requests()
            .concat()
            .contains(&format!("possible re-delivery of {held}"));
        let new = send(&daemon, &survivor, "after-restart", "Still there?")?;
        message_becomes(&daemon, &new, MailboxState::Delivered)?;
        Ok((quiet_after, agents, redelivered))
    };
    let (quiet_after, agents, redelivered) = daemon.explained(run()).unwrap();
    assert_eq!(
        (after_restart, quiet_after, agents, redelivered),
        (
            Some((ActivityValue::Unknown, Some("daemon restarted".to_owned()))),
            Some(ActivityValue::Unknown),
            (
                Some((AgentState::Running, survivor.terminal_id.clone())),
                Some(AgentState::Lost)
            ),
            true
        ),
        "the survivor read unknown at once, the quiet agent still unknown past its waiter's \
         retries, the survivor running on its terminal and the victim lost, and the held \
         message labelled a possible re-delivery"
    );
}
