//! The shell integration in zsh, bash and fish: the line it keeps of each shell, what it leaves
//! the shell as its own, and the line it types back at a restarted shell's prompt, however slow
//! the prompt or whatever was typed ahead of it.

#![cfg(target_os = "linux")]

use std::fs;
use std::time::Duration;

use bazhen_protocol::shells::{ShellCommandResponse, TerminalState};
use bazhen_protocol::stream::AttachmentMode::Interactive;
use serde_json::json;

use crate::support::{Cursor, Daemon, Kind, Res, Upgrade, View, wait_until, wait_within};

/// A line whose output holds `a  b`, which only the screen may show.
const TYPED: &str = r#"echo "$HOME" 'a  b'"#;

/// A line typed after a space, which the integration keeps nowhere.
const HIDDEN: &str = " export TOKEN=s3cret-kept-out";

/// Well inside the 30 s the daemon holds a line for a shell that reports no prompt, so a line
/// dropped only then fails the wait.
const DECLINED_WITHIN: Duration = Duration::from_secs(15);

/// Longer than a shell held in its rc, at most 5 s, takes to draw its first prompt.
const PROMPTED: Duration = Duration::from_secs(20);

/// An rc with a prompt that shows the last line's status, around the integration's line, as a
/// prompt framework would. bash's prompt reads the status in a prompt command set before the
/// integration's line, one that hands the status on and ends in `;`, and in one added after it,
/// and shows the lower of the two, so a hook that hands on another status shows 0 wherever it
/// runs.
fn status_rc(kind: Kind) -> String {
    let rc_line = kind.rc_line();
    match kind {
        Kind::Zsh => format!("{rc_line}\nPS1='[st=%?] '"),
        Kind::Bash => [
            "__before_hook() { __before=$?; return $__before; }",
            "PROMPT_COMMAND='__before_hook;'",
            rc_line,
            r"PROMPT_COMMAND+=$'\n''__after=$?'",
            "PS1='[st=$(( __before < __after ? __before : __after ))] '",
        ]
        .join("\n"),
        Kind::Fish => format!("{rc_line}\nfunction fish_prompt; echo -n \"[st=$status] \"; end"),
    }
}

/// An rc whose line editor takes no bracketed paste, in a UTF-8 locale and, once `marked`
/// exists, a C locale, as a daemon a service manager started without LANG gives its shells:
/// there the line can only arrive as keys.
fn keys_rc(kind: Kind, marked: &str) -> String {
    let locale =
        format!("if [[ -e {marked} ]]; then export LC_ALL=C; else export LC_ALL=C.UTF-8; fi");
    let editor = match kind {
        // The zle module sets zle_bracketed_paste as it loads, so it is loaded before the unset.
        Kind::Zsh => {
            "PS1='[st=%?] '\nzmodload zsh/zle\nunset zle_bracketed_paste\nbindkey -r '^[[200~'"
        }
        Kind::Bash | Kind::Fish => "PS1='[st=0] '\nbind 'set enable-bracketed-paste off'",
    };
    format!("{}\n{editor}\n{locale}", kind.rc_line())
}

/// An rc for a prompt that takes a while to draw, as a git-aware one does, after the
/// integration's hook has run: a slow prompt, and in zsh a slow zle-line-init, in fish a slow
/// right prompt, which run after the editor has left canonical mode and before it asks for
/// bracketed paste. And, once `marked` exists, a Z key that types X instead. A line typed back
/// before the editor reads would show twice, echoed by the terminal and then by the editor; one
/// typed as keys would run the editor's binding for Z. bash's case tells only whether the wait
/// for the editor works, not whether the paste is marked: readline asks for bracketed paste as
/// it leaves canonical mode, so a paste typed after that is marked either way.
///
/// Before any of it, the shell waits while `held` exists, for at most 5 s, so a test can type
/// ahead of it.
fn slow_rc(kind: Kind, marked: &str, held: &str) -> String {
    let rc_line = kind.rc_line();
    match kind {
        // zle-line-init runs in the shell's own process, as most widgets do: its process group
        // keeps the foreground.
        Kind::Zsh => format!(
            "for __bz_i in {{1..100}}; do [[ -e {held} ]] || break; sleep 0.05; done\n\
             {rc_line}\n\
             setopt PROMPT_SUBST\n\
             PS1='$(sleep 0.3)[st=%?] '\n\
             zmodload zsh/zselect\n\
             zle-line-init() {{ zselect -t 30 }}\n\
             zle -N zle-line-init\n\
             if [[ -e {marked} ]]; then __bz_z() {{ LBUFFER+=X }}; zle -N __bz_z; bindkey Z __bz_z; fi"
        ),
        Kind::Bash => format!(
            "for __bz_i in {{1..100}}; do [[ -e {held} ]] || break; sleep 0.05; done\n\
             {rc_line}\n\
             PS1='$(sleep 0.3)[st=0] '\n\
             [[ -e {marked} ]] && bind '\"Z\": \"X\"'"
        ),
        Kind::Fish => format!(
            "for __bz_i in (seq 100); test -e {held}; or break; sleep 0.05; end\n\
             {rc_line}\n\
             function fish_prompt; sleep 0.3; echo -n \"[st=0] \"; end\n\
             function fish_right_prompt; sleep 0.3; end\n\
             test -e {marked}; and bind Z 'commandline -i X'"
        ),
    }
}

