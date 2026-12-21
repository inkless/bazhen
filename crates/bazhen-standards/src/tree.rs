use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The files a check reads, by their paths from the repository's root.
pub trait Tree {
    fn paths(&self) -> &BTreeSet<String>;
    /// # Errors
    ///
    /// The file can't be read, or the tree doesn't hold it.
    fn read(&self, path: &str) -> io::Result<Vec<u8>>;
    /// Where the link at `path` points, if a link is there.
    fn link(&self, path: &str) -> Option<String>;
    /// Whether git tracks a file or a link at `path`, or one under it: what a fresh checkout has.
    fn exists(&self, path: &str) -> bool;
    /// Every link the tree lists, to a file, a folder or nothing; one to a file is in `paths` too.
    fn links(&self) -> BTreeSet<String>;
}

/// Whether one of `entries`, the files and links a tree holds, is at `path` or under it.
pub(crate) fn holds<'a>(mut entries: impl Iterator<Item = &'a String>, path: &str) -> bool {
    let path = path
        .trim_end_matches('/')
        .split('/')
        .filter(|segment| *segment != ".")
        .collect::<Vec<_>>()
        .join("/");
    let folder = format!("{path}/");
    entries.any(|entry| *entry == path || entry.starts_with(&folder))
}

/// A tree held in memory.
#[derive(Debug, Default)]
pub struct MemTree {
    paths: BTreeSet<String>,
    files: BTreeMap<String, Vec<u8>>,
    links: BTreeMap<String, String>,
}

impl MemTree {
    pub fn insert(&mut self, path: &str, text: impl Into<Vec<u8>>) {
        self.paths.insert(path.to_owned());
        self.files.insert(path.to_owned(), text.into());
    }

    pub fn remove(&mut self, path: &str) {
        self.paths.remove(path);
        self.files.remove(path);
        self.links.remove(path);
    }

    /// Puts a link at `path` to `target`, which isn't one of the tree's files.
    pub fn link_to(&mut self, path: &str, target: &str) {
        self.links.insert(path.to_owned(), target.to_owned());
    }
}

impl<P: AsRef<str>, T: AsRef<[u8]>> FromIterator<(P, T)> for MemTree {
    fn from_iter<I: IntoIterator<Item = (P, T)>>(files: I) -> Self {
        let mut tree = Self::default();
        for (path, text) in files {
            tree.insert(path.as_ref(), text.as_ref());
        }
        tree
    }
}

impl Tree for MemTree {
    fn paths(&self) -> &BTreeSet<String> {
        &self.paths
    }

    fn read(&self, path: &str) -> io::Result<Vec<u8>> {
        self.files
            .get(path)
            .cloned()
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "not in the tree"))
    }

    fn link(&self, path: &str) -> Option<String> {
        self.links.get(path).cloned()
    }

    fn exists(&self, path: &str) -> bool {
        holds(self.links.keys().chain(&self.paths), path)
    }

    fn links(&self) -> BTreeSet<String> {
        self.links.keys().cloned().collect()
    }
}

/// The repository's files as git sees them, tracked or not yet added but not ignored, that are
/// files on disk: a tracked file since deleted, and a link to a folder, are left out. `exists`
/// counts only those git tracks, a staged file among them, and goes through a tracked link.
#[derive(Debug)]
pub struct RepoTree {
    root: PathBuf,
    paths: BTreeSet<String>,
    links: BTreeSet<String>,
    /// The files and links of those above that are in git's index.
    tracked: BTreeSet<String>,
}

