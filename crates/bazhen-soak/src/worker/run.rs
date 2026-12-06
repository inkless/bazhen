//! A worker at work: its terminal's input read on a thread, probes sent and timed out on another,
//! a hang-up waited for on a third, and its mode's output written on the thread that started it.

use std::fs::{File, OpenOptions};
use std::io::{self, Read as _, Write as _};
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

use super::{
    Mode, Options, PROBE, Prober, flooding, marker, printable, replay_turns, take_replies,
};

/// How long a worker whose input or output failed waits before it exits: a hang-up's SIGHUP comes
/// with its EIO, and is let land first, so the record says what happened.
const HANGUP_GRACE: Duration = Duration::from_millis(100);
/// Lines a flood writes at once. A write to a terminal blocks until the holder has read room for
/// it, so a probe waits behind at most this much: enough to flood, little enough to probe.
const FLOOD_BATCH: usize = 50;
/// How much agent stream to cut into turns, replayed round and round.
const REPLAY_LINES: usize = 3_000;
/// The exit status of a process a hang-up ended, as a shell reports it.
const HUNG_UP: i32 = 129;

/// What the worker's threads share.
struct Worker {
    options: Options,
    log: Mutex<File>,
    out: Mutex<io::Stdout>,
    prober: Mutex<Prober>,
    /// When the input may next be read, after a probe under `--slow-probe`.
    read_after: Mutex<Option<Instant>>,
    ending: AtomicBool,
    /// The last marker the OS has taken, with every one before it.
    written: AtomicU64,
}

fn now_ms() -> u64 {
    let since = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
}

fn locked<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Worker {
    fn record(&self, mut event: Value) {
        if let Some(fields) = event.as_object_mut() {
            fields.insert("name".to_owned(), json!(self.options.name));
            fields.insert("t".to_owned(), json!(now_ms()));
        }
        // A record that can't be written is one the judge goes without; the worker goes on.
        let _ = writeln!(locked(&self.log), "{event}");
    }

    /// Ends the worker once, with the first cause to arrive.
    fn end(&self, event: Value, code: i32) {
        if self.ending.swap(true, Ordering::SeqCst) {
            return;
        }
        self.record(event);
        std::process::exit(code);
    }

    /// Ends the worker after a hang-up's grace, unless the hang-up ends it first.
    fn fail(self: &Arc<Self>, why: &'static str, code: i32) {
        let worker = Arc::clone(self);
        thread::spawn(move || {
            thread::sleep(HANGUP_GRACE);
            worker.end(json!({"kind": "exit", "why": why}), code);
        });
    }

    fn write(&self, text: &[u8]) -> io::Result<()> {
        let mut out = locked(&self.out);
        out.write_all(text)?;
        out.flush()
    }

    /// Writes `text`, which ends in markers up to `last`, and counts them written once the OS has
    /// them. A write that fails ends the worker; this thread then waits for that.
    fn write_markers(self: &Arc<Self>, text: &str, last: u64) {
        if self.write(text.as_bytes()).is_ok() {
            self.written.store(last, Ordering::SeqCst);
            return;
        }
        self.fail("output-failed", 1);
        loop {
            thread::park();
        }
    }
}

/// Reads the terminal's input: probe replies, and in echo mode what is typed.
fn read_input(worker: &Arc<Worker>) {
    let mut stdin = io::stdin();
    let mut chunk = [0_u8; 4096];
    let mut buffered = Vec::new();
    loop {
        let n = match stdin.read(&mut chunk) {
            Ok(0) => return worker.fail("input-ended", 0),
            Ok(n) => n,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return worker.fail("input-failed", 1),
        };
        let after = *locked(&worker.read_after);
        if let Some(wait) = after.map(|at| at.saturating_duration_since(Instant::now())) {
            thread::sleep(wait);
        }
        buffered.extend_from_slice(chunk.get(..n).unwrap_or_default());
        let replies = take_replies(&buffered);
        buffered = replies.rest;
        if worker.options.mode == Mode::Echo {
            let echoed = printable(&replies.typed);
            if !echoed.is_empty() && worker.write(echoed.as_bytes()).is_err() {
                worker.fail("output-failed", 1);
            }
        }
        let ms = locked(&worker.prober).read(replies.cpr, replies.da, Instant::now());
        if let Some(ms) = ms {
            let ms = u64::try_from(ms.as_millis()).unwrap_or(u64::MAX);
            worker.record(json!({"kind": "probe", "ms": ms}));
        }
    }
}

