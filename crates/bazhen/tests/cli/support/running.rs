//! A CLI left running: what it has printed so far, and how it ends.

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::os::fd::AsFd;
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::Path;
use std::process::{Child, ChildStdin, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::fs::OFlags;
use rustix::pty::{OpenptFlags, grantpt, openpt, ptsname, unlockpt};

use super::{CLI, Calls, RUN, Ran, Res};

#[derive(Debug, Default)]
struct Printed {
    stdout: Vec<u8>,
    stderr: Vec<u8>,
    /// The streams still being read.
    open: usize,
    /// Whether stdout is closed, read to its end or left unread.
    stdout_closed: bool,
}

impl Printed {
    fn lines(&self) -> usize {
        self.stdout
            .split_inclusive(|&b| b == b'\n')
            .filter(|line| line.ends_with(b"\n"))
            .count()
    }

    fn holds(&self, text: &str) -> bool {
        [&self.stdout, &self.stderr]
            .iter()
            .any(|bytes| String::from_utf8_lossy(bytes).contains(text))
    }
}

type Shared = Arc<(Mutex<Printed>, Condvar)>;

fn lock(printed: &Mutex<Printed>) -> MutexGuard<'_, Printed> {
    printed.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Which of the CLI's streams is a terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Terminal {
    Stdin,
    Stdout,
    Stderr,
}

#[derive(Debug)]
pub(crate) struct Running {
    child: Child,
    /// The CLI's stdin, where it was started fed, until closed.
    input: Option<ChildStdin>,
    args: String,
    printed: Shared,
    /// Set to stop reading stdout, as `head` does once it has its lines.
    stop: Arc<AtomicBool>,
    /// Set to leave what the CLI prints on stdout where it is, with stdout open.
    stuck: Arc<AtomicBool>,
    readers: Vec<JoinHandle<()>>,
    /// The test's end of the CLI's terminal, to type on.
    typed: Option<File>,
    /// The test's end of a terminal the CLI reads: closed, it would end the CLI's.
    _terminal: Option<File>,
    /// The scene's calls, and how many there were as it started, for a wait that runs out to say
    /// where the CLI stood.
    calls: Calls,
    from: usize,
}

impl Running {
    pub(super) fn start(
        args: &[&str],
        env: &[(String, String)],
        cwd: &Path,
        calls: &Calls,
    ) -> Res<Self> {
        Self::spawn(Path::new(CLI), args, env, cwd, calls, (false, &[]))
    }

    /// As `start`, of the CLI at `binary`, with one terminal as each stream of `at_terminal`.
    #[cfg(target_os = "linux")]
    pub(super) fn start_of(
        binary: &Path,
        args: &[&str],
        env: &[(String, String)],
        cwd: &Path,
        calls: &Calls,
        at_terminal: &[Terminal],
    ) -> Res<Self> {
        Self::spawn(binary, args, env, cwd, calls, (false, at_terminal))
    }

    /// As `start`, with a terminal as the stream `which` is.
    pub(super) fn start_at_terminal(
        which: Terminal,
        args: &[&str],
        env: &[(String, String)],
        cwd: &Path,
        calls: &Calls,
    ) -> Res<Self> {
        Self::spawn(Path::new(CLI), args, env, cwd, calls, (false, &[which]))
    }

    /// As `start`, with a stdin the test writes to with `feed` and closes with `close_input`.
    pub(super) fn start_fed(
        args: &[&str],
        env: &[(String, String)],
        cwd: &Path,
        calls: &Calls,
    ) -> Res<Self> {
        Self::spawn(Path::new(CLI), args, env, cwd, calls, (true, &[]))
    }