/// A line with a Z, which a slow shell's editor binds once marked.
const SLOW_TYPED: &str = r#"echo Z "$HOME""#;

/// The screen's last line with text on it.
fn last_line(screen: &str) -> &str {
    screen.trim_end().lines().last().unwrap_or_default()
}

/// Waits until the terminal's screen `holds` what a test waits on, failing with what it showed.
fn shows(
    daemon: &Daemon,
    terminal: &str,
    what: &str,
    within: Duration,
    holds: impl Fn(&str) -> bool,
) -> Res<String> {
    let mut screen = String::new();
    wait_within(what, within, || {
        screen = daemon.screen(terminal)?;
        Ok(holds(&screen))
    })
    .map_err(|e| format!("{e}; the screen showed:\n{screen}"))?;
    Ok(screen)
}

/// Waits until the terminal's last line is `line`.
fn ends_on(daemon: &Daemon, terminal: &str, line: &str) -> Res<String> {
    shows(daemon, terminal, line, PROMPTED, |s| last_line(s) == line)
}

/// A new shell, and a view driving it, once the shell has drawn its first prompt: a key typed
/// before its line editor starts can be lost.
fn prompted(daemon: &Daemon) -> Res<(String, View)> {
    let terminal = daemon.open_shell(json!({}))?;
    let view = daemon.view(&terminal, Interactive)?;
    view.drive()?;
    shows(daemon, &terminal, "a first prompt", PROMPTED, |s| {
        s.contains("[st=0]")
    })?;
    Ok((terminal, view))
}

/// Runs `line` at the view's shell, and waits until the daemon keeps it.
fn runs(daemon: &Daemon, view: &View, terminal: &str, line: &str) -> Res<()> {
    view.type_text(&format!("{line}\r"))?;
    wait_until(&format!("{terminal} to keep {line:?}"), || {
        Ok(daemon.kept_line(terminal)?.as_deref() == Some(line))
    })
}

/// Runs each of `lines` in a shell of its own, then ends the daemon and every terminal, as a
/// reboot would; runs `before` and starts the daemon again; and, once each shell shows as lost
/// with a line to type back, restarts it asking for the line. Each shell and the one restarted
/// in its place, and what `before` gave.
fn retyped_after_reboot<T>(
    daemon: &mut Daemon,
    lines: &[&str],
    before: impl FnOnce() -> Res<T>,
) -> Res<(Vec<(String, String)>, T)> {
    let mut shells = Vec::new();
    for line in lines {
        let (terminal, view) = prompted(daemon)?;
        runs(daemon, &view, &terminal, line)?;
        shells.push(terminal);
    }
    daemon.crash()?;
    daemon.close_holders()?;
    let given = before()?;
    daemon.restart()?;
    let mut restarted = Vec::new();
    for terminal in shells {
        let lost = daemon
            .shell_of(&terminal)?
            .ok_or_else(|| format!("{terminal} is gone"))?;
        if (lost.state, lost.retypeable) != (TerminalState::Lost, true) {
            return Err(format!("{terminal} came back {lost:?}").into());
        }
        let body = json!({
            "idempotencyKey": format!("retype-{terminal}"),
            "generation": lost.generation,
            "retype": true,
        });
        let next = daemon
            .call(
                "POST",
                &format!("/v1/shells/{terminal}/restart"),
                Some(&body),
            )?
            .json::<ShellCommandResponse>()?
            .terminal_id
            .to_string();
        restarted.push((terminal, next));
    }
    Ok((restarted, given))
}

