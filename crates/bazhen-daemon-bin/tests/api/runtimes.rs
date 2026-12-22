//! The runtimes a daemon reports: its terminals run on holders, and nothing names tmux.

use bazhen_protocol::daemon::{HealthResponse, RuntimeReportState};
use bazhen_protocol::shells::{OpenShellRequest, ShellCommandResponse, TerminalState};

use crate::support::{Daemon, wait_until};

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn reports_its_holders_passes_doctor_naming_nothing_of_tmux_and_runs_a_shell_on_a_holder() {
    bazhen_test_signal::require_sandbox().unwrap();
    let daemon = Daemon::start().unwrap();
    let health: HealthResponse = daemon
        .call("GET", "/v1/health", None::<&()>)
        .unwrap()
        .json()
        .unwrap();
    let doctor = daemon.bazhen(&["doctor"]).unwrap();
    let request = OpenShellRequest {
        idempotency_key: "on a holder".to_owned(),
        linked_agent_id: None,
        cwd: Some(daemon.work()),
        theme: None,
        cols: None,
        rows: None,
    };
    let shell: ShellCommandResponse = daemon
        .call("POST", "/v1/shells", Some(&request))
        .unwrap()
        .json()
        .unwrap();
    let runtimes: Vec<_> = health
        .runtimes
        .iter()
        .map(|r| (r.kind.as_str(), r.state))
        .collect();
    assert_eq!(runtimes, [("holder", RuntimeReportState::NotRunning)]);
    assert_eq!(doctor.code, Some(0), "{doctor:?}");
    assert!(
        !doctor.stdout.to_lowercase().contains("tmux"),
        "{}",
        doctor.stdout
    );
    wait_until("the shell to run on a holder", || {
        Ok(daemon.state()?.shells.iter().any(|s| {
            s.id == shell.terminal_id
                && s.state == TerminalState::Running
                && s.attach_command
                    .as_deref()
                    .is_some_and(|c| c.starts_with("bazhen terminals attach"))
        }))
    })
    .unwrap();
}