/// What `git ls-files` lists in `root` under `which`.
fn listed(root: &Path, which: &str) -> io::Result<Vec<String>> {
    let out = Command::new("git")
        .args(["ls-files", "-z", which, "--exclude-standard"])
        .current_dir(root)
        .output()?;
    if !out.status.success() {
        return Err(io::Error::other(format!(
            "git ls-files failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        )));
    }
    let listed = String::from_utf8(out.stdout)
        .map_err(|_| io::Error::other("git ls-files named a path that isn't UTF-8"))?;
    Ok(listed
        .split('\0')
        .filter(|path| !path.is_empty())
        .map(str::to_owned)
        .collect())
}

/// The most links `exists` goes through on one path, so a loop of them ends.
const LINKS_FOLLOWED: usize = 8;

impl RepoTree {
    /// `path` with the first tracked link on its way replaced by where it points. None if no link
    /// is on its way, or the link points out of the tree.
    fn through_link(&self, path: &str) -> Option<String> {
        let (link, rest) = path
            .match_indices('/')
            .map(|(at, _)| path.split_at(at))
            .find(|(start, _)| self.links.contains(*start) && self.tracked.contains(*start))?;
        let target = self.link(link).filter(|target| !target.starts_with('/'))?;
        let mut out: Vec<&str> = link.split('/').collect();
        out.pop();
        for segment in target.split('/') {
            match segment {
                "" | "." => {}
                ".." => {
                    out.pop()?;
                }
                name => out.push(name),
            }
        }
        Some(out.join("/") + rest)
    }

    /// # Errors
    ///
    /// git can't list the files, or names one in bytes that aren't UTF-8.
    pub fn list(root: &Path) -> io::Result<Self> {
        let files = listed(root, "-co")?;
        let paths: BTreeSet<String> = files
            .iter()
            .filter(|path| fs::metadata(root.join(path)).is_ok_and(|m| m.is_file()))
            .cloned()
            .collect();
        let links: BTreeSet<String> = files
            .into_iter()
            .filter(|path| fs::symlink_metadata(root.join(path)).is_ok_and(|m| m.is_symlink()))
            .collect();
        let tracked = listed(root, "-c")?
            .into_iter()
            .filter(|path| paths.contains(path) || links.contains(path))
            .collect();
        Ok(Self {
            root: root.to_path_buf(),
            paths,
            links,
            tracked,
        })
    }
}

impl Tree for RepoTree {
    fn paths(&self) -> &BTreeSet<String> {
        &self.paths
    }

    fn read(&self, path: &str) -> io::Result<Vec<u8>> {
        if !self.paths.contains(path) {
            return Err(io::Error::new(io::ErrorKind::NotFound, "not in the tree"));
        }
        fs::read(self.root.join(path))
    }

    fn link(&self, path: &str) -> Option<String> {
        let target = fs::read_link(self.root.join(path)).ok()?;
        target.to_str().map(str::to_owned)
    }

    fn exists(&self, path: &str) -> bool {
        let mut path = path.trim_start_matches("./").to_owned();
        for _ in 0..=LINKS_FOLLOWED {
            if holds(self.tracked.iter(), &path) {
                return true;
            }
            let Some(followed) = self.through_link(&path) else {
                break;
            };
            path = followed;
        }
        false
    }

    fn links(&self) -> BTreeSet<String> {
        self.links.clone()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::os::unix::fs::symlink;
    use std::time::{SystemTime, UNIX_EPOCH};

    use super::*;

    pub(crate) struct Scratch(pub(crate) PathBuf);

    impl Scratch {
        pub(crate) fn new() -> Self {
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let dir =
                std::env::temp_dir().join(format!("bz-standards-{}-{nanos}", std::process::id()));
            fs::create_dir(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).ok();
        }
    }

    pub(crate) fn git(dir: &Path, args: &[&str]) {
        let status = Command::new("git")
            .args(args)
            .current_dir(dir)
            .status()
            .unwrap();
        assert!(status.success(), "git {args:?}");
    }

    #[test]
    fn lists_the_files_git_would_commit_that_are_files_on_disk() {
        let scratch = Scratch::new();
        let dir = &scratch.0;
        git(dir, &["init", "--quiet"]);
        fs::create_dir(dir.join("d")).unwrap();
        for file in [".gitignore", "tracked", "gone", "d/new file", "ignored"] {
            fs::write(dir.join(file), "x").unwrap();
        }
        fs::write(dir.join(".gitignore"), "ignored\n").unwrap();
        symlink("d", dir.join("folder-link")).unwrap();
        symlink("tracked", dir.join("file-link")).unwrap();
        git(
            dir,
            &["add", ".gitignore", "tracked", "gone", "folder-link"],
        );
        fs::remove_file(dir.join("gone")).unwrap();

        let tree = RepoTree::list(dir).unwrap();

        assert_eq!(
            tree.paths().iter().map(String::as_str).collect::<Vec<_>>(),
            [".gitignore", "d/new file", "file-link", "tracked"]
        );
        assert_eq!(tree.read("d/new file").unwrap(), b"x");
        assert!(tree.read("ignored").is_err());
        assert_eq!(
            tree.links().iter().map(String::as_str).collect::<Vec<_>>(),
            ["file-link", "folder-link"]
        );
        assert_eq!(tree.link("folder-link").as_deref(), Some("d"));
        assert_eq!(tree.link("tracked"), None);
    }

    #[test]
    fn holds_only_what_git_tracks_and_is_on_disk() {
        let scratch = Scratch::new();
        let dir = &scratch.0;
        git(dir, &["init", "--quiet"]);
        for folder in ["d", "built", "new", "empty"] {
            fs::create_dir(dir.join(folder)).unwrap();
        }
        for file in [".gitignore", "d/staged", "gone", "built/out", "new/file"] {
            fs::write(dir.join(file), "x").unwrap();
        }
        fs::write(dir.join(".gitignore"), "built/\n").unwrap();
        symlink("d", dir.join("folder-link")).unwrap();
        git(
            dir,
            &["add", ".gitignore", "d/staged", "gone", "folder-link"],
        );
        fs::remove_file(dir.join("gone")).unwrap();

        let tree = RepoTree::list(dir).unwrap();

        for path in ["d", "d/", "d/staged", "./d/staged", "folder-link"] {
            assert!(tree.exists(path), "{path}");
        }
        for path in [
            "built",
            "built/",
            "built/out",
            "new",
            "new/file",
            "empty",
            "gone",
            "nothing",
            "../d",
            "/tmp",
            "d/../.gitignore",
        ] {
            assert!(!tree.exists(path), "{path}");
        }
    }

    #[test]
    fn follows_the_links_git_tracks_to_what_it_tracks() {
        let scratch = Scratch::new();
        let dir = &scratch.0;
        git(dir, &["init", "--quiet"]);
        for folder in ["a", "a/b", "links"] {
            fs::create_dir(dir.join(folder)).unwrap();
        }
        fs::write(dir.join("a/b/staged"), "x").unwrap();
        fs::write(dir.join("a/b/new"), "x").unwrap();
        symlink("../a/./b", dir.join("links/up")).unwrap();
        symlink("links/up", dir.join("chain")).unwrap();
        symlink("loop", dir.join("loop")).unwrap();
        symlink("../../a", dir.join("links/out")).unwrap();
        symlink(dir.join("a"), dir.join("absolute")).unwrap();
        symlink("a", dir.join("new-link")).unwrap();
        git(
            dir,
            &["add", "a/b/staged", "links", "chain", "loop", "absolute"],
        );

        let tree = RepoTree::list(dir).unwrap();

        for path in ["links/up/staged", "./links/up/staged", "chain/staged"] {
            assert!(tree.exists(path), "{path}");
        }
        for path in [
            "links/up/new",
            "links/up/nothing",
            "loop/staged",
            "links/out/b/staged",
            "absolute/b/staged",
            "new-link/b/staged",
        ] {
            assert!(!tree.exists(path), "{path}");
        }
    }

    #[test]
    fn holds_links_and_folders_in_memory() {
        let mut tree: MemTree = [("a/b/c.md", "x"), ("ab", "y")].into_iter().collect();
        tree.link_to("l", "a");
        assert_eq!(tree.link("l").as_deref(), Some("a"));
        assert_eq!(tree.links(), ["l".to_owned()].into());
        assert_eq!(tree.link("a"), None);
        for path in ["a", "a/", "a/b", "a/b/c.md", "ab", "l"] {
            assert!(tree.exists(path), "{path}");
        }
        for path in ["a/b/c", "b", "a/c"] {
            assert!(!tree.exists(path), "{path}");
        }
        tree.remove("l");
        assert!(!tree.exists("l"));
        assert!(!tree.paths().contains("l"));
    }
}
