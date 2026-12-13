//! Claude Code agents on holders the daemon finds again: a process the holder ran in the agent's
//! place, and terminals on several holders after a crash, one of which then ends.

use std::collections::BTreeMap;

use bazhen_protocol::agents::{AgentState, LaunchAgentResponse};
use bazhen_protocol::stream::AttachmentMode;
use bazhen_testkit::fake_anthropic::FakeAnthropic;
use serde_json::json;

use crate::support::{BOUND, Daemon, Res, UP, terminal, wait_within};

/// A daemon whose Claude Code agents take turns from `model`.
fn daemon(model: &FakeAnthropic) -> Res<Daemon> {
    Daemon::start_with(&[("ANTHROPIC_BASE_URL", model.url())])
}

/// Launches an agent and waits until it runs.
fn running(daemon: &Daemon, key: &str) -> Res<LaunchAgentResponse> {
    let launched = daemon.launch_up(key)?;
    daemon.agent_running(launched.agent_id.as_str())?;
    Ok(launched)
}

/// Waits until the agent is `state` at `generation`, as a client is shown it.
fn becomes(daemon: &Daemon, agent: &str, state: AgentState, generation: u64) -> Res<()> {
    wait_within(&format!("{agent} {state:?} at {generation}"), UP, || {
        let shown = daemon.shown_agent(agent)?;
        Ok(shown.state == state && shown.generation == Some(generation))
    })
}

/// Has the agent's holder kill it and run a `sleep` in its place: the new generation.
fn replaced(daemon: &Daemon, launched: &LaunchAgentResponse) -> Res<u64> {
    daemon.replace_process(&terminal(launched)?, &["sleep", "600"])
}

/// Each terminal's state and what it runs on, as a client is shown them: a holder, or none.
fn terminals(daemon: &Daemon) -> Res<BTreeMap<String, (String, &'static str)>> {
    let on = |attach: Option<&str>| match attach {
        Some(c) if c.starts_with("bazhen terminals attach") => "holder",
        Some(_) => "other",
        None => "none",
    };
    let state = daemon.state()?;
    let mut shown = BTreeMap::new();
    for a in &state.agents {
        let terminal = a
            .terminal_id
            .as_ref()
            .ok_or_else(|| format!("{} has no terminal", a.id))?;
        let on = on(a.attach_command.as_deref());
        shown.insert(terminal.to_string(), (format!("{:?}", a.state), on));
    }
    for s in &state.shells {
        let on = on(s.attach_command.as_deref());
        shown.insert(s.id.to_string(), (format!("{:?}", s.state), on));
    }
    Ok(shown)
}

/// Waits until the shell has run what it is typed, within `BOUND`.
fn answers(daemon: &Daemon, shell: &str, key: &str) -> Res<()> {
    let view = daemon.view(shell, AttachmentMode::Interactive)?;
    view.drive()?;
    view.type_text(&format!("echo {key}-$((6*7))\r"))?;
    let answered = wait_within(&format!("{shell} to answer {key}"), BOUND, || {
        Ok(daemon.screen(shell)?.contains(&format!("{key}-42")))
    });
    view.close();
    answered
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn takes_a_process_its_holder_ran_while_the_daemon_was_down_as_the_agents_signals_and_respawns() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeAnthropic::start().unwrap();
    let mut daemon = daemon(&model).unwrap();
    let before = |daemon: &Daemon| -> Res<_> {
        let launched = running(daemon, "replaced")?;
        let agent = launched.agent_id.to_string();
        // A turn on disk, so its session can be resumed once the new process exits.
        daemon.prompt(&launched, "Remember the word kestrel.")?;
        wait_within("the turn in its transcript", UP, || {
            Ok(daemon.transcript(&agent)?.contains(r#""type":"assistant""#))
        })?;
        Ok(launched)
    };
    let launched = daemon.explained(before(&daemon)).unwrap();
    let agent = launched.agent_id.to_string();
    daemon.crash().unwrap();
    let generation = replaced(&daemon, &launched).unwrap();
    daemon.restart().unwrap();
    let after = || -> Res<_> {
        // Its own, waiting on its harness to say it is up, which a `sleep` never does.
        becomes(&daemon, &agent, AgentState::Starting, 1)?;
        let signalled = daemon.agent_verb(
            &agent,
            "signal",
            "signal",
            json!({ "generation": 1, "signal": "SIGTERM" }),
        )?;
        becomes(&daemon, &agent, AgentState::Exited, 1)?;
        let respawned =
            daemon.agent_verb(&agent, "respawn", "respawn", json!({ "generation": 1 }))?;
        wait_within("the respawn's generation", UP, || {
            Ok(daemon.shown_agent(&agent)?.generation == Some(2))
        })?;
        Ok((signalled, respawned))
    };
    assert_eq!(
        (generation, daemon.explained(after()).unwrap()),
        (1, (200, 200)),
        "the holder's new process, signalled and respawned past"
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn takes_a_process_its_holder_runs_while_the_daemon_runs_as_the_agents_and_signals_it() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeAnthropic::start().unwrap();
    let daemon = daemon(&model).unwrap();
    let run = || -> Res<_> {
        let launched = running(&daemon, "replaced-live")?;
        let agent = launched.agent_id.to_string();
        let generation = replaced(&daemon, &launched)?;
        // Taken without waiting for the process to exit.
        becomes(&daemon, &agent, AgentState::Starting, 1)?;
        let signalled = daemon.agent_verb(
            &agent,
            "signal",
            "signal",
            json!({ "generation": 1, "signal": "SIGTERM" }),
        )?;
        becomes(&daemon, &agent, AgentState::Exited, 1)?;
        Ok((generation, signalled))
    };
    assert_eq!(daemon.explained(run()).unwrap(), (1, 200));
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn finds_each_terminal_on_its_holder_after_a_crash_and_calls_only_an_ended_ones_agent_lost() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeAnthropic::start().unwrap();
    let mut daemon = daemon(&model).unwrap();
    let shell = daemon.open_shell(json!({})).unwrap();
    let launched = daemon.explained(running(&daemon, "agent")).unwrap();
    let agent = terminal(&launched).unwrap();
    daemon.crash().unwrap();
    daemon.restart().unwrap();
    let run = || -> Res<_> {
        let found = (
            terminals(&daemon)?,
            daemon.holder_sockets()?,
            daemon.holder_at(&shell).exists() && daemon.holder_at(&agent).exists(),
        );
        answers(&daemon, &shell, "after-crash")?;
        daemon.end_terminal(&agent)?;
        wait_within("the ended agent lost", UP, || {
            Ok(terminals(&daemon)?.get(&agent).map(|t| t.0.as_str()) == Some("Lost"))
        })?;
        let ended = terminals(&daemon)?;
        answers(&daemon, &shell, "after-end")?;
        Ok((found, ended))
    };
    let on = |state: &str, runtime| (state.to_owned(), runtime);
    assert_eq!(
        daemon.explained(run()).unwrap(),
        (
            (
                BTreeMap::from([
                    (shell.clone(), on("Running", "holder")),
                    (agent.clone(), on("Running", "holder")),
                ]),
                2,
                true
            ),
            BTreeMap::from([
                (shell.clone(), on("Running", "holder")),
                (agent.clone(), on("Lost", "none")),
            ]),
        ),
        "both on their holders after the crash, then only the ended one's agent lost, the shell \
         still answering"
    );
}
