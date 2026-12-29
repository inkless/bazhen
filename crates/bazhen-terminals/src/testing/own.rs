//! What the tests of this crate share, each failing as a panic.

use std::sync::{Arc, Mutex};

use super::TempDir;
use crate::writer::Writer;

impl TempDir {
    pub(crate) fn new(name: &str) -> Self {
        Self::try_new(name).unwrap()
    }
}

/// The runtime a test runs on: tokio's, with a `block_on` compiled once for each type of answer,
/// not for each future (docs/standards/rust.md § Build profiles).
#[derive(Debug)]
pub(crate) struct Runtime(tokio::runtime::Runtime);

impl Runtime {
    pub(crate) fn block_on<T>(&self, future: impl Future<Output = T>) -> T {
        let future: std::pin::Pin<Box<dyn Future<Output = T> + '_>> = Box::pin(future);
        self.0.block_on(future)
    }
}

impl std::ops::Deref for Runtime {
    type Target = tokio::runtime::Runtime;

    fn deref(&self) -> &Self::Target {
        &self.0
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

pub(crate) fn runtime() -> Runtime {
    Runtime(logging_as_here().build().unwrap())
}

/// A runtime whose clock moves only as its timers come due, once nothing else can run.
pub(crate) fn paused() -> Runtime {
    Runtime(logging_as_here().start_paused(true).build().unwrap())
}

/// Makes every later write to `store` that appends an event of `kind`, an event type's name, fail
/// at that append.
pub(crate) async fn failing_appends(store: &Writer, kind: &str) {
    let sql = format!(
        "CREATE TEMP TRIGGER \"failing {kind}\" BEFORE INSERT ON events WHEN NEW.type = '{kind}'
         BEGIN SELECT RAISE(ABORT, 'an append this test fails'); END;"
    );
    store
        .run(move |s| s.write(|w| w.connection().execute_batch(&sql)))
        .await
        .unwrap()
        .unwrap();
}

/// What the daemon logs while it is set as the thread's subscriber.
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
    /// Captures what this thread logs until the guard drops, and what the threads of a
    /// `testing` runtime built meanwhile log.
    pub(crate) fn logging(&self) -> tracing::subscriber::DefaultGuard {
        let said = self.clone();
        let subscriber = tracing_subscriber::fmt()
            .with_ansi(false)
            .with_writer(move || said.clone())
            .finish();
        tracing::subscriber::set_default(subscriber)
    }

    /// As `logging`, at every level, the most verbose included.
    pub(crate) fn logging_everything(&self) -> tracing::subscriber::DefaultGuard {
        let said = self.clone();
        let subscriber = tracing_subscriber::fmt()
            .with_ansi(false)
            .with_max_level(tracing::Level::TRACE)
            .with_writer(move || said.clone())
            .finish();
        tracing::subscriber::set_default(subscriber)
    }

    /// Everything logged so far.
    pub(crate) fn text(&self) -> String {
        String::from_utf8_lossy(&self.0.lock().unwrap()).into_owned()
    }

    pub(crate) fn times(&self, text: &str) -> usize {
        String::from_utf8_lossy(&self.0.lock().unwrap())
            .matches(text)
            .count()
    }
}

/// Whether `future` is still waiting after one poll.
pub(crate) async fn waits<F: Future + Unpin>(future: &mut F) -> bool {
    tokio::select! {
        biased;
        _ = future => false,
        () = std::future::ready(()) => true,
    }
}