/// What the daemon logs for a restarted shell whose line it didn't type back, before why.
fn passed_over(terminal: &str) -> String {
    format!("shell {terminal}: last command not retyped")
}

/// What the daemon logs for a restarted shell whose integration said at its first prompt that
/// it won't take a line typed back.
fn not_retyped(terminal: &str) -> String {
    format!(
        "{}: the shell's integration said it can't take a line typed back",
        passed_over(terminal)
    )
}

/// Waits until the daemon's log holds `text`.
fn logs(daemon: &Daemon, text: &str, within: Duration) -> Res<()> {
    wait_within(&format!("the log to hold {text:?}"), within, || {
        Ok(daemon.log().contains(text))
    })
}

/// Which of `secrets` the daemon's events, from the first, or its log hold.
fn told(daemon: &Daemon, secrets: &[&str]) -> Res<Vec<String>> {
    let state = daemon.state()?;
    let events = daemon
        .events(&Cursor::at(&state.epoch, 0), Upgrade::default())?
        .map_err(|refused| format!("the events were refused {refused:?}"))?;
    daemon.caught_up(&events)?;
    let seen = [
        ("events", serde_json::to_string(&events.seen()?.frames)?),
        ("log", daemon.log()),
    ];
    Ok(seen
        .iter()
        .flat_map(|(at, text)| {
            secrets
                .iter()
                .filter(|secret| text.contains(**secret))
                .map(move |secret| format!("{secret} in {at}"))
        })
        .collect())
}

/// The `bazhen-hook shell-prompt` copies still waiting on the shell `pid` for its line editor.
fn prompt_waiters(pid: u64) -> Res<usize> {
    let pid = pid.to_string();
    let mut waiting = 0;
    for entry in fs::read_dir("/proc")? {
        let Ok(argv) = fs::read(entry?.path().join("cmdline")) else {
            continue;
        };
        let argv: Vec<&[u8]> = argv.split(|b| *b == 0).collect();
        let shell = argv
            .iter()
            .position(|arg| *arg == b"--shell")
            .and_then(|at| argv.get(at + 1));
        if argv.contains(&b"shell-prompt".as_slice())
            && argv.contains(&b"--detached".as_slice())
            && shell.is_some_and(|shell| *shell == pid.as_bytes())
        {
            waiting += 1;
        }
    }
    Ok(waiting)
}

