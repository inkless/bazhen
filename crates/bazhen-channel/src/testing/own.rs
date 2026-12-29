//! What the tests of this crate share, each failing as a panic.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use serde_json::Value;
use tokio::net::UnixListener;

use super::{Server, try_accepted, try_heard, try_say};

/// A directory of the test's own, removed when the test ends, whether or not it passed.
#[derive(Debug)]
pub(crate) struct TempDir(PathBuf);

impl TempDir {
    pub(crate) fn new(name: &str) -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let own = format!("bz-channel-{name}-{}-{n}", std::process::id());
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

pub(crate) fn runtime() -> tokio::runtime::Runtime {
    let mut runtime = tokio::runtime::Builder::new_current_thread();
    runtime.enable_all().build().unwrap()
}

/// A runtime whose clock moves only as its timers come due, once nothing else can run.
pub(crate) fn paused() -> tokio::runtime::Runtime {
    let mut runtime = tokio::runtime::Builder::new_current_thread();
    runtime.enable_all().start_paused(true).build().unwrap()
}

/// `test` within `limit`, so a test that would wait forever on a reply fails instead.
pub(crate) async fn within<T>(limit: Duration, test: impl Future<Output = T>) -> T {
    tokio::time::timeout(limit, test)
        .await
        .unwrap_or_else(|_| panic!("the test still waits after {limit:?}"))
}

pub(crate) async fn bounded<T>(test: impl Future<Output = T>) -> T {
    within(Duration::from_secs(5), test).await
}

pub(crate) async fn accepted(listener: &UnixListener) -> Server {
    try_accepted(listener).await.unwrap()
}

pub(crate) async fn heard(server: &mut Server) -> Value {
    try_heard(server).await.unwrap()
}

pub(crate) async fn say(server: &mut Server, value: Value) {
    try_say(server, &value).await.unwrap();
}

/// Asserts that neither `{:?}` nor `{:#?}` of `value` shows `s3cret`, the secret each test puts in
/// what it hides, as text or as a derive would show its bytes, and that `{:?}` shows each of
/// `shows`, so a `Debug` that showed nothing fails too.
pub(crate) fn hides_the_secret(value: &impl std::fmt::Debug, shows: &[&str]) {
    let flat = format!("{value:?}");
    for text in [&flat, &format!("{value:#?}")] {
        let squashed: String = text.split_whitespace().collect();
        assert!(!squashed.contains("115,51,99,114,101,116"), "{text}");
        assert!(!text.contains("s3cret"), "{text}");
    }
    for part in shows {
        assert!(flat.contains(part), "{part} in {flat}");
    }
}
