//! What was on main: the tree at the branch's merge base with it, read through git, and what the
//! branch changed of it. The rules that hold what shipped compare two trees, so their tests hold
//! the base in memory.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::tree::Tree;

/// git's location variables, which a hook exports: dropped, so git reads this repository.
const GIT_LOCATION_VARS: [&str; 6] = [
    "GIT_DIR",
    "GIT_INDEX_FILE",
    "GIT_WORK_TREE",
    "GIT_PREFIX",
    "GIT_OBJECT_DIRECTORY",
    "GIT_COMMON_DIR",
];

/// git's mode for a link.
const LINK_MODE: &str = "120000";

fn git(root: &Path, args: &[&str]) -> Result<Vec<u8>, String> {
    let mut command = Command::new("git");
    command.args(args).current_dir(root).stdin(Stdio::null());
    for name in GIT_LOCATION_VARS {
        command.env_remove(name);
    }
    let out = command
        .output()
        .map_err(|error| format!("git didn't start: {error}"))?;
    if out.status.success() {
        Ok(out.stdout)
    } else {
        Err(format!(
            "git {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        ))
    }
}

/// The commit the branch is held to: its merge base with origin/main, or with main where there
/// is no origin/main, so commits that landed there after the branch forked never count as its own.
///
/// # Errors
///
/// Why there is none: no such branch, or a history too shallow to hold the fork.
pub fn merge_base(root: &Path) -> Result<String, String> {
    let target = if git(
        root,
        &["rev-parse", "--verify", "--quiet", "origin/main^{commit}"],
    )
    .is_ok()
    {
        "origin/main"
    } else {
        "main"
    };
    let found = git(root, &["merge-base", target, "HEAD"])?;
    String::from_utf8(found)
        .map(|commit| commit.trim().to_owned())
        .map_err(|_| "git merge-base named a commit that isn't UTF-8".to_owned())
}

/// The repository's files at a commit, as git holds them.
#[derive(Debug)]
pub struct BaseTree {
    root: PathBuf,
    paths: BTreeSet<String>,
    /// Each file's object, links included.
    objects: BTreeMap<String, String>,
    links: BTreeSet<String>,
}

impl BaseTree {
    /// The tree of `commit` in the repository at `root`.
    ///
    /// # Errors
    ///
    /// git can't list the tree, or names a path in bytes that aren't UTF-8.
    pub fn at(root: &Path, commit: &str) -> Result<Self, String> {
        let listed = git(root, &["ls-tree", "-r", "-z", "--full-tree", commit])?;
        let listed = String::from_utf8(listed)
            .map_err(|_| "git ls-tree named a path that isn't UTF-8".to_owned())?;
        let mut tree = Self {
            root: root.to_path_buf(),
            paths: BTreeSet::new(),
            objects: BTreeMap::new(),
            links: BTreeSet::new(),
        };
        for entry in listed.split('\0').filter(|entry| !entry.is_empty()) {
            // `<mode> <type> <object>\t<path>`; a submodule is a commit, and no file.
            let Some((head, path)) = entry.split_once('\t') else {
                return Err(format!(
                    "git ls-tree listed `{entry}`, which isn't an entry"
                ));
            };
            let mut fields = head.split(' ');
            let (Some(mode), Some(kind), Some(object)) =
                (fields.next(), fields.next(), fields.next())
            else {
                return Err(format!(
                    "git ls-tree listed `{entry}`, which isn't an entry"
                ));
            };
            if kind != "blob" {
                continue;
            }
            tree.objects.insert(path.to_owned(), object.to_owned());
            if mode == LINK_MODE {
                tree.links.insert(path.to_owned());
            } else {
                tree.paths.insert(path.to_owned());
            }
        }
        Ok(tree)
    }

    fn object(&self, path: &str) -> io::Result<Vec<u8>> {
        let object = self
            .objects
            .get(path)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "not in the tree"))?;
        git(&self.root, &["cat-file", "blob", object]).map_err(io::Error::other)
    }
}

impl Tree for BaseTree {
    fn paths(&self) -> &BTreeSet<String> {
        &self.paths
    }

    fn read(&self, path: &str) -> io::Result<Vec<u8>> {
        if !self.paths.contains(path) {
            return Err(io::Error::new(io::ErrorKind::NotFound, "not in the tree"));
        }
        self.object(path)
    }

    fn link(&self, path: &str) -> Option<String> {
        if !self.links.contains(path) {
            return None;
        }
        self.object(path)
            .ok()
            .and_then(|target| String::from_utf8(target).ok())
    }

    fn exists(&self, path: &str) -> bool {
        let folder = format!("{}/", path.trim_end_matches('/'));
        self.objects.contains_key(path) || self.objects.keys().any(|p| p.starts_with(&folder))
    }

