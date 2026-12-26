//! `make test-real`: the suites that need a sandbox, the holder's mutants by group, and the soak's
//! short runs, each in a throwaway container built from this worktree (docs/standards/testing.md).
//! Each suite gets a container of its own, with nothing of the host's: no mount, no socket, no
//! network. The gallery rail (`renderer`) shares its sweep, labels and cleanup, to run the
//! gallery alone in its renderer on any Docker host.
//!
//! A run removes its containers, image and context on every exit it can observe, a signal
//! included: docker runs in a process group of its own, and a signal is passed on to it, as a
//! SIGINT, rather than ending this process mid-step. Under a systemd scope one stop arrives more
//! than once, so a copy of it within a moment changes nothing; a later signal, or a cleanup that
//! runs past its deadline, abandons the cleanup. What a run killed outright or abandoned left is
//! removed by the next run's sweep, which goes by the owner pid and host each run's names and
//! labels carry.

pub mod args;
pub mod budget;
pub mod context;
mod docker;
pub mod gallery;
pub mod host;
pub mod renderer;
pub mod run;
pub mod slice;
pub mod stop;
pub mod sweep;
pub mod working;

#[cfg(test)]
mod fake;

use std::path::{Path, PathBuf};
use std::time::Duration;

use args::{MUTANT_GROUPS, usage};

/// Why a run refuses to start.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Refused {
    #[error("unknown suite {0}; {usage}", usage = usage())]
    UnknownSuite(String),
    #[error("{}", usage())]
    Usage,
    #[error("--group, --shard and --only go with the mutants suite, which needs a group; {usage}", usage = usage())]
    MutantsOptions,
    #[error("{}", renderer::USAGE)]
    Gallery,
    #[error(
        "--update draws the baselines of this worktree, so the gallery rail builds its image: it takes no --image"
    )]
    GalleryUpdateImage,
    #[error(
        "test-real draws no gallery baselines: make gallery-baselines draws them, in the gallery's renderer, on any Docker host"
    )]
    Update,
    #[error("--pins prints the image's build arguments and takes no suite or other option; {usage}", usage = usage())]
    PinsAlone,
    #[error("the gallery rail copies nothing out of a container but the gallery's baselines, {baselines}, and its report, so not {0}", baselines = gallery::IN_CONTAINER)]
    CopyOut(String),
    #[error("no mutant group {0}; it is one of {groups}", groups = MUTANT_GROUPS.join(", "))]
    UnknownGroup(String),
    #[error("--only takes a regex, without lookaround or backreferences: {0}")]
    Only(String),
    #[error("--test goes with the rust and holder suites, so name one of them; {usage}", usage = usage())]
    TestOptions,
    #[error("-- goes with the e2e, gallery and desktop suites, so name one of them; {usage}", usage = usage())]
    BrowserSuite,
    #[error("the desktop suite has an image of its own, so it runs alone; {usage}", usage = usage())]
    OwnImage,
    #[error("-- takes Playwright's arguments, at least one and none holding a line break")]
    BrowserWords,
    #[error("--fish goes with the api suite, so name it; {usage}", usage = usage())]
    FishOption,
    #[error("--fish is 3 or 4, not \"{0}\"; 4 is the image's own")]
    FishVersion(String),
    #[error(
        "--test takes test names, each words of letters, digits and _ joined by ::, comma-separated, not \"{0}\""
    )]
    TestName(String),
    #[error("{var} must be a number of CPUs, at least 0.1, got \"{0}\"", var = budget::CPUS_VAR)]
    Cpus(String),
    #[error("{var} must be a number of GiB, at least 1, got \"{0}\"", var = budget::MEMORY_VAR)]
    Memory(String),
    #[error("this machine's memory couldn't be read, so {var} must say how many GiB a suite may use", var = budget::MEMORY_VAR)]
    NoMemory,
}

/// How one docker command ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DockerResult {
    /// Its exit code, or nothing where it was killed, couldn't start or was given up on.
    pub code: Option<i32>,
    pub out: String,
    pub err: String,
}

impl DockerResult {
    /// A command that never gave a result, and why.
    #[must_use]
    pub fn failed(why: &str) -> Self {
        Self {
            code: None,
            out: String::new(),
            err: why.to_owned(),
        }
    }
}

/// What a run passes on to a docker command it stops.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stop {
    Int,
    Term,
    Kill,
}