fn keeps_its_last_line_from_clients_and_logs_and_leaves_its_status_and_job_its_own(
    kind: Kind,
) -> Res<()> {
    let (daemon, _shell) = Daemon::integrated(kind, |_, _| status_rc(kind))?;
    let (terminal, view) = prompted(&daemon)?;
    runs(&daemon, &view, &terminal, TYPED)?;
    view.type_text(&format!("{HIDDEN}\r"))?;
    // Once the next prompt is drawn the line has been reported, by the hook's detached copy,
    // so a late report could still let a kept hidden line by, but never fail a working filter.
    shows(
        &daemon,
        &terminal,
        "the prompt after the hidden line",
        PROMPTED,
        |s| {
            let lines: Vec<&str> = s.trim_end().lines().map(str::trim_end).collect();
            matches!(lines.as_slice(), [.., hidden, "[st=0]"] if hidden.ends_with("s3cret-kept-out"))
        },
    )?;
    let after_hidden = daemon.kept_line(&terminal)?;
    runs(&daemon, &view, &terminal, "false")?;
    ends_on(&daemon, &terminal, "[st=1]")?;
    runs(&daemon, &view, &terminal, "true")?;
    ends_on(&daemon, &terminal, "[st=0]")?;

    // A background job's pid, shown again after another line has run. It is never quoted, where
    // zsh would read `!"` as history expansion. The job ends by itself.
    let (start, show) = match kind {
        Kind::Zsh | Kind::Bash => ("sleep 1 & echo bg=$!", "echo now=$!"),
        Kind::Fish => ("sleep 1 &; echo bg=$last_pid", "echo now=$last_pid"),
    };
    let pid_after = |screen: &str, label: &str| {
        screen
            .lines()
            .filter_map(|line| line.strip_prefix(label))
            .find(|pid| !pid.is_empty() && pid.bytes().all(|b| b.is_ascii_digit()))
            .map(str::to_owned)
    };
    runs(&daemon, &view, &terminal, start)?;
    runs(&daemon, &view, &terminal, "true")?;
    runs(&daemon, &view, &terminal, show)?;
    let screen = shows(&daemon, &terminal, "the job's pid again", PROMPTED, |s| {
        pid_after(s, "now=").is_some()
    })?;
    let jobs = [pid_after(&screen, "bg="), pid_after(&screen, "now=")];

    let token = daemon
        .terminal_env(&terminal)?
        .remove("BAZHEN_SHELL_TOKEN")
        .unwrap_or_default();
    let secrets = ["a  b", "s3cret", token.as_str()];
    let state = serde_json::to_string(&daemon.state()?)?;
    let in_state: Vec<&str> = secrets
        .into_iter()
        .filter(|secret| state.contains(secret))
        .collect();
    let elsewhere = told(&daemon, &secrets)?;

    // zsh and fish won't exit at once while the job runs.
    view.type_text("wait\r")?;
    view.type_text("exit\r")?;
    wait_until("the shell to close", || {
        Ok(daemon.shell_of(&terminal)?.is_none())
    })?;
    assert_eq!(
        jobs[1], jobs[0],
        "the job's pid, shown after another line ran"
    );
    assert_eq!(
        (
            after_hidden.as_deref(),
            token.len(),
            in_state,
            elsewhere,
            daemon.kept_line(&terminal)?
        ),
        (Some(TYPED), 43, vec![], vec![], None),
        "the line kept after the hidden one, the token's length, where its line or token showed, \
         and the line kept once it exited"
    );
    Ok(())
}

fn types_its_line_back_at_a_restarted_prompt_without_running_it_or_says_why_not(
    kind: Kind,
) -> Res<()> {
    let (mut daemon, _shell) = Daemon::integrated(kind, |_, _| status_rc(kind))?;
    let (shells, ()) = retyped_after_reboot(&mut daemon, &[TYPED], || Ok(()))?;
    let [(was, next)] = shells.as_slice() else {
        return Err("no shell restarted".into());
    };
    if !kind.types_back()? {
        logs(&daemon, &not_retyped(next), DECLINED_WITHIN)?;
        let screen = ends_on(&daemon, next, "[st=0]")?;
        assert!(!screen.contains("a  b"), "{screen}");
        return Ok(());
    }
    let retyped = format!("[st=0] {TYPED}");
    ends_on(&daemon, next, &retyped)?;
    // Had Enter been pressed, the line's output and a new prompt would follow it.
    std::thread::sleep(Duration::from_secs(1));
    let screen = daemon.screen(next)?;
    let home = daemon
        .terminal_env(next)?
        .remove("HOME")
        .unwrap_or_default();
    assert_eq!(
        (
            last_line(&screen),
            screen.contains(&format!("{home} a  b")),
            told(&daemon, &["a  b"])?,
            daemon.kept_line(was)?,
            daemon.kept_line(next)?,
        ),
        (retyped.as_str(), false, vec![], None, None),
        "the line, whether it ran, where it showed, and what was kept of either shell"
    );
    Ok(())
}

fn types_an_ascii_line_back_as_keys_and_no_other_where_the_editor_takes_no_paste(
    kind: Kind,
) -> Res<()> {
    let (mut daemon, shell) = Daemon::integrated(kind, |marked, _| keys_rc(kind, marked))?;
    // In the C locale the restarted shells start in, é's bytes typed as keys would be meta keys.
    let (shells, ()) =
        retyped_after_reboot(&mut daemon, &["echo plain-ascii", "echo café"], || {
            shell.mark()
        })?;
    let [(_, plain), (_, beyond)] = shells.as_slice() else {
        return Err("not both shells restarted".into());
    };
    let screen = ends_on(&daemon, plain, "[st=0] echo plain-ascii")?;
    logs(&daemon, &passed_over(beyond), PROMPTED)?;
    ends_on(&daemon, beyond, "[st=0]")?;
    assert_eq!(
        (
            screen.contains("200~") || screen.contains("201~"),
            daemon.log().contains("café"),
        ),
        (false, false),
        "a bracketed-paste sequence typed, and the other line in the log"
    );
    Ok(())
}

