//! What a folder under the one served holds, for the human to choose a file of. An agent writes it,
//! and may put anything there, a whole checkout too: so only so much of it is looked at, and it is
//! gone through the nearest folders first.
//!
//! Each folder is opened as `/v1/files` opens a file, by a walk no link can turn, and read by that
//! handle. Only plain files are listed, by names a path can hold: a link, a hidden name and one that
//! isn't UTF-8 are left out. One that route refuses for who may write to it is listed all the same,
//! as it tells the human why.

use std::collections::VecDeque;
use std::fmt::Write as _;
use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};

use bazhen_fs_trust::open_beneath;
use bazhen_protocol::edge::MAX_SAFE_INTEGER;
use bazhen_protocol::folders::{FolderFile, FolderFiles};
use rustix::fs::{AtFlags, Dir, FileType, Stat, statat};
use rustix::io::Errno;

use crate::keep::{Rule, copied_from, copies_beside};
use crate::web::plain_name;

/// The most files listed.
const FILES: usize = 500;
/// The most entries looked at, whatever they are.
const LOOKED: usize = 5_000;
/// How many folders within folders are gone into.
const DEPTH: usize = 8;
/// The latest second `iso` can write, in the last days of the year 9999.
const LATEST: i64 = 253_402_207_200;

/// How much of what is below a folder is listed as in it. Either way a file's old versions are where
/// that file is, whatever folder they lie in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reach {
    /// The files directly in it.
    Own,
    /// All of it, the folders in it too.
    Whole,
}

/// A list as it is made.
struct Listing<'a> {
    /// The folder listed, below the one served.
    top: &'a Path,
    reach: Reach,
    first: &'a [&'a str],
    /// What old versions are kept by, which tells the files that hold them.
    rules: &'a [Rule],
    looked: usize,
    listed: FolderFiles,
}

/// The files in the folder at `below`, plain names under `root`, or in `root` itself where it is
/// empty, as far as `reach` says; `root` is by its canonical path. Those in its top named in `first`
/// come before the rest, by name, and those that hold old versions kept by `rules` are marked. None
/// where the folder isn't there, or something else is in its place.
///
/// # Errors
///
/// The disk's own, but for a folder closed to the daemon, of which it says only that it may hold
/// more.
pub(crate) fn list(
    root: &Path,
    below: &Path,
    reach: Reach,
    first: &[&str],
    rules: &[Rule],
) -> io::Result<FolderFiles> {
    let mut listing = Listing::of(below, reach, first, rules);
    listing.look(root)?;
    Ok(listing.listed)
}

/// The folder at `below` under `root`, or `root` itself, which is the user's own to place.
fn opened(root: &Path, below: &Path) -> io::Result<File> {
    if below.as_os_str().is_empty() {
        File::open(root)
    } else {
        open_beneath(root, below)
    }
}

/// Whether `err` says there is no such folder: nothing there, a link or a file on the way, or a
/// socket in its place, which Linux and macOS each refuse to open in their own words.
fn absent(err: &io::Error) -> bool {
    [
        Errno::NOENT,
        Errno::LOOP,
        Errno::NOTDIR,
        Errno::NXIO,
        Errno::OPNOTSUPP,
    ]
    .iter()
    .any(|errno| err.raw_os_error() == Some(errno.raw_os_error()))
}

