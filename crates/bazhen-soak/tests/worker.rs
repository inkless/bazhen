//! The worker on a PTY whose other end the test plays as the terminal. A worker ends when its
//! terminal goes, which on a host is a hang-up of the session it runs in, so these run only in
//! `make test-real ARGS=rust`.
//!
//! The tests wait for what the worker does, never for a while: each step waits until the output or
//! the records show it, up to `BOUND`, the one clock, which only a hung worker reaches.

use std::error::Error;
use std::fs::OpenOptions;
use std::os::fd::OwnedFd;
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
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
/// The longest a test waits for any one thing the worker does, its end included.
const BOUND: Duration = Duration::from_secs(10);
/// A probe timeout, in ms, far past `BOUND`: a probe the terminal answers is timed however slow
/// the runner, and one it leaves unanswered waits, recording nothing, until the worker ends.
const NO_TIMEOUT: &str = "600000";
/// The most a read waits for output before the test looks at the records again.
const TICK: Timespec = Timespec {
    tv_sec: 0,
    tv_nsec: 10_000_000,
};

/// `bazhen-soak worker` on a PTY whose other end only the test holds, played as its terminal.
struct Terminal {
    child: Child,
    master: Option<OwnedFd>,
    out: PathBuf,
    shown: Vec<u8>,
}

impl Terminal {
    fn start(mode: &str, name: &str, options: &[&str]) -> Res<Self> {
        let out = scratch(name)?;
        let master = openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY)?;
        // Only the test holds the master: a worker that inherited it would keep its own terminal
        // open, and never see it go.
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
            .args([mode, name])
            .arg(&out)
            .args(options)
            .env_clear()
            .stdin(Stdio::from(slave.try_clone()?))
            .stdout(Stdio::from(slave.try_clone()?))
            .stderr(Stdio::from(slave))
            .spawn()?;
        Ok(Self {
            child,
            master: Some(master),
            out,
            shown: Vec::new(),
        })
    }

    fn master(&self) -> Res<&OwnedFd> {
        self.master
            .as_ref()
            .ok_or_else(|| "the terminal went".into())
    }

    fn shown(&self) -> String {
        String::from_utf8_lossy(&self.shown).into_owned()
    }

    /// The probes the worker has printed.
    fn probes(&self) -> usize {
        self.shown
            .windows(PROBE.len())
            .filter(|w| *w == PROBE.as_bytes())
            .count()
    }

    fn records(&self) -> Res<Vec<Value>> {
        records(&self.out)
    }

    fn type_in(&self, bytes: &[u8]) -> Res<()> {
        let written = rustix::io::write(self.master()?, bytes)?;
        if written == bytes.len() {
            Ok(())
        } else {
            Err(format!("the terminal took {written} of {} bytes", bytes.len()).into())
        }
    }

    /// Reads what the worker printed, waiting a tick at most.
    fn read(&mut self) -> Res<()> {
        let master = self.master()?;
        let mut fds = [PollFd::new(master, PollFlags::IN)];
        if !matches!(poll(&mut fds, Some(&TICK)), Ok(1..)) {
            return Ok(());
        }
        let mut chunk = [0_u8; 4096];
        let n = rustix::io::read(master, &mut chunk)?;
        self.shown.extend(chunk.iter().take(n));
        Ok(())
    }

    /// Reads until `done` holds, which it is asked after every read.
    fn until(&mut self, what: &str, mut done: impl FnMut(&Self) -> Res<bool>) -> Res<()> {
        let started = Instant::now();
        loop {
            self.read()?;
            if done(self)? {
                return Ok(());
            }
            if started.elapsed() > BOUND {
                return Err(format!("waited {BOUND:?} for {what}").into());
            }
        }
    }

    /// The terminal goes, and the worker with it: what it printed, and what it recorded.
    fn hang_up(mut self) -> Res<(String, Vec<Value>)> {
        drop(self.master.take());
        if bazhen_test_signal::end_within(&mut self.child, BOUND)?.is_none() {
            return Err("the worker outlived its terminal".into());
        }
        Ok((self.shown(), self.records()?))
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        let _ = bazhen_test_signal::end_within(&mut self.child, Duration::ZERO);
    }
}

/// The records in the file, as far as the worker has written them: it writes a record in more
/// than one write, and may exit, or be read, halfway through one.
fn records(path: &Path) -> Res<Vec<Value>> {
    let text = std::fs::read_to_string(path)?;
    Ok(text
        .split_inclusive('\n')
        .filter(|line| line.ends_with('\n'))
        .map(serde_json::from_str)
        .collect::<Result<_, _>>()?)
}

