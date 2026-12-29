//! The daemon as a process: one to a home and to a data folder, and stopping one that isn't running succeeds.

use std::fs::DirBuilder;
use std::os::unix::fs::DirBuilderExt as _;
use std::process::Command;

use bazhen_test_signal::Signal;

use crate::support::{BOUND, Daemon, Res, ran, wait_until};

/// The names of what is in the data folder of `daemon`, placed by the XDG variables, sorted.
fn in_data(daemon: &Daemon) -> Res<Vec<String>> {
    let mut names = Vec::new();
    for entry in std::fs::read_dir(daemon.home.join("share/bazhen"))? {
        names.push(entry?.file_name().to_string_lossy().into_owned());
    }
    names.sort();
    Ok(names)
}

/// What `daemon`, placed by the XDG variables and started by `bazhen start`, has logged: a stop that
/// fails says there what it waited for.
fn logged(daemon: &Daemon) -> String {
    let log = daemon.home.join(".local/state/bazhen/daemon.log");
    std::fs::read_to_string(&log).unwrap_or_else(|err| format!("{}: {err}", log.display()))
}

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
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn refuses_a_data_folder_a_bazhen_on_another_socket_uses_and_prints_the_command_that_stops_it() {
    bazhen_test_signal::require_sandbox().unwrap();
    let mut first = Daemon::by_cli_on_xdg(None).unwrap();
    let mut second = Daemon::by_cli_on_xdg(Some(&first)).unwrap();
    let started = first.cli_start(&[]).unwrap();
    assert_eq!(started.code, Some(0), "{started:?}");
    let before = in_data(&first).unwrap();

    let refused = second.cli_start(&[]).unwrap();
    let data = first.home.join("share/bazhen");
    let says = format!(
        "\nbazhen won't start: another Bazhen uses the data folder {}. ",
        data.display()
    );
    assert_eq!(refused.code, Some(1), "{refused:?}");
    assert!(refused.stderr.contains(&says), "{refused:?}");
    assert_eq!(in_data(&first).unwrap(), before);

    let (_, command) = refused.stderr.split_once("To stop it: ").unwrap();
    assert!(command.contains("/run time/"), "{command}");
    let mut typed = Command::new("/bin/sh");
    typed
        .args(["-c", command])
        .env_clear()
        .env("PATH", second.home.join("cli"))
        .env("HOME", &second.home);
    let stopped = ran(&mut typed, BOUND, command).unwrap();
    assert_eq!(
        (stopped.code, stopped.stdout.as_str()),
        (Some(0), "bazhen stopped; agents keep running\n"),
        "{stopped:?}\n{}",
        logged(&first)
    );
    let log = logged(&first);
    assert!(
        log.contains("\nbazhen: stopping: closing its store\n"),
        "{log}"
    );

    // Each start comes at once after a stop: on the other socket, on the same one, and back.
    for (stop, restarted) in [(false, true), (true, true), (true, false)] {
        if stop {
            let stopped = second.bazhen(&["stop"]).unwrap();
            assert_eq!(stopped.code, Some(0), "{stopped:?}\n{}", logged(&second));
        }
        let daemon = if restarted { &mut second } else { &mut first };
        let started = daemon.cli_start(&[]).unwrap();
        assert_eq!(started.code, Some(0), "{started:?}");
    }
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn finds_the_shells_of_a_daemon_whose_socket_was_removed_once_that_is_ended_as_the_refusal_says() {
    bazhen_test_signal::require_sandbox().unwrap();
    let mut daemon = Daemon::by_cli_on_xdg(None).unwrap();
    daemon.restart().unwrap();
    let shell = daemon.open_shell(serde_json::json!({})).unwrap();
    // The socket goes with its folder, which is there again for the next start.
    let runtime = daemon.home.join("run time");
    std::fs::remove_dir_all(&runtime).unwrap();
    DirBuilder::new().mode(0o700).create(&runtime).unwrap();

    let refused = daemon.cli_start(&[]).unwrap();
    assert_eq!(refused.code, Some(1), "{refused:?}");
    let says = "end its `bazhen-daemon` process, then start again.";
    assert!(refused.stderr.contains(says), "{refused:?}");

    daemon.crash().unwrap();
    let started = daemon.cli_start(&[]).unwrap();
    assert_eq!(started.code, Some(0), "{started:?}");
    wait_until("the shell to be found again", || {
        Ok(daemon
            .screen_found(&shell, 0)
            .is_ok_and(|screen| screen.is_some()))
    })
    .unwrap();
    let closed = daemon.close_shell(&shell, serde_json::json!({})).unwrap();
    assert_eq!(closed.status, 200, "{}", closed.text());
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn refuses_a_data_folder_in_use_through_a_link_and_starts_on_it_once_its_daemon_was_killed() {
    bazhen_test_signal::require_sandbox().unwrap();
    let mut first = Daemon::start().unwrap();
    let mut second = Daemon::unstarted().unwrap();
    second.link_data_of(&first).unwrap();
    let refused = second.restart().map_err(|err| err.to_string());
    let says = format!(
        "bazhen won't start: another Bazhen uses the data folder {}. ",
        second.home.join("data").display()
    );
    assert!(
        refused.as_ref().is_err_and(|said| said.contains(&says)),
        "{refused:?}"
    );
    first.crash().unwrap();
    second.restart().unwrap();
    second.crash().unwrap();
    first.restart().unwrap();
    let health = first.call("GET", "/v1/health", None::<&()>).unwrap();
    assert_eq!(health.status, 200, "{}", health.text());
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