fn types_nothing_behind_a_line_typed_ahead_as_a_slow_shell_starts(kind: Kind) -> Res<()> {
    let (mut daemon, shell) = Daemon::integrated(kind, |marked, held| slow_rc(kind, marked, held))?;
    let (shells, held) = retyped_after_reboot(&mut daemon, &["echo typed-back"], || shell.hold())?;
    let [(_, next)] = shells.as_slice() else {
        return Err("no shell restarted".into());
    };
    daemon.type_on_holder(next, "cat > typed-ahead.out\r")?;
    // The terminal echoes the line as it takes it, so the shell, held in its rc until now,
    // starts with the line typed ahead of anything pasted.
    shows(
        &daemon,
        next,
        "the line typed ahead",
        Duration::from_secs(5),
        |s| s.contains("cat > typed-ahead.out"),
    )?;
    drop(held);
    wait_within("cat to run", PROMPTED, || {
        Ok(daemon
            .shell_of(next)?
            .and_then(|s| s.foreground)
            .is_some_and(|f| f.command == "cat"))
    })?;
    // The line was dropped, or is held back by the hook's copy still waiting for the shell's
    // editor, as it is while cat reads: an editor that read the line typed ahead at once never
    // left canonical mode for it.
    let pid = daemon.terminal_pid(next)?;
    wait_within("the line dropped or held back", PROMPTED, || {
        Ok(daemon.log().contains(&passed_over(next)) || prompt_waiters(pid)? == 1)
    })?;
    daemon.type_on_holder(next, "\x04")?;
    shows(&daemon, next, "a prompt after cat", PROMPTED, |s| {
        ["[st=0]", "[st=0] echo typed-back"].contains(&last_line(s))
    })?;
    let typed_ahead = fs::read_to_string(format!("{}/typed-ahead.out", daemon.work()))?;
    assert_eq!(typed_ahead, "", "what cat read");
    Ok(())
}

