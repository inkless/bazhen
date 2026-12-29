//! Where a running program's own files are: in a checkout, where `make build` leaves each program
//! in the folder of its profile, or in an install, one flat folder that holds them all. This is
//! the one place that tells the two apart, for the daemon and the CLI alike.

use std::io;
use std::path::{Path, PathBuf};

use crate::Caller;

/// The file an install names who installed it in. Only an install has one.
pub const INSTALL_FILE: &str = "install.json";

/// The program that holds a terminal.
const HOLDER: &str = "bazhen-holder";
/// The folder of the holder's own profile, beside the folder of the others'.
const HOLDER_PROFILE: &str = "release-holder";
/// The folder cargo builds into, unless told another.
const TARGET: &str = "target";

/// Who reads a message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reader {
    Person,
    /// An agent does what it reads, and an install isn't its to change.
    Agent,
}

impl Reader {
    /// Who reads what is said to `caller`: an agent wherever anything says it may be one.
    pub fn of(caller: &Caller) -> Self {
        if caller.may_be_agent() {
            Self::Agent
        } else {
            Self::Person
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Checkout,
    Install,
}

/// The folder a program runs from, and which of the two it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layout {
    folder: PathBuf,
    kind: Kind,
}

/// This process's own program, links resolved: macOS names a program by the path it was started
/// by, which may be a link on the `PATH`.
///
/// # Errors
///
/// When the system can't say which program this is.
pub fn program() -> io::Result<PathBuf> {
    let named = std::env::current_exe()?;
    // One whose file was taken away since is still the program that runs.
    Ok(named.canonicalize().unwrap_or(named))
}

impl Layout {
    /// The layout `program` runs in, a path with its links resolved. What isn't a folder of cargo's
    /// is an install, and so is any folder with an `install.json`, whatever the one above is named.
    pub fn of(program: &Path) -> Self {
        let folder = program.parent().unwrap_or_else(|| Path::new("/"));
        let built = folder.parent().is_some_and(|above| {
            above.file_name() == Some(TARGET.as_ref()) || above.join(HOLDER_PROFILE).is_dir()
        });
        let says_install = folder.join(INSTALL_FILE).symlink_metadata().is_ok();
        let kind = if built && !says_install {
            Kind::Checkout
        } else {
            Kind::Install
        };
        Self {
            folder: folder.to_owned(),
            kind,
        }
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }

    pub fn is_install(&self) -> bool {
        self.kind == Kind::Install
    }

    /// Where the program `name` is: beside this one, in both.
    pub fn beside(&self, name: &str) -> PathBuf {
        self.folder.join(name)
    }

    /// Where the holder is, which a checkout builds in a profile of its own.
    pub fn holder(&self) -> PathBuf {
        match self.kind {
            Kind::Install => self.beside(HOLDER),
            Kind::Checkout => self
                .folder
                .parent()
                .unwrap_or_else(|| Path::new("/"))
                .join(HOLDER_PROFILE)
                .join(HOLDER),
        }
    }

