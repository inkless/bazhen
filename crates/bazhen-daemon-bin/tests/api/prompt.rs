//! A prompt typed through a view, into a program that draws what it is given late.

use std::time::Duration;

use crate::support::{Daemon, KEY_PROBE, KeyLog, PROBE_READY, wait_until};

/// How long the program takes to draw what it is given.
const ECHO: Duration = Duration::from_millis(300);

fn holds(bytes: &[u8], text: &[u8]) -> bool {
    bytes.windows(text.len()).any(|w| w == text)
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn is_entered_only_once_the_program_has_drawn_it_though_the_screen_showed_it_before() {
    bazhen_test_signal::require_sandbox().unwrap();
    let daemon = Daemon::start().unwrap();
    let log = KeyLog::at(daemon.home.join("prompt.log"));
    let echo = format!("--echo-after={}", ECHO.as_millis());
    // The probe prints `line 1` first, so the screen shows the prompt before it is typed.
    let (_, terminal) = daemon
        .program(&["node", KEY_PROBE, &log.path(), "--lines=1", &echo])
        .unwrap();
    wait_until("the key probe", || {
        Ok(daemon.screen(&terminal)?.contains(PROBE_READY))
    })
    .unwrap();

    daemon.prompt_in(&terminal, "line 1").unwrap();
    let arrived = |text: &[u8]| log.first_at(0, |bytes| holds(bytes, text));
    wait_until("the Enter in the program's input", || {
        Ok(arrived(b"\r")?.is_some())
    })
    .unwrap();
    let (typed, entered) = (arrived(b"line 1").unwrap(), arrived(b"\r").unwrap());
    let waited = entered
        .zip(typed)
        .map(|(entered, typed)| entered.saturating_sub(typed));
    assert!(
        waited.is_some_and(|ms| ms >= ECHO.as_millis()),
        "entered {waited:?} ms after typed, the program drawing it after {ECHO:?}"
    );
}