    fn links(&self) -> BTreeSet<String> {
        self.links.clone()
    }
}

/// How the branch changed a file the base had, or added one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    Added,
    Removed,
    Edited,
}

/// Each file `held` takes that `now` changed from `base`, by path: one only `now` has is added,
/// one only `base` has removed, and one whose bytes differ edited. A file renamed is the one
/// removed and the other added. A file either tree can't read counts as edited.
pub fn changes(
    base: &dyn Tree,
    now: &dyn Tree,
    held: impl Fn(&str) -> bool,
) -> BTreeMap<String, Change> {
    let mut out = BTreeMap::new();
    for path in base.paths().iter().filter(|path| held(path)) {
        if !now.paths().contains(path) {
            out.insert(path.clone(), Change::Removed);
            continue;
        }
        match (base.read(path), now.read(path)) {
            (Ok(before), Ok(after)) if before == after => {}
            _ => {
                out.insert(path.clone(), Change::Edited);
            }
        }
    }
    for path in now.paths().iter().filter(|path| held(path)) {
        if !base.paths().contains(path) {
            out.insert(path.clone(), Change::Added);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::symlink;
    use std::time::{SystemTime, UNIX_EPOCH};

    use super::*;
    use crate::tree::MemTree;

    struct Scratch(PathBuf);

    impl Scratch {
        fn new() -> Self {
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let dir = std::env::temp_dir().join(format!(
                "bz-standards-history-{}-{nanos}",
                std::process::id()
            ));
            fs::create_dir(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).ok();
        }
    }

    fn run(dir: &Path, args: &[&str]) {
        git(dir, args).unwrap();
    }

    fn commit(dir: &Path, message: &str) {
        run(
            dir,
            &[
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@t",
                "-c",
                "commit.gpgsign=false",
                "-c",
                "core.hooksPath=/dev/null",
                "commit",
                "--quiet",
                "-m",
                message,
            ],
        );
    }

    #[test]
    fn reads_the_tree_where_the_branch_left_main_not_main_since() {
        let scratch = Scratch::new();
        let dir = &scratch.0;
        run(dir, &["init", "--quiet", "--initial-branch=main"]);
        fs::create_dir(dir.join("d")).unwrap();
        fs::write(dir.join("d/a"), "shipped").unwrap();
        symlink("d", dir.join("l")).unwrap();
        run(dir, &["add", "d/a", "l"]);
        commit(dir, "base");
        run(dir, &["switch", "--quiet", "-c", "branch"]);
        fs::write(dir.join("d/a"), "branch").unwrap();
        run(dir, &["add", "d/a"]);
        commit(dir, "branch");
        run(dir, &["switch", "--quiet", "main"]);
        fs::write(dir.join("d/b"), "later").unwrap();
        run(dir, &["add", "d/b"]);
        commit(dir, "main moves on");
        run(dir, &["switch", "--quiet", "branch"]);

        let base = BaseTree::at(dir, &merge_base(dir).unwrap()).unwrap();

        assert_eq!(base.paths().iter().collect::<Vec<_>>(), ["d/a"]);
        assert_eq!(base.read("d/a").unwrap(), b"shipped");
        assert!(base.read("d/b").is_err());
        assert_eq!(base.links(), ["l".to_owned()].into());
        assert_eq!(base.link("l").as_deref(), Some("d"));
        assert_eq!(base.link("d/a"), None);
        for path in ["d", "d/", "d/a", "l"] {
            assert!(base.exists(path), "{path}");
        }
        assert!(!base.exists("d/b"));
    }

    #[test]
    fn says_why_there_is_no_merge_base() {
        let scratch = Scratch::new();
        let dir = &scratch.0;
        run(dir, &["init", "--quiet", "--initial-branch=other"]);
        fs::write(dir.join("a"), "x").unwrap();
        run(dir, &["add", "a"]);
        commit(dir, "no main");
        assert!(merge_base(dir).unwrap_err().contains("merge-base"));
        assert!(BaseTree::at(dir, "nothing").is_err());
    }

    #[test]
    fn names_each_file_added_removed_or_edited_under_what_is_held() {
        let base: MemTree = [
            ("h/same", "x"),
            ("h/edited", "x"),
            ("h/gone", "x"),
            ("o/b", "x"),
        ]
        .into_iter()
        .collect();
        let now: MemTree = [
            ("h/same", "x"),
            ("h/edited", "y"),
            ("h/new", "x"),
            ("o/a", "x"),
        ]
        .into_iter()
        .collect();
        assert_eq!(
            changes(&base, &now, |path| path.starts_with("h/")),
            [
                ("h/edited".to_owned(), Change::Edited),
                ("h/gone".to_owned(), Change::Removed),
                ("h/new".to_owned(), Change::Added),
            ]
            .into()
        );
    }
}
