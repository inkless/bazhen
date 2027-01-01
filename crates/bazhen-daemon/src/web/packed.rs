//! The web build packed into one file, as `packBuild` in scripts/vite-plugins.ts writes it: a line
//! that says the format, a line for each file with its packed size and its path, an empty line, and
//! the files in that order, each gzipped.
//!
//! What a pack holds leaves here in two ways only, the ones `Packed` has: a file as the body of a
//! response, and the build's name, once it is seen to be a hash. The type that has its bytes is
//! private to this file.

use std::fmt;
use std::io::Read as _;
use std::ops::Range;
use std::path::Path;
use std::sync::Arc;

use super::File;
use axum::body::{Body, Bytes};
use flate2::read::GzDecoder;

/// The first line of a pack this reads.
const VERSION: &str = "bazhen page 1";

/// The build in this program. The file is empty in the repository, and so is this; only
/// scripts/build-daemon-packed.sh puts the web build there, for as long as it builds a daemon.
const PAGE: &[u8] = if cfg!(feature = "packed-page") {
    include_bytes!("../../page.pack")
} else {
    &[]
};

const _: () = assert!(
    cfg!(debug_assertions) || !cfg!(feature = "packed-page") || !PAGE.is_empty(),
    "a release that carries its page is built by `make build-daemon-packed`, which puts it there"
);

/// A packed build, as the rest of the daemon has it.
pub(crate) trait Packed: fmt::Debug + Send + Sync {
    /// Whether it holds a page to serve.
    fn has_page(&self) -> bool;
    /// The file at a request's path, and its type.
    fn file(&self, path: &str, gzip: bool) -> Option<File>;
    /// The name the build gives itself: a hash in hex.
    fn build(&self) -> Option<String>;
}

/// The build this program carries, if it was built with one.
pub(crate) fn in_program() -> Option<Arc<dyn Packed>> {
    carried(PAGE)
}

/// The build `packed` is, unless it is empty.
fn carried(packed: &'static [u8]) -> Option<Arc<dyn Packed>> {
    (!packed.is_empty()).then(|| read(packed))
}

/// The packed build `packed` is.
pub(crate) fn read(packed: impl Into<Bytes>) -> Arc<dyn Packed> {
    Arc::new(Pack::new(packed.into()))
}

struct Pack {
    packed: Bytes,
    /// Each file's path from the build's root, and where it is in `packed`. None of a pack that
    /// can't be read.
    files: Vec<(String, Range<usize>)>,
}

/// How many files it holds, and nothing of them.
impl fmt::Debug for Pack {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Pack")
            .field("files", &self.files.len())
            .finish_non_exhaustive()
    }
}

impl Pack {
    fn new(packed: Bytes) -> Self {
        let files = files(&packed).unwrap_or_default();
        Self { packed, files }
    }

    /// The file a request's path names as it was sent, byte for byte, by the rules of a build in a
    /// folder.
    fn compressed(&self, path: &str) -> Option<Bytes> {
        let path = super::inside(path)?;
        let (_, at) = self.files.iter().find(|(name, _)| name == path)?;
        Some(self.packed.slice(at.clone()))
    }

    fn unpacked(&self, path: &str) -> Option<Vec<u8>> {
        let mut file = Vec::new();
        GzDecoder::new(&self.compressed(path)?[..])
            .read_to_end(&mut file)
            .ok()?;
        Some(file)
    }
}

impl Packed for Pack {
    fn has_page(&self) -> bool {
        self.files.iter().any(|(name, _)| name == "index.html")
    }

    fn file(&self, path: &str, gzip: bool) -> Option<File> {
        let kind = super::content_type(Path::new(path));
        let vary = super::varies(path, Path::new(path), kind);
        let gzip = gzip && vary;
        let body = if gzip {
            Body::from(self.compressed(path)?)
        } else {
            Body::from(self.unpacked(path)?)
        };
        Some(File {
            kind,
            vary,
            gzip,
            body,
        })
    }

    fn build(&self) -> Option<String> {
        super::build_name(self.unpacked(super::BUILD_ID)?)
    }
}

/// Each file `packed` lists, and where it is. None where it isn't a pack, or its files don't take
/// up all that follows the list.
fn files(packed: &[u8]) -> Option<Vec<(String, Range<usize>)>> {
    let end = packed.windows(2).position(|two| two == b"\n\n")?;
    let mut lines = std::str::from_utf8(packed.get(..end)?).ok()?.split('\n');
    if lines.next()? != VERSION {
        return None;
    }
    let mut at = end.checked_add(2)?;
    let mut files = Vec::new();
    for line in lines {
        let (size, name) = line.split_once(' ')?;
        let next = at.checked_add(size.parse().ok()?)?;
        files.push((name.to_owned(), at..next));
        at = next;
    }
    (at == packed.len()).then_some(files)
}