fn types_its_line_once_as_a_paste_once_a_slow_editor_reads_or_says_why_not(kind: Kind) -> Res<()> {
    let (mut daemon, shell) = Daemon::integrated(kind, |marked, held| slow_rc(kind, marked, held))?;
    let (shells, ()) = retyped_after_reboot(&mut daemon, &[SLOW_TYPED], || shell.mark())?;
    let [(_, next)] = shells.as_slice() else {
        return Err("no shell restarted".into());
    };
    let screen = if kind.types_back()? {
        let screen = ends_on(&daemon, next, &format!("[st=0] {SLOW_TYPED}"))?;
        assert_eq!(screen.matches("echo").count(), 1, "{screen}");
        screen
    } else {
        logs(&daemon, &not_retyped(next), DECLINED_WITHIN)?;
        // The shell says so as its first prompt starts, before the slow prompt is drawn.
        ends_on(&daemon, next, "[st=0]")?
    };
    assert!(!screen.contains('X'), "{screen}");
    Ok(())
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_zsh_shell_keeps_its_last_line_from_clients_and_logs_and_leaves_its_status_and_job_its_own() {
    bazhen_test_signal::require_sandbox().unwrap();
    keeps_its_last_line_from_clients_and_logs_and_leaves_its_status_and_job_its_own(Kind::Zsh)
        .unwrap();
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_bash_shell_keeps_its_last_line_from_clients_and_logs_and_leaves_its_status_and_job_its_own() {
    bazhen_test_signal::require_sandbox().unwrap();
    keeps_its_last_line_from_clients_and_logs_and_leaves_its_status_and_job_its_own(Kind::Bash)
        .unwrap();
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_fish_shell_keeps_its_last_line_from_clients_and_logs_and_leaves_its_status_and_job_its_own() {
    bazhen_test_signal::require_sandbox().unwrap();
    keeps_its_last_line_from_clients_and_logs_and_leaves_its_status_and_job_its_own(Kind::Fish)
        .unwrap();
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_restarted_zsh_shell_has_its_line_typed_back_without_running_it() {
    bazhen_test_signal::require_sandbox().unwrap();
    types_its_line_back_at_a_restarted_prompt_without_running_it_or_says_why_not(Kind::Zsh)
        .unwrap();
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_restarted_bash_shell_has_its_line_typed_back_without_running_it() {
    bazhen_test_signal::require_sandbox().unwrap();
    types_its_line_back_at_a_restarted_prompt_without_running_it_or_says_why_not(Kind::Bash)
        .unwrap();
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_restarted_fish_shell_has_its_line_typed_back_on_a_tested_fish_or_is_told_why_not() {
    bazhen_test_signal::require_sandbox().unwrap();
    types_its_line_back_at_a_restarted_prompt_without_running_it_or_says_why_not(Kind::Fish)
        .unwrap();
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_zsh_shell_taking_no_paste_has_an_ascii_line_typed_back_as_keys_and_no_other() {
    bazhen_test_signal::require_sandbox().unwrap();
    types_an_ascii_line_back_as_keys_and_no_other_where_the_editor_takes_no_paste(Kind::Zsh)
        .unwrap();
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_bash_shell_taking_no_paste_has_an_ascii_line_typed_back_as_keys_and_no_other() {
    bazhen_test_signal::require_sandbox().unwrap();
    types_an_ascii_line_back_as_keys_and_no_other_where_the_editor_takes_no_paste(Kind::Bash)
        .unwrap();
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_slow_zsh_shell_has_nothing_typed_behind_a_line_typed_ahead_as_it_starts() {
    bazhen_test_signal::require_sandbox().unwrap();
    types_nothing_behind_a_line_typed_ahead_as_a_slow_shell_starts(Kind::Zsh).unwrap();
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_slow_bash_shell_has_nothing_typed_behind_a_line_typed_ahead_as_it_starts() {
    bazhen_test_signal::require_sandbox().unwrap();
    types_nothing_behind_a_line_typed_ahead_as_a_slow_shell_starts(Kind::Bash).unwrap();
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_slow_fish_shell_has_nothing_typed_behind_a_line_typed_ahead_as_it_starts() {
    bazhen_test_signal::require_sandbox().unwrap();
    types_nothing_behind_a_line_typed_ahead_as_a_slow_shell_starts(Kind::Fish).unwrap();
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_slow_zsh_shell_has_its_line_typed_once_as_a_paste_once_its_editor_reads() {
    bazhen_test_signal::require_sandbox().unwrap();
    types_its_line_once_as_a_paste_once_a_slow_editor_reads_or_says_why_not(Kind::Zsh).unwrap();
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_slow_bash_shell_has_its_line_typed_once_once_its_editor_reads() {
    bazhen_test_signal::require_sandbox().unwrap();
    types_its_line_once_as_a_paste_once_a_slow_editor_reads_or_says_why_not(Kind::Bash).unwrap();
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_slow_fish_shell_has_its_line_typed_once_as_a_paste_on_a_tested_fish_or_is_told_why_not() {
    bazhen_test_signal::require_sandbox().unwrap();
    types_its_line_once_as_a_paste_once_a_slow_editor_reads_or_says_why_not(Kind::Fish).unwrap();
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_bash_shell_with_no_line_editor_leaves_no_hook_waiting_for_one_once_it_is_gone() {
    bazhen_test_signal::require_sandbox().unwrap();
    let rc = format!(
        "{}\nset +o emacs +o vi\nPS1='[st=0] '",
        Kind::Bash.rc_line()
    );
    let (daemon, _shell) = Daemon::integrated(Kind::Bash, |_, _| rc).unwrap();
    let terminal = daemon.open_shell(json!({})).unwrap();
    shows(&daemon, &terminal, "a first prompt", PROMPTED, |s| {
        s.contains("[st=0]")
    })
    .unwrap();
    let pid = daemon.terminal_pid(&terminal).unwrap();
    // The terminal stays canonical, so the copy waits, for up to 10 s, until the shell has gone:
    // its terminal hangs up as the shell's closes, which ends the wait.
    wait_within("the hook's copy to wait", Duration::from_secs(5), || {
        Ok(prompt_waiters(pid)? == 1)
    })
    .unwrap();
    let view = daemon.view(&terminal, Interactive).unwrap();
    view.drive().unwrap();
    view.type_text("exit\r").unwrap();
    wait_within("the copy to go", Duration::from_secs(3), || {
        Ok(prompt_waiters(pid)? == 0)
    })
    .unwrap();
}
