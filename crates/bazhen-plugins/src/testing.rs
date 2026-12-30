//! What the crate's tests share.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

/// A directory of the test's own, removed when the test ends, whether or not it passed.
#[derive(Debug)]
pub(crate) struct TempDir(PathBuf);

impl TempDir {
    pub(crate) fn new(name: &str) -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        loop {
            let n = NEXT.fetch_add(1, Ordering::Relaxed);
            let name = format!("bz-plugins-{name}-{}-{n}", std::process::id());
            let dir = std::env::temp_dir().join(name);
            match std::fs::create_dir(&dir) {
                // Left by a test that was killed, in a process of the same number.
                Err(taken) if taken.kind() == std::io::ErrorKind::AlreadyExists => {}
                made => {
                    made.unwrap();
                    return Self(dir);
                }
            }
        }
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

/// The runtime a test runs on: tokio's, with a [`block_on`](Self::block_on) that is compiled once
/// for each type of answer, not for each future.
#[derive(Debug)]
pub(crate) struct Runtime(tokio::runtime::Runtime);

impl Runtime {
    /// Runs `future` to its end, as tokio's does.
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

impl From<tokio::runtime::Runtime> for Runtime {
    fn from(runtime: tokio::runtime::Runtime) -> Self {
        Self(runtime)
    }
}

/// One of a single thread, whose blocking threads log where the calling one does now.
pub(crate) fn runtime() -> Runtime {
    let here = tracing::dispatcher::get_default(Clone::clone);
    let built = tokio::runtime::Builder::new_current_thread()
        .on_thread_start(move || {
            // Dropping the guard would end the logging at once; the thread is this runtime's alone.
            std::mem::forget(tracing::dispatcher::set_default(&here));
        })
        .enable_all()
        .build();
    Runtime(built.unwrap())
}

/// A public key of a device that never signs, another each time.
pub(crate) fn a_key() -> [u8; 65] {
    static MADE: AtomicU64 = AtomicU64::new(0);
    let mut key = [0; 65];
    let made = MADE.fetch_add(1, Ordering::Relaxed);
    key[..8].copy_from_slice(&made.to_be_bytes());
    key
}
