//! What the tests of the terminals and shells, and those of the crates above, share beyond the
//! fakes, which stand beside what each stands in for. Compiled only in tests: under the `testing`
//! feature, which a shipped build never turns on.

#[cfg(test)]
mod own;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

#[cfg(test)]
pub(crate) use own::*;

/// Why a part couldn't be built, or didn't do what a test asked of it.
pub type Failed = Box<dyn std::error::Error + Send + Sync>;

/// A directory of the test's own, removed when the test ends, whether or not it passed.
#[derive(Debug)]
pub struct TempDir(PathBuf);

impl TempDir {
    pub(crate) fn try_new(name: &str) -> Result<Self, Failed> {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        loop {
            let n = NEXT.fetch_add(1, Ordering::Relaxed);
            let own = format!("bz-terminals-{name}-{}-{n}", std::process::id());
            let dir = std::env::temp_dir().join(own);
            match std::fs::create_dir(&dir) {
                // Left by a test that was killed, in a process of the same number.
                Err(taken) if taken.kind() == std::io::ErrorKind::AlreadyExists => {}
                made => {
                    made?;
                    return Ok(Self(dir));
                }
            }
        }
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        // A directory left in the temp dir costs nothing a test would see.
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