    /// What `reader` is told of an install in which the file at `path` isn't there. None in a
    /// checkout, where what to do is to build it.
    pub fn broken_without(&self, path: &Path, reader: Reader) -> Option<String> {
        self.is_install()
            .then(|| broken(&format!("{} isn't there", path.display()), reader))
    }
}

/// What `reader` is told of an install that `what` shows to be broken.
pub fn broken(what: &str, reader: Reader) -> String {
    let mend = match reader {
        Reader::Person => ": install Bazhen again",
        Reader::Agent => ". Only the person can mend that: ask them.",
    };
    format!("{what}, so this install of Bazhen is broken{mend}")
}

/// The version a build says: `number`, and for one between releases, which ends in `-dev`, the
/// commit it was built from where that is known.
pub fn version(number: &str, commit: Option<&str>) -> String {
    match commit {
        Some(commit) if number.ends_with("-dev") && !commit.is_empty() => {
            format!("{number}+{commit}")
        }
        _ => number.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::atomic::{AtomicU32, Ordering};

    /// A folder of the test's own, its links resolved, removed when this drops.
    struct Root(PathBuf);

    impl Root {
        fn new() -> Self {
            static MADE: AtomicU32 = AtomicU32::new(0);
            let made = MADE.fetch_add(1, Ordering::Relaxed);
            let root =
                std::env::temp_dir().join(format!("bz-layout-{}-{made}", std::process::id()));
            fs::create_dir(&root).unwrap();
            Self(root.canonicalize().unwrap())
        }

        /// The daemon's path in `folder`, which is made.
        fn daemon_in(&self, folder: &str) -> PathBuf {
            let folder = self.0.join(folder);
            fs::create_dir_all(&folder).unwrap();
            folder.join("bazhen-daemon")
        }
    }

    impl Drop for Root {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn takes_a_folder_in_target_for_a_checkout_with_the_holder_in_its_own_profile() {
        let root = Root::new();
        let layout = Layout::of(&root.daemon_in("target/release"));
        assert_eq!(
            (layout.is_install(), layout.holder()),
            (false, root.0.join("target/release-holder/bazhen-holder"))
        );
    }

    #[test]
    fn takes_a_build_folder_by_any_name_for_a_checkout_once_the_holders_profile_is_beside() {
        let root = Root::new();
        let daemon = root.daemon_in("built/release");
        let before = Layout::of(&daemon).is_install();
        fs::create_dir(root.0.join("built/release-holder")).unwrap();
        let after = Layout::of(&daemon);
        assert_eq!(
            (before, after.is_install(), after.holder()),
            (
                true,
                false,
                root.0.join("built/release-holder/bazhen-holder")
            )
        );
    }

    #[test]
    fn takes_any_other_folder_for_an_install_with_the_holder_beside() {
        let root = Root::new();
        let daemon = root.daemon_in("tools/bazhen");
        let layout = Layout::of(&daemon);
        assert_eq!(
            (layout.is_install(), layout.holder()),
            (true, daemon.with_file_name("bazhen-holder"))
        );
    }

    #[test]
    fn takes_a_folder_with_an_install_file_for_an_install_wherever_it_is_and_whatever_it_holds() {
        let root = Root::new();
        let daemon = root.daemon_in("target/bazhen");
        fs::create_dir(root.0.join("target/release-holder")).unwrap();
        fs::write(daemon.with_file_name(INSTALL_FILE), "not json").unwrap();
        assert!(Layout::of(&daemon).is_install());
    }

    #[test]
    fn names_the_running_program_by_its_real_path() {
        let program = program().unwrap();
        assert_eq!(program, program.canonicalize().unwrap());
    }

    #[test]
    fn tells_a_person_to_install_again_and_an_agent_to_ask_them_and_neither_in_a_checkout() {
        let install = Layout::of(Path::new("/nowhere/bazhen/bazhen-daemon"));
        let checkout = Layout::of(Path::new("/nowhere/target/release/bazhen-daemon"));
        let hook = install.beside("bazhen-hook");
        assert_eq!(
            [
                install.broken_without(&hook, Reader::Person),
                install.broken_without(&hook, Reader::Agent),
                checkout.broken_without(&hook, Reader::Person),
            ],
            [
                Some(
                    "/nowhere/bazhen/bazhen-hook isn't there, so this install of Bazhen is \
                     broken: install Bazhen again"
                        .to_owned()
                ),
                Some(
                    "/nowhere/bazhen/bazhen-hook isn't there, so this install of Bazhen is \
                     broken. Only the person can mend that: ask them."
                        .to_owned()
                ),
                None,
            ]
        );
    }

    #[test]
    fn says_the_commit_only_between_releases_and_only_where_it_is_known() {
        assert_eq!(
            [
                version("0.1.0-dev", Some("52b92b426-dirty")),
                version("0.1.0-dev", Some("")),
                version("0.1.0-dev", None),
                version("0.1.0", Some("52b92b426")),
            ],
            [
                "0.1.0-dev+52b92b426-dirty",
                "0.1.0-dev",
                "0.1.0-dev",
                "0.1.0"
            ]
        );
    }
}
