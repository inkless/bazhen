//! A contained holder's two cgroups. The daemon delegates the terminal's scope to the holder, which
//! moves itself into `holder` and makes `terminal` beside it, under the terminal's caps, for its
//! child. Past its cap the kernel then kills only what is in `terminal`, and memory a killed child
//! leaves charged there can't take the holder too.

use std::fs::{self, OpenOptions};
use std::io::{self, Write as _};
use std::os::fd::{AsFd as _, BorrowedFd, OwnedFd};
use std::path::{Path, PathBuf};

use bazhen_holder_proto::body::{Containment, Count};

/// Where cgroup v2 is mounted, as systemd mounts it.
const CGROUP_ROOT: &str = "/sys/fs/cgroup";
/// The holder's own cgroup in its scope.
pub const HOLDER_CGROUP: &str = "holder";
/// Its child's, and everything the child starts.
pub const TERMINAL_CGROUP: &str = "terminal";

/// Where a terminal's child goes as it starts: `terminal`'s `cgroup.procs`, open to write. None
/// for a holder that isn't contained, whose child stays in the holder's cgroup.
#[derive(Debug)]
pub struct ChildCgroup(Option<OwnedFd>);

impl ChildCgroup {
    pub const fn none() -> Self {
        Self(None)
    }

    /// The cgroup whose `cgroup.procs` is `procs`, open to write.
    pub const fn at(procs: OwnedFd) -> Self {
        Self(Some(procs))
    }

    pub fn procs(&self) -> Option<BorrowedFd<'_>> {
        self.0.as_ref().map(|fd| fd.as_fd())
    }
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

/// Moves this process into `holder` in the cgroup it runs in, and makes `terminal` beside it under
/// `caps`.
///
/// # Errors
///
/// When this isn't Linux, the cgroup can't be read, or the tree refuses a step, as it does in a
/// scope not delegated to this user.
pub fn contain(caps: Containment) -> io::Result<ChildCgroup> {
    if !cfg!(target_os = "linux") {
        return Err(io::Error::other("containment takes Linux's cgroups"));
    }
    let own = fs::read_to_string("/proc/self/cgroup")?;
    let cgroup =
        unified(&own).ok_or_else(|| io::Error::other(format!("no cgroup v2 path in {own:?}")))?;
    contain_in(&mut Kernel, &Path::new(CGROUP_ROOT).join(cgroup), caps)
}

/// The cgroup v2 path in `/proc/self/cgroup`'s text, relative to the mount.
pub fn unified(text: &str) -> Option<&str> {
    text.lines()
        .find_map(|line| line.strip_prefix("0::/"))
        .filter(|path| !path.is_empty())
}

fn contain_in(tree: &mut impl Tree, scope: &Path, caps: Containment) -> io::Result<ChildCgroup> {
    let at = |path: PathBuf| {
        move |e: io::Error| io::Error::new(e.kind(), format!("{}: {e}", path.display()))
    };
    let holder = scope.join(HOLDER_CGROUP);
    tree.make(&holder).map_err(at(holder.clone()))?;
    // A cgroup with processes of its own can't hand a controller to its children.
    let procs = holder.join("cgroup.procs");
    tree.write(&procs, "0").map_err(at(procs))?;
    let control = scope.join("cgroup.subtree_control");
    tree.write(&control, "+memory").map_err(at(control))?;
    let terminal = scope.join(TERMINAL_CGROUP);
    tree.make(&terminal).map_err(at(terminal.clone()))?;
    for (file, cap) in [
        ("memory.max", caps.memory_max),
        ("memory.swap.max", caps.swap_max),
    ] {
        if let Some(bytes) = cap.map(Count::get) {
            let file = terminal.join(file);
            tree.write(&file, &bytes.to_string()).map_err(at(file))?;
        }
    }
    let procs = terminal.join("cgroup.procs");
    let fd = tree.open(&procs).map_err(at(procs))?;
    Ok(ChildCgroup(Some(fd)))
}

#[cfg(test)]
mod tests {
    use std::fs::File;
    use std::io;
    use std::os::fd::OwnedFd;
    use std::path::{Path, PathBuf};

    use bazhen_holder_proto::body::{Containment, Count};

    use super::{Tree, contain_in, unified};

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

    fn at(path: &str) -> PathBuf {
        Path::new(SCOPE).join(path)
    }

    fn caps(memory: Option<u64>, swap: Option<u64>) -> Containment {
        Containment {
            memory_max: memory.map(|b| Count::new(b).unwrap()),
            swap_max: swap.map(|b| Count::new(b).unwrap()),
        }
    }

    #[test]
    fn moves_the_holder_out_before_it_hands_down_memory_and_caps_only_the_child() {
        let mut tree = Fake::default();
        let child = contain_in(&mut tree, Path::new(SCOPE), caps(Some(128 << 20), Some(0)));
        assert!(child.unwrap().procs().is_some());
        assert_eq!(
            tree.steps,
            [
                Step::Make(at("holder")),
                Step::Write(at("holder/cgroup.procs"), "0".to_owned()),
                Step::Write(at("cgroup.subtree_control"), "+memory".to_owned()),
                Step::Make(at("terminal")),
                Step::Write(at("terminal/memory.max"), "134217728".to_owned()),
                Step::Write(at("terminal/memory.swap.max"), "0".to_owned()),
                Step::Open(at("terminal/cgroup.procs")),
            ]
        );
    }

    #[test]
    fn leaves_a_cap_it_isn_t_given_as_the_kernel_s_default() {
        let mut tree = Fake::default();
        contain_in(&mut tree, Path::new(SCOPE), caps(None, None)).unwrap();
        assert!(
            !tree.steps.iter().any(
                |step| matches!(step, Step::Write(file, _) if file.starts_with(at("terminal")))
            ),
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
        let refused = contain_in(&mut tree, Path::new(SCOPE), caps(Some(1), None)).unwrap_err();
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
        let cases = [
            ("0::/a.slice/t.scope\n", Some("a.slice/t.scope")),
            ("1:name=systemd:/x\n0::/a/b\n", Some("a/b")),
            ("0::/\n", None),
            ("1:memory:/x\n", None),
            ("", None),
        ];
        for (text, path) in cases {
            assert_eq!(unified(text), path, "{text:?}");
        }
    }
}
