//! A process's two cgroups in a cgroup delegated to it: one it moves itself into, and one beside it,
//! under caps, for what it starts. Past the child's cap the kernel kills only in the child's
//! cgroup, so memory a killed process leaves charged there, a moment after it has gone from the
//! task list, can't take the parent as a second kill: the parent charges the cgroup above, whose
//! limit leaves it room.

use std::fs::{self, OpenOptions};
use std::io::{self, Write as _};
use std::os::fd::OwnedFd;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

mod join;

/// Where cgroup v2 is mounted, as systemd mounts it.
pub const CGROUP_ROOT: &str = "/sys/fs/cgroup";

/// The names of the two cgroups: the parent's own, and its child's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Leaves {
    pub own: &'static str,
    pub child: &'static str,
}

impl Leaves {
    /// A terminal's: its holder, and the terminal's child.
    pub const TERMINAL: Self = Self {
        own: "holder",
        child: "terminal",
    };

    /// The cgroup `cgroup` is one of the two leaves of, or `cgroup` itself when it is neither.
    #[must_use]
    pub fn scope_of<'a>(&self, cgroup: &'a str) -> &'a str {
        [self.own, self.child]
            .iter()
            .find_map(|leaf| cgroup.strip_suffix(leaf)?.strip_suffix('/'))
            .unwrap_or(cgroup)
    }
}

/// The caps the child's cgroup gets, in bytes; `None` leaves the kernel's default, no limit.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Caps {
    pub memory_max: Option<u64>,
    pub swap_max: Option<u64>,
}

/// The unified-hierarchy cgroup a `/proc/<pid>/cgroup` names.
#[must_use]
pub fn cgroup_of(text: &[u8]) -> Option<&str> {
    text.split(|b| *b == b'\n').find_map(|line| {
        let path = std::str::from_utf8(line.strip_prefix(b"0::")?).ok()?;
        (path.starts_with('/') && !path.contains(char::is_whitespace)).then_some(path)
    })
}

/// Where a child goes as it starts: its cgroup's `cgroup.procs`, open to write, or nowhere, for a
/// child that stays in its parent's cgroup.
#[derive(Debug, Clone, Default)]
pub struct ChildCgroup(Option<Arc<OwnedFd>>);

impl ChildCgroup {
    #[must_use]
    pub const fn none() -> Self {
        Self(None)
    }

    /// The cgroup whose `cgroup.procs` is `procs`, open to write.
    #[must_use]
    pub fn at(procs: OwnedFd) -> Self {
        Self(Some(Arc::new(procs)))
    }

    /// The cgroup at `dir`, by its `cgroup.procs`.
    ///
    /// # Errors
    ///
    /// When `cgroup.procs` can't be opened to write, naming it.
    pub fn open(dir: &Path) -> io::Result<Self> {
        let procs = dir.join("cgroup.procs");
        Kernel.open(&procs).map(Self::at).map_err(at(&procs))
    }

    #[must_use]
    pub const fn is_none(&self) -> bool {
        self.0.is_none()
    }

    /// Puts what `command` spawns into this cgroup between fork and exec, so that it and all it
    /// starts are charged and capped there from before its `exec`. The command holds the
    /// descriptor open, so a spawn never writes to a descriptor closed and reused since.
    pub fn join_on_spawn(&self, command: &mut Command) {
        if let Some(procs) = &self.0 {
            join::on_spawn(command, Arc::clone(procs));
        }
    }
}

/// The cgroup this process runs in, under the mount, other than the root.
///
/// # Errors
///
/// When this isn't Linux, `/proc/self/cgroup` can't be read, or it names no cgroup of its own.
pub fn own_cgroup() -> io::Result<PathBuf> {
    if !cfg!(target_os = "linux") {
        return Err(io::Error::other("cgroups take Linux"));
    }
    let text = fs::read("/proc/self/cgroup")?;
    let path = cgroup_of(&text)
        .filter(|path| *path != "/")
        .ok_or_else(|| {
            io::Error::other(format!(
                "no cgroup v2 path of its own in {:?}",
                String::from_utf8_lossy(&text)
            ))
        })?;
    Ok(Path::new(CGROUP_ROOT).join(path.trim_start_matches('/')))
}

