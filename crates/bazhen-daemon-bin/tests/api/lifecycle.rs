//! An agent's lifecycle after launch: its process ending, and its close, respawn and signal.

use bazhen_holder_proto::body::Signal;
use bazhen_protocol::agents::{AgentCommandResponse, AgentState, ExitStatus};
use serde_json::json;

use crate::support::{Daemon, Reply, Res, wait_until};

/// Waits until the daemon shows `agent` in `state`.
fn becomes(daemon: &Daemon, agent: &str, state: AgentState) -> Res<()> {
    wait_until(&format!("{agent} {state:?}"), || {
        Ok(daemon.agent(agent)?.is_some_and(|a| a.state == state))
    })
    .map_err(|e| {
        let screen = daemon
            .agent(agent)
            .ok()
            .flatten()
            .and_then(|a| a.terminal_id)
            .map_or_else(
                || Ok("(no terminal)".to_owned()),
                |terminal| daemon.screen(&terminal.to_string()),
            )
            .unwrap_or_else(|e| format!("({e})"));
        let log = daemon.log();
        let tail: Vec<&str> = log.lines().rev().take(40).collect();
        let tail: Vec<&str> = tail.into_iter().rev().collect();
        format!(
            "{e}; its screen showed:\n{screen}\nthe daemon's log ended:\n{}",
            tail.join("\n")
        )
        .into()
    })
}

/// Posts the agent command `name` to `agent`, at `generation`, with `body`'s fields.
fn command(
    daemon: &Daemon,
    agent: &str,
    name: &str,
    key: &str,
    generation: u64,
    body: serde_json::Value,
) -> Res<Reply> {
    let mut request = json!({ "idempotencyKey": key, "generation": generation });
    if let (Some(request), serde_json::Value::Object(body)) = (request.as_object_mut(), body) {
        request.extend(body);
    }
    daemon.call(
        "POST",
        &format!("/v1/agents/{agent}/{name}"),
        Some(&request),
    )
}

/// An agent whose process the daemon has seen killed, on a session it can resume.
fn exited_agent(daemon: &Daemon) -> Res<String> {
    let (agent, _) = daemon.program(&["sleep", "300"])?;
    daemon.give_transcript(&agent)?;
    daemon.signal_agent(&agent, Signal::Sigkill)?;
    becomes(daemon, &agent, AgentState::Exited)?;
    Ok(agent)
}

