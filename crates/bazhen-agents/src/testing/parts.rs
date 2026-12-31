//! What the tests of the agents share with those of what is served over them.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// A public key of a device that never signs, another each time.
pub fn a_key() -> [u8; 65] {
    static MADE: AtomicU64 = AtomicU64::new(0);
    let made = MADE.fetch_add(1, Ordering::Relaxed).to_be_bytes();
    let mut key = [0; 65];
    for (to, from) in key.iter_mut().zip(made) {
        *to = from;
    }
    key
}

/// What the daemon logs while it is set as the thread's subscriber.
#[derive(Debug, Clone, Default)]
pub struct Said(Arc<Mutex<String>>);

impl std::io::Write for Said {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.held().push_str(&String::from_utf8_lossy(buf));
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Said {
    fn held(&self) -> MutexGuard<'_, String> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Captures what this thread logs until the guard drops, and what the threads of a
    /// `testing` runtime built meanwhile log.
    pub fn logging(&self) -> tracing::subscriber::DefaultGuard {
        let said = self.clone();
        let subscriber = tracing_subscriber::fmt()
            .with_ansi(false)
            .with_writer(move || said.clone())
            .finish();
        tracing::subscriber::set_default(subscriber)
    }

    /// As `logging`, at every level, the most verbose included.
    pub fn logging_everything(&self) -> tracing::subscriber::DefaultGuard {
        let said = self.clone();
        let subscriber = tracing_subscriber::fmt()
            .with_ansi(false)
            .with_max_level(tracing::Level::TRACE)
            .with_writer(move || said.clone())
            .finish();
        tracing::subscriber::set_default(subscriber)
    }

    /// Everything logged so far.
    pub fn text(&self) -> String {
        self.held().clone()
    }

    pub fn times(&self, text: &str) -> usize {
        self.held().matches(text).count()
    }
}

/// Whether `future` is still waiting after one poll.
pub async fn waits<F: Future + Unpin>(future: &mut F) -> bool {
    tokio::select! {
        biased;
        _ = future => false,
        () = std::future::ready(()) => true,
    }
}
