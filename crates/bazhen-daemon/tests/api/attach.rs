//! `bazhen terminals attach`, run in a terminal of its own as a person runs it: through the daemon,
//! straight to the holder while the daemon is down, and with `--direct`.

#![cfg(target_os = "linux")]

use bazhen_protocol::agents::AgentCommand;
use bazhen_protocol::stream::AttachmentMode;
use serde_json::json;

use crate::support::{DETACH, Daemon, Res, wait_until};

/// A shell's terminal, in the work directory.
fn shell(daemon: &Daemon) -> Res<String> {
    daemon.open_shell(json!({}))
}

/// What an attach says once an agent's harness exits with code 0, on a thread it resumes.
fn next_steps(name: &str) -> String {
    format!(
        "{name}: Claude Code exited (code 0); its terminal and thread are kept. \
         `bazhen agents respawn {name}` starts it again on the same thread; \
         `bazhen agents close {name}` ends it."
    )
}

/// An agent whose harness prints `ready`, then on a line typed prints its last words and exits 0,
/// as Codex does on `/exit`, on a session it can resume: its id, terminal and name.
fn quitting(daemon: &Daemon) -> Res<(String, String, String)> {
    let (agent, terminal) = daemon.program(&[
        "sh",
        "-c",
        r"printf 'ready\n'; read line; printf 'last-words-%s\n' 7; exit 0",
    ])?;
    daemon.give_transcript(&agent)?;
    wait_until("the agent to be resumable", || {
        Ok(daemon.agent(&agent)?.is_some_and(|a| a.resumable))
    })?;
    let name = daemon.agent(&agent)?.ok_or("no agent")?.name;
    Ok((agent, terminal, name))
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn types_into_the_terminal_shows_what_it_prints_and_detaches_leaving_it_running() {
    bazhen_test_signal::require_sandbox().unwrap();
    let daemon = Daemon::start().unwrap();
    let terminal = shell(&daemon).unwrap();
    let mut attached = daemon.attach(&[&terminal]).unwrap();
    attached.type_keys("printf 'attached-%s\\n' 42\r").unwrap();
    attached
        .shows("attached-42", "the command's output")
        .unwrap();
    attached.type_keys(DETACH).unwrap();
    let code = attached.exited().unwrap();
    let shown = attached.shown();
    assert_eq!(
        (
            code,
            shown.contains(&format!("attaching to {terminal}: Ctrl-] Ctrl-] detaches")),
            shown.contains(&format!("detached from {terminal}")),
        ),
        (Some(0), true, true),
        "{shown:?}"
    );
    assert_eq!(
        daemon.shell_of(&terminal).unwrap().map(|shell| shell.state),
        Some(bazhen_protocol::shells::TerminalState::Running)
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn refuses_detach_keys_that_name_none_before_it_attaches() {
    bazhen_test_signal::require_sandbox().unwrap();
    let daemon = Daemon::start().unwrap();
    let terminal = shell(&daemon).unwrap();
    let mut attached = daemon
        .attach(&[&terminal, "--detach-keys", "ctrl-1"])
        .unwrap();
    let code = attached.exited().unwrap();
    let shown = attached.shown();
    assert_eq!(
        (
            code,
            shown.contains(r#"--detach-keys: "ctrl-1" isn't a key"#),
            shown.contains("attaching to"),
        ),
        (Some(2), true, false),
        "{shown:?}"
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn with_direct_while_the_daemon_runs_only_views_and_the_web_app_s_keys_still_land() {
    bazhen_test_signal::require_sandbox().unwrap();
    let daemon = Daemon::start().unwrap();
    let terminal = shell(&daemon).unwrap();
    let mut direct = daemon.attach(&[&terminal, "--direct"]).unwrap();
    direct.type_keys("printf 'direct-%s\\n' 9\r").unwrap();
    let view = daemon
        .socket_view(&terminal, AttachmentMode::Interactive)
        .unwrap();
    view.drive().unwrap();
    view.type_text("printf 'viewed-%s\\n' 7\r").unwrap();
    direct
        .shows("viewed-7", "the web's command, seen directly")
        .unwrap();
    direct.type_keys(DETACH).unwrap();
    let code = direct.exited().unwrap();
    let shown = direct.shown();
    assert_eq!(
        (
            code,
            shown.contains("direct-9"),
            shown.contains("--direct only viewed the terminal"),
        ),
        (Some(0), false, true),
        "{shown:?}"
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn ends_saying_so_when_the_shell_s_program_exits() {
    bazhen_test_signal::require_sandbox().unwrap();
    let daemon = Daemon::start().unwrap();
    let terminal = shell(&daemon).unwrap();
    let mut attached = daemon.attach(&[&terminal]).unwrap();
    attached.type_keys("exit 0\r").unwrap();
    let said = format!("{terminal}: its program exited (code 0)");
    attached
        .shows(&said, "the attach saying the shell exited")
        .unwrap();
    assert_eq!(attached.exited().unwrap(), Some(0));
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn types_straight_to_the_holder_while_the_daemon_is_down_and_lets_go_once_it_is_back() {
    bazhen_test_signal::require_sandbox().unwrap();
    let mut daemon = Daemon::start().unwrap();
    let terminal = shell(&daemon).unwrap();
    daemon.crash().unwrap();
    let mut direct = daemon.attach(&[&terminal]).unwrap();
    direct.type_keys("printf 'straight-%s\\n' 5\r").unwrap();
    direct.shows("straight-5", "the command's output").unwrap();
    daemon.restart().unwrap();
    let code = direct.exited().unwrap();
    let shown = direct.shown();
    assert_eq!(
        (
            code,
            shown.contains("bazhen is not running: attaching straight"),
            shown.contains("the daemon is back, so this attachment let go"),
        ),
        (Some(0), true, true),
        "{shown:?}"
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn detaches_on_the_keys_config_toml_names_or_detach_keys_names_over_them_on_either_path() {
    bazhen_test_signal::require_sandbox().unwrap();
    let daemon = Daemon::configured("[attach]\ndetach_keys = \"ctrl-p,ctrl-q\"\n").unwrap();
    let terminal = shell(&daemon).unwrap();
    let mut configured = daemon.attach(&[&terminal]).unwrap();
    configured
        .shows(
            &format!("attaching to {terminal}: Ctrl-P Ctrl-Q detaches"),
            "the attach saying config.toml's keys detach",
        )
        .unwrap();
    // Ctrl-U after the default keys clears whatever the shell's line made of them.
    configured.type_keys(&format!("{DETACH}\x15")).unwrap();
    configured.type_keys("printf 'still-%s\\n' 3\r").unwrap();
    configured
        .shows("still-3", "a command typed after the default keys")
        .unwrap();
    configured.type_keys("\x10\x11").unwrap();
    let mut ends = vec![(configured.exited().unwrap(), configured.shown())];
    for how in [&[][..], &["--direct"][..]] {
        let args: Vec<&str> = [terminal.as_str()]
            .into_iter()
            .chain(how.iter().copied())
            .chain(["--detach-keys", "ctrl-x,ctrl-y"])
            .collect();
        let mut flagged = daemon.attach(&args).unwrap();
        flagged
            .shows(
                "Ctrl-X Ctrl-Y detaches",
                "the attach saying which keys detach",
            )
            .unwrap();
        flagged.type_keys("\x18\x19").unwrap();
        ends.push((flagged.exited().unwrap(), flagged.shown()));
    }
    let detached = format!("detached from {terminal}");
    assert_eq!(
        ends.iter()
            .map(|(code, shown)| (*code, shown.contains(&detached)))
            .collect::<Vec<_>>(),
        [(Some(0), true); 3],
        "{ends:?}"
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn ends_after_an_agent_s_last_output_when_its_harness_exits_and_says_how_to_start_it_again() {
    bazhen_test_signal::require_sandbox().unwrap();
    let daemon = Daemon::start().unwrap();
    let (agent, _, name) = quitting(&daemon).unwrap();
    let mut attached = daemon.attach(&[&name]).unwrap();
    attached
        .shows("ready", "the harness's first output")
        .unwrap();
    attached.type_keys("/exit\r").unwrap();
    let said = next_steps(&name);
    attached
        .shows(&said, "the attach saying how to start the agent again")
        .unwrap();
    let code = attached.exited().unwrap();
    // Read the moment the attach ends: the daemon records the exit before it tells any view.
    let shown = daemon.agent(&agent).unwrap().unwrap();
    let before = attached
        .shown()
        .split(&said)
        .next()
        .unwrap_or_default()
        .to_owned();
    assert_eq!(
        (
            code,
            before.contains("last-words-7"),
            shown.state,
            shown.commands.contains(&AgentCommand::Respawn),
        ),
        (
            Some(0),
            true,
            bazhen_protocol::agents::AgentState::Exited,
            true
        ),
        "{before:?}"
    );
    let respawned = daemon
        .call(
            "POST",
            &format!("/v1/agents/{agent}/respawn"),
            Some(&json!({ "idempotencyKey": "respawn-after-exit", "generation": 0 })),
        )
        .unwrap();
    assert_eq!(respawned.status, 200, "{}", respawned.text());
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn with_direct_ends_after_an_agent_s_last_output_when_its_harness_exits() {
    bazhen_test_signal::require_sandbox().unwrap();
    let daemon = Daemon::start().unwrap();
    let (_, terminal, name) = quitting(&daemon).unwrap();
    let mut direct = daemon.attach(&[&terminal, "--direct"]).unwrap();
    direct.shows("ready", "the harness's first output").unwrap();
    let view = daemon
        .socket_view(&terminal, AttachmentMode::Interactive)
        .unwrap();
    view.drive().unwrap();
    view.type_text("/exit\r").unwrap();
    let said = next_steps(&name);
    direct
        .shows(&said, "the attach saying how to start the agent again")
        .unwrap();
    let code = direct.exited().unwrap();
    let before = direct
        .shown()
        .split(&said)
        .next()
        .unwrap_or_default()
        .to_owned();
    assert_eq!(
        (code, before.contains("last-words-7")),
        (Some(0), true),
        "{before:?}"
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn ends_saying_the_terminal_closed_when_its_agent_is_closed_offering_no_respawn() {
    bazhen_test_signal::require_sandbox().unwrap();
    let daemon = Daemon::start().unwrap();
    let (agent, _) = daemon
        .program(&["sh", "-c", r"printf 'ready\n'; exec sleep 300"])
        .unwrap();
    let name = daemon.agent(&agent).unwrap().unwrap().name;
    let mut attached = daemon.attach(&[&name]).unwrap();
    attached.shows("ready", "the agent's first output").unwrap();
    let closed = daemon
        .call(
            "POST",
            &format!("/v1/agents/{agent}/close"),
            Some(&json!({ "idempotencyKey": "close-attached", "generation": 0 })),
        )
        .unwrap();
    attached
        .shows(
            &format!("{name}: the terminal closed"),
            "the attach saying the terminal closed",
        )
        .unwrap();
    let code = attached.exited().unwrap();
    let shown = attached.shown();
    assert_eq!(
        (closed.status, code, shown.contains("respawn")),
        (200, Some(0), false),
        "{shown:?}"
    );
}