/// Moves this process into `leaves.own` in `scope`, a cgroup delegated to it, and makes
/// `leaves.child` beside it under `caps`.
///
/// # Errors
///
/// When the tree refuses a step, as it does in a cgroup not delegated to this user, naming the
/// file it refused.
pub fn make_leaves(scope: &Path, leaves: Leaves, caps: Caps) -> io::Result<ChildCgroup> {
    make_leaves_in(&mut Kernel, scope, leaves, caps).map(ChildCgroup::at)
}

/// What making the two cgroups asks of the cgroup tree.
trait Tree {
    fn make(&mut self, dir: &Path) -> io::Result<()>;
    fn write(&mut self, file: &Path, text: &str) -> io::Result<()>;
    fn open(&mut self, file: &Path) -> io::Result<OwnedFd>;
}

#[derive(Debug)]
struct Kernel;

impl Tree for Kernel {
    fn make(&mut self, dir: &Path) -> io::Result<()> {
        fs::create_dir(dir)
    }

    fn write(&mut self, file: &Path, text: &str) -> io::Result<()> {
        OpenOptions::new()
            .write(true)
            .open(file)?
            .write_all(text.as_bytes())
    }

    fn open(&mut self, file: &Path) -> io::Result<OwnedFd> {
        Ok(OpenOptions::new().write(true).open(file)?.into())
    }
}

fn at(path: &Path) -> impl FnOnce(io::Error) -> io::Error + use<> {
    let path = path.to_owned();
    move |e| io::Error::new(e.kind(), format!("{}: {e}", path.display()))
}

fn make_leaves_in(
    tree: &mut impl Tree,
    scope: &Path,
    leaves: Leaves,
    caps: Caps,
) -> io::Result<OwnedFd> {
    let own = scope.join(leaves.own);
    tree.make(&own).map_err(at(&own))?;
    // A cgroup with processes of its own can't hand a controller to its children.
    let procs = own.join("cgroup.procs");
    tree.write(&procs, "0").map_err(at(&procs))?;
    let control = scope.join("cgroup.subtree_control");
    tree.write(&control, "+memory").map_err(at(&control))?;
    let child = scope.join(leaves.child);
    tree.make(&child).map_err(at(&child))?;
    for (file, cap) in [
        ("memory.max", caps.memory_max),
        ("memory.swap.max", caps.swap_max),
    ] {
        if let Some(bytes) = cap {
            let file = child.join(file);
            tree.write(&file, &bytes.to_string()).map_err(at(&file))?;
        }
    }
    let procs = child.join("cgroup.procs");
    tree.open(&procs).map_err(at(&procs))
}

#[cfg(test)]
mod tests {
    use std::fs::File;
    use std::io;
    use std::os::fd::OwnedFd;
    use std::path::{Path, PathBuf};

    use super::{Caps, Leaves, Tree, cgroup_of, make_leaves_in};

    #[derive(Debug, PartialEq, Eq)]
    enum Step {
        Make(PathBuf),
        Write(PathBuf, String),
        Open(PathBuf),
    }

    #[derive(Debug, Default)]
    struct Fake {
        steps: Vec<Step>,
        refuse: Option<PathBuf>,
    }

    impl Fake {
        fn step(&mut self, path: &Path, step: Step) -> io::Result<()> {
            self.steps.push(step);
            if self.refuse.as_deref() == Some(path) {
                return Err(io::Error::from(io::ErrorKind::PermissionDenied));
            }
            Ok(())
        }
    }

    impl Tree for Fake {
        fn make(&mut self, dir: &Path) -> io::Result<()> {
            self.step(dir, Step::Make(dir.to_owned()))
        }

