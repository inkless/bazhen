//! The daemon as a process: one to a home, and stopping one that isn't running succeeds.

use bazhen_test_signal::Signal;

use crate::support::Daemon;

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn exits_already_running_when_a_second_starts_on_its_home_and_leaves_the_first_answering() {
    bazhen_test_signal::require_sandbox().unwrap();
    let daemon = Daemon::start().unwrap();
    let second = daemon.start_another().unwrap();
    assert_eq!(second.code, Some(1), "{second:?}");
    assert!(
        format!("{}{}", second.stdout, second.stderr).contains("already running"),
        "{second:?}"
    );
    assert_eq!(
        daemon
            .call("GET", "/v1/health", None::<&()>)
            .unwrap()
            .status,
        200
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn starts_on_another_port_when_another_daemon_holds_the_one_it_was_given() {
    bazhen_test_signal::require_sandbox().unwrap();
    let holder = Daemon::start().unwrap();
    let daemon = Daemon::start_on_port_of(&holder).unwrap();
    assert_ne!(daemon.url(), holder.url());
    for daemon in [&holder, &daemon] {
        let health = daemon.call("GET", "/v1/health", None::<&()>).unwrap();
        assert_eq!(health.status, 200, "{}", health.text());
        let health = daemon
            .browser("GET", "/v1/health", &[], None::<&()>)
            .unwrap();
        assert!(matches!(health.status, 200 | 401), "{}", health.text());
    }
}

#[test]
#[cfg(target_os = "linux")]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn serves_with_one_of_two_daemons_started_at_once_on_a_home_the_other_exiting_running_or_held() {
    bazhen_test_signal::require_sandbox().unwrap();
    let (serving, mut exited) = Daemon::start_two_at_once().unwrap();
    let code = exited.ended().unwrap();
    let log = exited.log();
    let said = match code {
        Some(1) => "already running",
        Some(75) => "another daemon holds",
        _ => panic!("the other daemon exited {code:?}: {log}"),
    };
    assert!(log.contains(said), "exited {code:?}: {log}");
    assert_eq!(
        serving
            .call("GET", "/v1/health", None::<&()>)
            .unwrap()
            .status,
        200
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn says_it_is_not_running_and_succeeds_when_stopped_with_no_daemon_whether_one_ran_or_not() {
    bazhen_test_signal::require_sandbox().unwrap();
    let never = Daemon::unstarted().unwrap();
    let mut ended = Daemon::start().unwrap();
    ended.signal(Signal::TERM).unwrap();
    ended.ended().unwrap();
    for daemon in [&never, &ended] {
        let stopped = daemon.bazhen(&["stop"]).unwrap();
        assert_eq!(
            (stopped.code, stopped.stdout.as_str()),
            (Some(0), "bazhen is not running\n"),
            "{stopped:?}"
        );
    }
}
