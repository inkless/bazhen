//! Probe, not for merging: how often /bin/sh runs its SIGINT trap when its group is sent a SIGINT
//! while it loops on a foreground `sleep`, as the fake suite in signalled.rs does.

use std::fmt::Write as _;
use std::fs;
use std::os::unix::process::CommandExt as _;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use bazhen_test_signal::Signal;

const PRELUDE: &str = r#"trap 'echo stopped >> "$0"; exit 130' INT; echo started >> "$0"; "#;

fn script(body: &str) -> String {
    format!("{PRELUDE}{body}")
}

#[derive(Default, Debug)]
struct Tally {
    trapped: usize,
    survived: usize,
    killed: usize,
    other: Vec<String>,
}

fn once(body: &str, log: &Path, delay: Duration) -> (String, Option<i32>, bool) {
    fs::write(log, "").unwrap();
    let mut child = Command::new("/bin/sh")
        .args(["-c", &script(body)])
        .arg(log)
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let started = Instant::now();
    while !fs::read_to_string(log).unwrap().contains("started") {
        assert!(started.elapsed() < Duration::from_secs(10), "never started");
        std::thread::sleep(Duration::from_millis(2));
    }
    std::thread::sleep(delay);
    bazhen_test_signal::signal_group(child.id(), Signal::INT).unwrap();
    let status = bazhen_test_signal::end_within(&mut child, Duration::from_secs(3)).unwrap();
    (
        fs::read_to_string(log).unwrap(),
        status.and_then(|s| s.code()),
        status.is_none(),
    )
}

fn tally(name: &str, body: &str, runs: usize, out: &mut String) {
    let log = std::env::temp_dir().join(format!("probe-sigint-{}-{name}", std::process::id()));
    let mut t = Tally::default();
    for i in 0..runs {
        let delay = Duration::from_millis(((i * 7) % 60) as u64);
        let (text, code, killed) = once(body, &log, delay);
        if killed {
            t.killed += 1;
        } else if text.lines().any(|l| l == "stopped") {
            t.trapped += 1;
        } else if text.lines().any(|l| l == "survived") {
            t.survived += 1;
        } else {
            t.other.push(format!("{code:?} {text:?}"));
        }
    }
    let _ = fs::remove_file(&log);
    let _ = writeln!(out, "{name} x{runs}: {t:?}");
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn probe_sigint_trap_under_bin_sh() {
    bazhen_test_signal::require_sandbox().unwrap();
    let mut out = String::new();
    let who = Command::new("/bin/sh")
        .args(["-c", r#"echo "BASH_VERSION=${BASH_VERSION:-none}"; ls -l /private/var/select/sh 2>/dev/null; ls -l /bin/sh"#])
        .output()
        .unwrap();
    let _ = writeln!(out, "{}", String::from_utf8_lossy(&who.stdout));
    tally(
        "child_ignores_int_and_exits_0",
        r#"sh -c 'trap "" INT; sleep 0.4'; echo survived >> "$0"; exit 0"#,
        20,
        &mut out,
    );
    tally(
        "child_dies_of_int",
        r#"sleep 0.4; echo survived >> "$0"; exit 0"#,
        20,
        &mut out,
    );
    tally(
        "foreground_sleep_loop",
        r#"i=0; while [ "$i" -lt 600 ]; do sleep 0.05; i=$((i + 1)); done; echo survived >> "$0"; exit 0"#,
        800,
        &mut out,
    );
    tally(
        "background_sleep_wait_loop",
        r#"i=0; while [ "$i" -lt 600 ]; do sleep 0.05 & wait $!; i=$((i + 1)); done; echo survived >> "$0"; exit 0"#,
        800,
        &mut out,
    );
    panic!("probe results:\n{out}");
}
