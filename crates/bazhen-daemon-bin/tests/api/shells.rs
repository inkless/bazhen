//! Shell terminals: the user's shell, opened, watched, closed, and restarted once lost.

use std::path::{Path, PathBuf};

use bazhen_holder_proto::body::Theme;
use bazhen_protocol::agents::AgentState;
use bazhen_protocol::shells::TuiTheme;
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

/// A script that asks its terminal for the colour of the OSC code `$2` and shows the answer after
/// `$1`. The answer is the question with `rgb:` and three colours of four digits for its `?`.
const ASKS_COLOUR: &str = r#"old=$(stty -g)
stty raw -echo
printf '\033]%s;?\007' "$2"
answer=$(dd bs=1 count=$((${#2} + 22)) 2>/dev/null | tr -d '\033\007')
stty "$old"
echo "$1 $answer"
"#;

/// The colour of the OSC `code` a program in `terminal` is told, asked as question `n`: `rgb:` and
/// what follows.
fn told(daemon: &Daemon, terminal: &str, n: u32, code: &str) -> Res<String> {
    std::fs::write(daemon.in_work("ask.sh"), ASKS_COLOUR)?;
    let view = driving(daemon, terminal)?;
    view.type_text(&format!("sh ask.sh told-{n} '{code}'\r"))?;
    let mark = format!("told-{n} ]{code};");
    let mut told = String::new();
    wait_until("the colour a program is told", || {
        let screen = daemon.screen(terminal)?;
        let Some(answer) = screen.lines().find_map(|line| line.strip_prefix(&mark)) else {
            return Ok(false);
        };
        answer.trim().clone_into(&mut told);
        Ok(true)
    })?;
    Ok(told)
}

/// The background a program in `terminal` is told, asked as question `n`.
fn told_background(daemon: &Daemon, terminal: &str, n: u32) -> Res<String> {
    told(daemon, terminal, n, "11")
}

/// The background of `theme`, as a terminal tells it.
fn background_of(theme: Theme) -> String {
    let [red, green, blue] = theme.colours().background;
    format!("rgb:{red:02x}{red:02x}/{green:02x}{green:02x}/{blue:02x}{blue:02x}")
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn tells_a_running_shell_s_programs_the_colours_of_the_theme_chosen_and_still_does_after_a_restart()
{
    bazhen_test_signal::require_sandbox().unwrap();
    let mut daemon = Daemon::start().unwrap();
    let terminal = daemon.open_shell(json!({})).unwrap();
    let before = told_background(&daemon, &terminal, 1).unwrap();
    let chosen = daemon.choose_theme("light").unwrap();
    let after = told_background(&daemon, &terminal, 2).unwrap();
    daemon.crash().unwrap();
    daemon.restart().unwrap();
    let restarted = told_background(&daemon, &terminal, 3).unwrap();
    let light = background_of(Theme::Light);
    assert_eq!(
        [before, after, restarted],
        [background_of(Theme::Dark), light.clone(), light]
    );
    assert_eq!(
        (
            chosen.kept,
            daemon.shell_of(&terminal).unwrap().map(|shell| shell.theme)
        ),
        (Vec::new(), Some(TuiTheme::Light))
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn tells_a_running_shell_s_programs_the_background_and_the_red_of_the_colours_chosen() {
    bazhen_test_signal::require_sandbox().unwrap();
    let daemon = Daemon::start().unwrap();
    let terminal = daemon.open_shell(json!({})).unwrap();
    let before = told_background(&daemon, &terminal, 1).unwrap();
    let chosen = daemon.choose_colours("gruvbox").unwrap();
    let after = told_background(&daemon, &terminal, 2).unwrap();
    let red = told(&daemon, &terminal, 3, "4;1").unwrap();
    assert_eq!(
        [before.as_str(), &after, &red],
        [
            background_of(Theme::Dark).as_str(),
            "rgb:1d1d/2020/2121",
            "rgb:f0f0/4c4c/3e3e"
        ]
    );
    assert_eq!(chosen.kept, Vec::new());
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn changes_the_theme_only_to_one_there_is_and_never_for_an_agent() {
    bazhen_test_signal::require_sandbox().unwrap();
    let daemon = Daemon::start().unwrap();
    let terminal = daemon.open_shell(json!({})).unwrap();
    let (agent, _) = daemon.running_program(&["sleep", "300"]).unwrap();
    let token = daemon.token_of(&agent).unwrap();
    let refused = |headers: &[(&str, &str)], theme: &str| {
        let body = json!({ "idempotencyKey": theme, "theme": theme });
        let reply = daemon
            .call_with("POST", "/v1/theme", headers, Some(&body))
            .unwrap();
        let error = reply.error().unwrap().error;
        (reply.status, serde_json::to_value(error).unwrap())
    };
    assert_eq!(
        [
            refused(&[], "blue"),
            refused(&[("bazhen-agent-token", &token)], "light")
        ],
        [(400, json!("invalid_request")), (403, json!("forbidden"))]
    );
    assert_eq!(
        daemon.shell_of(&terminal).unwrap().map(|shell| shell.theme),
        Some(TuiTheme::Dark)
    );
}

/// Types the CLI with `args` in the shell `view` drives, its errors kept in a file: that file.
fn types_cli(daemon: &Daemon, view: &View, args: &[&str]) -> Res<PathBuf> {
    let said = daemon.home.join("said");
    let line = daemon.cli_line(args);
    view.type_text(&format!("{line} 2>'{}'\r", said.display()))?;
    Ok(said)
}

/// What a close asked for in `shell` said in `file`: nothing where the shell closed.
fn refusal(daemon: &Daemon, shell: &str, file: &Path) -> Res<String> {
    let mut said = String::new();
    wait_until("a refusal, or the shell to close", || {
        said = std::fs::read_to_string(file).unwrap_or_default();
        Ok(said.ends_with('\n') || daemon.shell_of(shell)?.is_none())
    })?;
    Ok(said)
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn closes_an_agent_and_every_shell_beside_it_by_the_command_typed_in_one_of_them() {
    bazhen_test_signal::require_sandbox().unwrap();
    let daemon = Daemon::start().unwrap();
    let (agent, _) = daemon.running_program(&["sleep", "300"]).unwrap();
    let beside = || daemon.open_shell(json!({ "cwd": null, "linkedAgentId": agent }));
    let shells = [beside().unwrap(), beside().unwrap()];
    let view = driving(&daemon, &shells[0]).unwrap();
    let said = types_cli(&daemon, &view, &["agents", "close", &agent]).unwrap();
    assert_eq!(refusal(&daemon, &shells[0], &said).unwrap(), "");
    wait_until("the agent and its shells to close", || {
        let closed = daemon
            .agent(&agent)?
            .is_none_or(|a| a.state == AgentState::Closed);
        Ok(closed && daemon.state()?.shells.is_empty())
    })
    .unwrap();
    assert_eq!(
        shells.map(|shell| daemon.terminal_open(&shell).unwrap()),
        [false, false]
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn names_only_the_editor_in_another_shell_when_an_agent_s_close_is_typed_beside_it() {
    bazhen_test_signal::require_sandbox().unwrap();
    let daemon = Daemon::start().unwrap();
    let (agent, _) = daemon.running_program(&["sleep", "300"]).unwrap();
    let beside = || daemon.open_shell(json!({ "cwd": null, "linkedAgentId": agent }));
    let (own, other) = (beside().unwrap(), beside().unwrap());
    let editor = daemon.editor().unwrap();
    let editing = driving(&daemon, &other).unwrap();
    editing
        .type_text(&format!("'{}' 300\r", editor.display()))
        .unwrap();
    waits_for_foreground(&daemon, &other, Some("vim")).unwrap();
    let view = driving(&daemon, &own).unwrap();
    let said = types_cli(&daemon, &view, &["agents", "close", &agent]).unwrap();
    let refused = refusal(&daemon, &own, &said).unwrap();
    assert!(
        refused.contains(&format!("vim is running in agent {agent}'s shells")),
        "{refused}"
    );
    assert_eq!(
        [own, other].map(|shell| daemon.terminal_open(&shell).unwrap()),
        [true, true]
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn closes_a_shell_by_the_command_typed_in_it_but_asks_where_a_script_runs_the_command() {
    bazhen_test_signal::require_sandbox().unwrap();
    let daemon = Daemon::start().unwrap();
    let shell = daemon.open_shell(json!({})).unwrap();
    let close = ["shells", "close", &shell];
    let (script, said) = (
        daemon.home.join("close.sh"),
        daemon.home.join("said-to-script"),
    );
    let line = daemon.cli_line(&close);
    std::fs::write(
        &script,
        format!("{line} 2>'{}'\necho done\n", said.display()),
    )
    .unwrap();
    let view = driving(&daemon, &shell).unwrap();
    view.type_text(&format!("sh '{}'\r", script.display()))
        .unwrap();
    let refused = refusal(&daemon, &shell, &said).unwrap();
    assert!(
        refused.contains(&format!("sh is running in shell {shell}")),
        "{refused}"
    );
    waits_for_foreground(&daemon, &shell, None).unwrap();
    let said = types_cli(&daemon, &view, &close).unwrap();
    assert_eq!(refusal(&daemon, &shell, &said).unwrap(), "");
    assert!(!daemon.terminal_open(&shell).unwrap());
}
