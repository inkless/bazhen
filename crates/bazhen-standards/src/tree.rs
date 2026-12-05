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
}

/// A tree held in memory.
#[derive(Debug, Default)]
pub struct MemTree {
    paths: BTreeSet<String>,
    files: BTreeMap<String, Vec<u8>>,
}

impl MemTree {
    pub fn insert(&mut self, path: &str, text: impl Into<Vec<u8>>) {
        self.paths.insert(path.to_owned());
        self.files.insert(path.to_owned(), text.into());
    }

    pub fn remove(&mut self, path: &str) {
        self.paths.remove(path);
        self.files.remove(path);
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
}

/// The repository's files as git sees them, tracked or not yet added but not ignored, that are
/// files on disk: a tracked file since deleted, and a link to a folder, are left out.
#[derive(Debug)]
pub struct RepoTree {
    root: PathBuf,
    paths: BTreeSet<String>,
}

impl RepoTree {
    /// # Errors
    ///
    /// git can't list the files, or names one in bytes that aren't UTF-8.
    pub fn list(root: &Path) -> io::Result<Self> {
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
        let paths = listed
            .split('\0')
            .filter(|path| {
                !path.is_empty() && fs::metadata(root.join(path)).is_ok_and(|m| m.is_file())
            })
            .map(str::to_owned)
            .collect();
        Ok(Self {
            root: root.to_path_buf(),
            paths,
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
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;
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
        assert!(tree.read("ignored").is_err());
    }
}