impl<'a> Listing<'a> {
    /// One of the folder at `top`, with nothing looked at yet.
    fn of(top: &'a Path, reach: Reach, first: &'a [&'a str], rules: &'a [Rule]) -> Self {
        Self {
            top,
            reach,
            first,
            rules,
            looked: 0,
            listed: FolderFiles::default(),
        }
    }

    /// Lists the folder, under `root`: the folders in its top that it doesn't go into.
    fn look(&mut self, root: &Path) -> io::Result<VecDeque<PathBuf>> {
        let top = match opened(root, self.top) {
            Err(err) if absent(&err) => return Ok(VecDeque::new()),
            Err(err) if err.kind() == io::ErrorKind::PermissionDenied => {
                self.listed.more = true;
                return Ok(VecDeque::new());
            }
            top => top?,
        };
        if !top.metadata()?.is_dir() {
            return Ok(VecDeque::new());
        }
        // Looked up by name, so that no number of other files keeps them out.
        for name in self.first {
            if let Some(stat) = self.stat(&top, name) {
                self.file(Path::new(name), &stat);
            }
        }
        let mut folders = VecDeque::new();
        if self.folder(&top, Path::new(""), &mut folders).is_err() {
            self.listed.more = true;
        }
        if self.reach == Reach::Whole {
            self.within(root, folders);
            return Ok(VecDeque::new());
        }
        let beside = copies_beside(self.rules, self.top);
        let there = |at: &PathBuf| {
            at.iter()
                .next()
                .is_some_and(|at| folders.contains(&at.into()))
        };
        self.within(root, beside.into_iter().filter(there).collect());
        Ok(folders)
    }

    /// Whether the file at `path` below the top is listed as in it, being of `original`, below the
    /// folder served, where it holds old versions of that one.
    fn holds(&self, path: &Path, original: Option<&Path>) -> bool {
        match (self.reach, original) {
            (Reach::Own, Some(original)) => original.parent() == Some(self.top),
            (Reach::Own, None) => path.components().count() == 1,
            (Reach::Whole, Some(original)) => original.starts_with(self.top),
            (Reach::Whole, None) => true,
        }
    }

    /// Whether no more is to be looked at.
    fn full(&self) -> bool {
        self.looked >= LOOKED || self.listed.files.len() >= FILES
    }

    /// What `name` is in the folder `at`, a link as itself. One that is there and can't be told may
    /// be a file.
    fn stat(&mut self, at: &File, name: &str) -> Option<Stat> {
        let stat = statat(at, name, AtFlags::SYMLINK_NOFOLLOW);
        if stat.as_ref().is_err_and(|err| *err != Errno::NOENT) {
            self.listed.more = true;
        }
        stat.ok()
    }

    /// Lists what is in `folders`, below the top, and in the folders within them. An agent may have
    /// put a link in the place of one since it was seen, so each is opened from `root` anew.
    fn within(&mut self, root: &Path, mut folders: VecDeque<PathBuf>) {
        while let Some(folder) = folders.pop_front() {
            if self.full() {
                self.listed.more = true;
                break;
            }
            let gone_through = open_beneath(root, &self.top.join(&folder))
                .and_then(|handle| self.folder(&handle, &folder, &mut folders));
            if gone_through.is_err() {
                self.listed.more = true;
            }
        }
    }

    /// Lists the files of the folder `handle` is open on, `folder` below the top, and puts the
    /// folders in it at the end of `folders`.
    fn folder(
        &mut self,
        handle: &File,
        folder: &Path,
        folders: &mut VecDeque<PathBuf>,
    ) -> io::Result<()> {
        let mut names = Vec::new();
        for entry in Dir::read_from(handle)? {
            let entry = entry?;
            let name = entry.file_name();
            if matches!(name.to_bytes(), b"." | b"..") {
                continue;
            }
            if self.looked >= LOOKED {
                self.listed.more = true;
                break;
            }
            self.looked += 1;
            if let Some(name) = name.to_str().ok().filter(|name| plain_name(name)) {
                names.push((name.to_owned(), entry.file_type()));
            }
        }
        names.sort_unstable_by(|(a, _), (b, _)| a.cmp(b));
        for (name, kind) in names {
            let path = folder.join(&name);
            // A folder isn't asked about: it may be a disk an agent mounted, which never answers.
            if kind != FileType::Directory {
                let told = folder.as_os_str().is_empty() && self.first.contains(&name.as_str());
                if told {
                    continue;
                }
                let Some(stat) = self.stat(handle, &name) else {
                    continue;
                };
                // Some disks don't say in a folder's list what each entry is.
                if FileType::from_raw_mode(stat.st_mode) != FileType::Directory {
                    self.file(&path, &stat);
                    continue;
                }
            }
            if path.components().count() <= DEPTH {
                folders.push_back(path);
            } else {
                self.listed.more = true;
            }
        }
        Ok(())
    }

    /// Lists the file at `path` below the top, if it is a plain one and there is room. An agent can
    /// give a file any size and time: one the wire can't carry is told as the nearest it can, since
    /// a client refuses a whole list for it.
    fn file(&mut self, path: &Path, stat: &Stat) {
        if FileType::from_raw_mode(stat.st_mode) != FileType::RegularFile {
            return;
        }
        let whole = self.top.join(path);
        let original = copied_from(self.rules, &whole);
        if !self.holds(path, original.as_deref()) {
            return;
        }
        if self.listed.files.len() >= FILES {
            self.listed.more = true;
            return;
        }
        let Some((path, address)) = path.to_str().zip(address(&whole)) else {
            return;
        };
        self.listed.files.push(FolderFile {
            path: path.to_owned(),
            address,
            bytes: u64::try_from(stat.st_size)
                .unwrap_or_default()
                .min(MAX_SAFE_INTEGER),
            modified_at: crate::paired::iso(stat.st_mtime.clamp(0, LATEST) * 1_000),
            kept: original.is_some(),
        });
    }
}

/// `below` as `/v1/files/` takes it: each byte escaped but those that mean nothing in an address.
pub(crate) fn address(below: &Path) -> Option<String> {
    let mut address = String::new();
    for part in below {
        if !address.is_empty() {
            address.push('/');
        }
        for byte in part.to_str()?.bytes() {
            if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) {
                address.push(char::from(byte));
            } else {
                let _ = write!(address, "%{byte:02X}");
            }
        }
    }
    Some(address)
}