/// How an agent killed by SIGKILL ended, as the daemon shows it: by the signal, or unknown when
/// its holder saw the exit before it could tell.
fn killed(exit: Option<&ExitStatus>) -> bool {
    matches!(
        exit,
        Some(ExitStatus::Signalled { signal }) if signal == "SIGKILL"
    ) || matches!(exit, Some(ExitStatus::Unknown))
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn shows_an_agent_whose_process_was_killed_from_outside_as_exited_with_how_it_ended() {
    bazhen_test_signal::require_sandbox().unwrap();
    let daemon = Daemon::start().unwrap();
    let (agent, _) = daemon.program(&["sleep", "300"]).unwrap();
    daemon.signal_agent(&agent, Signal::Sigkill).unwrap();
    becomes(&daemon, &agent, AgentState::Exited).unwrap();
    let exit = daemon.agent(&agent).unwrap().and_then(|a| a.exit);
    assert!(killed(exit.as_ref()), "{exit:?}");
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn closes_an_agent_ending_its_terminal_and_answers_a_repeat_the_same_way() {
    bazhen_test_signal::require_sandbox().unwrap();
    let daemon = Daemon::start().unwrap();
    let (agent, terminal) = daemon.program(&["sleep", "300"]).unwrap();
    let first = command(&daemon, &agent, "close", "close-once", 0, json!({})).unwrap();
    let again = command(&daemon, &agent, "close", "close-once", 0, json!({})).unwrap();
    let events = first
        .json::<AgentCommandResponse>()
        .unwrap()
        .event_ids
        .len();
    assert_eq!((first.status, events), (200, 2), "{}", first.text());
    assert_eq!(again.text(), first.text());
    assert_eq!(
        (
            daemon.agent(&agent).unwrap().map(|a| a.state),
            daemon.terminal_open(&terminal).unwrap(),
        ),
        (Some(AgentState::Closed), false)
    );
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn respawns_an_exited_agent_under_the_same_id_at_the_next_generation_on_its_session() {
    bazhen_test_signal::require_sandbox().unwrap();
    let daemon = Daemon::start().unwrap();
    let (agent, _) = daemon.program(&["sleep", "300"]).unwrap();
    let before = daemon.agent_pid(&agent).unwrap();
    let session = daemon.agent(&agent).unwrap().and_then(|a| a.external_ref);
    daemon.give_transcript(&agent).unwrap();
    daemon.signal_agent(&agent, Signal::Sigkill).unwrap();
    becomes(&daemon, &agent, AgentState::Exited).unwrap();
    let respawned = daemon.respawn_as(&agent, 0, &["sleep", "300"]).unwrap();
    let events = respawned
        .json::<AgentCommandResponse>()
        .unwrap()
        .event_ids
        .len();
    let shown = daemon.agent(&agent).unwrap().unwrap();
    let after = daemon.agent_pid(&agent).unwrap();
    assert_eq!(
        (
            events,
            shown.generation,
            shown.external_ref,
            after != before
        ),
        (2, Some(1), session, true)
    );
    assert!(
        std::path::Path::new(&format!("/proc/{after}")).exists(),
        "the respawned process {after} has gone"
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn names_the_program_a_respawn_failed_for_want_of_and_respawns_once_the_env_is_refreshed() {
    bazhen_test_signal::require_sandbox().unwrap();
    let daemon = Daemon::start().unwrap();
    let agent = exited_agent(&daemon).unwrap();
    daemon.login_env(&[("PATH", "/usr/bin:/bin")]).unwrap();
    let refreshed = daemon.bazhen(&["env", "refresh"]).unwrap();
    assert_eq!(refreshed.code, Some(0), "{}", refreshed.out());
    let refused = command(&daemon, &agent, "respawn", "without", 0, json!({})).unwrap();
    let said = refused.error().unwrap().message;
    assert!(
        said.contains("Bazhen can't find Claude Code: "),
        "{} {said}",
        refused.status
    );
    // Claude Code has no server of its own for the daemon to start, so a refresh is enough for it.
    daemon.login_env(&[]).unwrap();
    daemon.bazhen(&["env", "refresh"]).unwrap();
    let respawned = daemon.respawn_as(&agent, 0, &["sleep", "300"]).unwrap();
    assert_eq!(respawned.status, 200, "{}", respawned.text());
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn signals_a_running_agent_s_own_process_through_the_daemon_which_then_shows_exited() {
    bazhen_test_signal::require_sandbox().unwrap();
    let daemon = Daemon::start().unwrap();
    let (agent, _) = daemon.running_program(&["sleep", "300"]).unwrap();
    becomes(&daemon, &agent, AgentState::Running).unwrap();
    let sent = command(
        &daemon,
        &agent,
        "signal",
        "signal",
        0,
        json!({ "signal": "SIGKILL" }),
    )
    .unwrap();
    assert_eq!(sent.status, 200, "{}", sent.text());
    becomes(&daemon, &agent, AgentState::Exited).unwrap();
    let exit = daemon.agent(&agent).unwrap().and_then(|a| a.exit);
    assert!(killed(exit.as_ref()), "{exit:?}");
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn refuses_what_an_agent_s_state_or_generation_rules_out_and_leaves_it_as_it_was() {
    bazhen_test_signal::require_sandbox().unwrap();
    let daemon = Daemon::start().unwrap();
    let (running, _) = daemon.running_program(&["sleep", "300"]).unwrap();
    becomes(&daemon, &running, AgentState::Running).unwrap();
    // Sent first, so a signal wrongly let through has had the seconds the setups below take to
    // end the agent before its state is read.
    let stale_signal = command(
        &daemon,
        &running,
        "signal",
        "signal-stale",
        3,
        json!({ "signal": "SIGKILL" }),
    )
    .unwrap()
    .status;
    let moved_on = exited_agent(&daemon).unwrap();
    let exited = exited_agent(&daemon).unwrap();
    let vanished = exited_agent(&daemon).unwrap();
    // Respawned to generation 1, which runs `claude` with nothing queued, so it may exit at
    // once: what matters is that generation 0 no longer names it. It comes after the setups,
    // each of which queues a program for its launch, which this one, started late, could take.
    let respawned = command(&daemon, &moved_on, "respawn", "moved-on", 0, json!({})).unwrap();
    assert_eq!(respawned.status, 200, "{}", respawned.text());
    let terminal = daemon
        .agent(&vanished)
        .unwrap()
        .unwrap()
        .terminal_id
        .unwrap();
    daemon.end_terminal(&terminal.to_string()).unwrap();
    let refusal = |agent: &str, name: &str, generation: u64, body| {
        let key = format!("{name}-{agent}-{generation}");
        let reply = command(&daemon, agent, name, &key, generation, body).unwrap();
        let code = reply.error().ok().and_then(|e| {
            serde_json::to_value(e.error)
                .ok()?
                .as_str()
                .map(str::to_owned)
        });
        (reply.status, code)
    };
    let stale_generation = Some("stale_generation");
    // Where the code isn't given, only the status is held to.
    let cases = [
        (
            "respawning a running agent",
            refusal(&running, "respawn", 0, json!({})),
            None,
        ),
        (
            "respawning at a stale generation",
            refusal(&exited, "respawn", 4, json!({})),
            stale_generation,
        ),
        (
            "closing at a generation respawned past",
            refusal(&moved_on, "close", 0, json!({})),
            stale_generation,
        ),
        (
            "signalling at a stale generation",
            (stale_signal, None),
            None,
        ),
        (
            "respawning one whose terminal vanished",
            refusal(&vanished, "respawn", 0, json!({})),
            None,
        ),
    ];
    let got: Vec<_> = cases
        .iter()
        .map(|(what, (status, code), want)| (*what, *status, want.and(code.as_deref())))
        .collect();
    let want: Vec<_> = cases
        .iter()
        .map(|(what, _, code)| (*what, 409, *code))
        .collect();
    assert_eq!(got, want);
    let state = |agent: &str| daemon.agent(agent).unwrap().map(|a| a.state);
    assert_ne!(state(&moved_on), Some(AgentState::Closed));
    assert_eq!(
        (state(&running), state(&vanished)),
        (Some(AgentState::Running), Some(AgentState::Exited))
    );
    let closed = command(&daemon, &vanished, "close", "close-vanished", 0, json!({})).unwrap();
    assert_eq!(closed.status, 200, "{}", closed.text());
}
