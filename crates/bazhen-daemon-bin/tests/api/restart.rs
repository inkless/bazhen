//! Claude Code agents across a kill -9 of the daemon and its start again.

use std::thread;
use std::time::Duration;

use bazhen_protocol::agents::{
    ActivityValue, AgentState, BackgroundCount, BackgroundKind, LaunchAgentResponse,
};
use bazhen_protocol::mail::MailboxState;
use bazhen_protocol::stream::AttachmentMode;
use bazhen_testkit::fake_anthropic::FakeAnthropic;

use crate::support::{BANNER, Daemon, Res, Size, UP, replay, terminal, wait_within};

/// The size the daemon gives every agent's terminal.
const SIZE: Size = Size {
    cols: 120,
    rows: 40,
};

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

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn reads_a_busy_agent_unknown_and_an_idle_one_idle_runs_the_one_whose_terminal_outlived_it_and_delivers_its_mail()
 {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeAnthropic::start().unwrap();
    let mut daemon =
        Daemon::start_with(&[("ANTHROPIC_BASE_URL", model.url()), ("DEBUG", "1")]).unwrap();
    let setup = || -> Res<_> {
        let survivor = daemon.launch_up("survivor")?;
        let victim = daemon.launch_up("victim")?;
        let quiet = daemon.launch_up("quiet")?;
        // Started, with no mail: idle, its SessionStart waiter held open across the kill.
        wait_within("the quiet agent idle", UP, || {
            Ok(activity_value(&daemon, &quiet)? == Some(ActivityValue::Idle))
        })?;
        // A message mid-turn when the daemon dies: seen, with the turn that would deliver it
        // still running.
        let held = daemon.mail(
            &survivor.agent_id.to_string(),
            "held",
            "[[fake:slow:15000]] Hold on to this.",
        )?;
        daemon.message_becomes(&held, MailboxState::Seen, UP)?;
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
        // which must not pass for its own word.
        thread::sleep(Duration::from_secs(5));
        let quiet_id = quiet.agent_id.to_string();
        let subagent = serde_json::json!({
            "session_id": daemon.session_of(&quiet_id)?, "agent_id": "subagent-1",
        });
        // As an idle compaction ends one whose start no hook told of.
        daemon.post_hook(&quiet_id, "SubagentStop", &subagent)?;
        let quiet_after = activity(&daemon, &quiet)?;
        daemon.post_hook(&quiet_id, "SubagentStart", &subagent)?;
        daemon.post_hook(&quiet_id, "SubagentStop", &subagent)?;
        let waited = daemon.as_agent(
            &survivor.agent_id.to_string(),
            &["agents", "wait", &quiet_id, "idle", "--timeout", "5"],
        )?;
        let quiet_waited = waited
            .out()
            .contains("is idle, as it was when the daemon restarted");
        daemon.message_becomes(&held, MailboxState::Delivered, UP)?;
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
        let new = daemon.mail(
            &survivor.agent_id.to_string(),
            "after-restart",
            "Still there?",
        )?;
        daemon.message_becomes(&new, MailboxState::Delivered, UP)?;
        Ok((quiet_after, quiet_waited, agents, redelivered))
    };
    let (quiet_after, quiet_waited, agents, redelivered) = daemon.explained(run()).unwrap();
    assert_eq!(
        (
            after_restart,
            quiet_after,
            quiet_waited,
            agents,
            redelivered
        ),
        (
            Some((ActivityValue::Unknown, Some("daemon restarted".to_owned()))),
            Some((ActivityValue::Idle, Some("daemon restarted".to_owned()))),
            true,
            (
                Some((AgentState::Running, survivor.terminal_id.clone())),
                Some(AgentState::Lost)
            ),
            true
        ),
        "the survivor read unknown at once, the quiet agent idle by the daemon's own mark past \
         its waiter's retries and its subagents' ends, a wait for it to be idle met, the \
         survivor running on its terminal and the victim lost, and the held message labelled a \
         possible re-delivery"
    );
}

/// A shell Claude Code runs without asking, which never ends by itself.
const LEFT_RUNNING: &str = "tail -f /dev/null";

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn says_an_idle_agent_left_a_shell_running_and_again_once_the_daemon_has_restarted_under_it() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeAnthropic::start().unwrap();
    let mut daemon =
        Daemon::start_with(&[("ANTHROPIC_BASE_URL", model.url()), ("DEBUG", "1")]).unwrap();
    let left = |daemon: &Daemon, agent: &str| -> Res<Option<BackgroundCount>> {
        Ok(daemon.shown_agent(agent)?.background)
    };
    let shell = BackgroundCount {
        running: 1,
        kind: Some(BackgroundKind::Shell),
        jobs: 0,
        next_job_at: None,
    };
    let setup = || -> Res<_> {
        let agent = daemon.launch_up("leaves")?.agent_id.to_string();
        daemon.mail(
            &agent,
            "leave",
            &format!("[[fake:background:{LEFT_RUNNING}]]"),
        )?;
        wait_within("the ask to run it", UP, || {
            Ok(daemon.open_naming(LEFT_RUNNING)?.len() == 1)
        })?;
        for item in daemon.open_naming(LEFT_RUNNING)? {
            daemon.answer(&item, "allow-leave", "allow")?;
        }
        wait_within("the shell left running", UP, || {
            Ok(left(&daemon, &agent)?.as_ref() == Some(&shell))
        })?;
        daemon.doing_becomes(&agent, ActivityValue::Idle, UP)?;
        let listed = daemon.as_agent(&agent, &["agents"])?.out();
        Ok((agent, listed))
    };
    let (agent, listed) = daemon.explained(setup()).unwrap();
    assert!(listed.contains(", 1 shell running"), "{listed}");
    daemon.crash().unwrap();
    daemon.restart().unwrap();
    // Its waiter, which outlives the daemon, asks the new one again, with the same list.
    let again = wait_within("the shell again", UP, || {
        Ok(left(&daemon, &agent)?.as_ref() == Some(&shell))
    });
    daemon.explained(again).unwrap();
}