#[cfg(test)]
mod tests {
    use std::fs::{self, Permissions};
    use std::os::unix::ffi::OsStrExt as _;
    use std::os::unix::fs::{PermissionsExt as _, symlink};
    use std::os::unix::net::UnixListener;

    use super::*;
    use crate::testing::TempDir;

    /// A folder served, by its canonical path, with the task folder `t` in it.
    struct Served {
        _dir: TempDir,
        root: PathBuf,
    }

    impl Served {
        fn new() -> Self {
            let dir = TempDir::new("listed");
            let root = dir.path().canonicalize().unwrap();
            fs::create_dir(root.join("t")).unwrap();
            Self { _dir: dir, root }
        }

        /// Files of the task's folder, each holding its own path.
        fn write(&self, paths: &[&str]) {
            for path in paths {
                let whole = self.root.join("t").join(path);
                fs::create_dir_all(whole.parent().unwrap()).unwrap();
                fs::write(whole, path).unwrap();
            }
        }

        fn list(&self) -> FolderFiles {
            let rule = Rule::new("t/plan.md", "old/{date}.md", crate::keep::When::Daily).unwrap();
            list(
                &self.root,
                Path::new("t"),
                Reach::Whole,
                &["plan.md", "notes.md"],
                &[rule],
            )
            .unwrap()
        }

        fn paths(&self) -> Vec<String> {
            self.list()
                .files
                .into_iter()
                .map(|file| file.path)
                .collect()
        }
    }

    #[test]
    fn lists_the_files_told_of_then_the_top_s_then_the_nearest_folders_with_size_and_time() {
        let served = Served::new();
        served.write(&[
            "a/z/deep.md",
            "b/in.md",
            "a.md",
            "zz.md",
            "plan.md",
            "a/x.md",
            "a/plan.md",
        ]);
        let written = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_hours(24);
        let plan = File::options()
            .write(true)
            .open(served.root.join("t/plan.md"));
        plan.unwrap().set_modified(written).unwrap();
        assert_eq!(
            served.paths(),
            [
                "plan.md",
                "a.md",
                "zz.md",
                "a/plan.md",
                "a/x.md",
                "b/in.md",
                "a/z/deep.md"
            ]
        );
        let listed = served.list();
        assert_eq!(
            (listed.files.first(), listed.more),
            (
                Some(&FolderFile {
                    path: "plan.md".to_owned(),
                    address: "t/plan.md".to_owned(),
                    bytes: 7,
                    modified_at: "1970-01-02T00:00:00.000Z".to_owned(),
                    kept: false,
                }),
                false
            )
        );
    }

    #[test]
    fn marks_the_files_a_rule_made_and_no_other() {
        let served = Served::new();
        served.write(&[
            "plan.md",
            "old/2026-12-24.md",
            "old/why.md",
            "a/old/2026-12-24.md",
        ]);
        let files = served.list().files;
        let kept = files.iter().filter(|file| file.kept);
        assert_eq!(
            kept.map(|file| file.path.as_str()).collect::<Vec<_>>(),
            ["old/2026-12-24.md"]
        );
    }

