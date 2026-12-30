//! Where a program is on the `PATH` a person's shell has, as that shell finds it.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use rustix::fs::{Access, access};

use crate::env::Env;

/// Where a command the agents run is looked for: the captured environment's `PATH` and `HOME`.
#[derive(Debug, Clone)]
pub struct Search {
    path: Option<OsString>,
    home: Option<OsString>,
}

impl Search {
    pub fn of(env: &Env) -> Self {
        let var = |name: &str| env.get(OsStr::new(name)).cloned();
        Self {
            path: var("PATH"),
            home: var("HOME"),
        }
    }

    /// Whether there is a `PATH` to look on.
    pub(crate) fn has_path(&self) -> bool {
        self.path.is_some()
    }

    /// The first `program` on the `PATH`, as a shell finds it, resolved through links; one named
    /// by its whole path is looked for there alone. A relative `PATH` entry means the agent's own
    /// directory, which isn't known here, so it is skipped.
    pub fn find(&self, program: &str) -> Option<String> {
        self.first(program, runnable)
    }

    /// The same by the name the shell runs it by, links as they are: a version manager's link leads to
    /// a program of its own, which goes by the name it was called by.
    pub(crate) fn find_as_named(&self, program: &str) -> Option<PathBuf> {
        self.first(program, |file| runnable(file).map(|_| file.to_owned()))
    }

    /// What `runs` makes of the first place where `program` may be that it makes anything of.
    fn first<T>(&self, program: &str, runs: impl Fn(&Path) -> Option<T>) -> Option<T> {
        if program.starts_with('/') {
            return runs(Path::new(program));
        }
        let home = self.home.as_deref();
        std::env::split_paths(self.path.as_deref().unwrap_or_default())
            .map(|entry| expanded(entry.as_os_str(), home))
            .filter(|dir| dir.is_absolute())
            .find_map(|dir| runs(&dir.join(program)))
    }
}

/// `file` as a shell would run it, resolved through links; none for anything it would skip.
pub fn runnable(file: &Path) -> Option<String> {
    let found = std::fs::metadata(file).ok()?;
    if !found.is_file() || access(file, Access::EXEC_OK).is_err() {
        return None;
    }
    let real = std::fs::canonicalize(file).ok()?;
    Some(real.to_string_lossy().into_owned())
}

/// `entry` as bash reads a `PATH` entry: a leading `~` is the home directory, when that is
/// absolute.
fn expanded(entry: &OsStr, home: Option<&OsStr>) -> PathBuf {
    let entry = Path::new(entry);
    let Some(home) = home.map(Path::new).filter(|home| home.is_absolute()) else {
        return entry.to_owned();
    };
    // Only a whole first component of `~` is one: `~user` is left as it is.
    entry
        .strip_prefix("~")
        .map_or_else(|_| entry.to_owned(), |rest| home.join(rest))
}
