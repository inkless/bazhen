//! `bazhen terminals attach` in a terminal of its own, which util-linux's `script` gives it, sized
//! as a person's would be.

use std::io::{Read as _, Write as _};
use std::process::{Child, ChildStdin, Command, ExitStatus, Stdio};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use super::{BOUND, Res, SETTLE};

/// `Ctrl-]` twice: what detaches unless the person names other keys.
pub(crate) const DETACH: &str = "\x1d\x1d";

/// What it has shown, and whether its output has closed: once it has, `script` has exited and
/// every byte it wrote is in `text`.
#[derive(Debug, Default)]
struct Shown {
    text: Vec<u8>,
    closed: bool,
}

type Output = Arc<(Mutex<Shown>, Condvar)>;

/// A running attach: what it shows, keys to type into it, and how it exits.
#[derive(Debug)]
pub(crate) struct Attached {
    child: Child,
    keys: Option<ChildStdin>,
    output: Output,
    status: Option<ExitStatus>,
}

impl Attached {
    /// Runs `command`, a shell command line that ends in the attach, under `script`.
    pub(crate) fn start(mut command: Command, line: &str) -> Res<Self> {
        let mut child = command
            .args([
                "-qfec",
                &format!("stty cols 100 rows 30 && exec {line}"),
                "/dev/null",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()?;
        let keys = child.stdin.take();
        let mut shown = child.stdout.take().ok_or("no stdout")?;
        let output = Output::default();
        thread::spawn({
            let output = Arc::clone(&output);
            move || {
                let (seen, changed) = &*output;
                let mut chunk = [0u8; 8192];
                while let Ok(n @ 1..) = shown.read(&mut chunk) {
                    lock(seen)
                        .text
                        .extend_from_slice(chunk.get(..n).unwrap_or_default());
                    changed.notify_all();
                }
                lock(seen).closed = true;
                changed.notify_all();
            }
        });
        Ok(Self {
            child,
            keys,
            output,
            status: None,
        })
    }

    /// Everything it has shown so far.
    pub(crate) fn shown(&self) -> String {
        String::from_utf8_lossy(&lock(&self.output.0).text).into_owned()
    }

    /// Waits until it has shown `text`, failing with `what` and what it showed instead.
    pub(crate) fn shows(&self, text: &str, what: &str) -> Res<()> {
        let (shown, changed) = &*self.output;
        let started = Instant::now();
        let mut guard = lock(shown);
        loop {
            let so_far = String::from_utf8_lossy(&guard.text);
            if so_far.contains(text) {
                return Ok(());
            }
            let left = SETTLE.saturating_sub(started.elapsed());
            if left.is_zero() {
                return Err(format!("waited {SETTLE:?} for {what}; it showed {so_far:?}").into());
            }
            guard = changed
                .wait_timeout(guard, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }

    /// Types `keys` into its terminal.
    pub(crate) fn type_keys(&mut self, keys: &str) -> Res<()> {
        let stdin = self.keys.as_mut().ok_or("its input is closed")?;
        stdin.write_all(keys.as_bytes())?;
        stdin.flush()?;
        Ok(())
    }

    /// Waits until it exits and everything it wrote has been read: its exit code, none if a
    /// signal ended it. One still attached past the bound is ended, and fails the test.
    pub(crate) fn exited(&mut self) -> Res<Option<i32>> {
        let Some(status) = self.ended_within(SETTLE)? else {
            return Err(format!(
                "still attached after {SETTLE:?}; it showed {:?}",
                self.shown()
            )
            .into());
        };
        if !self.closed_within(BOUND) {
            return Err(format!(
                "exited, but its output was still open after {BOUND:?}; it showed {:?}",
                self.shown()
            )
            .into());
        }
        Ok(status.code())
    }

    /// Whether its output closed within `within`.
    fn closed_within(&self, within: Duration) -> bool {
        let (shown, changed) = &*self.output;
        changed
            .wait_timeout_while(lock(shown), within, |seen| !seen.closed)
            .unwrap_or_else(PoisonError::into_inner)
            .0
            .closed
    }

    /// How it ended, if it did within `within`; one still running then is ended.
    fn ended_within(&mut self, within: Duration) -> Res<Option<ExitStatus>> {
        if self.status.is_none() {
            let ended = bazhen_test_signal::end_within(&mut self.child, within)?;
            self.status = Some(ended.map_or_else(|| self.child.wait(), Ok)?);
            return Ok(ended);
        }
        Ok(self.status)
    }
}

fn lock(shown: &Mutex<Shown>) -> std::sync::MutexGuard<'_, Shown> {
    shown.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Drop for Attached {
    /// Detaches, should a test have left it attached, and waits a while for it to go.
    fn drop(&mut self) {
        if self.status.is_none() {
            let _ = self.type_keys(DETACH);
            drop(self.keys.take());
            let _ = self.ended_within(BOUND);
        }
    }
}
