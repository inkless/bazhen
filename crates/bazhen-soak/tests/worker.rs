//! The worker on a PTY whose other end the test plays as the terminal. A worker ends when its
//! terminal goes, which on a host is a hang-up of the session it runs in, so these run only in
//! `make test-real ARGS=rust`.

use std::error::Error;
use std::fs::OpenOptions;
use std::os::fd::OwnedFd;
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use bazhen_soak::worker::{PROBE, markers_in};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::fs::OFlags;
use rustix::io::{FdFlags, fcntl_setfd};
use rustix::pty::{OpenptFlags, grantpt, openpt, ptsname, unlockpt};
use serde_json::Value;

type Res<T> = Result<T, Box<dyn Error>>;

/// The replies a terminal gives a probe: a cursor position report, then device attributes.
const REPLIES: &[u8] = b"\x1b[3;1R\x1b[?62;22c";
/// The longest a worker is given to end once its terminal goes.
const BOUND: Duration = Duration::from_secs(10);

/// `bazhen-soak worker` on a PTY whose other end only the test holds.
fn worker(args: &[&str]) -> Res<(Child, OwnedFd)> {
    let master = openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY)?;
    // Only the test holds the master: a worker that inherited it would keep its own terminal open,
    // and never see it go.
    fcntl_setfd(&master, FdFlags::CLOEXEC)?;
    grantpt(&master)?;
    unlockpt(&master)?;
    let path = ptsname(&master, Vec::new())?;
    let slave = OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(i32::try_from(OFlags::NOCTTY.bits())?)
        .open(path.to_str()?)?;
    let child = Command::new(env!("CARGO_BIN_EXE_bazhen-soak"))
        .arg("worker")
        .args(args)
        .env_clear()
        .stdin(Stdio::from(slave.try_clone()?))
        .stdout(Stdio::from(slave.try_clone()?))
        .stderr(Stdio::from(slave))
        .spawn()?;
    Ok((child, master))
}

/// Plays the terminal for `run`: reads what the worker prints, answers its first `answered`
/// probes, and types `typed` once the worker has printed, as it does only once its terminal is
/// raw: typed sooner, the terminal would take it as a line to edit. Then the terminal goes, and
/// the worker with it.
fn play(
    child: &mut Child,
    master: OwnedFd,
    run: Duration,
    answered: usize,
    typed: &[u8],
) -> Res<String> {
    let played = played(child, master, run, answered, typed);
    if played.is_err() {
        end(child);
    }
    played
}

/// Kills a worker the test gave up on, and reaps it. Unreaped, its pid is still the one the test
/// started.
fn end(child: &mut Child) {
    if matches!(child.try_wait(), Ok(None)) {
        let _ = bazhen_test_signal::signal(child.id(), bazhen_test_signal::Signal::KILL);
        let _ = child.wait();
    }
}

fn played(
    child: &mut Child,
    master: OwnedFd,
    run: Duration,
    answered: usize,
    typed: &[u8],
) -> Res<String> {
    let mut shown = Vec::new();
    let mut probes = 0;
    let mut chunk = [0_u8; 4096];
    let mut to_type = Some(typed);
    let started = Instant::now();
    let tick = Timespec {
        tv_sec: 0,
        tv_nsec: 10_000_000,
    };
    while started.elapsed() < run {
        let mut fds = [PollFd::new(&master, PollFlags::IN)];
        if !matches!(poll(&mut fds, Some(&tick)), Ok(1..)) {
            continue;
        }
        let n = rustix::io::read(&master, &mut chunk)?;
        shown.extend(chunk.iter().take(n));
        if let Some(text) = to_type.take_if(|_| !shown.is_empty()) {
            rustix::io::write(&master, text)?;
        }
        let seen = shown
            .windows(PROBE.len())
            .filter(|w| *w == PROBE.as_bytes())
            .count();
        while probes < seen {
            probes += 1;
            if probes <= answered {
                rustix::io::write(&master, REPLIES)?;
            }
        }
    }
    drop(master);
    let ended = Instant::now();
    while child.try_wait()?.is_none() {
        if ended.elapsed() > BOUND {
            return Err("the worker outlived its terminal".into());
        }
        thread::sleep(Duration::from_millis(20));
    }
    Ok(String::from_utf8_lossy(&shown).into_owned())
}

fn records(path: &Path) -> Res<Vec<Value>> {
    let text = std::fs::read_to_string(path)?;
    Ok(text
        .lines()
        .map(serde_json::from_str)
        .collect::<Result<_, _>>()?)
}

fn of<'a>(records: &'a [Value], kind: &str) -> Vec<&'a Value> {
    records
        .iter()
        .filter(|r| r.get("kind").and_then(Value::as_str) == Some(kind))
        .collect()
}

fn scratch(name: &str) -> Res<std::path::PathBuf> {
    let dir = std::env::temp_dir().join(format!("bz-soak-worker-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    Ok(dir.join(format!("{name}.jsonl")))
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn prints_its_markers_in_order_times_the_probes_answered_and_records_the_rest_as_null() {
    bazhen_test_signal::require_sandbox().unwrap();
    let out = scratch("i1").unwrap();
    let args = [
        "idle",
        "i1",
        out.to_str().unwrap(),
        "--marker-every",
        "20",
        "--probe-every",
        "150",
        "--probe-timeout",
        "60",
    ];
    let (mut child, master) = worker(&args).unwrap();
    let shown = play(&mut child, master, Duration::from_millis(1500), 2, b"").unwrap();
    let records = records(&out).unwrap();
    let markers = markers_in(&shown, "i1");
    let printed: Vec<u64> = (1..=u64::try_from(markers.len()).unwrap()).collect();
    assert_eq!(markers, printed, "markers out of order");
    let times: Vec<Option<&Value>> = of(&records, "probe").iter().map(|r| r.get("ms")).collect();
    assert!(times.len() >= 4, "{times:?}");
    assert!(
        times
            .iter()
            .take(2)
            .all(|ms| ms.is_some_and(Value::is_number)),
        "{times:?}"
    );
    assert!(
        times
            .iter()
            .skip(2)
            .all(|ms| ms.is_some_and(Value::is_null)),
        "{times:?}"
    );
    let written = of(&records, "marker")
        .iter()
        .filter_map(|r| r.get("n").and_then(Value::as_u64))
        .max();
    assert!(
        written.is_some_and(|n| n > 0 && n <= *printed.last().unwrap()),
        "{written:?} of {printed:?}"
    );
    assert_eq!(of(&records, "start").len(), 1, "{records:?}");
    assert_eq!(
        of(&records, "exit").len() + of(&records, "hup").len(),
        1,
        "{records:?}"
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn echoes_what_is_typed_printable_only_in_echo_mode_alone() {
    bazhen_test_signal::require_sandbox().unwrap();
    let mut seen = Vec::new();
    for mode in ["echo", "idle"] {
        let out = scratch(mode).unwrap();
        let (mut child, master) = worker(&[mode, mode, out.to_str().unwrap()]).unwrap();
        let shown = play(
            &mut child,
            master,
            Duration::from_millis(500),
            0,
            b"ab\tc\x7fd\r",
        )
        .unwrap();
        seen.push(shown.contains("abcd"));
    }
    assert_eq!(seen, [true, false]);
}