    fn spawn(
        binary: &Path,
        args: &[&str],
        env: &[(String, String)],
        cwd: &Path,
        calls: &Calls,
        (fed, at_terminal): (bool, &[Terminal]),
    ) -> Res<Self> {
        let from = calls.len();
        let mut stdin = if fed { Stdio::piped() } else { Stdio::null() };
        let (mut stdout, mut stderr) = (Stdio::piped(), Stdio::piped());
        // The end the test reads, open until the CLI's is.
        let mut ours = None;
        // The one the test types on, where the CLI reads that terminal too.
        let mut typed = None;
        if !at_terminal.is_empty() {
            let (reads, its) = terminal()?;
            typed = Some(reads.try_clone()?);
            ours = Some(reads);
            for which in at_terminal {
                let its = its.try_clone()?;
                match which {
                    Terminal::Stdin => stdin = its.into(),
                    Terminal::Stdout => stdout = its.into(),
                    Terminal::Stderr => stderr = its.into(),
                }
            }
        }
        let mut child = Command::new(binary)
            .args(args)
            .env_clear()
            .envs(env.iter().map(|(k, v)| (k, v)))
            .current_dir(cwd)
            .stdin(stdin)
            .stdout(stdout)
            .stderr(stderr)
            .spawn()?;
        let input = child.stdin.take();
        let printed: Shared = Arc::default();
        lock(&printed.0).open = 2;
        let stop = Arc::new(AtomicBool::new(false));
        let stuck = Arc::new(AtomicBool::new(false));
        let out: Box<dyn Readable> = match child.stdout.take() {
            Some(piped) => Box::new(piped),
            None => Box::new(ours.take().ok_or("no stdout")?),
        };
        let errors_from: Box<dyn Readable> = match child.stderr.take() {
            Some(piped) => Box::new(piped),
            None => Box::new(ours.take().ok_or("no stderr")?),
        };
        let readers = vec![
            read(
                out,
                &printed,
                (Arc::clone(&stop), Arc::clone(&stuck)),
                |p| &mut p.stdout,
                |p| {
                    p.stdout_closed = true;
                },
            ),
            read(
                errors_from,
                &printed,
                Default::default(),
                |p| &mut p.stderr,
                |_| {},
            ),
        ];
        Ok(Self {
            child,
            input,
            args: args.join(" "),
            printed,
            stop,
            stuck,
            readers,
            typed,
            _terminal: ours,
            calls: calls.clone(),
            from,
        })
    }

    /// Writes `text` to the CLI's stdin, or types it on its terminal.
    pub(crate) fn feed(&mut self, text: &str) -> Res<()> {
        let input: &mut dyn Write = match (&mut self.input, &mut self.typed) {
            (Some(input), _) => input,
            (None, Some(terminal)) => terminal,
            (None, None) => return Err("the CLI's stdin isn't open".into()),
        };
        input.write_all(text.as_bytes())?;
        Ok(input.flush()?)
    }

    /// Closes the CLI's stdin, as a client that has gone does.
    pub(crate) fn close_input(&mut self) {
        self.input = None;
    }

    /// Waits until stdout or stderr holds `text`; fails if the CLI ends first, or by the deadline.
    pub(crate) fn printed(&self, text: &str) -> Res<()> {
        self.until(&format!("{text:?}"), |seen| seen.holds(text))
    }

    /// Waits until stdout holds `n` whole lines; fails if the CLI ends first, or by the deadline.
    pub(crate) fn printed_lines(&self, n: usize) -> Res<()> {
        self.until(&format!("{n} lines"), |seen| seen.lines() >= n)
    }

