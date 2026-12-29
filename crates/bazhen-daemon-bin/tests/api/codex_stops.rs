//! What a Codex agent runs once its own program has ended: its turn and its commands run in Codex's
//! app-server, which outlives that program.

use std::fs;
use std::thread;
use std::time::Duration;

use bazhen_holder_proto::body::Signal;
use bazhen_protocol::agents::{
    ActivityValue, AgentState, BackgroundCount, BackgroundKind, LaunchAgentResponse,
};
use bazhen_testkit::fake_responses::FakeResponses;
use serde_json::json;

use crate::support::{Daemon, Res, SETTLE, UP, command_lines, wait_within};

/// A command that writes a line to `ticks-<its argument>` five times a second for two minutes.
const TICKS: &str =
    "i=0; while [ $i -lt 600 ]; do echo x >> ticks-$1; sleep 0.2; i=$((i+1)); done\n";

/// Long enough for a command still running to write several lines more.
const WATCHED: Duration = Duration::from_secs(2);

/// How long a process may take to end once Codex has answered that it ended it: it answers first,
/// and the process may write a last line meanwhile.
const ENDING: Duration = Duration::from_secs(1);

/// How long a new turn's command may take to write on a server that is up. Short, so the test of it
/// fails within the few times its usual run that falsify gives it under a break.
const AGAIN: Duration = Duration::from_secs(10);

fn ticking_on(model: &FakeResponses) -> Res<Daemon> {
    let daemon = Daemon::codex_on(model, "")?;
    fs::write(daemon.in_work("ticks.sh"), TICKS)?;
    Ok(daemon)
}

fn ticks(daemon: &Daemon, key: &str) -> usize {
    fs::read_to_string(daemon.in_work(&format!("ticks-{key}"))).map_or(0, |all| all.lines().count())
}

/// Whether the command of `key` writes on.
fn goes_on(daemon: &Daemon, key: &str) -> bool {
    let before = ticks(daemon, key);
    thread::sleep(WATCHED);
    ticks(daemon, key) > before
}

/// Whether a process of the command of `key` is left.
fn runs(key: &str) -> Res<bool> {
    let command = ["sh", "ticks.sh", key];
    Ok(command_lines()?
        .iter()
        .any(|line| line.split_whitespace().eq(command)))
}

fn gone(key: &str, within: Duration) -> bool {
    wait_within("its process gone", within, || Ok(!runs(key)?)).is_ok()
}

/// Has the agent run the command of `key` as `how` marks it, until it writes.
fn runs_ticks(
    daemon: &Daemon,
    launched: &LaunchAgentResponse,
    (how, key): (&str, &str),
    within: Duration,
) -> Res<()> {
    daemon.prompt(launched, &format!("[[fake:{how}:sh ticks.sh {key}]]"))?;
    wait_within(&format!("{key} to write"), within, || {
        Ok(ticks(daemon, key) > 1 && runs(key)?)
    })
}

fn ticking(daemon: &Daemon, how: &str, key: &str) -> Res<LaunchAgentResponse> {
    let launched = daemon.launch_codex_in(key, "auto")?;
    runs_ticks(daemon, &launched, (how, key), UP)?;
    Ok(launched)
}

fn close(daemon: &Daemon, agent: &str) -> Res<()> {
    let generation = daemon.shown_agent(agent)?.generation.unwrap_or_default();
    let key = format!("close {agent}");
    match daemon.agent_verb(agent, "close", &key, json!({ "generation": generation }))? {
        200 => Ok(()),
        status => Err(format!("closing {agent} answered {status}").into()),
    }
}

