//! The path that leads to a program for longest: past an update, which puts the new version in
//! another folder and moves a link.

use std::ffi::OsStr;
use std::path::{Component, Path, PathBuf};

/// The link beside the versions of an install of our own that leads to the one in use.
const CURRENT: &str = "current";
/// Where Homebrew keeps each version of each formula, and the links to those in use.
const CELLAR: &str = "Cellar";
const OPT: &str = "opt";

/// The path to name `program` by, its links resolved: through the link its installer keeps, where
/// that leads to this very program, else its own.
pub fn lasting(program: &Path) -> PathBuf {
    [through_current(program), through_opt(program)]
        .into_iter()
        .flatten()
        .find(|path| leads_to(path, program))
        .unwrap_or_else(|| program.to_owned())
}

/// Whether `path` leads to `program`, whose links are resolved.
pub fn leads_to(path: &Path, program: &Path) -> bool {
    path.canonicalize().is_ok_and(|real| real == program)
}

/// `<root>/<version>/<name>` by `<root>/current/<name>`.
fn through_current(program: &Path) -> Option<PathBuf> {
    let root = program.parent()?.parent()?;
    Some(root.join(CURRENT).join(program.file_name()?))
}

/// `<prefix>/Cellar/<formula>/<version>/<rest>` by `<prefix>/opt/<formula>/<rest>`.
fn through_opt(program: &Path) -> Option<PathBuf> {
    let mut parts = program.components();
    let mut prefix = PathBuf::new();
    loop {
        match parts.next()? {
            Component::Normal(name) if name == OsStr::new(CELLAR) => break,
            part => prefix.push(part),
        }
    }
    let formula = parts.next()?;
    let _version = parts.next()?;
    Some(prefix.join(OPT).join(formula).join(parts.as_path()))
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::symlink;
    use std::sync::atomic::{AtomicU32, Ordering};

    use super::*;

    /// A folder of the test's own, its links resolved, removed when this drops.
    struct Root(PathBuf);

    impl Root {
        fn new() -> Self {
            static MADE: AtomicU32 = AtomicU32::new(0);
            let made = MADE.fetch_add(1, Ordering::Relaxed);
            let root = std::env::temp_dir().join(format!("bz-place-{}-{made}", std::process::id()));
            fs::create_dir(&root).unwrap();
            Self(root.canonicalize().unwrap())
        }

        /// A program at `path`, its folders made.
        fn program(&self, path: &str) -> PathBuf {
            let program = self.0.join(path);
            fs::create_dir_all(program.parent().unwrap()).unwrap();
            fs::write(&program, path).unwrap();
            program
        }
    }

    impl Drop for Root {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn names_an_install_of_our_own_through_its_link_only_while_that_leads_to_it() {
        let root = Root::new();
        let (old, new) = (root.program("a/1/bazhen"), root.program("a/2/bazhen"));
        assert_eq!(lasting(&new), new);
        symlink("2", root.0.join("a/current")).unwrap();
        assert_eq!(
            [lasting(&new), lasting(&old)],
            [root.0.join("a/current/bazhen"), old]
        );
    }

    #[test]
    fn names_a_homebrew_kegs_program_through_opt_only_while_that_leads_to_it() {
        let root = Root::new();
        let keg = root.program("brew/Cellar/bazhen/0.1.0/libexec/bazhen");
        assert_eq!(lasting(&keg), keg);
        fs::create_dir(root.0.join("brew/opt")).unwrap();
        symlink("../Cellar/bazhen/0.1.0", root.0.join("brew/opt/bazhen")).unwrap();
        assert_eq!(lasting(&keg), root.0.join("brew/opt/bazhen/libexec/bazhen"));
    }

    #[test]
    fn names_any_other_program_by_its_own_path() {
        let root = Root::new();
        let built = root.program("bazhen/target/release/bazhen");
        assert_eq!(lasting(&built), built);
    }
}