/// Each probe round: the markers written so far, and a probe, timed out if no reply comes.
fn probe(worker: &Arc<Worker>) {
    loop {
        thread::sleep(worker.options.probe_every);
        let written = worker.written.load(Ordering::SeqCst);
        if written > 0 {
            worker.record(json!({"kind": "marker", "n": written}));
        }
        let now = Instant::now();
        let Some(id) = locked(&worker.prober).send(now) else {
            continue;
        };
        let timeout = worker.options.probe_timeout;
        let waiting = Arc::clone(worker);
        thread::spawn(move || {
            thread::sleep(timeout);
            if locked(&waiting.prober).expire(id, Instant::now()) {
                waiting.record(json!({"kind": "probe", "ms": null}));
            }
        });
        if !worker.options.slow_probe.is_zero() {
            *locked(&worker.read_after) = Some(now + worker.options.slow_probe);
        }
        if worker.write(PROBE.as_bytes()).is_err() {
            worker.fail("output-failed", 1);
        }
    }
}

/// Waits for a hang-up, and ends the worker with it.
fn hang_up(worker: &Arc<Worker>, mut woken: UnixStream) {
    let mut byte = [0_u8; 1];
    if woken.read(&mut byte).is_ok_and(|n| n > 0) {
        worker.end(json!({"kind": "hup"}), HUNG_UP);
    }
}

/// The mode's output, round and round, a marker after each piece.
fn print(worker: &Arc<Worker>) -> ! {
    let options = &worker.options;
    let mut markers = 0_u64;
    let mut next = || {
        markers += 1;
        (marker(&options.name, markers), markers)
    };
    match options.mode {
        Mode::Replay => {
            let turns = replay_turns(REPLAY_LINES);
            let per_line = Duration::from_secs(1)
                / u32::try_from(options.lines_per_second).unwrap_or(u32::MAX);
            loop {
                for turn in &turns {
                    let (line, n) = next();
                    worker.write_markers(&format!("{turn}{line}"), n);
                    let lines = u32::try_from(turn.split("\r\n").count()).unwrap_or(u32::MAX);
                    thread::sleep(per_line.saturating_mul(lines));
                }
            }
        }
        Mode::Flood => {
            let started = Instant::now();
            loop {
                if flooding(started.elapsed(), options.flood_on, options.flood_off) {
                    let batch: Vec<(String, u64)> = (0..FLOOD_BATCH).map(|_| next()).collect();
                    let last = batch.last().map_or(0, |(_, n)| *n);
                    let text: String = batch.into_iter().map(|(line, _)| line).collect();
                    worker.write_markers(&text, last);
                } else {
                    let (line, n) = next();
                    worker.write_markers(&line, n);
                    thread::sleep(options.marker_every);
                }
            }
        }
        Mode::Idle | Mode::Echo => loop {
            let (line, n) = next();
            worker.write_markers(&line, n);
            thread::sleep(options.marker_every);
        },
    }
}

/// Puts the terminal in raw mode, so replies and keys come as they are typed. Left so: the worker
/// runs until its terminal goes.
fn raw_mode() -> io::Result<()> {
    use rustix::termios::{OptionalActions, isatty, tcgetattr, tcsetattr};
    if !isatty(io::stdin()) {
        return Ok(());
    }
    let mut raw = tcgetattr(io::stdin())?;
    raw.make_raw();
    tcsetattr(io::stdin(), OptionalActions::Now, &raw)?;
    Ok(())
}

/// Runs a worker until its terminal's input ends or fails, or it is hung up.
///
/// # Errors
///
/// Its record file can't be opened, its hang-up can't be waited for, or its terminal can't be put
/// in raw mode.
pub fn run(options: Options) -> io::Result<std::convert::Infallible> {
    let log = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&options.out)?;
    let (woken, waker) = UnixStream::pair()?;
    signal_hook::low_level::pipe::register(signal_hook::consts::SIGHUP, waker)?;
    let worker = Arc::new(Worker {
        prober: Mutex::new(Prober::new(options.probe_timeout)),
        options,
        log: Mutex::new(log),
        out: Mutex::new(io::stdout()),
        read_after: Mutex::new(None),
        ending: AtomicBool::new(false),
        written: AtomicU64::new(0),
    });
    worker.record(json!({
        "kind": "start",
        "mode": worker.options.mode.name(),
        "pid": std::process::id(),
    }));
    raw_mode()?;
    for task in [hang_up_task(woken), Box::new(read_input), Box::new(probe)] {
        let worker = Arc::clone(&worker);
        thread::spawn(move || task(&worker));
    }
    print(&worker)
}

type Task = Box<dyn FnOnce(&Arc<Worker>) + Send>;

fn hang_up_task(woken: UnixStream) -> Task {
    Box::new(move |worker| hang_up(worker, woken))
}
