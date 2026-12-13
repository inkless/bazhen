use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, Read as _};
use std::path::Path;
use std::process::Command;

use cap_std::ambient_authority;
use cap_std::fs::{Dir, OpenOptions, OpenOptionsExt as _};

/// The files a check reads, by their paths from the repository's root.
pub trait Tree {
    fn paths(&self) -> &BTreeSet<String>;
    /// # Errors
    ///
    /// The file can't be read, or the tree doesn't hold it.
    fn read(&self, path: &str) -> io::Result<Vec<u8>>;
    /// Where the link at `path` points, if a link is there.
    fn link(&self, path: &str) -> Option<String>;
    /// Whether a file or a folder is at `path`, tracked or not.
    fn exists(&self, path: &str) -> bool;
    /// Every link the tree lists, to a file, a folder or nothing; one to a file is in `paths` too.
    fn links(&self) -> BTreeSet<String>;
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
        let folder = format!("{}/", path.trim_end_matches('/'));
        self.links.contains_key(path)
            || self.paths.contains(path)
            || self.paths.iter().any(|p| p.starts_with(&folder))
    }

    fn links(&self) -> BTreeSet<String> {
        self.links.keys().cloned().collect()
    }
}

/// The repository's files as git sees them, tracked or not yet added but not ignored, that are
/// regular files within the root: deleted files and links to folders are left out of `paths`.
/// Relative links that stay within the root can be read; absolute and escaping links cannot.
#[derive(Debug)]
pub struct RepoTree {
    root: Dir,
    paths: BTreeSet<String>,
    links: BTreeSet<String>,
}

impl RepoTree {
    /// # Errors
    ///
    /// The root can't be opened, git can't list the files, or it names one in bytes that aren't UTF-8.
    pub fn list(root: &Path) -> io::Result<Self> {
        let directory = Dir::open_ambient_dir(root, ambient_authority())?;
        let out = Command::new("git")
            .args(["ls-files", "-z", "-co", "--exclude-standard"])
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
        let listed: Vec<&str> = listed.split('\0').filter(|path| !path.is_empty()).collect();
        let paths = listed
            .iter()
            .filter(|path| directory.is_file(path))
            .map(|path| (*path).to_owned())
            .collect();
        let links = listed
            .iter()
            .filter(|path| {
                directory
                    .symlink_metadata(path)
                    .is_ok_and(|m| m.is_symlink())
            })
            .map(|path| (*path).to_owned())
            .collect();
        Ok(Self {
            root: directory,
            paths,
            links,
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
        // Open beneath the held directory even if the listed file or an ancestor was replaced.
        // NONBLOCK keeps a replacement FIFO from hanging the check before metadata can reject it.
        let mut file = self.root.open_with(
            path,
            OpenOptions::new().read(true).custom_flags(libc::O_NONBLOCK),
        )?;
        if !file.metadata()?.is_file() {
            return Err(io::Error::other("not a regular file"));
        }
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)?;
        Ok(bytes)
    }

    fn link(&self, path: &str) -> Option<String> {
        let target = self.root.read_link_contents(path).ok()?;
        target.to_str().map(str::to_owned)
    }

    fn exists(&self, path: &str) -> bool {
        Path::new(path).components().all(|c| {
            matches!(
                c,
                std::path::Component::Normal(_) | std::path::Component::CurDir
            )
        }) && self.root.exists(path)
    }

    fn links(&self) -> BTreeSet<String> {
        self.links.clone()
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::symlink;
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    use super::*;

    struct Scratch(PathBuf);

    impl Scratch {
        fn new() -> Self {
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

    fn git(dir: &Path, args: &[&str]) {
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
        assert_eq!(tree.read("file-link").unwrap(), b"x");
        assert!(tree.read("ignored").is_err());
        // What is on disk, listed or not, links and folders included, is there; what is outside
        // the root isn't, however it is named.
        assert_eq!(
            tree.links().iter().map(String::as_str).collect::<Vec<_>>(),
            ["file-link", "folder-link"]
        );
        assert_eq!(tree.link("folder-link").as_deref(), Some("d"));
        assert_eq!(tree.link("tracked"), None);
        for path in ["d", "d/", "folder-link", "ignored", "./tracked"] {
            assert!(tree.exists(path), "{path}");
        }
        for path in ["gone", "nothing", "../d", "/tmp", "d/../tracked"] {
            assert!(!tree.exists(path), "{path}");
        }
    }

    #[test]
    fn refuses_reads_through_replaced_repository_paths() {
        let scratch = Scratch::new();
        let root = scratch.0.join("repo");
        let outside = scratch.0.join("outside");
        fs::create_dir_all(root.join("standards")).unwrap();
        fs::create_dir(&outside).unwrap();
        git(&root, &["init", "--quiet"]);
        for dir in [root.join("standards"), outside.clone()] {
            fs::write(dir.join("signals.toml"), "fixture").unwrap();
            fs::write(dir.join("tests.toml"), "fixture").unwrap();
        }
        let tree = RepoTree::list(&root).unwrap();

        let policy = root.join("standards/signals.toml");
        fs::remove_file(&policy).unwrap();
        symlink("../../outside/signals.toml", &policy).unwrap();
        let leaf = tree.read("standards/signals.toml");

        fs::rename(root.join("standards"), root.join("old-standards")).unwrap();
        symlink(&outside, root.join("standards")).unwrap();
        let ancestor = tree.read("standards/tests.toml");
        assert!(leaf.is_err() && ancestor.is_err(), "{leaf:?}, {ancestor:?}");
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
