//! Git as the tests of worktrees run it: the real one, on settings of the tests' own.

use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use bazhen_harness::{BoxFuture, Output, RunError, RunPort};
use bazhen_worktrees::{Git, Plain};

use super::Failed;
use crate::worktrees::{aside, plain};

/// Git that others get on beside while each of its runs goes on, the longest for a folder with
/// `last` in its path.
#[derive(Debug)]
pub struct Slow {
    last: &'static str,
    now: AtomicUsize,
    most: AtomicUsize,
    ran: Mutex<Vec<Vec<String>>>,
}

struct SlowRun(Arc<Slow>, Plain);

impl Slow {
    pub fn new(last: &'static str) -> Arc<Self> {
        Arc::new(Self {
            last,
            now: AtomicUsize::new(0),
            most: AtomicUsize::new(0),
            ran: Mutex::default(),
        })
    }

    pub fn git(self: &Arc<Self>, home: &str) -> Git {
        Git::new(Arc::new(SlowRun(Arc::clone(self), plain(home))), aside)
    }

    /// The most that went on at once.
    pub fn most(&self) -> usize {
        self.most.load(Ordering::Relaxed)
    }

    /// The words of each run since this was last asked.
    pub fn ran(&self) -> Vec<Vec<String>> {
        std::mem::take(&mut *self.ran.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

impl RunPort for SlowRun {
    fn run<'a>(
        &'a self,
        argv: &'a [String],
        timeout: Duration,
    ) -> BoxFuture<'a, Result<Output, RunError>> {
        self.run_fed(argv, "", usize::MAX, timeout)
    }

    fn run_fed<'a>(
        &'a self,
        argv: &'a [String],
        input: &'a str,
        keep: usize,
        timeout: Duration,
    ) -> BoxFuture<'a, Result<Output, RunError>> {
        Box::pin(async move {
            let Self(slow, plain) = self;
            slow.ran
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(argv.to_vec());
            let now = slow.now.fetch_add(1, Ordering::Relaxed) + 1;
            slow.most.fetch_max(now, Ordering::Relaxed);
            let last = argv.iter().any(|word| word.contains(slow.last));
            for _ in 0..if last { 500 } else { 5 } {
                tokio::task::yield_now().await;
            }
            let ran = plain.run_fed(argv, input, keep, timeout).await;
            slow.now.fetch_sub(1, Ordering::Relaxed);
            ran
        })
    }

    fn run_holding<'a>(
        &'a self,
        argv: &'a [String],
        held: std::fs::File,
        timeout: Duration,
    ) -> BoxFuture<'a, Result<Output, RunError>> {
        self.1.run_holding(argv, held, timeout)
    }
}

/// What git answers `args` in the folder `at`.
///
/// # Errors
///
/// Running git, or what it said where it failed.
pub fn try_git(at: &Path, args: &[&str]) -> Result<String, Failed> {
    let at = at.to_string_lossy();
    let words: Vec<String> = ["git", "-C", &at]
        .iter()
        .chain(args)
        .map(|word| (*word).to_owned())
        .collect();
    let ran = super::Runtime::from(tokio::runtime::Builder::new_current_thread().build()?)
        .block_on(plain(&at).run(&words, Duration::MAX))?;
    if ran.code != Some(0) {
        return Err(ran.stderr.into());
    }
    Ok(ran.stdout.trim_end().to_owned())
}

/// Makes the folder `at` a git repository with one commit.
///
/// # Errors
///
/// As [`try_git`].
pub fn try_repository(at: &Path) -> Result<(), Failed> {
    try_git(at, &["init", "--quiet", "-b", "trunk"])?;
    try_git(at, &["commit", "--quiet", "--allow-empty", "-m", "one"])?;
    Ok(())
}