    #[test]
    fn lists_a_folder_s_own_files_with_their_old_versions_and_leaves_those_out_of_every_other() {
        let served = Served::new();
        served.write(&[
            "plan.md",
            "old/2026-12-24.md",
            "old/why.md",
            "a/plan.md",
            "a/old/2026-12-24.md",
        ]);
        fs::write(served.root.join("top.md"), "t").unwrap();
        let rule = Rule::new("**/plan.md", "old/{date}.md", crate::keep::When::Daily).unwrap();
        let rules = [rule];
        let listed = |below: &str, reach| {
            let listed = list(&served.root, Path::new(below), reach, &[], &rules).unwrap();
            assert!(!listed.more);
            let files = listed.files.into_iter();
            files.map(|file| file.address).collect::<Vec<_>>()
        };
        assert_eq!(
            listed("t", Reach::Own),
            ["t/plan.md", "t/old/2026-12-24.md"]
        );
        assert_eq!(listed("t/old", Reach::Whole), ["t/old/why.md"]);
        assert_eq!(
            listed("t/a", Reach::Whole),
            ["t/a/plan.md", "t/a/old/2026-12-24.md"]
        );
        assert_eq!(listed("", Reach::Own), ["top.md"]);
    }

    #[test]
    fn tells_a_size_and_a_time_the_wire_can_t_carry_as_the_nearest_it_can() {
        let served = Served::new();
        served.write(&["a"]);
        let mut listing = Listing::of(Path::new("t"), Reach::Whole, &[], &[]);
        let top = File::open(served.root.join("t")).unwrap();
        let mut stat = listing.stat(&top, "a").unwrap();
        for (size, time) in [(1, -1), (i64::MAX, i64::MAX)] {
            stat.st_size = size;
            stat.st_mtime = time;
            listing.file(Path::new("a"), &stat);
        }
        let told = listing.listed.files.iter();
        assert_eq!(
            told.map(|file| (file.bytes, file.modified_at.as_str()))
                .collect::<Vec<_>>(),
            [
                (1, "1970-01-01T00:00:00.000Z"),
                (MAX_SAFE_INTEGER, "9999-12-30T22:00:00.000Z"),
            ]
        );
    }

    #[test]
    fn gives_each_odd_name_an_address_that_opens_that_very_file() {
        let served = Served::new();
        let odd = [
            "a b",
            "a#b",
            "a%2eb",
            "a?b",
            "a.b",
            "é&+;=\"<\n",
            "x%2Fy/%2e%2e",
        ];
        served.write(&odd);
        let listed = served.list().files;
        assert_eq!(listed.len(), odd.len());
        for file in listed {
            let below = crate::files::below(&file.address).unwrap();
            assert_eq!(
                fs::read_to_string(served.root.join(below)).unwrap(),
                file.path
            );
            let bare = |c: char| c.is_ascii_alphanumeric() || "-_.~%/".contains(c);
            assert!(file.address.chars().all(bare), "{}", file.address);
        }
    }

    #[test]
    fn leaves_out_links_sockets_hidden_names_and_those_no_address_can_hold() {
        let served = Served::new();
        served.write(&["kept.md", ".hidden", ".git/config", r"a\b"]);
        let beyond = served.root.join("beyond");
        fs::create_dir(&beyond).unwrap();
        fs::write(beyond.join("secret.md"), "s").unwrap();
        let top = served.root.join("t");
        symlink(&beyond, top.join("folder")).unwrap();
        symlink(beyond.join("secret.md"), top.join("notes.md")).unwrap();
        let _socket = UnixListener::bind(top.join("socket")).unwrap();
        // macOS takes no name that isn't UTF-8.
        let unnamed = top.join(std::ffi::OsStr::from_bytes(b"\xff.md"));
        let _ = fs::write(unnamed, "u");
        assert_eq!(
            (served.paths(), served.list().more),
            (vec!["kept.md".to_owned()], false)
        );
    }

    #[test]
    fn goes_into_no_link_put_in_the_place_of_a_folder_it_saw_and_says_so() {
        let served = Served::new();
        served.write(&["kept/in.md"]);
        fs::create_dir(served.root.join("beyond")).unwrap();
        fs::write(served.root.join("beyond/secret.md"), "s").unwrap();
        symlink(served.root.join("beyond"), served.root.join("t/swapped")).unwrap();
        let mut listing = Listing::of(Path::new("t"), Reach::Whole, &[], &[]);
        let seen = VecDeque::from(["swapped", "kept"].map(PathBuf::from));
        listing.within(&served.root, seen);
        let listed = listing.listed;
        let paths: Vec<_> = listed.files.iter().map(|file| file.path.as_str()).collect();
        assert_eq!((paths, listed.more), (vec!["kept/in.md"], true));
    }