    fn until(&self, what: &str, done: impl Fn(&Printed) -> bool) -> Res<()> {
        let (printed, changed) = &*self.printed;
        let deadline = Instant::now() + RUN;
        let mut seen = lock(printed);
        while !done(&seen) {
            let left = deadline.saturating_duration_since(Instant::now());
            if seen.open == 0 || left.is_zero() {
                return Err(format!(
                    "bazhen {} didn't print {what}; it printed:\n{}{}\n{}",
                    self.args,
                    String::from_utf8_lossy(&seen.stdout),
                    String::from_utf8_lossy(&seen.stderr),
                    self.calls.since(self.from)
                )
                .into());
            }
            seen = changed
                .wait_timeout(seen, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
        Ok(())
    }

    /// Stops reading the CLI's stdout, as `head` does once it has its lines: once this returns,
    /// what the CLI writes there finds no reader.
    pub(crate) fn stop_reading(&self) -> Res<()> {
        self.stop.store(true, Ordering::SeqCst);
        let (printed, changed) = &*self.printed;
        let (seen, waited) = changed
            .wait_timeout_while(lock(printed), RUN, |p| !p.stdout_closed)
            .unwrap_or_else(PoisonError::into_inner);
        drop(seen);
        if waited.timed_out() {
            return Err(format!("stdout stayed open; {}", self.calls.since(self.from)).into());
        }
        Ok(())
    }

    /// Reads no more of the CLI's stdout and leaves it open, as a reader that hangs does.
    pub(crate) fn leave_unread(&self) {
        self.stuck.store(true, Ordering::SeqCst);
    }

    /// Whether the CLI has yet to end.
    pub(crate) fn still_running(&mut self) -> Res<bool> {
        Ok(self.child.try_wait()?.is_none())
    }

    /// Interrupts the CLI, as Ctrl-C does, and waits for it to end.
    pub(crate) fn interrupted(&mut self) -> Res<ExitStatus> {
        bazhen_test_signal::signal(self.child.id(), bazhen_test_signal::Signal::INT)?;
        self.status()
    }

    /// Waits for the CLI to end, by the deadline. Its stdin is closed first, if still open.
    pub(crate) fn ended(&mut self) -> Res<Ran> {
        let status = self.status()?;
        let code = status
            .code()
            .ok_or_else(|| format!("bazhen {} ended by a signal: {status}", self.args))?;
        let printed = lock(&self.printed.0);
        Ok(Ran {
            code,
            stdout: String::from_utf8_lossy(&printed.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&printed.stderr).into_owned(),
        })
    }

    fn status(&mut self) -> Res<ExitStatus> {
        self.close_input();
        let deadline = Instant::now() + RUN;
        let status = loop {
            if let Some(status) = self.child.try_wait()? {
                break status;
            }
            if Instant::now() >= deadline {
                return Err(format!(
                    "bazhen {} ran past {RUN:?}; {}",
                    self.args,
                    self.calls.since(self.from)
                )
                .into());
            }
            thread::sleep(Duration::from_millis(5));
        };
        for reader in self.readers.drain(..) {
            let _ = reader.join();
        }
        Ok(status)
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        if matches!(self.child.try_wait(), Ok(None)) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

trait Readable: std::io::Read + AsFd + Send {}

impl<T: std::io::Read + AsFd + Send> Readable for T {}

/// A terminal: the end the test reads, and the CLI's.
fn terminal() -> Res<(File, File)> {
    let ours = openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY)?;
    grantpt(&ours)?;
    unlockpt(&ours)?;
    let its = OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(i32::try_from(OFlags::NOCTTY.bits())?)
        .open(ptsname(&ours, Vec::new())?.to_str()?)?;
    Ok((File::from(ours), its))
}

/// Reads `from` into the part of `printed` that `into` picks until it ends, or until `stop` is
/// set, when it closes `from` unread. While `stuck` is set it reads nothing.
fn read(
    mut from: Box<dyn Readable>,
    printed: &Shared,
    (stop, stuck): (Arc<AtomicBool>, Arc<AtomicBool>),
    into: fn(&mut Printed) -> &mut Vec<u8>,
    closed: fn(&mut Printed),
) -> JoinHandle<()> {
    let printed = Arc::clone(printed);
    thread::spawn(move || {
        let tick = Timespec {
            tv_sec: 0,
            tv_nsec: 10_000_000,
        };
        let mut chunk = [0; 4096];
        while !stop.load(Ordering::SeqCst) {
            if stuck.load(Ordering::SeqCst) {
                thread::sleep(Duration::from_millis(10));
                continue;
            }
            let mut fds = [PollFd::new(&from, PollFlags::IN)];
            match poll(&mut fds, Some(&tick)) {
                Ok(0) | Err(rustix::io::Errno::INTR) => continue,
                Ok(_) => {}
                Err(_) => break,
            }
            match from.read(&mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    let (printed, changed) = &*printed;
                    into(&mut lock(printed)).extend_from_slice(chunk.get(..n).unwrap_or_default());
                    changed.notify_all();
                }
            }
        }
        drop(from);
        let (printed, changed) = &*printed;
        let mut seen = lock(printed);
        seen.open -= 1;
        closed(&mut seen);
        changed.notify_all();
    })
}