/// Whether Codex ended everything it was asked to, a turn by no id among it.
fn all_ended(daemon: &Daemon) -> bool {
    !daemon.log().contains("may still go on")
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_codex_agent_shown_closed_has_nothing_running_its_subagents_command_included() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeResponses::start().unwrap();
    let daemon = ticking_on(&model).unwrap();
    let run = || -> Res<_> {
        let mut seen = Vec::new();
        for how in ["sandboxed", "subagent"] {
            let launched = ticking(&daemon, how, how)?;
            close(&daemon, launched.agent_id.as_str())?;
            let gone = gone(how, ENDING);
            let written = ticks(&daemon, how);
            thread::sleep(WATCHED);
            seen.push((how, gone, ticks(&daemon, how) > written));
        }
        Ok((seen, all_ended(&daemon)))
    };
    let result = run();
    let seen = daemon.explained(result).unwrap();
    assert_eq!(
        seen,
        (
            vec![("sandboxed", true, false), ("subagent", true, false)],
            true
        )
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_codex_agents_command_goes_on_through_a_restart_of_the_daemon_and_stops_once_it_is_terminated()
{
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeResponses::start().unwrap();
    let mut daemon = ticking_on(&model).unwrap();
    let run = |daemon: &mut Daemon| -> Res<_> {
        let launched = ticking(daemon, "sandboxed", "kept")?;
        let agent = launched.agent_id.as_str();
        daemon.crash()?;
        daemon.restart()?;
        daemon.agent_running(agent)?;
        let kept = goes_on(daemon, "kept");
        daemon.signal_agent(agent, Signal::Sigterm)?;
        daemon.agent_becomes(agent, AgentState::Exited)?;
        let gone = gone("kept", SETTLE);
        Ok((kept, gone, goes_on(daemon, "kept"), all_ended(daemon)))
    };
    let result = run(&mut daemon);
    assert_eq!(daemon.explained(result).unwrap(), (true, true, false, true));
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_codex_agent_respawned_as_soon_as_it_was_terminated_keeps_its_new_turn() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeResponses::start().unwrap();
    let daemon = ticking_on(&model).unwrap();
    let run = || -> Res<_> {
        let launched = ticking(&daemon, "sandboxed", "old")?;
        let agent = launched.agent_id.as_str();
        daemon.signal_agent(agent, Signal::Sigterm)?;
        daemon.agent_becomes(agent, AgentState::Exited)?;
        let ran = daemon.bazhen(&["agents", "respawn", agent])?;
        daemon.agent_running(agent)?;
        let began = runs_ticks(&daemon, &launched, ("sandboxed", "new"), AGAIN).is_ok();
        // A stop of the old turn that came late would end this one meanwhile.
        thread::sleep(WATCHED);
        Ok((ran.code, began, goes_on(&daemon, "new")))
    };
    let result = run();
    assert_eq!(daemon.explained(result).unwrap(), (Some(0), true, true));
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_codex_agent_at_work_is_restarted_only_once_confirmed_which_stops_its_command() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeResponses::start().unwrap();
    let daemon = ticking_on(&model).unwrap();
    let run = || -> Res<_> {
        let launched = ticking(&daemon, "sandboxed", "old")?;
        let agent = launched.agent_id.as_str();
        let refused = daemon.bazhen(&["agents", "restart", agent])?;
        let kept = goes_on(&daemon, "old");
        let confirmed = daemon.bazhen(&["agents", "restart", agent, "--confirm-busy"])?;
        daemon.agent_running(agent)?;
        let gone = gone("old", SETTLE);
        let began = runs_ticks(&daemon, &launched, ("sandboxed", "new"), AGAIN).is_ok();
        // A stop of the old turn that came late would end this one meanwhile.
        thread::sleep(WATCHED);
        let new = began && goes_on(&daemon, "new");
        Ok(((refused.code, kept), (confirmed.code, gone, new)))
    };
    let result = run();
    assert_eq!(
        daemon.explained(result).unwrap(),
        ((Some(1), true), (Some(0), true, true))
    );
}

/// A command that ends once the file `over` is there.
const UNTIL_OVER: &str = "while [ ! -e over ]; do sleep 0.2; done\n";

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn says_an_idle_codex_agent_left_a_shell_running_after_a_restart_too_and_nothing_once_it_ended() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeResponses::start().unwrap();
    let mut daemon = Daemon::codex_on(&model, "").unwrap();
    let shell = BackgroundCount {
        running: 1,
        kind: Some(BackgroundKind::Shell),
        jobs: 0,
        next_job_at: None,
    };
    let run = |daemon: &mut Daemon| -> Res<()> {
        fs::write(daemon.in_work("until-over.sh"), UNTIL_OVER)?;
        let launched = daemon.launch_codex_in("leaves", "auto")?;
        let agent = launched.agent_id.as_str();
        let becomes = |daemon: &Daemon, what: &str, left: Option<&BackgroundCount>| {
            wait_within(what, UP, || {
                Ok(daemon.shown_agent(agent)?.background.as_ref() == left)
            })
        };
        daemon.prompt(&launched, "[[fake:sandboxed:sh until-over.sh]]")?;
        becomes(daemon, "the shell left running", Some(&shell))?;
        daemon.doing_becomes(agent, ActivityValue::Idle, UP)?;
        daemon.crash()?;
        daemon.restart()?;
        becomes(daemon, "the shell again", Some(&shell))?;
        fs::write(daemon.in_work("over"), "")?;
        becomes(daemon, "nothing once it ended", None)
    };
    let result = run(&mut daemon);
    daemon.explained(result).unwrap();
}