    #[test]
    fn lists_nothing_for_a_folder_that_isn_t_there_or_has_something_else_in_its_place() {
        let served = Served::new();
        served.write(&["file"]);
        symlink(served.root.join("t"), served.root.join("link")).unwrap();
        let _socket = UnixListener::bind(served.root.join("socket")).unwrap();
        for below in ["none", "none/t", "link", "t/file", "t/file/x", "socket"] {
            let listed = list(&served.root, Path::new(below), Reach::Whole, &["file"], &[]);
            assert_eq!(listed.unwrap(), FolderFiles::default(), "{below}");
        }
    }

    #[test]
    fn says_there_may_be_more_where_a_folder_is_closed_to_it() {
        // Root reads past any mode.
        if rustix::process::geteuid().is_root() {
            return;
        }
        let served = Served::new();
        served.write(&["plan.md"]);
        let with = |below: &str, mode| {
            let folder = served.root.join(below);
            fs::set_permissions(&folder, Permissions::from_mode(mode)).unwrap();
            let listed = served.list();
            fs::set_permissions(&folder, Permissions::from_mode(0o755)).unwrap();
            (listed.files.len(), listed.more)
        };
        // Closed, only its names to be read, and only its files to be opened.
        assert_eq!(
            [0, 0o400, 0o100].map(|mode| with("t", mode)),
            [(0, true); 3]
        );
        served.write(&["a/in.md"]);
        assert_eq!(with("t/a", 0), (1, true));
    }

    #[test]
    fn stops_at_its_most_files_and_still_lists_those_told_of() {
        let served = Served::new();
        let many: Vec<String> = (0..FILES).map(|n| format!("a{n:04}")).collect();
        let many: Vec<&str> = many.iter().map(String::as_str).collect();
        served.write(&many);
        let exactly = served.list();
        assert_eq!((exactly.files.len(), exactly.more), (FILES, false));
        served.write(&["plan.md", "notes.md"]);
        let listed = served.list();
        assert_eq!((listed.files.len(), listed.more), (FILES, true));
        assert_eq!(listed.files[1].path, "notes.md");

        let served = Served::new();
        served.write(&many);
        served.write(&["z/one-more"]);
        let listed = served.list();
        assert_eq!((listed.files.len(), listed.more), (FILES, true));
    }

    #[test]
    fn looks_at_no_more_entries_and_no_deeper_than_its_limits_and_says_so() {
        let served = Served::new();
        let deepest = format!("{}in.md", "d/".repeat(DEPTH));
        served.write(&[&deepest]);
        let listed = served.list();
        assert_eq!((listed.files.len(), listed.more), (1, false));
        served.write(&[&format!("d/{deepest}")]);
        let listed = served.list();
        assert_eq!((listed.files.len(), listed.more), (1, true));
    }

    #[test]
    fn counts_each_entry_it_looks_at_also_those_it_leaves_out() {
        // macOS takes no name that isn't UTF-8.
        let kinds: &[&[u8]] = if cfg!(target_os = "macos") {
            &[b"a", b"."]
        } else {
            &[b"a", b".", b"\xff"]
        };
        for kind in kinds {
            let served = Served::new();
            served.write(&["plan.md", "z/last.md"]);
            for n in 0..LOOKED {
                let name = [kind, n.to_string().as_bytes()].concat();
                let folder = served
                    .root
                    .join("t")
                    .join(std::ffi::OsStr::from_bytes(&name));
                fs::create_dir(folder).unwrap();
            }
            let listed = served.list();
            assert_eq!((listed.files.len(), listed.more), (1, true), "{kind:?}");

            let mut listing = Listing::of(Path::new("t"), Reach::Whole, &[], &[]);
            let top = File::open(served.root.join("t")).unwrap();
            let mut folders = VecDeque::new();
            listing.folder(&top, Path::new(""), &mut folders).unwrap();
            assert_eq!(
                (listing.looked, listing.listed.more),
                (LOOKED, true),
                "{kind:?}"
            );
        }
    }
}
