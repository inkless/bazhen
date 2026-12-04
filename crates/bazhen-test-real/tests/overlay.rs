//! What `make test-real` puts over HEAD in its build context, read from a throwaway repository
//! with changes staged, unstaged, deleted, renamed and untracked.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use std::io;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use bazhen_test_real::context::{Error, Git, Overlay, build_context, is_inside, overlay};

const ODD: &str = "odd dir/a\nb.ts";
const CHANGED: [&str; 7] = [
    "added.ts",
    "kept.pem",
    "new.ts",
    ODD,
    "staged.ts",
    "unstaged.ts",
    "untracked/u.ts",
];
/// Deleted or renamed away, then ignored and secret.
const GONE: [&str; 6] = [
    "deleted.ts",
    "old.ts",
    "staged-gone.ts",
    "ignored.ts",
    "added.key",
    ".env",
];

/// A directory of the test's own, removed when it drops.
struct Scratch(PathBuf);

/// Tells apart the dirs of tests that share a process.
static SCRATCHES: AtomicUsize = AtomicUsize::new(0);

impl Scratch {
    fn new(name: &str) -> io::Result<Self> {
        let n = SCRATCHES.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("bz-{name}-{}-{n}", std::process::id()));
        // What a crashed run of this test left.
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir)?;
        Ok(Self(dir))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        // A dir left behind is the next run's to remove.
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// A repository with a commit of files, run by git with no config of the user's.
struct Repo {
    scratch: Scratch,
    git: Git,
}

impl Repo {
    fn new() -> Result<Self, Error> {
        let scratch = Scratch::new("overlay").map_err(io_error)?;
        let mut env: BTreeMap<OsString, OsString> = BTreeMap::new();
        for name in ["PATH", "HOME"] {
            if let Some(value) = std::env::var_os(name) {
                env.insert(name.into(), value);
            }
        }
        env.insert("GIT_CONFIG_GLOBAL".into(), "/dev/null".into());
        env.insert("GIT_CONFIG_NOSYSTEM".into(), "1".into());
        let repo = Self {
            scratch,
            git: Git::new(env),
        };
        repo.run(&["init", "--quiet", "--initial-branch=main"])?;
        repo.run(&["config", "user.email", "test@example.com"])?;
        repo.run(&["config", "user.name", "Test"])?;
        for file in [
            "staged.ts",
            "unstaged.ts",
            "deleted.ts",
            "staged-gone.ts",
            "old.ts",
            "kept.pem",
            ODD,
        ] {
            repo.write(file, &format!("{file} at HEAD\n"))?;
        }
        repo.write(".gitignore", "ignored.ts\n")?;
        repo.run(&["add", "--all"])?;
        repo.run(&["commit", "--quiet", "--message", "base"])?;
        Ok(repo)
    }

    fn top(&self) -> &Path {
        &self.scratch.0
    }

    fn run(&self, args: &[&str]) -> Result<(), Error> {
        let args: Vec<&std::ffi::OsStr> = args.iter().map(std::ffi::OsStr::new).collect();
        self.git.output(self.top(), &args).map(drop)
    }

    fn write(&self, file: &str, text: &str) -> Result<(), Error> {
        let path = self.top().join(file);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(io_error)?;
        }
        fs::write(path, text).map_err(io_error)
    }

    /// Every kind of change the worktree can hold against HEAD.
    fn change(&self) -> Result<(), Error> {
        self.write("staged.ts", "staged\n")?;
        self.run(&["add", "staged.ts"])?;
        self.write("unstaged.ts", "unstaged\n")?;
        fs::remove_file(self.top().join("deleted.ts")).map_err(io_error)?;
        self.run(&["rm", "--quiet", "staged-gone.ts"])?;
        self.run(&["mv", "old.ts", "new.ts"])?;
        self.write("added.ts", "added and staged\n")?;
        self.run(&["add", "added.ts"])?;
        self.write(ODD, "odd\n")?;
        self.write("untracked/u.ts", "untracked\n")?;
        self.write("ignored.ts", "ignored\n")?;
        self.write("kept.pem", "a secret HEAD already has\n")?;
        self.write("added.key", "a secret added and staged\n")?;
        self.run(&["add", "added.key"])?;
        self.write(".env", "SECRET=1\n")
    }

    fn context(&self) -> Result<(Scratch, PathBuf), Error> {
        let parent = Scratch::new("overlay-context").map_err(io_error)?;
        let (dir, _) = build_context(&self.git, self.top(), "HEAD", &parent.0, "ctx-")?;
        Ok((parent, dir))
    }
}

fn io_error(source: io::Error) -> Error {
    Error::Io {
        what: "the test's files".to_owned(),
        source,
    }
}

fn paths(files: &[&str]) -> Vec<PathBuf> {
    files.iter().map(PathBuf::from).collect()
}

