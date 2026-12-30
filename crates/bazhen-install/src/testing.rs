//! What the tests here share.

use std::fs;
use std::io::Write as _;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use bazhen_client::layout::INSTALL_FILE;
use flate2::Compression;
use flate2::write::GzEncoder;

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

/// A tar as scripts/tar.ts writes one, and what a test has it say otherwise.
#[derive(Debug, Clone)]
pub(crate) struct Tar {
    /// Each file by its whole name in it.
    pub(crate) files: Vec<(String, Vec<u8>)>,
    /// Bytes of the first header, by where they are; its checksum counts them.
    pub(crate) set: Vec<(usize, u8)>,
    /// The files that aren't marked as ones to be run.
    pub(crate) unrun: Vec<&'static str>,
    /// The size that the first header says.
    pub(crate) size: Option<u64>,
}

/// The files of a release that say `text`, in `folder`.
pub(crate) fn archived(folder: &str, text: &str) -> Tar {
    let files = COPIED.into_iter().chain([INSTALL_FILE]);
    let files = files.map(|name| (format!("{folder}/{name}"), format!("{name} {text}").into()));
    Tar {
        files: files.collect(),
        set: Vec::new(),
        unrun: vec!["licences.txt", INSTALL_FILE],
        size: None,
    }
}

impl Tar {
    pub(crate) fn bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        for (at, (name, held)) in self.files.iter().enumerate() {
            let size = self.size.filter(|_| at == 0);
            let size = size.unwrap_or_else(|| u64::try_from(held.len()).unwrap());
            let mut header = [0; 512];
            let mut write = |at: usize, text: &str| {
                header[at..at + text.len()].copy_from_slice(text.as_bytes());
            };
            write(0, name);
            let is_unrun = self.unrun.iter().any(|own| name.ends_with(own));
            write(100, if is_unrun { "0000644" } else { "0000755" });
            write(108, "0000000");
            write(116, "0000000");
            write(124, &format!("{size:011o}"));
            write(136, "00000000000");
            write(148, "        ");
            write(156, "0");
            write(257, "ustar\x0000");
            for (at, byte) in self.set.iter().filter(|_| at == 0) {
                header[*at] = *byte;
            }
            let sum: u32 = header.iter().map(|byte| u32::from(*byte)).sum();
            header[148..155].copy_from_slice(format!("{sum:06o}\0").as_bytes());
            out.extend(header);
            out.extend(held);
            out.resize(out.len().next_multiple_of(512), 0);
        }
        out.resize(out.len() + 1024, 0);
        out
    }

    pub(crate) fn zipped(&self) -> Vec<u8> {
        let mut zip = GzEncoder::new(Vec::new(), Compression::fast());
        zip.write_all(&self.bytes()).unwrap();
        zip.finish().unwrap()
    }
}
