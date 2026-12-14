//! This machine, as a run sees it.

use std::fmt::Write as _;
use std::fs;
use std::io::Write as _;
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use bazhen_rails::{Env, sandboxed};
use rustix::process::Pid;
use sha2::{Digest as _, Sha256};
use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};

use bazhen_cgroup::cgroup_of;
use bazhen_host_guard::scope::mem_total;

use crate::budget::read_memory_max;
use crate::context::{self, Git, build_context, pins, read_in};
use crate::docker::{docker_env, start};
use crate::sweep::owner_of;
use crate::{Call, Host, Prepared};

/// How long a run waits before it looks again at what it waits on.
const TICK: Duration = Duration::from_millis(50);
/// Where the cgroup tree is mounted.
const CGROUP_ROOT: &str = "/sys/fs/cgroup";

/// Whether a SIGINT, SIGTERM or SIGHUP arrived since the run last looked. Each is set by a handler
/// that does nothing else, and cleared when read, so a later one counts as a second.
static INT: AtomicBool = AtomicBool::new(false);
static TERM: AtomicBool = AtomicBool::new(false);
static HUP: AtomicBool = AtomicBool::new(false);

/// This machine, with the run's environment and the repository it runs in.
#[derive(Debug)]
pub struct Machine {
    pid: u32,
    id: String,
    pid_space: Result<String, String>,
    env: Env,
    git: Git,
    /// The repository the run builds from.
    top: PathBuf,
    origin: Instant,
}

/// This machine's id, the one systemd gives it, which no copy of an image shares. It is never
/// shown as it is: systemd asks that it not be, so what names it is [`MACHINE_KEY`]'s hash of it.
const MACHINE_ID: &str = "/etc/machine-id";
/// What the machine id is hashed with, so the hash names this machine to test-real alone, as
/// systemd's app-specific ids do.
const MACHINE_KEY: &str = "bazhen-test-real";
/// This process's pid namespace, whose inode names it.
const PID_NAMESPACE: &str = "/proc/self/ns/pid";

/// The pid namespace this process sees pids in, as `<machine>:<namespace inode>`, the machine
/// named by [`machine_hash`].
fn pid_space() -> Result<String, String> {
    let read = fs::read_to_string(MACHINE_ID).map_err(|error| format!("{MACHINE_ID}: {error}"))?;
    let machine = read.trim();
    if machine.is_empty() || !machine.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(format!("{MACHINE_ID} holds no machine id"));
    }
    let machine = machine_hash(machine);
    let namespace =
        fs::metadata(PID_NAMESPACE).map_err(|error| format!("{PID_NAMESPACE}: {error}"))?;
    Ok(format!("{machine}:{}", namespace.ino()))
}

/// The first 16 hex digits of the SHA-256 of [`MACHINE_KEY`] and the machine id `machine`.
#[must_use]
pub fn machine_hash(machine: &str) -> String {
    let mut hash = Sha256::new();
    hash.update(MACHINE_KEY.as_bytes());
    hash.update(b":");
    hash.update(machine.as_bytes());
    hash.finalize()
        .iter()
        .take(8)
        .fold(String::new(), |mut hex, byte| {
            let _ = write!(hex, "{byte:02x}");
            hex
        })
}

/// Why the machine couldn't be read.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Context(#[from] context::Error),
    #[error("couldn't listen for signals: {0}")]
    Signals(std::io::Error),
}

impl Machine {
    /// This machine, running in the repository at `cwd`, with `env`. It takes over SIGINT,
    /// SIGTERM and SIGHUP, which no longer end the process: the run passes them on.
    ///
    /// # Errors
    ///
    /// When `cwd` is in no repository, or the signals can't be taken over.
    pub fn new(env: Env, cwd: &Path) -> Result<Self, Error> {
        for (signal, flag) in [(SIGINT, &INT), (SIGTERM, &TERM), (SIGHUP, &HUP)] {
            signal_hook::flag::register(signal, flag).map_err(Error::Signals)?;
        }
        let git = Git::new(env.clone());
        let top = git.top(cwd)?;
        let id = rustix::system::uname()
            .nodename()
            .to_string_lossy()
            .into_owned();
        Ok(Self {
            pid: std::process::id(),
            id,
            pid_space: pid_space(),
            env,
            git,
            top,
            origin: Instant::now(),
        })
    }
}