#[cfg(test)]
pub(super) mod tests {
    use std::fmt::Write as _;
    use std::io::Write as _;

    use flate2::Compression;
    use flate2::write::GzEncoder;
    use proptest::prelude::*;

    use super::*;

    /// A pack of `files`, each a path and what it holds.
    fn pack(files: &[(String, Vec<u8>)]) -> Vec<u8> {
        let (mut list, mut held) = (VERSION.to_owned(), Vec::new());
        for (name, file) in files {
            let mut gzip = GzEncoder::new(Vec::new(), Compression::fast());
            gzip.write_all(file).unwrap();
            let file = gzip.finish().unwrap();
            write!(list, "\n{} {name}", file.len()).unwrap();
            held.extend(file);
        }
        [list.as_bytes(), b"\n\n", &held].concat()
    }

    /// The build at `root`, packed as the web build packs it: every plain file, and no link.
    pub(in crate::web) fn packed(root: &Path) -> Vec<u8> {
        let (mut folders, mut files) = (vec![root.to_path_buf()], Vec::new());
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(folder).unwrap() {
                let entry = entry.unwrap();
                let (kind, path) = (entry.file_type().unwrap(), entry.path());
                if kind.is_dir() {
                    folders.push(path);
                } else if kind.is_file() {
                    let name = path.strip_prefix(root).unwrap().to_str().unwrap();
                    files.push((name.to_owned(), std::fs::read(&path).unwrap()));
                }
            }
        }
        pack(&files)
    }

    fn small() -> Vec<u8> {
        pack(&[
            ("index.html".to_owned(), b"<p>page</p>".to_vec()),
            ("assets/a.js".to_owned(), b"run()".to_vec()),
        ])
    }

    #[test]
    fn unpacks_each_file_by_its_whole_path_alone() {
        let pack = Pack::new(small().into());
        assert_eq!(
            ["/index.html", "/assets/a.js", "/a.js", "/assets", "/"].map(|p| pack.unpacked(p)),
            [
                Some(b"<p>page</p>".to_vec()),
                Some(b"run()".to_vec()),
                None,
                None,
                None
            ]
        );
    }

    #[test]
    fn holds_no_page_when_it_is_cut_short_or_runs_on_or_is_of_another_format() {
        let whole = small();
        let longer = [&whole[..], b"x"].concat();
        let other = String::from_utf8_lossy(&whole[..13]).replace('1', "2");
        let other = [other.as_bytes(), &whole[13..]].concat();
        let page = |bytes: &[u8]| Pack::new(bytes.to_vec().into()).has_page();
        assert_eq!(
            [
                page(&whole),
                page(&whole[..whole.len() - 1]),
                page(&longer),
                page(&other),
                page(b""),
            ],
            [true, false, false, false, false]
        );
    }

    #[test]
    fn finds_nothing_at_a_file_whose_gzip_is_broken() {
        let mut bytes = small();
        let last = bytes.len() - 5;
        bytes[last] ^= 0xff;
        let pack = Pack::new(bytes.into());
        assert_eq!(
            [pack.has_page(), pack.unpacked("/assets/a.js").is_some()],
            [true, false]
        );
    }

    #[test]
    fn a_program_carries_no_page_unless_a_release_put_one_there() {
        let held = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/page.pack")).unwrap();
        assert_eq!((held.len(), in_program().is_none()), (0, true));
        assert_eq!(carried(b"x").map(|pack| pack.has_page()), Some(false));
    }

    #[test]
    fn says_in_debug_how_many_files_it_holds_and_nothing_of_them() {
        assert_eq!(format!("{:?}", read(small())), "Pack { files: 2, .. }");
    }

    proptest! {
        /// Whatever a pack's bytes, reading it ends, and each file it lists is within them.
        #[test]
        fn any_bytes_list_only_files_within_them(
            list in "(bazhen page 1|x)(\n[0-9]{1,20} [a-z.]{0,4}){0,4}\n\n",
            held in prop::collection::vec(any::<u8>(), 0..64),
        ) {
            let bytes = [list.as_bytes(), &held].concat();
            let size = bytes.len();
            for (_, at) in Pack::new(bytes.into()).files {
                prop_assert!(at.start <= at.end && at.end <= size);
            }
        }
    }
}
