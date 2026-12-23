//! The terminal budget, `terminals.max_open`: how many terminals may be open at once.

use bazhen_protocol::shells::{
    CloseShellRequest, OpenShellRequest, ShellCommandResponse, TerminalState,
};

use crate::support::{Daemon, Reply, Res, wait_until};

fn budgeted(max: u32) -> Res<Daemon> {
    Daemon::configured(&format!("[terminals]\nmax_open = {max}\n"))
}

/// Asks for a shell in the daemon's work directory: the reply, refused or not.
fn open(daemon: &Daemon, key: &str) -> Res<Reply> {
    let request = OpenShellRequest {
        idempotency_key: key.to_owned(),
        linked_agent_id: None,
        cwd: Some(daemon.work()),
        theme: None,
        cols: None,
        rows: None,
    };
    daemon.call("POST", "/v1/shells", Some(&request))
}

fn opened(daemon: &Daemon, key: &str) -> Res<ShellCommandResponse> {
    open(daemon, key)?.json()
}

fn shell_states(daemon: &Daemon) -> Res<Vec<TerminalState>> {
    Ok(daemon.state()?.shells.iter().map(|s| s.state).collect())
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn refuses_a_shell_past_the_budget_saying_why_until_one_is_closed() {
    bazhen_test_signal::require_sandbox().unwrap();
    let daemon = budgeted(2).unwrap();
    let first = opened(&daemon, "first").unwrap();
    opened(&daemon, "second").unwrap();
    let refused = open(&daemon, "third").unwrap();
    let close = CloseShellRequest {
        idempotency_key: "close".to_owned(),
        generation: 0,
        confirm_busy: Some(true),
        confirmed_program: None,
        force: None,
    };
    let path = format!("/v1/shells/{}/close", first.terminal_id);
    let closed = daemon.call("POST", &path, Some(&close)).unwrap();
    let after = open(&daemon, "after the close").unwrap();
    let why = refused.error().unwrap();
    assert_eq!(
        (
            refused.status,
            serde_json::to_value(why.error).unwrap(),
            why.message.as_str()
        ),
        (
            409,
            serde_json::json!("terminal_limit"),
            "2 terminals are open, the most at once (terminals.max_open = 2): close one you no \
             longer need to open another"
        )
    );
    assert_eq!(
        (closed.status, after.status),
        (200, 200),
        "{}",
        after.text()
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn shows_the_open_count_against_the_budget_in_doctor() {
    bazhen_test_signal::require_sandbox().unwrap();
    let daemon = budgeted(3).unwrap();
    opened(&daemon, "one").unwrap();
    let doctor = daemon.bazhen(&["doctor"]).unwrap();
    assert!(
        doctor
            .stdout
            .contains("terminals: 1 open, at most 3 (terminals.max_open)\n"),
        "{doctor:?}"
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn keeps_terminals_open_above_a_budget_lowered_across_a_restart_and_refuses_new_ones() {
    bazhen_test_signal::require_sandbox().unwrap();
    let mut daemon = Daemon::start().unwrap();
    opened(&daemon, "one").unwrap();
    opened(&daemon, "two").unwrap();
    wait_until("both shells to run", || {
        Ok(shell_states(&daemon)? == [TerminalState::Running; 2])
    })
    .unwrap();
    daemon.crash().unwrap();
    daemon.write_config("[terminals]\nmax_open = 1\n").unwrap();
    daemon.restart().unwrap();
    assert_eq!(shell_states(&daemon).unwrap(), [TerminalState::Running; 2]);
    assert_eq!(open(&daemon, "three").unwrap().status, 409);
    assert!(
        daemon.log().contains(
            "2 terminals are open, above terminals.max_open (1): they keep running, and a new \
             one opens once 2 of them have closed"
        ),
        "{}",
        daemon.log()
    );
}