        fn write(&mut self, file: &Path, text: &str) -> io::Result<()> {
            self.step(file, Step::Write(file.to_owned(), text.to_owned()))
        }

        fn open(&mut self, file: &Path) -> io::Result<OwnedFd> {
            self.step(file, Step::Open(file.to_owned()))?;
            Ok(File::open("/dev/null")?.into())
        }
    }

    const SCOPE: &str = "/sys/fs/cgroup/a.slice/t.scope";
    const LEAVES: Leaves = Leaves {
        own: "parent",
        child: "child",
    };

    fn at(path: &str) -> PathBuf {
        Path::new(SCOPE).join(path)
    }

    const fn caps(memory_max: Option<u64>, swap_max: Option<u64>) -> Caps {
        Caps {
            memory_max,
            swap_max,
        }
    }

    #[test]
    fn moves_the_parent_out_before_it_hands_down_memory_and_caps_only_the_child() {
        let mut tree = Fake::default();
        make_leaves_in(
            &mut tree,
            Path::new(SCOPE),
            LEAVES,
            caps(Some(128 << 20), Some(0)),
        )
        .unwrap();
        assert_eq!(
            tree.steps,
            [
                Step::Make(at("parent")),
                Step::Write(at("parent/cgroup.procs"), "0".to_owned()),
                Step::Write(at("cgroup.subtree_control"), "+memory".to_owned()),
                Step::Make(at("child")),
                Step::Write(at("child/memory.max"), "134217728".to_owned()),
                Step::Write(at("child/memory.swap.max"), "0".to_owned()),
                Step::Open(at("child/cgroup.procs")),
            ]
        );
    }

    #[test]
    fn leaves_a_cap_it_isn_t_given_as_the_kernel_s_default() {
        let mut tree = Fake::default();
        make_leaves_in(&mut tree, Path::new(SCOPE), LEAVES, caps(None, None)).unwrap();
        assert!(
            !tree
                .steps
                .iter()
                .any(|step| matches!(step, Step::Write(file, _) if file.starts_with(at("child")))),
            "{:?}",
            tree.steps
        );
    }

    #[test]
    fn stops_at_the_first_step_the_tree_refuses_and_names_its_file() {
        let mut tree = Fake {
            refuse: Some(at("cgroup.subtree_control")),
            ..Fake::default()
        };
        let refused =
            make_leaves_in(&mut tree, Path::new(SCOPE), LEAVES, caps(Some(1), None)).unwrap_err();
        assert_eq!(refused.kind(), io::ErrorKind::PermissionDenied);
        assert!(
            refused
                .to_string()
                .contains("t.scope/cgroup.subtree_control"),
            "{refused}"
        );
        assert_eq!(tree.steps.len(), 3);
    }

    #[test]
    fn reads_the_unified_cgroup_alone() {
        let cases: [(&[u8], Option<&str>); 6] = [
            (b"0::/a.slice/t.scope\n", Some("/a.slice/t.scope")),
            (b"1:name=systemd:/x\n0::/a/b\n", Some("/a/b")),
            (b"0::/\n", Some("/")),
            (b"0::a/b\n", None),
            (b"1:memory:/x\n", None),
            (b"", None),
        ];
        for (text, path) in cases {
            assert_eq!(cgroup_of(text), path, "{text:?}");
        }
    }

    #[test]
    fn reads_a_leaf_as_its_scope_and_anything_else_as_itself() {
        let leaves = Leaves::TERMINAL;
        assert_eq!(leaves.scope_of("/a/t.scope/holder"), "/a/t.scope");
        assert_eq!(leaves.scope_of("/a/t.scope/terminal"), "/a/t.scope");
        assert_eq!(leaves.scope_of("/a/t.scope"), "/a/t.scope");
        assert_eq!(leaves.scope_of("/a/t.scope/xholder"), "/a/t.scope/xholder");
        assert_eq!(leaves.scope_of("holder"), "holder");
    }
}
