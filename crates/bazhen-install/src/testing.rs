//! What the tests here share.

use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use crate::places::{COPIED, PROGRAMS};

/// A folder of the test's own, its links resolved, removed when this drops.
#[derive(Debug)]
pub(crate) struct TempDir(PathBuf);

impl TempDir {
    pub(crate) fn new(name: &str) -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let own = format!("bz-install-{name}-{}-{n}", std::process::id());
        let dir = std::env::temp_dir().join(own);
        fs::create_dir(&dir).unwrap();
        Self(dir.canonicalize().unwrap())
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }

    /// A folder with the files of a Bazhen that say `text`, as an archive unpacks to.
    pub(crate) fn unpacked(&self, text: &str) -> PathBuf {
        let folder = self.0.join(format!("unpacked-{text}"));
        fs::create_dir(&folder).unwrap();
        for name in COPIED {
            let file = folder.join(name);
            fs::write(&file, format!("{name} {text}")).unwrap();
            let mode = if PROGRAMS.contains(&name) {
                0o755
            } else {
                0o644
            };
            fs::set_permissions(&file, fs::Permissions::from_mode(mode)).unwrap();
        }
        folder
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        // A directory left in the temp dir costs nothing a test would see.
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// The names in `folder`, in order.
pub(crate) fn names(folder: &Path) -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}
