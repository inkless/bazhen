//! Shell terminals: the user's shell, opened, watched, closed, and restarted once lost.

use bazhen_protocol::stream::AttachmentMode;
use serde_json::json;

#[cfg(target_os = "linux")]
use crate::support::Size;
use crate::support::{Daemon, Res, View, wait_until};

/// A view driving the shell `terminal`.
fn driving(daemon: &Daemon, terminal: &str) -> Res<View> {
    let view = daemon.view(terminal, AttachmentMode::Interactive)?;
    view.drive()?;
    Ok(view)
}

/// Waits until the shell shows `command` in its foreground, by name, or none: a shell gone from
/// the state shows neither.
fn waits_for_foreground(daemon: &Daemon, terminal: &str, command: Option<&str>) -> Res<()> {
    wait_until(&format!("{command:?} in the foreground"), || {
        Ok(daemon
            .shell_of(terminal)?
            .is_some_and(|shell| shell.foreground.as_ref().map(|f| f.command.as_str()) == command))
    })
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn runs_the_user_s_shell_in_the_directory_asked_for_told_its_terminal_but_no_agent() {
    bazhen_test_signal::require_sandbox().unwrap();
    let daemon = Daemon::start().unwrap();
    let terminal = daemon.open_shell(json!({})).unwrap();
    wait_until("the shell's terminal", || daemon.terminal_open(&terminal)).unwrap();
    let env = daemon.terminal_env(&terminal).unwrap();
    assert_eq!(daemon.terminal_cwd(&terminal).unwrap(), daemon.work());
    assert_eq!(
        [env.get("BAZHEN_TERMINAL_ID"), env.get("BAZHEN_AGENT_ID")],
        [Some(&terminal), None]
    );
    assert_eq!(
        daemon.shell_of(&terminal).unwrap().map(|s| s.state),
        Some(bazhen_protocol::shells::TerminalState::Running)
    );
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn shows_the_directory_an_idle_shell_moved_to_and_when_it_opened() {
    bazhen_test_signal::require_sandbox().unwrap();
    let daemon = Daemon::start().unwrap();
    let terminal = daemon.open_shell(json!({})).unwrap();
    let view = driving(&daemon, &terminal).unwrap();
    let moved = format!("{}/moved-into", daemon.work());
    view.type_text("mkdir moved-into && cd moved-into\r")
        .unwrap();
    wait_until("the shell's new directory", || {
        Ok(daemon
            .shell_of(&terminal)?
            .and_then(|shell| shell.current_cwd)
            .is_some_and(|cwd| cwd == moved))
    })
    .unwrap();
    let shell = daemon.shell_of(&terminal).unwrap().unwrap();
    assert_eq!(
        (
            shell.opened_at.is_some(),
            shell.foreground,
            shell.last_command
        ),
        (true, None, None)
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn refuses_to_close_while_a_program_runs_naming_it_and_ends_it_once_confirmed() {
    bazhen_test_signal::require_sandbox().unwrap();
    let daemon = Daemon::start().unwrap();
    let terminal = daemon.open_shell(json!({})).unwrap();
    let view = driving(&daemon, &terminal).unwrap();
    view.type_text("sleep 300\r").unwrap();
    waits_for_foreground(&daemon, &terminal, Some("sleep")).unwrap();
    let refused = daemon.close_shell(&terminal, json!({})).unwrap();
    let error = refused.error().unwrap();
    assert_eq!(
        (refused.status, serde_json::to_value(error.error).unwrap()),
        (409, json!("busy"))
    );
    assert!(error.message.contains("sleep"), "{}", error.message);
    assert!(daemon.terminal_open(&terminal).unwrap());
    let confirmed = daemon
        .close_shell(&terminal, json!({ "confirmBusy": true }))
        .unwrap();
    assert_eq!(
        (confirmed.status, daemon.terminal_open(&terminal).unwrap()),
        (200, false)
    );
    assert!(daemon.shell_of(&terminal).unwrap().is_none());
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn shows_nothing_in_the_foreground_once_its_program_ends_and_closes_at_its_prompt_unasked() {
    bazhen_test_signal::require_sandbox().unwrap();
    let daemon = Daemon::start().unwrap();
    let terminal = daemon.open_shell(json!({})).unwrap();
    let view = driving(&daemon, &terminal).unwrap();
    view.type_text("sleep 301\r").unwrap();
    waits_for_foreground(&daemon, &terminal, Some("sleep")).unwrap();
    view.type_text("\x03").unwrap();
    waits_for_foreground(&daemon, &terminal, None).unwrap();
    view.type_text("echo ready-$((40+2))\r").unwrap();
    view.wait_for("the shell's answer", |seen| {
        seen.text().contains("ready-42")
    })
    .unwrap();
    let closed = daemon.close_shell(&terminal, json!({})).unwrap();
    assert_eq!(
        (closed.status, daemon.terminal_open(&terminal).unwrap()),
        (200, false)
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn closes_at_once_when_exit_is_typed_in_it() {
    bazhen_test_signal::require_sandbox().unwrap();
    let daemon = Daemon::start().unwrap();
    let terminal = daemon.open_shell(json!({})).unwrap();
    let view = driving(&daemon, &terminal).unwrap();
    view.type_text("exit\r").unwrap();
    wait_until("the shell to go", || {
        Ok(daemon.shell_of(&terminal)?.is_none())
    })
    .unwrap();
    assert!(!daemon.terminal_open(&terminal).unwrap());
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn shows_as_lost_once_its_terminal_ended_while_the_daemon_was_down_and_restarts_where_it_was() {
    bazhen_test_signal::require_sandbox().unwrap();
    let mut daemon = Daemon::start().unwrap();
    let terminal = daemon.open_shell(json!({})).unwrap();
    let view = driving(&daemon, &terminal).unwrap();
    // The read that sees sleep start in the new directory is the one that records it.
    view.type_text("mkdir -p moved && cd moved && sleep 30\r")
        .unwrap();
    waits_for_foreground(&daemon, &terminal, Some("sleep")).unwrap();
    drop(view);
    daemon.crash().unwrap();
    daemon.close_holders().unwrap();
    daemon.restart().unwrap();
    let lost = daemon.shell_of(&terminal).unwrap().map(|s| s.state);
    let restarted = daemon
        .call(
            "POST",
            &format!("/v1/shells/{terminal}/restart"),
            Some(&json!({ "idempotencyKey": "restart", "generation": 0 })),
        )
        .unwrap();
    let replacement = restarted
        .json::<bazhen_protocol::shells::ShellCommandResponse>()
        .unwrap()
        .terminal_id
        .to_string();
    wait_until("the new shell's terminal", || {
        daemon.terminal_open(&replacement)
    })
    .unwrap();
    assert_eq!(lost, Some(bazhen_protocol::shells::TerminalState::Lost));
    assert_eq!(
        daemon.terminal_cwd(&replacement).unwrap(),
        format!("{}/moved", daemon.work())
    );
    // Watching leaves a terminal's size alone, so it is told the one the shell started at.
    let phone = Size { cols: 50, rows: 60 };
    let watching = daemon
        .attached_view(&replacement, AttachmentMode::Observe, phone)
        .unwrap();
    assert_eq!(watching.told_sizes().unwrap(), [(100, 30)]);
    assert!(daemon.shell_of(&terminal).unwrap().is_none());
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn shells_beside_an_agent_close_with_it_except_the_one_kept_which_runs_on_unlinked() {
    bazhen_test_signal::require_sandbox().unwrap();
    let daemon = Daemon::start().unwrap();
    let (agent, _) = daemon.program(&["sleep", "300"]).unwrap();
    let linked = json!({ "cwd": null, "linkedAgentId": agent });
    let closing = daemon.open_shell(linked.clone()).unwrap();
    let kept = daemon.open_shell(linked).unwrap();
    wait_until("the kept shell's terminal", || daemon.terminal_open(&kept)).unwrap();
    let linked_before = daemon.linked_agent_of(&kept).unwrap();
    let closed = daemon
        .call(
            "POST",
            &format!("/v1/agents/{agent}/close"),
            Some(
                &json!({ "idempotencyKey": "close-agent", "generation": 0, "keepShells": [kept] }),
            ),
        )
        .unwrap();
    assert_eq!(linked_before, Some(agent));
    assert_eq!(closed.status, 200, "{}", closed.text());
    assert_eq!(
        [
            daemon.terminal_open(&closing).unwrap(),
            daemon.terminal_open(&kept).unwrap()
        ],
        [false, true]
    );
    assert_eq!(daemon.linked_agent_of(&kept).unwrap(), None);
    assert_eq!(
        daemon.shell_of(&kept).unwrap().map(|s| s.linked_agent_id),
        Some(None)
    );
}