fn sorted(mut files: Vec<PathBuf>) -> Vec<PathBuf> {
    files.sort();
    files
}

fn contents(root: &Path, files: &[&str]) -> Vec<Option<String>> {
    files
        .iter()
        .map(|file| fs::read_to_string(root.join(file)).ok())
        .collect()
}

#[test]
fn is_empty_for_a_worktree_that_matches_head() {
    let repo = Repo::new().unwrap();
    assert_eq!(overlay(&repo.git, repo.top()).unwrap(), Overlay::default());
}

#[test]
fn copies_what_is_staged_or_not_removes_what_is_deleted_or_renamed_away() {
    let repo = Repo::new().unwrap();
    repo.change().unwrap();
    let found = overlay(&repo.git, repo.top()).unwrap();
    assert_eq!(sorted(found.copy), sorted(paths(&CHANGED)));
    assert_eq!(sorted(found.remove), paths(&GONE[..3]));
    assert_eq!(found.skipped, paths(&["added.key", ".env"]));
}

#[test]
fn builds_a_context_whose_files_are_the_worktrees_not_heads() {
    let repo = Repo::new().unwrap();
    repo.change().unwrap();
    let (_parent, context) = repo.context().unwrap();
    assert_eq!(contents(&context, &CHANGED), contents(repo.top(), &CHANGED));
    assert_eq!(
        contents(&context, &GONE),
        [None, None, None, None, None, None]
    );
}

#[test]
fn removes_a_tracked_directorys_files_when_a_symlink_replaced_it_and_copies_links_as_links() {
    let repo = Repo::new().unwrap();
    let outside = Scratch::new("overlay-outside").unwrap();
    fs::write(outside.0.join("x.ts"), "outside\n").unwrap();
    repo.write("d/x.ts", "inside\n").unwrap();
    repo.run(&["add", "d/x.ts"]).unwrap();
    repo.run(&["commit", "--quiet", "--message", "d"]).unwrap();
    fs::remove_dir_all(repo.top().join("d")).unwrap();
    symlink(&outside.0, repo.top().join("d")).unwrap();
    symlink(outside.0.join("x.ts"), repo.top().join("f.ts")).unwrap();
    assert_eq!(
        overlay(&repo.git, repo.top()).unwrap(),
        Overlay {
            copy: paths(&["d", "f.ts"]),
            remove: paths(&["d/x.ts"]),
            skipped: vec![],
        }
    );
    let (_parent, context) = repo.context().unwrap();
    let is_link = |file: &str| {
        fs::symlink_metadata(context.join(file))
            .unwrap()
            .file_type()
            .is_symlink()
    };
    assert!(is_link("d"));
    assert!(is_link("f.ts"));
}

#[test]
fn replaces_a_link_head_has_with_the_worktrees_file_and_writes_nothing_where_it_pointed() {
    let repo = Repo::new().unwrap();
    let outside = Scratch::new("overlay-outside-target").unwrap();
    fs::write(outside.0.join("x.ts"), "outside\n").unwrap();
    symlink(outside.0.join("x.ts"), repo.top().join("f.ts")).unwrap();
    symlink(&outside.0, repo.top().join("d")).unwrap();
    repo.run(&["add", "f.ts", "d"]).unwrap();
    repo.run(&["commit", "--quiet", "--message", "links"])
        .unwrap();
    fs::remove_file(repo.top().join("f.ts")).unwrap();
    repo.write("f.ts", "the worktree's\n").unwrap();
    fs::remove_file(repo.top().join("d")).unwrap();
    repo.write("d/x.ts", "the worktree's too\n").unwrap();
    let (_parent, context) = repo.context().unwrap();
    assert_eq!(
        contents(&outside.0, &["x.ts"]),
        [Some("outside\n".to_owned())]
    );
    assert_eq!(fs::read_dir(&outside.0).unwrap().count(), 1);
    assert_eq!(
        contents(&context, &["f.ts", "d/x.ts"]),
        [
            Some("the worktree's\n".to_owned()),
            Some("the worktree's too\n".to_owned())
        ]
    );
    let is_link = |file: &str| {
        fs::symlink_metadata(context.join(file))
            .unwrap()
            .file_type()
            .is_symlink()
    };
    assert!(!is_link("f.ts"));
    assert!(!is_link("d"));
}

#[test]
fn tells_a_file_whose_directory_resolves_outside_the_repository_from_one_inside() {
    let repo = Repo::new().unwrap();
    let outside = Scratch::new("overlay-outside-dir").unwrap();
    symlink(&outside.0, repo.top().join("link")).unwrap();
    fs::create_dir(repo.top().join("..sneaky")).unwrap();
    let inside = |file: &str| is_inside(repo.top(), Path::new(file)).unwrap();
    assert!(inside("staged.ts"));
    assert!(inside("odd dir/x.ts"));
    assert!(inside("..sneaky/x.ts"));
    assert!(!inside("link/x.ts"));
}