fn of<'a>(records: &'a [Value], kind: &str) -> Vec<&'a Value> {
    records
        .iter()
        .filter(|r| r.get("kind").and_then(Value::as_str) == Some(kind))
        .collect()
}

fn probe_times(records: &[Value]) -> Vec<Option<&Value>> {
    of(records, "probe").iter().map(|r| r.get("ms")).collect()
}

/// An empty records file for worker `name`. Made before the worker starts, which opens it to
/// append, so a test that reads it before the worker has opened it finds no records rather than
/// no file.
fn scratch(name: &str) -> Res<PathBuf> {
    let dir = std::env::temp_dir().join(format!("bz-soak-worker-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    let out = dir.join(format!("{name}.jsonl"));
    std::fs::File::create(&out)?;
    Ok(out)
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn prints_its_markers_in_order_and_times_each_probe_the_terminal_answers() {
    bazhen_test_signal::require_sandbox().unwrap();
    let options = [
        "--marker-every",
        "20",
        "--probe-every",
        "20",
        "--probe-timeout",
        NO_TIMEOUT,
    ];
    let mut terminal = Terminal::start("idle", "i1", &options).unwrap();
    let mut answered = 0;
    terminal
        .until(
            "two answered probes timed, and a marker recorded written that the terminal shows",
            |terminal| {
                while answered < terminal.probes().min(2) {
                    terminal.type_in(REPLIES)?;
                    answered += 1;
                }
                let records = terminal.records()?;
                let written = of(&records, "marker")
                    .iter()
                    .filter_map(|r| r.get("n").and_then(Value::as_u64))
                    .max();
                let shown = markers_in(&terminal.shown(), "i1").last().copied();
                Ok(of(&records, "probe").len() >= 2
                    && written.is_some_and(|n| shown.is_some_and(|last| n <= last)))
            },
        )
        .unwrap();
    let (shown, records) = terminal.hang_up().unwrap();
    let markers = markers_in(&shown, "i1");
    let printed: Vec<u64> = (1..=u64::try_from(markers.len()).unwrap()).collect();
    assert_eq!(markers, printed, "markers out of order");
    let times = probe_times(&records);
    assert_eq!(times.len(), 2, "{times:?}");
    assert!(
        times.iter().all(|ms| ms.is_some_and(Value::is_number)),
        "{times:?}"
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
fn records_each_probe_the_terminal_leaves_unanswered_as_null() {
    bazhen_test_signal::require_sandbox().unwrap();
    let options = ["--probe-every", "20", "--probe-timeout", "1"];
    let mut terminal = Terminal::start("idle", "n1", &options).unwrap();
    terminal
        .until("two unanswered probes recorded", |terminal| {
            Ok(of(&terminal.records()?, "probe").len() >= 2)
        })
        .unwrap();
    let (_, records) = terminal.hang_up().unwrap();
    let times = probe_times(&records);
    assert!(times.len() >= 2, "{times:?}");
    assert!(
        times.iter().all(|ms| ms.is_some_and(Value::is_null)),
        "{times:?}"
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn echoes_what_is_typed_printable_only_in_echo_mode_alone() {
    bazhen_test_signal::require_sandbox().unwrap();
    let options = ["--probe-every", "20", "--probe-timeout", NO_TIMEOUT];
    let typed = [b"ab\tc\x7fd\r".as_slice(), REPLIES].concat();
    let mut seen = Vec::new();
    for mode in ["echo", "idle"] {
        let mut terminal = Terminal::start(mode, mode, &options).unwrap();
        // Typed once the worker probes, as it does only once its terminal is raw: typed sooner,
        // the terminal would take it as a line to edit.
        terminal
            .until("the first probe", |terminal| Ok(terminal.probes() >= 1))
            .unwrap();
        terminal.type_in(&typed).unwrap();
        // The worker reads its input in order, echoes it before it takes the replies after it,
        // and probes again only once those replies are taken: so the second probe follows any
        // echo of what was typed.
        terminal
            .until("the probe after the one answered", |terminal| {
                Ok(terminal.probes() >= 2)
            })
            .unwrap();
        let (shown, _) = terminal.hang_up().unwrap();
        seen.push(shown.contains("abcd"));
    }
    assert_eq!(seen, [true, false]);
}
