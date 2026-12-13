//! Keys typed through a terminal's stream, as the program in it receives them: the key probe logs
//! each chunk of input it is given.

use bazhen_protocol::stream::AttachmentMode::Interactive;

use crate::support::{Daemon, KEY_PROBE, KeyLog, PROBE_READY, Res, Seen, View, now_ms, wait_until};

/// The longest a lone Esc may take from the view to the program. The hub, the route before it and
/// the holder client after it are held by order to pass an Esc on at once and alone; the holder's
/// control connection and the holder's loop are not, so this bounds them end to end. It is well
/// under a terminal that holds an Esc for the rest of a sequence (tmux's 500 ms escape time) and
/// well over the 111 ms an Esc held by nothing has taken on a fully loaded test run.
const AT_ONCE_MS: u128 = 400;

/// Runs the key probe in a shell terminal of `daemon`'s own, and waits until it is ready: the
/// terminal and its log.
fn probed(daemon: &Daemon) -> Res<(String, KeyLog)> {
    let log = KeyLog::at(daemon.home.join("keys.log"));
    let terminal = daemon.shell_program(&["node", KEY_PROBE, &log.path()])?;
    wait_until("the key probe", || {
        Ok(daemon.screen(&terminal)?.contains(PROBE_READY))
    })?;
    Ok((terminal, log))
}

/// Waits until the input given after `mark` holds `text`, and answers all of it.
fn given(log: &KeyLog, mark: usize, text: &str) -> Res<String> {
    let mut input = String::new();
    wait_until(&format!("{text:?} in the program's input"), || {
        input = log.after(mark)?;
        Ok(input.contains(text))
    })
    .map_err(|e| format!("{e}, given {input:?}"))?;
    Ok(input)
}

fn driver(daemon: &Daemon, terminal: &str) -> Res<View> {
    let view = daemon.view(terminal, Interactive)?;
    view.drive()?;
    Ok(view)
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn gives_the_program_a_lone_esc_alone_and_the_drivers_focus_reports_but_never_a_terminal_reply() {
    bazhen_test_signal::require_sandbox().unwrap();
    let daemon = Daemon::start().unwrap();
    let (terminal, log) = probed(&daemon).unwrap();
    let view = driver(&daemon, &terminal).unwrap();

    let mark = log.mark().unwrap();
    view.type_text("\x1b").unwrap();
    // Sent: `type_text` returns once the view has written it.
    let sent = now_ms().unwrap();
    let focus_report = |bytes: &[u8]| bytes == b"\x1b[I" || bytes == b"\x1b[O";
    let mut first = None;
    wait_until("input after a lone Esc", || {
        first = log.first_after(mark, focus_report)?;
        Ok(first.is_some())
    })
    .unwrap();
    let (arrived, bytes) = first.unwrap();
    let late = arrived.saturating_sub(sent);
    assert_eq!(
        (bytes, late < AT_ONCE_MS),
        (b"\x1b".to_vec(), true),
        "the program's first input after a lone Esc, {late} ms after it was sent"
    );

    let mark = log.mark().unwrap();
    view.type_text("\x1b[?2004;1$y").unwrap();
    view.type_text("after").unwrap();
    assert_eq!(given(&log, mark, "after").unwrap(), "after");

    let mark = log.mark().unwrap();
    view.type_text("\x1b[O").unwrap();
    view.type_text("\x1b[I").unwrap();
    assert_eq!(given(&log, mark, "\x1b[I").unwrap(), "\x1b[O\x1b[I");
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn keeps_the_lease_through_another_views_focus_report_or_wheel_and_gives_it_for_a_stray_key() {
    bazhen_test_signal::require_sandbox().unwrap();
    let daemon = Daemon::start().unwrap();
    let (terminal, log) = probed(&daemon).unwrap();
    let laptop = driver(&daemon, &terminal).unwrap();
    let phone = daemon.view(&terminal, Interactive).unwrap();
    phone.attached().unwrap();

    for (report, what) in [("\x1b[O", "a lost focus"), ("\x1b[<65;10;5M", "a wheel")] {
        let mark = log.mark().unwrap();
        phone.type_text(report).unwrap();
        laptop.type_text("still-driving").unwrap();
        let input = given(&log, mark, "still-driving").unwrap();
        assert_eq!(
            (
                input.as_str(),
                laptop.seen().unwrap().driving(),
                phone.seen().unwrap().driving()
            ),
            ("still-driving", true, false),
            "after {what} from the phone"
        );
    }

    let mark = log.mark().unwrap();
    phone.type_text("stray").unwrap();
    phone.wait_for("the lease", Seen::driving).unwrap();
    phone.type_text("typed").unwrap();
    assert_eq!(given(&log, mark, "typed").unwrap(), "typed");
}