impl Host for Machine {
    fn pid(&self) -> u32 {
        self.pid
    }

    fn id(&self) -> &str {
        &self.id
    }

    fn pid_space(&self) -> Result<&str, &str> {
        self.pid_space.as_deref().map_err(String::as_str)
    }

    fn uid(&self) -> u32 {
        rustix::process::getuid().as_raw()
    }

    fn disposable(&self) -> bool {
        sandboxed()
    }

    fn total_memory(&self) -> Option<u64> {
        mem_total(&fs::read("/proc/meminfo").ok()?)
    }

    fn cores(&self) -> usize {
        std::thread::available_parallelism().map_or(1, usize::from)
    }

    fn var(&self, name: &str) -> Option<String> {
        self.env
            .get(std::ffi::OsStr::new(name))
            .map(|value| value.to_string_lossy().into_owned())
    }

    /// One whose state can't be read counts as alive: the sweep then keeps its leftovers.
    fn is_alive(&self, pid: u32) -> bool {
        let pid = i32::try_from(pid).ok().and_then(Pid::from_raw);
        pid.is_none_or(|pid| bazhen_host_guard::is_alive(pid).unwrap_or(true))
    }

    fn cgroup_of(&self, pid: u32) -> Option<String> {
        let cgroups = fs::read(format!("/proc/{pid}/cgroup")).ok()?;
        cgroup_of(&cgroups).map(str::to_owned)
    }

    fn memory_max(&self, cgroup: &str) -> Option<u64> {
        read_memory_max(Path::new(CGROUP_ROOT), cgroup)
    }

    fn run_dirs(&self) -> Vec<PathBuf> {
        let parent = std::env::temp_dir();
        let Ok(entries) = fs::read_dir(&parent) else {
            return vec![];
        };
        entries
            .filter_map(Result::ok)
            .filter(|entry| owner_of(&entry.file_name().to_string_lossy()).is_some())
            .map(|entry| entry.path())
            .collect()
    }

    fn remove_dir(&self, dir: &Path) {
        // What can't be removed is the next sweep's.
        let _ = fs::remove_dir_all(dir);
    }

    fn read(&self, path: &Path) -> std::io::Result<Vec<u8>> {
        fs::read(path)
    }

    fn prepare(&self, base: &str, prefix: &str) -> Result<Prepared, context::Error> {
        let (dir, skipped) =
            build_context(&self.git, &self.top, base, &std::env::temp_dir(), prefix)?;
        if !skipped.is_empty() {
            let skipped: Vec<String> = skipped.iter().map(|f| f.display().to_string()).collect();
            self.say(&format!(
                "test-real: left out of the image: {}",
                skipped.join(", ")
            ));
        }
        match pins(|path| read_in(&dir, path)) {
            Ok(build_args) => Ok(Prepared { dir, build_args }),
            Err(error) => {
                self.remove_dir(&dir);
                Err(error)
            }
        }
    }

    fn pins(&self) -> Result<Vec<(String, String)>, context::Error> {
        pins(|path| read_in(&self.top, path))
    }

    fn docker(&self, args: &[String], quiet: bool) -> Box<dyn Call> {
        start(args, quiet, &docker_env(&self.env))
    }

    fn signals(&self) -> Vec<i32> {
        [(&INT, SIGINT), (&TERM, SIGTERM), (&HUP, SIGHUP)]
            .into_iter()
            .filter(|(flag, _)| flag.swap(false, Ordering::SeqCst))
            .map(|(_, signal)| signal)
            .collect()
    }

    fn tick(&self) {
        std::thread::sleep(TICK);
    }

    fn now(&self) -> Duration {
        self.origin.elapsed()
    }

    fn say(&self, line: &str) {
        // Nothing is left to tell of a stream that can't be written.
        let _ = writeln!(std::io::stderr(), "{line}");
    }

    fn tell(&self, line: &str) {
        let _ = writeln!(std::io::stdout(), "{line}");
    }
}