/// One docker command in flight.
pub trait Call {
    /// How it ended, once it has; nothing while it runs.
    fn poll(&mut self) -> Option<DockerResult>;
    /// Passes a signal on to it, which then gets a grace period to stop before it is killed.
    fn stop(&mut self, stop: Stop);
}

/// The build context a run made, and the image's build arguments, in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prepared {
    pub dir: PathBuf,
    pub build_args: Vec<(String, String)>,
}

/// Everything a run does to the host, so a test can stand in for it.
pub trait Host {
    fn pid(&self) -> u32;
    /// This machine, as the host label records it.
    fn id(&self) -> &str;
    /// The pid space this process sees pids in, or why it can't be named. Two runs with one host
    /// id in different pid spaces, a devcontainer driving this host's Podman among them, see
    /// different processes under the same pid.
    ///
    /// On Linux it is `<machine>:<pid namespace inode>`, the machine named by a hash of its machine
    /// id, or of its boot id where it has none. On macOS it is `<machine>:machine`, the machine
    /// named by a hash of its hardware UUID: macOS has no pid namespaces, so the one pid space is
    /// the machine's, and the fixed token, no inode, stands in for the namespace. Elsewhere it
    /// can't be named.
    ///
    /// # Errors
    ///
    /// When the machine or its pid space can't be named, with why.
    fn pid_space(&self) -> Result<&str, &str>;
    fn uid(&self) -> u32;
    /// Whether this host exists to be thrown away, a CI runner: no other run shares its memory,
    /// so containers may run outside the shared slice there, and nowhere else.
    fn disposable(&self) -> bool;
    /// This machine's memory, in bytes, or nothing where it can't be read.
    fn total_memory(&self) -> Option<u64>;
    /// The CPUs this process may use.
    fn cores(&self) -> usize;
    /// A variable of the run's environment, as text.
    fn var(&self, name: &str) -> Option<String>;
    fn is_alive(&self, pid: u32) -> bool;
    /// The cgroup a process on this host is in, from its `/proc/<pid>/cgroup`.
    fn cgroup_of(&self, pid: u32) -> Option<String>;
    /// A cgroup's `memory.max` in bytes, or nothing where it is unset or can't be read.
    fn memory_max(&self, cgroup: &str) -> Option<u64>;
    /// Every run's context dir on this host.
    fn run_dirs(&self) -> Vec<PathBuf>;
    fn remove_dir(&self, dir: &Path);
    /// A file's bytes, as the sweep reads a working container's `buildah.json`.
    ///
    /// # Errors
    ///
    /// Why the file couldn't be read.
    fn read(&self, path: &Path) -> std::io::Result<Vec<u8>>;
    /// Makes this run's build context, a dir named by `prefix`, and its build arguments.
    ///
    /// # Errors
    ///
    /// Why the context couldn't be made.
    fn prepare(&self, base: &str, prefix: &str) -> Result<Prepared, context::Error>;
    /// The image's build arguments, read from this worktree, with no context made.
    ///
    /// # Errors
    ///
    /// Why the pins couldn't be read.
    fn pins(&self) -> Result<Vec<(String, String)>, context::Error>;
    /// Replaces the folder `at` beneath the worktree's top, the gallery's baselines
    /// ([`gallery::SNAPSHOTS`]) or a folder of its report ([`gallery::REPORTS`]), with what `copy`
    /// puts at the path it is handed, a sibling of it named for the run, which doesn't exist
    /// before. It writes no other path of the worktree, and leaves `at` as it was when `copy`
    /// fails: whether it replaced it.
    ///
    /// # Errors
    ///
    /// Why the staged copy couldn't take its place.
    fn replace(&self, at: &str, copy: &mut dyn FnMut(&Path) -> bool) -> std::io::Result<bool>;
    /// Starts docker with `args`; a quiet call captures its output instead of printing it.
    fn docker(&self, args: &[String], quiet: bool) -> Box<dyn Call>;
    /// How many of SIGINT, SIGTERM and SIGHUP have arrived since the last ask, each by number.
    fn signals(&self) -> Vec<i32>;
    /// Waits a moment before the run looks again at what it waits on.
    fn tick(&self);
    /// Time on a clock that only goes forward.
    fn now(&self) -> Duration;
    /// A diagnostic line, for stderr.
    fn say(&self, line: &str);
    /// A line of the run's answer, for stdout.
    fn tell(&self, line: &str);
}
