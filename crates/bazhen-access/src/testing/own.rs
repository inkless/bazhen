//! What the tests of this crate share.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// A directory of the test's own, removed when the test ends, whether or not it passed.
#[derive(Debug)]
pub(crate) struct TempDir(PathBuf);

impl TempDir {
    pub(crate) fn new(name: &str) -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let own = format!("bz-access-{name}-{}-{n}", std::process::id());
        let dir = std::env::temp_dir().join(own);
        std::fs::create_dir(&dir).unwrap();
        Self(dir)
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        // A directory left in the temp dir costs nothing a test would see.
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A runtime whose every thread, its blocking ones included, logs where the calling thread does
/// now: a thread's own subscriber isn't its children's.
fn logging_as_here() -> tokio::runtime::Builder {
    let here = tracing::dispatcher::get_default(Clone::clone);
    let mut runtime = tokio::runtime::Builder::new_current_thread();
    runtime.enable_all().on_thread_start(move || {
        // Dropping the guard would end the logging at once; the thread is this runtime's alone.
        std::mem::forget(tracing::dispatcher::set_default(&here));
    });
    runtime
}

pub(crate) fn runtime() -> tokio::runtime::Runtime {
    logging_as_here().build().unwrap()
}

/// A runtime whose clock moves only as its timers come due, once nothing else can run.
pub(crate) fn paused() -> tokio::runtime::Runtime {
    logging_as_here().start_paused(true).build().unwrap()
}

/// What is logged while it is set as the thread's subscriber.
#[derive(Debug, Clone, Default)]
pub(crate) struct Said(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for Said {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Said {
    /// Captures what this thread logs until the guard drops, and what the threads of a `runtime`
    /// built meanwhile log.
    pub(crate) fn logging(&self) -> tracing::subscriber::DefaultGuard {
        let said = self.clone();
        let subscriber = tracing_subscriber::fmt()
            .with_ansi(false)
            .with_writer(move || said.clone())
            .finish();
        tracing::subscriber::set_default(subscriber)
    }

    pub(crate) fn times(&self, text: &str) -> usize {
        self.text().matches(text).count()
    }

    /// Everything logged so far.
    pub(crate) fn text(&self) -> String {
        String::from_utf8_lossy(&self.0.lock().unwrap()).into_owned()
    }
}

/// A gate blocking readings wait at until it opens.
#[derive(Default)]
pub(crate) struct Gate {
    open: std::sync::Mutex<bool>,
    opened: std::sync::Condvar,
    pub(crate) started: std::sync::atomic::AtomicUsize,
}

impl Gate {
    pub(crate) fn wait(&self) {
        self.started
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let mut open = self.open.lock().unwrap();
        while !*open {
            open = self.opened.wait(open).unwrap();
        }
    }

    pub(crate) fn open(&self) {
        *self
            .open
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = true;
        self.opened.notify_all();
    }

    /// Waits until `n` readings have started, letting the runtime's tasks run meanwhile.
    pub(crate) async fn started_by(&self, n: usize) {
        let by = std::time::Instant::now() + Duration::from_secs(10);
        while self.started.load(std::sync::atomic::Ordering::SeqCst) < n {
            assert!(std::time::Instant::now() < by, "{n} readings never started");
            tokio::task::yield_now().await;
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

/// Opens its gate when dropped, so a test that fails with readings still waiting ends.
pub(crate) struct Opens(pub(crate) std::sync::Arc<Gate>);

impl Drop for Opens {
    fn drop(&mut self) {
        self.0.open();
    }
}
