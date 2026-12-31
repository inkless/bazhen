//! The daemon under test, run as `make build` lays it out, on a home of the test's own.

use std::fs::{self, DirBuilder};
use std::io::Read;
use std::os::unix::fs::{DirBuilderExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, mpsc};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use bazhen_daemon::testing::Browser;
use bazhen_host_guard::holder::{HolderProcess, holder_running};
use bazhen_protocol::agents::{Agent, StateSnapshot};
use bazhen_protocol::computers::NameComputerRequest;
use bazhen_protocol::daemon::{ErrorCode, HealthResponse};
use bazhen_protocol::mail::HOOK_PROTOCOL_VERSION;
use bazhen_protocol::notices::{PairRequest, PairingCodeResponse, PassResponse};
use bazhen_protocol::shells::{Shell, ShellCommandResponse};
use bazhen_protocol::stream::AttachmentMode;
use bazhen_protocol::terminals::TerminalScreen;
use bazhen_protocol::theme::ThemeResponse;
use bazhen_test_signal::Signal;
use bazhen_testkit::port::{self, Start};
use serde::Serialize;

#[cfg(target_os = "linux")]
use super::attach::Attached;
use super::codex::codex_home;
use super::events::{self, Cursor, EventStream, Outcome, Refused, Upgrade};
use super::http::{self, Reply, Via};
use super::programs::{Programs, login_shell};
use super::screen::Shown;
#[cfg(target_os = "linux")]
use super::shells::{Kind, RcShell};
use super::view::{Opening, Size, View};
use super::{BOUND, Res, holder, wait_within};

/// Past any start a daemon under test makes, slow as a loaded machine makes it, and past the 120 s
/// that `bazhen start` waits before it gives up, so that what a test reports of a start is the
/// start's own verdict, with the step it was in.
const START: Duration = Duration::from_secs(150);

/// How much of what the daemon prints `log` keeps: its latest.
const LOG_KEPT: usize = 256 * 1024;

/// The daemon cargo built for these tests.
const DAEMON: &str = env!("CARGO_BIN_EXE_bazhen-daemon");

/// A binary the workspace builds beside the daemon, in the same profile's directory.
fn beside_daemon(name: &str) -> Res<PathBuf> {
    let path = Path::new(DAEMON).with_file_name(name);
    if path.is_file() {
        Ok(path)
    } else {
        Err(format!(
            "no {}: run the workspace's tests, which build it",
            path.display()
        )
        .into())
    }
}

/// The binaries a daemon is laid out from.
pub(super) struct Builds {
    daemon: PathBuf,
    cli: PathBuf,
    hook: PathBuf,
    holder: PathBuf,
}

impl Builds {
    /// What cargo built for these tests.
    fn tested() -> Res<Self> {
        Ok(Self {
            daemon: DAEMON.into(),
            cli: beside_daemon("bazhen")?,
            hook: beside_daemon("bazhen-hook")?,
            holder: beside_daemon("bazhen-holder")?,
        })
    }

    /// The release builds `make test-fleet` and `make test-computers` make first.
    #[cfg(target_os = "linux")]
    pub(super) fn released() -> Res<Self> {
        let target = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target");
        let of = |name: &str| {
            let path = target.join(name);
            fs::canonicalize(&path).map_err(|e| format!("{}: {e}", path.display()))
        };
        Ok(Self {
            daemon: of("release/bazhen-daemon")?,
            cli: of("release/bazhen")?,
            hook: of("release/bazhen-hook")?,
            holder: of("release-holder/bazhen-holder")?,
        })
    }
}

/// Puts the release builds flat in the new folder `folder`, as an install has them, each with `more`
/// after its end: another build of the same Bazhen, which runs as well.
#[cfg(target_os = "linux")]
pub(crate) fn lay_flat(folder: &Path, more: &str) -> Res<()> {
    fs::create_dir_all(folder)?;
    let builds = Builds::released()?;
    for built in [&builds.daemon, &builds.cli, &builds.hook, &builds.holder] {
        let copy = folder.join(built.file_name().ok_or("a build with no name")?);
        fs::copy(built, &copy)?;
        let mut copy = fs::OpenOptions::new().append(true).open(copy)?;
        std::io::Write::write_all(&mut copy, more.as_bytes())?;
    }
    Ok(())
}

/// A directory under `/tmp` of this process's own: short, as a socket's path must be.
fn fresh_home() -> Res<PathBuf> {
    static MADE: AtomicU32 = AtomicU32::new(0);
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH)?.subsec_nanos();
    let home = PathBuf::from(format!(
        "/tmp/bz-api-{}-{}-{nanos:x}",
        std::process::id(),
        MADE.fetch_add(1, Ordering::Relaxed)
    ));
    DirBuilder::new().mode(0o700).create(&home)?;
    Ok(fs::canonicalize(home)?)
}

/// The directory of `home`'s own for terminals to start in, named as the home is. An agent is named
/// after the directory it starts in, and Claude Code finds a session it sends to by that name among
/// every session on the machine, every other test's included. `fresh_home` makes a home only where
/// nothing is, so no two live homes share a name, nor do their agents.
fn work_dir(home: &Path) -> PathBuf {
    home.join(home.file_name().unwrap_or_default())
}

/// What the daemon has printed, both streams as they came, and how many are still open.
#[derive(Debug, Default)]
struct Printed {
    text: Vec<u8>,
    open: usize,
}

type Log = Arc<(Mutex<Printed>, Condvar)>;

fn lock(printed: &Mutex<Printed>) -> MutexGuard<'_, Printed> {
    printed.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Reads `from` into `log` on a thread of its own until it closes.
fn keep(log: &Log, mut from: impl Read + Send + 'static) {
    lock(&log.0).open += 1;
    let log = Arc::clone(log);
    thread::spawn(move || {
        let mut chunk = [0u8; 8192];
        let (printed, closed) = &*log;
        while let Ok(n @ 1..) = from.read(&mut chunk) {
            let mut printed = lock(printed);
            printed
                .text
                .extend_from_slice(chunk.get(..n).unwrap_or_default());
            let over = printed.text.len().saturating_sub(LOG_KEPT);
            printed.text.drain(..over);
        }
        lock(printed).open -= 1;
        closed.notify_all();
    });
}

/// A daemon on a fresh home, the CLI that reaches it, and the clients a test drives it with. It
/// is stopped, with the holders it left, and its home removed, when this drops.
#[derive(Debug)]
pub(crate) struct Daemon {
    pub(crate) home: PathBuf,
    /// Whether dropping this removes the home, which a second daemon on it leaves to the first.
    owns_home: bool,
    pub(crate) binary: PathBuf,
    pub(crate) cli: PathBuf,
    pub(crate) port: u16,
    /// What the daemon runs with, but its port; the CLI reaches this daemon with it too.
    pub(super) env: Vec<(String, String)>,
    child: Option<Child>,
    /// Whether the current daemon process is reaped, when its pid is no longer its.
    reaped: bool,
    /// How it exited, once reaped; `None` if it was killed at the bound.
    status: Option<ExitStatus>,
    log: Log,
    /// The stand-in `claude` and `$SHELL` it runs, which run what a test queues.
    programs: Programs,
    /// Whether `bazhen start` started it, detached, so `bazhen stop` is what ends it.
    by_cli: bool,
}

impl Daemon {
    /// A daemon on a fresh home, once it answers.
    pub(crate) fn start() -> Res<Self> {
        Self::start_with(&[])
    }

    /// As `start`, with `env` over the daemon's environment.
    pub(crate) fn start_with(env: &[(&str, &str)]) -> Res<Self> {
        let mut daemon = Self::prepared(env)?;
        daemon.restart()?;
        Ok(daemon)
    }

    /// As `start`, with `toml` as its config file.
    pub(crate) fn configured(toml: &str) -> Res<Self> {
        Self::configured_with(&[], toml)
    }

    /// As `start`, with `env` over the daemon's environment and `toml` as its config file.
    pub(crate) fn configured_with(env: &[(&str, &str)], toml: &str) -> Res<Self> {
        let mut daemon = Self::prepared(env)?;
        daemon.write_config(toml)?;
        daemon.restart()?;
        Ok(daemon)
    }

    /// A daemon laid out on a fresh home with `toml` as its config file, for `bazhen start` to
    /// start as a user would, with the CLI beside the daemon's binary as an install has it. It is
    /// ended with `bazhen stop` when this drops.
    pub(crate) fn by_cli(toml: &str) -> Res<Self> {
        let mut daemon = Self::prepared(&[])?;
        daemon.write_config(toml)?;
        daemon.cli = daemon.binary.with_file_name("bazhen");
        fs::copy(beside_daemon("bazhen")?, &daemon.cli)?;
        // The agents' `bazhen` is the copy, beside the daemon it starts.
        let link = daemon.home.join("cli/bazhen");
        fs::remove_file(&link)?;
        std::os::unix::fs::symlink(&daemon.cli, link)?;
        [daemon.port] = port::free()?;
        daemon.by_cli = true;
        daemon.login_env(&[])?;
        Ok(daemon)
    }

    /// As `by_cli`, placed by the XDG variables, and macOS's `TMPDIR`, with no `BAZHEN_HOME`: its
    /// socket in a folder of its own, whose name a shell must have quoted, and its data folder
    /// `sharing`'s, else one of its own.
    pub(crate) fn by_cli_on_xdg(sharing: Option<&Self>) -> Res<Self> {
        let mut daemon = Self::by_cli("")?;
        let runtime = daemon.home.join("run time");
        DirBuilder::new().mode(0o700).create(&runtime)?;
        // Where the clients of a test look for the socket.
        std::os::unix::fs::symlink(runtime.join("bazhen"), daemon.home.join("run"))?;
        let share = sharing
            .map_or(&daemon.home, |other| &other.home)
            .join("share");
        daemon.env.retain(|(name, _)| name != "BAZHEN_HOME");
        daemon.env.extend(
            [
                ("XDG_RUNTIME_DIR", &runtime),
                ("TMPDIR", &runtime),
                ("XDG_DATA_HOME", &share),
            ]
            .map(|(name, at)| (name.to_owned(), at.display().to_string())),
        );
        Ok(daemon)
    }

    /// Has this daemon, not yet started, find `other`'s data folder at its own, through a link.
    pub(crate) fn link_data_of(&self, other: &Self) -> Res<()> {
        std::os::unix::fs::symlink(other.home.join("data"), self.home.join("data"))?;
        Ok(())
    }

    /// As `start`, keeping each shell's last line to type back at a restart, with `$SHELL` a
    /// `kind` shell on the rc `rc` makes (see `RcShell::write`).
    #[cfg(target_os = "linux")]
    pub(crate) fn integrated(
        kind: Kind,
        rc: impl FnOnce(&str, &str) -> String,
    ) -> Res<(Self, RcShell)> {
        Self::integrated_on(|dir| RcShell::write(dir, kind, rc))
    }

    /// As `integrated`, with `$SHELL` the shell `write` lays out in the directory it is given.
    #[cfg(target_os = "linux")]
    pub(crate) fn integrated_on(write: impl FnOnce(&Path) -> Res<RcShell>) -> Res<(Self, RcShell)> {
        let mut daemon = Self::prepared(&[])?;
        let shell = write(&daemon.home.join("rc"))?;
        daemon.env.retain(|(name, _)| name != "SHELL");
        daemon
            .env
            .push(("SHELL".to_owned(), shell.shell().display().to_string()));
        daemon.write_config("[shells]\nretype_last_command = true\n")?;
        daemon.restart()?;
        Ok((daemon, shell))
    }

    /// A program that goes by `vim` in a terminal's foreground, for the machines that have no
    /// editor: it says nothing and sleeps the seconds it is given. A copy, as macOS names a
    /// program run through a link after the file linked to, and its `sh` runs another shell.
    pub(crate) fn editor(&self) -> Res<PathBuf> {
        let editor = self.home.join("vim");
        fs::copy(beside_daemon("bazhen-test-sleeper")?, &editor)?;
        Ok(editor)
    }

    /// A daemon laid out on a fresh home, never started.
    pub(crate) fn unstarted() -> Res<Self> {
        Self::prepared(&[])
    }

    /// As `unstarted`, on the release builds, where a suite makes no others.
    #[cfg(target_os = "linux")]
    pub(crate) fn released() -> Res<Self> {
        Self::prepared_from(&Builds::released()?, &[])
    }

    /// A daemon laid out on a fresh home, with `env` over its environment, not yet started.
    pub(super) fn prepared(env: &[(&str, &str)]) -> Res<Self> {
        Self::prepared_from(&Builds::tested()?, env)
    }

    /// As `prepared`, running `builds`.
    pub(super) fn prepared_from(builds: &Builds, env: &[(&str, &str)]) -> Res<Self> {
        let home = fresh_home()?;
        fs::create_dir(work_dir(&home))?;
        let mut daemon = Self {
            owns_home: true,
            binary: home.join("target/release/bazhen-daemon"),
            cli: builds.cli.clone(),
            port: 0,
            env: Vec::new(),
            child: None,
            reaped: false,
            status: None,
            log: Log::default(),
            programs: Programs::lay_out(&home, CLAUDE, &login_shell())?,
            by_cli: false,
            home,
        };
        daemon.lay_out(builds)?;
        // The `bazhen` an agent's commands run, as a user's PATH would have it.
        let cli = daemon.home.join("cli");
        fs::create_dir(&cli)?;
        std::os::unix::fs::symlink(&daemon.cli, cli.join("bazhen"))?;
        let path = format!(
            "{}:{}:{}",
            cli.display(),
            daemon.programs.dir().display(),
            std::env::var("PATH").unwrap_or_else(|_| "/usr/bin:/bin".into())
        );
        let home = daemon.home.display().to_string();
        let shell = daemon.programs.shell().display().to_string();
        let claude = claude_home(&daemon.home.join("claude"), &daemon.work())?;
        let codex = codex_home(&daemon.codex_dir(), &daemon.work())?;
        daemon.env = [
            ("HOME", home.as_str()),
            ("BAZHEN_HOME", &home),
            ("PATH", &path),
            ("SHELL", &shell),
        ]
        .into_iter()
        .chain(claude.iter().chain(&codex).map(|(k, v)| (*k, v.as_str())))
        .chain(env.iter().copied())
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect();
        Ok(daemon)
    }

    /// The release builds as an install has them: flat in `folder`, with no checkout near them, and
    /// started by `bazhen start`. The agents' `bazhen` is a link to the one there.
    #[cfg(target_os = "linux")]
    pub(crate) fn installed_at(folder: &Path) -> Res<Self> {
        let daemon = Self::released()?;
        fs::remove_dir_all(daemon.home.join("target"))?;
        daemon.run_from(folder)
    }

    /// As `installed_at`, in a folder of the person's own, `tools/bazhen` in the home, with `says`
    /// as its `install.json`, if it has one.
    #[cfg(target_os = "linux")]
    pub(crate) fn installed(says: Option<&str>) -> Res<Self> {
        let daemon = Self::released()?;
        fs::remove_dir_all(daemon.home.join("target"))?;
        let folder = daemon.home.join("tools/bazhen");
        lay_flat(&folder, "")?;
        if let Some(says) = says {
            fs::write(folder.join("install.json"), says)?;
        }
        daemon.run_from(&folder)
    }

    /// The same daemon, not yet started, on the programs in `folder`.
    #[cfg(target_os = "linux")]
    fn run_from(mut self, folder: &Path) -> Res<Self> {
        self.binary = folder.join("bazhen-daemon");
        self.cli = folder.join("bazhen");
        let link = self.linked_cli();
        fs::remove_file(&link)?;
        std::os::unix::fs::symlink(&self.cli, link)?;
        [self.port] = port::free()?;
        self.by_cli = true;
        // Where nothing listens: an install of a release's version would ask GitHub for a newer one.
        self.env
            .push(("HTTPS_PROXY".to_owned(), "http://127.0.0.1:9".to_owned()));
        self.login_env(&[])?;
        Ok(self)
    }

    /// The link to `bazhen` on the daemon's PATH.
    #[cfg(target_os = "linux")]
    pub(crate) fn linked_cli(&self) -> PathBuf {
        self.home.join("cli/bazhen")
    }

    /// The daemon's program, where it runs from.
    #[cfg(target_os = "linux")]
    pub(crate) fn binary(&self) -> &Path {
        &self.binary
    }

    /// Another daemon on this one's home, not yet started, which leaves the home to this one.
    #[cfg(target_os = "linux")]
    fn beside(&self) -> Self {
        Self {
            home: self.home.clone(),
            owns_home: false,
            binary: self.binary.clone(),
            cli: self.cli.clone(),
            port: 0,
            env: self.env.clone(),
            child: None,
            reaped: false,
            status: None,
            log: Log::default(),
            programs: self.programs.clone(),
            by_cli: false,
        }
    }

    /// Two daemons on one fresh home, started at once. Their config file is a FIFO until both have
    /// opened it, so both read it, and go on to start, at the same moment, before either can take
    /// the home; then it is gone. Once one of them has exited, gives the other once it answers,
    /// then the one that exited. Both start again, on a fresh home and ports, if either found its
    /// port taken.
    #[cfg(target_os = "linux")]
    pub(crate) fn start_two_at_once() -> Res<(Self, Self)> {
        port::retrying(port::free()?, Self::two_at_once)
    }

    /// `start_two_at_once`, with `ports` one each.
    #[cfg(target_os = "linux")]
    fn two_at_once(ports: [u16; 2]) -> Res<Start<(Self, Self)>> {
        let first = Self::prepared(&[])?;
        let second = first.beside();
        let mut both = [first, second];
        let config = both[0].config_file();
        fs::create_dir_all(config.parent().ok_or("a config file in no directory")?)?;
        let made = Command::new("mkfifo")
            .args(["-m", "600"])
            .arg(&config)
            .status()?;
        if !made.success() {
            return Err(format!("mkfifo {}: {made}", config.display()).into());
        }
        // Open for writing too, so each daemon's open of it doesn't wait, and its read waits for
        // this to close.
        let gate = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(&config)?;
        for (daemon, port) in both.iter_mut().zip(ports) {
            daemon.launch(port)?;
        }
        super::wait_until("both daemons to open their config", || {
            Ok(both.iter().all(|d| d.holds_open(&config)))
        })?;
        drop(gate);
        fs::remove_file(&config)?;
        let started = Instant::now();
        let [mut first, mut second] = both;
        loop {
            if first.exited()?.is_some() {
                (first.owns_home, second.owns_home) = (false, true);
                return Self::one_of_two(second, first);
            }
            if second.exited()?.is_some() {
                return Self::one_of_two(first, second);
            }
            if started.elapsed() > START {
                return Err(format!("both daemons still ran after {START:?}").into());
            }
            thread::sleep(Duration::from_millis(50));
        }
    }

    /// Of two daemons started at once, `serving` once it answers and `exited`, which has; a port
    /// taken if either found its own so.
    #[cfg(target_os = "linux")]
    fn one_of_two(mut serving: Self, mut exited: Self) -> Res<Start<(Self, Self)>> {
        exited.ended()?;
        let log = exited.log();
        if port::taken(&log, exited.port) {
            return Ok(Start::Taken(log));
        }
        Ok(match serving.answering()? {
            Start::Started(()) => Start::Started((serving, exited)),
            Start::Taken(log) => Start::Taken(log),
        })
    }

    /// Whether the daemon process has `path` open, from `/proc`.
    #[cfg(target_os = "linux")]
    fn holds_open(&self, path: &Path) -> bool {
        let Some(child) = &self.child else {
            return false;
        };
        fs::read_dir(format!("/proc/{}/fd", child.id()))
            .into_iter()
            .flatten()
            .flatten()
            .any(|fd| fs::read_link(fd.path()).is_ok_and(|to| to == path))
    }

    /// Runs a second daemon on this home and port, as a user starting one again would, to its
    /// end.
    pub(crate) fn start_another(&self) -> Res<Ran> {
        let mut command = Command::new(&self.binary);
        command
            .env_clear()
            .envs(self.env.iter().map(|(k, v)| (k, v)))
            .env("BAZHEN_PORT", self.port.to_string());
        ran(&mut command, START, "a second daemon")
    }

    fn config_file(&self) -> PathBuf {
        self.home.join("config/config.toml")
    }

    /// Replaces its config file, which the daemon reads when it next starts.
    pub(crate) fn write_config(&self, toml: &str) -> Res<()> {
        let config = self.config_file();
        fs::create_dir_all(config.parent().ok_or("a config file in no directory")?)?;
        fs::write(config, toml)?;
        Ok(())
    }

    /// Writes a skill of the person's named `name`, which an agent started from now on is given.
    pub(crate) fn write_skill(&self, name: &str) -> Res<()> {
        let folder = self.home.join("config/skills").join(name);
        fs::create_dir_all(&folder)?;
        let front = format!("name: {name}\ndescription: Use when a version goes out.");
        fs::write(
            folder.join("SKILL.md"),
            format!("---\n{front}\n---\nAsk what changed.\n"),
        )?;
        Ok(())
    }

    /// A directory of the home's own for terminals to start in.
    pub(crate) fn work(&self) -> String {
        work_dir(&self.home).display().to_string()
    }

    /// The file `name` in the work directory, where a command run there writes it.
    pub(crate) fn in_work(&self, name: &str) -> PathBuf {
        work_dir(&self.home).join(name)
    }

    /// The daemon and holder builds copied under the home, as `make build` lays them out: the
    /// daemon starts holders from `release-holder` beside its own directory, and finds that from
    /// its own path, so a link to the build cargo made would find none.
    fn lay_out(&self, builds: &Builds) -> Res<()> {
        let target = self.home.join("target");
        fs::create_dir_all(target.join("release"))?;
        fs::create_dir_all(target.join("release-holder"))?;
        fs::copy(&builds.daemon, &self.binary)?;
        // Agents report through the hook client, which the daemon looks for beside itself.
        fs::copy(&builds.hook, self.binary.with_file_name("bazhen-hook"))?;
        fs::copy(&builds.holder, target.join("release-holder/bazhen-holder"))?;
        Ok(())
    }

    /// Links the agents' `bazhen` beside the daemon's binary, where an install has it.
    pub(crate) fn link_cli_beside(&self) -> Res<()> {
        std::os::unix::fs::symlink(&self.cli, self.binary.with_file_name("bazhen"))?;
        Ok(())
    }

    /// Starts the daemon on its home, on a port it is free to take, and waits until it answers.
    pub(crate) fn restart(&mut self) -> Res<()> {
        self.start_on(port::free()?)
    }

    /// As `restart`, on the port it had, which a client that comes back to it by its port needs.
    pub(crate) fn restart_in_place(&mut self) -> Res<()> {
        self.launch(self.port)?;
        match self.answering()? {
            Start::Started(()) => Ok(()),
            Start::Taken(log) => Err(format!("another took its port meanwhile:\n{log}").into()),
        }
    }

    /// The home of this daemon and of all it starts.
    #[cfg(target_os = "linux")]
    pub(crate) fn home_dir(&self) -> PathBuf {
        self.home.clone()
    }

    /// A daemon on a fresh home, started first on the port `other` holds, as one is when another
    /// test's daemon takes the port it picked before it can.
    pub(crate) fn start_on_port_of(other: &Self) -> Res<Self> {
        let mut daemon = Self::prepared(&[])?;
        daemon.start_on([other.port])?;
        Ok(daemon)
    }

    /// Starts the daemon on its home on `first`, then on a port drawn afresh each time it finds
    /// its port taken, and waits until it answers.
    fn start_on(&mut self, first: [u16; 1]) -> Res<()> {
        port::retrying(first, |[port]| {
            self.launch(port)?;
            self.answering()
        })
    }

    /// Starts the daemon on its home, on `port`.
    fn launch(&mut self, port: u16) -> Res<()> {
        if self.running() {
            return Err("the daemon is still running".into());
        }
        self.port = port;
        let mut child = Command::new(&self.binary)
            .env_clear()
            .envs(self.env.iter().map(|(k, v)| (k, v)))
            .env("BAZHEN_PORT", self.port.to_string())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        self.log = Log::default();
        keep(&self.log, child.stdout.take().ok_or("no stdout")?);
        keep(&self.log, child.stderr.take().ok_or("no stderr")?);
        self.child = Some(child);
        self.reaped = false;
        self.status = None;
        Ok(())
    }

    /// Waits for the daemon to answer on its socket. The socket is in its own home, so only it
    /// can answer there, and it binds the socket only once it holds its port. Over TCP, another
    /// test's daemon could answer on a port this one found taken.
    fn answering(&mut self) -> Res<Start<()>> {
        let started = Instant::now();
        loop {
            if let Some(status) = self.exited()? {
                self.ended()
                    .map_err(|e| format!("{e}; it exited, {status}:\n{}", self.log()))?;
                let log = self.log();
                if port::taken(&log, self.port) {
                    return Ok(Start::Taken(log));
                }
                return Err(format!("the daemon exited, {status}:\n{log}").into());
            }
            let health = self.call("GET", "/v1/health", None::<&()>);
            if health.is_ok_and(|r| r.status == 200) {
                return Ok(Start::Started(()));
            }
            if started.elapsed() > START {
                return Err(
                    format!("the daemon didn't answer in {START:?}:\n{}", self.log()).into(),
                );
            }
            thread::sleep(Duration::from_millis(50));
        }
    }

    /// How the daemon exited, if it has; reaped then, so it is never signalled after.
    fn exited(&mut self) -> Res<Option<ExitStatus>> {
        if !self.reaped
            && let Some(child) = &mut self.child
            && let Some(status) = child.try_wait()?
        {
            self.reaped = true;
            self.status = Some(status);
        }
        Ok(self.status)
    }

    fn running(&self) -> bool {
        self.child.is_some() && !self.reaped
    }

    /// Sends `signal` to the daemon process, which the test started and hasn't reaped.
    pub(crate) fn signal(&self, signal: Signal) -> Res<()> {
        match &self.child {
            Some(child) if !self.reaped => {
                bazhen_test_signal::signal(child.id(), signal).map_err(|e| format!("{e:?}").into())
            }
            _ => Err("no daemon is running".into()),
        }
    }

    /// How the daemon exited, once it has and has closed its output; killed if it still runs
    /// past the bound, when its code is `None`.
    pub(crate) fn ended(&mut self) -> Res<Option<i32>> {
        let status = match (&mut self.child, self.reaped) {
            (_, true) => self.status,
            (Some(child), false) => bazhen_test_signal::end_within(child, BOUND)?,
            (None, false) => return Err("no daemon was started".into()),
        };
        self.reaped = true;
        self.status = status;
        let (printed, closed) = &*self.log;
        let (printed, waited) = closed
            .wait_timeout_while(lock(printed), BOUND, |p| p.open > 0)
            .unwrap_or_else(PoisonError::into_inner);
        drop(printed);
        if waited.timed_out() {
            return Err("the daemon's output stayed open after it exited".into());
        }
        Ok(status.and_then(|s| s.code()))
    }

    /// Kills the daemon outright, as a crash would.
    pub(crate) fn crash(&mut self) -> Res<()> {
        self.signal(Signal::KILL)?;
        self.ended()?;
        Ok(())
    }

    /// What the daemon has printed since it last started, its latest when that is long.
    pub(crate) fn log(&self) -> String {
        String::from_utf8_lossy(&lock(&self.log.0).text).into_owned()
    }

    pub(crate) fn socket(&self) -> PathBuf {
        self.home.join("run/bazhen.sock")
    }

    /// The daemon as its socket's clients reach it.
    pub(crate) fn local(&self) -> Via {
        Via::Socket(self.socket())
    }

    /// The daemon as a browser reaches it.
    pub(crate) fn tcp(&self) -> Via {
        Via::Tcp(self.port)
    }

    /// The daemon's own origin, as a page it serves has.
    pub(crate) fn url(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    /// A request over the socket, with `body` as JSON when there is one.
    pub(crate) fn call(
        &self,
        method: &str,
        path: &str,
        body: Option<&impl Serialize>,
    ) -> Res<Reply> {
        self.call_with(method, path, &[], body)
    }

    /// As `call`, with `headers`.
    pub(crate) fn call_with(
        &self,
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: Option<&impl Serialize>,
    ) -> Res<Reply> {
        let body = body
            .map(serde_json::to_vec)
            .transpose()?
            .unwrap_or_default();
        http::request(&self.local(), method, path, headers, &body)
            .map_err(|e| format!("{method} {path}: {e}").into())
    }

    /// As `call`, waiting up to `within` for each read of the answer: for a route that does real
    /// work before it answers.
    pub(crate) fn call_within(
        &self,
        method: &str,
        path: &str,
        body: Option<&impl Serialize>,
        within: Duration,
    ) -> Res<Reply> {
        let body = body
            .map(serde_json::to_vec)
            .transpose()?
            .unwrap_or_default();
        http::request_within(&self.local(), method, path, &[], &body, within)
            .map_err(|e| format!("{method} {path}: {e}").into())
    }

    /// As `call_within`, as `agent`, with its own token.
    pub(crate) fn call_as(
        &self,
        agent: &str,
        path: &str,
        body: &impl Serialize,
        within: Duration,
    ) -> Res<Reply> {
        let token = self.token_of(agent)?;
        let headers = [("bazhen-agent-token", token.as_str())];
        let body = serde_json::to_vec(body)?;
        http::request_within(&self.local(), "POST", path, &headers, &body, within)
            .map_err(|e| format!("POST {path}: {e}").into())
    }

    /// A request over HTTP, as a browser makes it, with `headers` and `body` as JSON when there is
    /// one. It shows no pass unless `headers` does, as from a browser that never paired.
    pub(crate) fn browser(
        &self,
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: Option<&impl Serialize>,
    ) -> Res<Reply> {
        let body = body
            .map(serde_json::to_vec)
            .transpose()?
            .unwrap_or_default();
        http::request(&self.tcp(), method, path, headers, &body)
    }

    pub(crate) fn state(&self) -> Res<StateSnapshot> {
        self.call("GET", "/v1/state", None::<&()>)?.json()
    }

    /// The `DPoP` header `browser`'s page on `origin` proves its key with, for a `POST` to `path`.
    pub(crate) fn proof(&self, browser: &Browser, origin: &str, path: &str) -> Res<String> {
        let headers = [("Origin", origin)];
        let asked = self.browser("POST", "/v1/pass/challenge", &headers, None::<&()>)?;
        let nonce = asked.header("dpop-nonce").ok_or("no nonce was given")?;
        browser.proof(&format!("{origin}{path}"), nonce)
    }

    /// The `Authorization` header of a pass just given to `browser`, its page on `origin`.
    pub(crate) fn pass_of(&self, browser: &Browser, origin: &str) -> Res<String> {
        let proof = self.proof(browser, origin, "/v1/pass")?;
        let headers = [("Origin", origin), ("dpop", proof.as_str())];
        let given = self.browser("POST", "/v1/pass", &headers, None::<&()>)?;
        if given.status != 200 {
            return Err(format!("a pass answered {}: {}", given.status, given.text()).into());
        }
        Ok(format!("Bearer {}", given.json::<PassResponse>()?.pass))
    }

    /// Pairs a browser named `name` on `origin`: a code over the socket, traded over HTTP for a
    /// device under its key. The `Authorization` header it shows from then on.
    pub(crate) fn pair_browser(&self, name: &str, origin: &str) -> Res<String> {
        let browser = &Browser::try_new()?;
        let code: PairingCodeResponse = self
            .call("POST", "/v1/pairing/codes", None::<&()>)?
            .json()?;
        let asked = PairRequest {
            code: code.code,
            name: Some(name.to_owned()),
        };
        let proof = self.proof(browser, origin, "/v1/pairing")?;
        let headers = [("Origin", origin), ("dpop", proof.as_str())];
        let paired = self.browser("POST", "/v1/pairing", &headers, Some(&asked))?;
        if paired.status != 200 {
            return Err(format!("pairing answered {}: {}", paired.status, paired.text()).into());
        }
        self.pass_of(browser, origin)
    }

    /// Names its computer in Settings, on the paired device that shows `pass`.
    pub(crate) fn name_computer(&self, pass: &str, name: &str) -> Res<()> {
        name_computer(&self.tcp(), pass, name)
    }

    /// The event stream over the socket, as `bazhen events` opens it, resuming after `cursor`.
    pub(crate) fn socket_events(&self, cursor: &Cursor) -> Res<EventStream> {
        self.socket_upgrade(cursor, Upgrade::default())?
            .map_err(|Refused(status)| format!("the stream was refused {status}").into())
    }

    /// As `socket_events`, saying what `upgrade` says: the stream, or the status it was refused
    /// with.
    pub(crate) fn socket_upgrade(
        &self,
        cursor: &Cursor,
        upgrade: Upgrade<'_>,
    ) -> Res<Result<EventStream, Refused>> {
        EventStream::open(&self.local(), cursor, upgrade)
    }

    /// How the daemon answers an upgrade of `path` over its socket, with `headers` said beside a
    /// client's own.
    pub(crate) fn socket_outcome(&self, path: &str, headers: &[(&str, &str)]) -> Res<Outcome> {
        events::outcome(&self.local(), path, headers)
    }

    /// How the daemon answers an upgrade of `path` over HTTP with the desktop app's pass.
    pub(crate) fn http_outcome(&self, path: &str) -> Res<Outcome> {
        let pass = self.desktop_pass()?;
        events::outcome(&self.tcp(), path, &[("authorization", &pass)])
    }

    /// The `Authorization` header the desktop app's window shows.
    pub(crate) fn desktop_pass(&self) -> Res<String> {
        let given = self.call("POST", "/v1/pass/desktop", None::<&()>)?;
        Ok(format!("Bearer {}", given.json::<PassResponse>()?.pass))
    }

    /// The event stream over HTTP, from the daemon's own origin and with the desktop app's pass
    /// unless `upgrade` names another: the stream, or the status it was refused with.
    pub(crate) fn events(
        &self,
        cursor: &Cursor,
        upgrade: Upgrade<'_>,
    ) -> Res<Result<EventStream, Refused>> {
        let (url, pass) = (self.url(), self.desktop_pass()?);
        let upgrade = Upgrade {
            origin: upgrade.origin.or(Some(&url)),
            pass: upgrade.pass.or(Some(&pass)),
            ..upgrade
        };
        EventStream::open(&self.tcp(), cursor, upgrade)
    }

    /// Waits until `stream` has every event the store holds now.
    pub(crate) fn caught_up(&self, stream: &EventStream) -> Res<()> {
        let held = self.state()?.event_id;
        stream.wait_for(&format!("the stream to reach event {held}"), |seen| {
            seen.last() >= held
        })?;
        Ok(())
    }

    /// Where the home's holders keep their sockets.
    pub(super) fn holders(&self) -> PathBuf {
        bazhen_client::paths::holders_dir(
            &self.home.join("run"),
            rustix::process::getuid().as_raw(),
        )
    }

    /// The socket of the holder `terminal` runs on, or ran on once it is closed.
    pub(crate) fn holder_at(&self, terminal: &str) -> PathBuf {
        self.holders().join(format!("{terminal}.sock"))
    }

    /// How many holder sockets the home's holders have made.
    pub(crate) fn holder_sockets(&self) -> Res<usize> {
        Ok(fs::read_dir(self.holders())?
            .filter_map(Result::ok)
            .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "sock"))
            .count())
    }

    /// Whether `terminal` is still open: its holder answers.
    pub(crate) fn terminal_open(&self, terminal: &str) -> Res<bool> {
        holder::open(&self.holder_at(terminal))
    }

    /// The tags `terminal`'s holder carries, as the daemon set them.
    #[cfg(target_os = "linux")]
    pub(crate) fn holder_tags(
        &self,
        terminal: &str,
    ) -> Res<std::collections::BTreeMap<String, String>> {
        holder::tags(&self.holder_at(terminal))
    }

    /// The agent a shell is linked to, by the tag the daemon wrote on its holder.
    pub(crate) fn linked_agent_of(&self, terminal: &str) -> Res<Option<String>> {
        Ok(holder::tags(&self.holder_at(terminal))?.remove("linkedAgentId"))
    }

    /// The directory `terminal`'s process is in now.
    #[cfg(target_os = "linux")]
    pub(crate) fn terminal_cwd(&self, terminal: &str) -> Res<String> {
        holder::cwd(holder::child(&self.holder_at(terminal))?)
    }

    /// The environment `terminal`'s process runs with.
    #[cfg(target_os = "linux")]
    pub(crate) fn terminal_env(
        &self,
        terminal: &str,
    ) -> Res<std::collections::BTreeMap<String, String>> {
        holder::env(holder::child(&self.holder_at(terminal))?)
    }

    /// What `terminal` shows, as the daemon reads it for a client; nothing once it has no such
    /// terminal.
    pub(crate) fn screen(&self, terminal: &str) -> Res<String> {
        self.screen_after(terminal, 0)
    }

    /// As `screen`, after up to `history` rows of the history above it.
    pub(crate) fn screen_after(&self, terminal: &str, history: u32) -> Res<String> {
        Ok(self.screen_found(terminal, history)?.unwrap_or_default())
    }

    /// As `screen_after`, None once the daemon has no such terminal, where it answers 404. While
    /// it answers that the holder can't be reached just now, as for one late to say hello, it is
    /// asked again for up to `BOUND`.
    pub(crate) fn screen_found(&self, terminal: &str, history: u32) -> Res<Option<String>> {
        let path = format!("/v1/terminals/{terminal}/screen?history={history}");
        let started = Instant::now();
        let mut reply = self.call("GET", &path, None::<&()>)?;
        while reply.status == 503
            && reply.error()?.error == ErrorCode::Unavailable
            && started.elapsed() < BOUND
        {
            thread::sleep(Duration::from_millis(100));
            reply = self.call("GET", &path, None::<&()>)?;
        }
        match reply.status {
            404 => Ok(None),
            200 => Ok(Some(reply.json::<TerminalScreen>()?.text)),
            status => {
                Err(format!("{terminal}'s screen answered {status}: {}", reply.text()).into())
            }
        }
    }

    /// What `terminal`'s holder shows, its cursor with it, read from its snapshot.
    pub(crate) fn holder_shows(&self, terminal: &str) -> Res<Shown> {
        holder::shown(&self.holder_at(terminal))
    }

    /// Respawns the exited `agent` at `generation`, running `argv` as its process: the answer.
    pub(crate) fn respawn_as(&self, agent: &str, generation: u64, argv: &[&str]) -> Res<Reply> {
        let mut answer = None;
        self.programs.as_next_agent(argv, || {
            let request = serde_json::json!({
                "idempotencyKey": key("respawn"),
                "generation": generation,
            });
            let reply = self.call(
                "POST",
                &format!("/v1/agents/{agent}/respawn"),
                Some(&request),
            )?;
            if reply.status != 200 {
                return Err(
                    format!("respawning answered {}: {}", reply.status, reply.text()).into(),
                );
            }
            answer = Some(reply);
            Ok(agent.to_owned())
        })?;
        answer.ok_or_else(|| "no respawn".into())
    }

    /// The agent as `/v1/state` shows it now.
    pub(crate) fn agent(&self, agent: &str) -> Res<Option<Agent>> {
        Ok(self
            .state()?
            .agents
            .into_iter()
            .find(|a| a.id.as_str() == agent))
    }

    /// The terminal the agent runs in now.
    pub(crate) fn terminal_of(&self, agent: &str) -> Res<String> {
        self.agent(agent)?
            .and_then(|a| a.terminal_id)
            .map(|t| t.to_string())
            .ok_or_else(|| format!("{agent} has no terminal").into())
    }

    /// Signals the agent's process from outside the daemon, as a user's `kill` would: its holder
    /// sends it, to the child it started.
    pub(crate) fn signal_agent(
        &self,
        agent: &str,
        signal: bazhen_holder_proto::body::Signal,
    ) -> Res<()> {
        holder::signal(&self.holder_at(&self.terminal_of(agent)?), signal)
    }

    /// The agent's process: its holder's child.
    pub(crate) fn agent_pid(&self, agent: &str) -> Res<u64> {
        self.terminal_pid(&self.terminal_of(agent)?)
    }

    /// What the agent's holder says of itself and of the agent's process.
    #[cfg(target_os = "linux")]
    pub(crate) fn agent_holder(&self, agent: &str) -> Res<bazhen_holder_proto::body::HelloReply> {
        holder::hello(&self.holder_at(&self.terminal_of(agent)?))
    }

    /// The terminal's process: its holder's child.
    pub(crate) fn terminal_pid(&self, terminal: &str) -> Res<u64> {
        holder::child(&self.holder_at(terminal))
    }

    /// Adds `settings` to the Claude Code settings this daemon's agents start with, as the user's
    /// own would be: for agents launched after.
    pub(crate) fn claude_settings(&self, settings: serde_json::Value) -> Res<()> {
        let file = self.home.join("claude/settings.json");
        let mut current: serde_json::Value = serde_json::from_str(&fs::read_to_string(&file)?)?;
        let (Some(current_map), serde_json::Value::Object(settings)) =
            (current.as_object_mut(), settings)
        else {
            return Err("Claude Code settings are merged as JSON objects".into());
        };
        current_map.extend(settings);
        Ok(fs::write(file, current.to_string())?)
    }

    /// Has the terminal's holder kill its process and run `argv` in its place, from outside the
    /// daemon, as any client of the holder may: the new process's generation.
    pub(crate) fn replace_process(&self, terminal: &str, argv: &[&str]) -> Res<u64> {
        holder::replace_child(&self.holder_at(terminal), argv)
    }

    /// Types `input` into the terminal straight at its holder, as keys would, from a writer of
    /// its own: for while the daemon holds no writer there.
    pub(crate) fn type_on_holder(&self, terminal: &str, input: &str) -> Res<()> {
        holder::type_keys(&self.holder_at(terminal), input)
    }

    /// The shell's line the daemon keeps to type back at a restart, as its store has it: none
    /// before one has run, or once it is forgotten.
    #[cfg(target_os = "linux")]
    pub(crate) fn kept_line(&self, terminal: &str) -> Res<Option<String>> {
        self.store_row("SELECT last_command FROM terminals WHERE id = ?1", terminal)
    }

    /// The daemon's store, opened read-only.
    fn store(&self) -> Res<rusqlite::Connection> {
        let db = rusqlite::Connection::open_with_flags(
            self.home.join("data/bazhen.db"),
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )?;
        db.busy_timeout(BOUND)?;
        Ok(db)
    }

    /// The first column of the row `sql` finds for `id`: none if no row does, or it is null.
    pub(crate) fn store_row<T: rusqlite::types::FromSql>(
        &self,
        sql: &str,
        id: &str,
    ) -> Res<Option<T>> {
        use rusqlite::OptionalExtension as _;
        let value = self
            .store()?
            .query_row(sql, [id], |row| row.get::<_, Option<T>>(0))
            .optional()?;
        Ok(value.flatten())
    }

    /// The first two columns of each row `sql` finds.
    pub(crate) fn store_rows<A: rusqlite::types::FromSql, B: rusqlite::types::FromSql>(
        &self,
        sql: &str,
    ) -> Res<Vec<(A, B)>> {
        let db = self.store()?;
        let mut query = db.prepare(sql)?;
        let rows = query
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<Result<_, _>>()?;
        Ok(rows)
    }

    /// Gives the agent's bound session a conversation to resume, as its harness would on a first
    /// prompt: a transcript on disk, named by a hook of that session, posted with the agent's
    /// token. Sent from outside the agent's terminal, it is no sign of life: see `running_program`.
    pub(crate) fn give_transcript(&self, agent: &str) -> Res<()> {
        let session = self.session_of(agent)?;
        let transcript = self.home.join(format!("{session}.jsonl"));
        fs::write(
            &transcript,
            format!(
                "{}\n",
                serde_json::json!({ "type": "user", "sessionId": session })
            ),
        )?;
        let payload = serde_json::json!({
            "session_id": session,
            "transcript_path": transcript,
            "prompt": "",
            "prompt_id": "p-1",
        });
        self.post_hook(agent, "UserPromptSubmit", &payload)
    }

    /// The id of the session the agent is bound to.
    pub(crate) fn session_of(&self, agent: &str) -> Res<String> {
        let session = self.agent(agent)?.and_then(|a| a.external_ref);
        Ok(session.ok_or_else(|| format!("{agent} has no session"))?.id)
    }

    /// Posts a hook with the agent's token, from outside its terminal.
    pub(crate) fn post_hook(
        &self,
        agent: &str,
        event: &str,
        payload: &serde_json::Value,
    ) -> Res<()> {
        let pid = std::process::id();
        let body = serde_json::json!({
            "protocolVersion": HOOK_PROTOCOL_VERSION,
            "agentId": agent,
            "event": event,
            "pid": pid,
            "ppid": pid,
            "payload": payload,
        });
        let token = self.token_of(agent)?;
        let reply = http::request(
            &self.local(),
            "POST",
            "/v1/hooks",
            &[("bazhen-agent-token", &token)],
            &serde_json::to_vec(&body)?,
        )?;
        if (200..300).contains(&reply.status) {
            Ok(())
        } else {
            Err(format!("the hook answered {}: {}", reply.status, reply.text()).into())
        }
    }

    /// The token of the agent's latest start, as the file its environment names holds it.
    pub(crate) fn token_of(&self, agent: &str) -> Res<String> {
        Ok(fs::read_to_string(self.token_file(agent)?)?
            .trim()
            .to_owned())
    }

    /// The newest file holding a token of the agent's, its latest start's.
    pub(crate) fn token_file(&self, agent: &str) -> Res<PathBuf> {
        let latest = fs::read_dir(self.home.join("run/agents"))?
            .flatten()
            .filter(|f| {
                let name = f.file_name();
                let name = name.to_string_lossy();
                name.starts_with(&format!("{agent}.")) && name.ends_with(".token")
            })
            .max_by_key(|f| f.metadata().and_then(|m| m.modified()).ok())
            .ok_or_else(|| format!("no token file for {agent}"))?;
        Ok(latest.path())
    }

    /// `bazhen terminals attach` with `args`, in a terminal of its own, reaching this daemon.
    #[cfg(target_os = "linux")]
    pub(crate) fn attach(&self, args: &[&str]) -> Res<Attached> {
        let mut command = Command::new("script");
        command
            .env_clear()
            .envs(self.env.iter().map(|(k, v)| (k, v)))
            .env("BAZHEN_PORT", self.port.to_string())
            .current_dir(&self.home);
        let words: Vec<String> = [self.cli.display().to_string()]
            .into_iter()
            .chain(["terminals", "attach"].map(str::to_owned))
            .chain(args.iter().map(|a| (*a).to_owned()))
            .map(|w| super::programs::shell_word(&w))
            .collect();
        Attached::start(command, &words.join(" "))
    }

    /// Opens a shell in the work directory, with `body`'s fields over the request's: its terminal.
    pub(crate) fn open_shell(&self, body: serde_json::Value) -> Res<String> {
        let mut request = serde_json::json!({ "idempotencyKey": key("open"), "cwd": self.work() });
        merge(&mut request, body);
        let reply = self.call("POST", "/v1/shells", Some(&request))?;
        if reply.status != 200 {
            return Err(format!(
                "opening a shell answered {}: {}",
                reply.status,
                reply.text()
            )
            .into());
        }
        Ok(reply
            .json::<ShellCommandResponse>()?
            .terminal_id
            .to_string())
    }

    /// Chooses `theme` for the page, the shells and what starts from now on, as Settings does.
    pub(crate) fn choose_theme(&self, theme: &str) -> Res<ThemeResponse> {
        let request = serde_json::json!({ "idempotencyKey": key("theme"), "theme": theme });
        let reply = self.call("POST", "/v1/theme", Some(&request))?;
        if reply.status != 200 {
            return Err(format!(
                "choosing {theme} answered {}: {}",
                reply.status,
                reply.text()
            )
            .into());
        }
        reply.json()
    }

    /// Chooses whose colours the page, the shells and what starts from now on are drawn in.
    pub(crate) fn choose_colours(&self, colours: &str) -> Res<ThemeResponse> {
        let request = serde_json::json!({ "idempotencyKey": key("colours"), "colours": colours });
        let reply = self.call("POST", "/v1/theme/colours", Some(&request))?;
        if reply.status != 200 {
            return Err(format!(
                "choosing {colours} answered {}: {}",
                reply.status,
                reply.text()
            )
            .into());
        }
        reply.json()
    }

    /// Asks to close the shell of `terminal`, with `body`'s fields over the request's.
    pub(crate) fn close_shell(&self, terminal: &str, body: serde_json::Value) -> Res<Reply> {
        let mut request = serde_json::json!({ "idempotencyKey": key("close"), "generation": 0 });
        merge(&mut request, body);
        self.call(
            "POST",
            &format!("/v1/shells/{terminal}/close"),
            Some(&request),
        )
    }

    /// The shell of `terminal` as `/v1/state` has it, if it has it.
    pub(crate) fn shell_of(&self, terminal: &str) -> Res<Option<Shell>> {
        Ok(self
            .state()?
            .shells
            .into_iter()
            .find(|s| s.id.to_string() == terminal))
    }

    /// An agent running `argv` in place of Claude Code: its id and its terminal's.
    pub(crate) fn program(&self, argv: &[&str]) -> Res<(String, String)> {
        self.launched(argv, None)
    }

    /// As `program`, with the program first giving the sign of life Claude Code's first prompt
    /// gives, from inside its terminal, so the daemon shows the agent running.
    pub(crate) fn running_program(&self, argv: &[&str]) -> Res<(String, String)> {
        self.program_reporting(&self.binary.with_file_name("bazhen-hook"), argv)
    }

    /// As `running_program`, reporting through `hook`.
    pub(crate) fn program_reporting(&self, hook: &Path, argv: &[&str]) -> Res<(String, String)> {
        self.launched(argv, Some(hook))
    }

    fn launched(&self, argv: &[&str], hook: Option<&Path>) -> Res<(String, String)> {
        let mut terminal = String::new();
        let launch = || {
            let launched =
                self.launch_agent_with(serde_json::json!({ "idempotencyKey": key("program") }))?;
            terminal = super::terminal(&launched)?;
            Ok(launched.agent_id.to_string())
        };
        let agent = if let Some(hook) = hook {
            self.programs.as_next_running_agent(hook, argv, launch)?
        } else {
            self.programs.as_next_agent(argv, launch)?
        };
        Ok((agent, terminal))
    }

    /// A shell terminal running `argv` in place of the shell: its terminal.
    pub(crate) fn shell_program(&self, argv: &[&str]) -> Res<String> {
        self.programs
            .as_next_shell(argv, || self.open_shell(serde_json::json!({})))
    }

    /// As `shell_program`, the terminal created at `size`.
    pub(crate) fn shell_program_at(&self, argv: &[&str], size: Size) -> Res<String> {
        let asked = serde_json::json!({ "cols": size.cols, "rows": size.rows });
        self.programs.as_next_shell(argv, || self.open_shell(asked))
    }

    /// A view of `terminal` over HTTP, as the desktop app's window opens it.
    pub(crate) fn view(&self, terminal: &str, mode: AttachmentMode) -> Res<View> {
        self.view_with(terminal, mode, Opening::default())?
            .map_err(|Refused(status)| format!("the view was refused {status}").into())
    }

    /// A view of `terminal` of `size`, once the daemon has attached it.
    pub(crate) fn attached_view(
        &self,
        terminal: &str,
        mode: AttachmentMode,
        size: Size,
    ) -> Res<View> {
        let view = self
            .view_with(
                terminal,
                mode,
                Opening {
                    size,
                    ..Opening::default()
                },
            )?
            .map_err(|Refused(status)| format!("the view was refused {status}"))?;
        view.attached()?;
        Ok(view)
    }

    /// As `view`, opened as `opening` says: the view, or the status it was refused with.
    pub(crate) fn view_with(
        &self,
        terminal: &str,
        mode: AttachmentMode,
        opening: Opening<'_>,
    ) -> Res<Result<View, Refused>> {
        let (url, pass) = (self.url(), self.desktop_pass()?);
        let opening = Opening {
            origin: opening.origin.or(Some(&url)),
            pass: opening.pass.or(Some(&pass)),
            ..opening
        };
        View::open(&self.tcp(), terminal, mode, opening)
    }

    /// A view of `terminal` over the socket, as `bazhen terminals attach` opens it.
    pub(crate) fn socket_view(&self, terminal: &str, mode: AttachmentMode) -> Res<View> {
        View::open(&self.local(), terminal, mode, Opening::default())?
            .map_err(|Refused(status)| format!("the view was refused {status}").into())
    }

    /// Closes every holder under the home, by the holders' own protocol, as one would by hand
    /// after the daemon is gone; fails naming one still answering after.
    pub(crate) fn close_holders(&self) -> Res<()> {
        Ok(bazhen_testkit::holders::close_holders_under(&self.home)?)
    }

    /// Ends `terminal` from outside the daemon, as a user would by hand: its holder closed by its
    /// own protocol. Returns once the holder's process is gone, not when it hangs up: it hangs up,
    /// then exits, then the daemon, its parent, reaps it, and until then its pid still reads as the
    /// holder, which the daemon can't call gone.
    pub(crate) fn end_terminal(&self, terminal: &str) -> Res<()> {
        let socket = self.holder_at(terminal);
        let hello = holder::hello(&socket)?;
        if !bazhen_testkit::holders::close_holder(&socket)? {
            return Err(format!("no holder serves {terminal}").into());
        }
        let pid = hello.holder_pid.get();
        let holder = HolderProcess {
            pid: i32::try_from(pid)
                .ok()
                .and_then(rustix::process::Pid::from_raw)
                .ok_or_else(|| format!("{terminal}'s holder said its pid is {pid}"))?,
            start: hello.holder_start.get(),
            mark: None,
        };
        let mut read = None;
        let gone = wait_within("the holder to be gone", BOUND, || {
            read = holder_running(holder);
            Ok(read == Some(false))
        });
        gone.map_err(|_| {
            let read = read.map_or("unreadable", |_| "still the holder");
            format!(
                "{terminal}'s holder, pid {pid}, isn't gone {} s after it closed: its pid last \
                 read as {read}",
                BOUND.as_secs()
            )
            .into()
        })
    }

    /// Crowds `terminal`'s holder with idle connections, as other clients of it would, until
    /// `until` holds, opening at most `most`. A full holder drops its oldest connection that holds
    /// no writer slot for each newcomer, never one younger than its grace, so each waits out the
    /// grace before the next: the daemon's own connections, older than these, go first.
    pub(crate) fn crowd_holder(
        &self,
        terminal: &str,
        until: impl Fn() -> bool,
        most: usize,
    ) -> Res<()> {
        let socket = self.holder_at(terminal);
        let mut crowd = Vec::new();
        while !until() {
            if crowd.len() == most {
                return Err(format!(
                    "{most} connections to {}, and still not what was waited for",
                    socket.display()
                )
                .into());
            }
            crowd.push(holder::greeted(&socket)?);
            thread::sleep(PAST_HOLDER_NEW_GRACE);
        }
        Ok(())
    }

    /// A count of the sockets `terminal`'s holder has open: its listener, and one per connection.
    #[cfg(target_os = "linux")]
    pub(crate) fn holder_socket_count(&self, terminal: &str) -> Res<impl Fn() -> usize> {
        let fds = PathBuf::from(format!(
            "/proc/{}/fd",
            u64::from(holder::hello(&self.holder_at(terminal))?.holder_pid)
        ));
        Ok(move || {
            fs::read_dir(&fds)
                .into_iter()
                .flatten()
                .flatten()
                .filter(|fd| {
                    fs::read_link(fd.path())
                        .is_ok_and(|to| to.to_string_lossy().starts_with("socket:"))
                })
                .count()
        })
    }

    /// Runs the CLI with `args`, reaching this daemon, to its end.
    pub(crate) fn bazhen(&self, args: &[&str]) -> Res<Ran> {
        self.bazhen_with(args, &[])
    }

    /// As `bazhen`, with `env` over the daemon's environment.
    pub(crate) fn bazhen_with(&self, args: &[&str], env: &[(&str, &str)]) -> Res<Ran> {
        self.bazhen_within(args, env, BOUND)
    }

    /// As `bazhen_with`, given up to `bound` to end.
    pub(crate) fn bazhen_within(
        &self,
        args: &[&str],
        env: &[(&str, &str)],
        bound: Duration,
    ) -> Res<Ran> {
        let mut command = self.cli_command(args);
        command.envs(env.iter().copied());
        ran(&mut command, bound, &format!("bazhen {}", args.join(" ")))
    }

    /// The line that runs the CLI with `args`, reaching this daemon, typed at a shell's prompt.
    pub(crate) fn cli_line(&self, args: &[&str]) -> String {
        let cli = self.cli.display().to_string();
        let words = std::iter::once(cli.as_str())
            .chain(args.iter().copied())
            .map(super::programs::shell_word)
            .collect::<Vec<_>>();
        format!(
            "BAZHEN_HOME={} {}",
            super::programs::shell_word(&self.home.display().to_string()),
            words.join(" ")
        )
    }

    /// The PATH in the daemon's environment.
    #[cfg(target_os = "linux")]
    pub(crate) fn path(&self) -> Res<&str> {
        let path = self.env.iter().find(|(name, _)| name == "PATH");
        Ok(path.ok_or("the daemon has no PATH")?.1.as_str())
    }

    /// Has the person's login files set `env` over the daemon's environment, in each shell but
    /// fish, for what asks the login shell from now on.
    pub(crate) fn login_env(&self, env: &[(&str, &str)]) -> Res<()> {
        let own = self.env.iter().map(|(n, v)| (n.as_str(), v.as_str()));
        let lines: Vec<String> = own
            .chain(env.iter().copied())
            // The one they run in, which knows its own name.
            .filter(|(name, _)| *name != "SHELL")
            .map(|(name, value)| format!("export {name}={}\n", super::programs::shell_word(value)))
            .collect();
        let lines = lines.concat();
        for file in [".profile", ".zprofile"] {
            fs::write(self.home.join(file), &lines)?;
        }
        Ok(())
    }

    /// `bazhen start` with `env` over the daemon's environment, as a user starts it, run again on
    /// a port drawn afresh each time the daemon finds its port taken; gives the start that wasn't.
    /// Each start may take `START`.
    pub(crate) fn cli_start(&mut self, env: &[(&str, &str)]) -> Res<Ran> {
        port::retrying([self.port], |[port]| {
            self.port = port;
            let ran = self.bazhen_within(&["start"], env, START)?;
            let out = ran.out();
            Ok(if port::taken(&out, port) {
                Start::Taken(out)
            } else {
                Start::Started(ran)
            })
        })
    }

    /// `bazhen start --login-env` with `env`, as the desktop app runs it: from an environment that
    /// names no home. On a port drawn afresh as in `cli_start`.
    #[cfg(target_os = "linux")]
    pub(crate) fn app_start(&mut self, env: &[(&str, &str)]) -> Res<Ran> {
        self.app_started(|daemon| {
            let mut command = daemon.cli_command(&["start", "--login-env"]);
            command.env_remove("BAZHEN_HOME").envs(env.iter().copied());
            ran(&mut command, START, "bazhen start --login-env")
        })
    }

    /// The same with `program`, `bazhen` or the daemon's own, typed in a terminal, which `script`
    /// gives it. `program` leads the terminal's session.
    #[cfg(target_os = "linux")]
    pub(crate) fn app_start_in_terminal(
        &mut self,
        program: &Path,
        env: &[(&str, &str)],
    ) -> Res<Ran> {
        let [out, err] = ["terminal-out", "terminal-err"].map(|name| self.home.join(name));
        let word = |path: &Path| super::programs::shell_word(&path.display().to_string());
        let line = format!(
            "exec {} start --login-env >{} 2>{}",
            word(program),
            word(&out),
            word(&err)
        );
        self.app_started(|daemon| {
            let mut command = Command::new("script");
            let given = daemon.cli_command(&[]);
            let given = given
                .get_envs()
                .filter_map(|(name, value)| Some((name, value?)));
            command
                .args(["-qfec", &line, "/dev/null"])
                .env_clear()
                .envs(given)
                .env_remove("BAZHEN_HOME")
                .envs(env.iter().copied());
            let typed = ran(
                &mut command,
                START,
                "bazhen start --login-env in a terminal",
            )?;
            Ok(Ran {
                stdout: fs::read_to_string(&out)?,
                stderr: format!("{}{}", fs::read_to_string(&err)?, typed.stdout),
                code: typed.code,
            })
        })
    }

    /// `start`, run again on a port drawn afresh each time it finds its port taken.
    #[cfg(target_os = "linux")]
    fn app_started(&mut self, start: impl Fn(&Self) -> Res<Ran>) -> Res<Ran> {
        port::retrying([self.port], |[port]| {
            self.port = port;
            let ran = start(self)?;
            let out = ran.out();
            Ok(if port::taken(&out, port) {
                Start::Taken(out)
            } else {
                Start::Started(ran)
            })
        })
    }

    /// `bazhen start` on `port`, once, with `START` to end in.
    pub(crate) fn cli_start_on(&self, port: u16) -> Res<Ran> {
        self.bazhen_within(&["start"], &[("BAZHEN_PORT", &port.to_string())], START)
    }

    /// `bazhen start` with no port in the environment, once; the daemon is reached from then on at
    /// the port its health names, where one answers.
    pub(crate) fn cli_start_unnamed(&mut self) -> Res<Ran> {
        // Empty is unset to the daemon.
        let ran = self.bazhen_within(&["start"], &[("BAZHEN_PORT", "")], START)?;
        if ran.code == Some(0) {
            let health: HealthResponse = self.call("GET", "/v1/health", None::<&()>)?.json()?;
            let page = health.page.ok_or("health names no page")?;
            let (_, port) = page.rsplit_once(':').ok_or("a page with no port")?;
            self.port = port.parse()?;
        }
        Ok(ran)
    }

    /// Claude Code with `args` in `cwd`, its stdin the file `input`, in the environment this
    /// daemon's agents get but with no daemon to reach, not yet run.
    pub(crate) fn claude_command(&self, cwd: &Path, args: &[&str], input: &Path) -> Command {
        let mut command = Command::new("/bin/sh");
        command
            .args(["-c", r#"exec claude "$@" <"$0""#])
            .arg(input)
            .args(args)
            .env_clear()
            .envs(self.env.iter().map(|(k, v)| (k, v)))
            .current_dir(cwd);
        command
    }

    /// The CLI with `args`, reaching this daemon, from its home, not yet run.
    pub(crate) fn cli_command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(&self.cli);
        command
            .args(args)
            .env_clear()
            .envs(self.env.iter().map(|(k, v)| (k, v)))
            .env("BAZHEN_PORT", self.port.to_string())
            .current_dir(&self.home);
        command
    }
}

/// What the stand-in `claude` runs when no program is queued: the Claude Code pinned beside these
/// tests (`package.json`), which `pnpm install` puts here.
const CLAUDE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/api/node_modules/.bin/claude"
);

/// The key Claude Code is given, which no model server checks.
const DUMMY_KEY: &str = "sk-ant-api-tests-00000000000000000000000000";

/// Writes a throwaway Claude Code configuration under `dir`, with onboarding done, `trusted`
/// trusted, the dummy key approved and the default permission mode, and gives the environment
/// that points Claude Code at it, through `CLAUDE_CONFIG_DIR`, with a model endpoint where
/// nothing listens.
fn claude_home(dir: &Path, trusted: &str) -> Res<Vec<(&'static str, String)>> {
    fs::create_dir_all(dir)?;
    let approved = DUMMY_KEY
        .get(DUMMY_KEY.len() - 20..)
        .ok_or("a key shorter than 20")?;
    fs::write(
        dir.join(".claude.json"),
        serde_json::json!({
            "hasCompletedOnboarding": true,
            "hasSeenAutoDefaultNudge": true,
            "customApiKeyResponses": { "approved": [approved], "rejected": [] },
            // Trust is keyed by the real path.
            "projects": {
                trusted: { "hasTrustDialogAccepted": true, "hasCompletedProjectOnboarding": true }
            },
        })
        .to_string(),
    )?;
    fs::write(
        dir.join("settings.json"),
        serde_json::json!({ "permissions": { "defaultMode": "default" } }).to_string(),
    )?;
    Ok(vec![
        ("CLAUDE_CONFIG_DIR", dir.display().to_string()),
        ("ANTHROPIC_API_KEY", DUMMY_KEY.to_owned()),
        ("ANTHROPIC_BASE_URL", "http://127.0.0.1:9".to_owned()),
        // Whatever the base URL, it asks Anthropic's own servers about the account too, and can give
        // up once they refuse a made-up one: a proxy where nothing listens keeps it from them.
        ("HTTPS_PROXY", "http://127.0.0.1:9".to_owned()),
        ("NO_PROXY", "127.0.0.1".to_owned()),
        ("DISABLE_AUTOUPDATER", "1".to_owned()),
        // Without this, Claude Code fetches feature flags where it has a network, and what it does
        // can change from one day to the next at the same version.
        ("DISABLE_GROWTHBOOK", "1".to_owned()),
        // Without this, a fresh config dir makes Claude Code fetch the official plugin
        // marketplace in a `git` child that can outlive the test and the daemon that started it.
        (
            "CLAUDE_CODE_DISABLE_OFFICIAL_MARKETPLACE_AUTOINSTALL",
            "1".to_owned(),
        ),
        // Ask before tools run, even where a machine's managed settings pick another mode.
        ("BAZHEN_CLAUDE_PERMISSION_MODE", "default".to_owned()),
    ])
}

/// Past `NEW_GRACE` in bazhen-holder's server.rs, under which a holder drops no connection.
const PAST_HOLDER_NEW_GRACE: Duration = Duration::from_millis(400);

/// Idempotency keys, one per call the harness makes for a test.
fn key(what: &str) -> String {
    static KEYS: AtomicU32 = AtomicU32::new(0);
    format!("{what}-{}", KEYS.fetch_add(1, Ordering::Relaxed))
}

/// Sets each of `fields`' fields on `request`, and leaves out each one `fields` sets to null: the
/// daemon takes an absent field as unset, and refuses a null.
fn merge(request: &mut serde_json::Value, fields: serde_json::Value) {
    if let (Some(request), serde_json::Value::Object(fields)) = (request.as_object_mut(), fields) {
        for (name, value) in fields {
            if value.is_null() {
                request.remove(&name);
            } else {
                request.insert(name, value);
            }
        }
    }
}

/// How a run of the CLI ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Ran {
    pub(crate) code: Option<i32>,
    pub(crate) stdout: String,
    pub(crate) stderr: String,
}

impl Ran {
    /// What it printed, its stdout then its stderr.
    pub(crate) fn out(&self) -> String {
        format!("{}{}", self.stdout, self.stderr)
    }
}

/// How long a run's output may take to arrive once its process has exited, however near the bound
/// that was.
const OUTPUT_AFTER_EXIT: Duration = Duration::from_secs(1);

/// Runs `command` with no input to its end, within `bound`; `what` names it in a failure. A
/// process it leaves holding its output open doesn't hold the run past the bound.
pub(crate) fn ran(command: &mut Command, bound: Duration, what: &str) -> Res<Ran> {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let deadline = Instant::now() + bound;
    let stdout = drained(child.stdout.take().ok_or("no stdout")?);
    let stderr = drained(child.stderr.take().ok_or("no stderr")?);
    let status = bazhen_test_signal::end_within(&mut child, bound)?
        .ok_or_else(|| format!("{what} ran past {bound:?}"))?;
    let deadline = deadline.max(Instant::now() + OUTPUT_AFTER_EXIT);
    let read = |from: mpsc::Receiver<Result<String, String>>, name: &str| {
        from.recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .map_err(|_| format!("{what} exited, but its {name} stayed open"))?
            .map_err(|e| format!("reading {what}'s {name}: {e}"))
    };
    Ok(Ran {
        code: status.code(),
        stdout: read(stdout, "stdout")?,
        stderr: read(stderr, "stderr")?,
    })
}

/// Everything `from` gives until it closes, read on a thread of its own so a full pipe never
/// stops the child writing to it.
fn drained(mut from: impl Read + Send + 'static) -> mpsc::Receiver<Result<String, String>> {
    let (sent, read) = mpsc::channel();
    thread::spawn(move || {
        let mut bytes = Vec::new();
        let whole = from
            .read_to_end(&mut bytes)
            .map(|_| String::from_utf8_lossy(&bytes).into_owned())
            .map_err(|e| e.to_string());
        let _ = sent.send(whole);
    });
    read
}

impl Drop for Daemon {
    fn drop(&mut self) {
        if self.by_cli {
            let _ = self.bazhen(&["stop"]);
        }
        if self.running() {
            let _ = self.signal(Signal::TERM);
            let _ = self.ended();
        }
        // The home's holders, which a daemon beside this one may still be serving, are its
        // owner's to close.
        if !self.owns_home {
            return;
        }
        let _ = self.close_holders();
        let _ = self.stop_codex();
        let _ = open_folders(&self.home.join("data/plugins"));
        let _ = fs::remove_dir_all(&self.home);
    }
}

/// Makes `dir` and each folder in it one that can be cleared: the copies of plugins are read-only.
fn open_folders(dir: &Path) -> std::io::Result<()> {
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            open_folders(&entry.path())?;
        }
    }
    Ok(())
}

/// Names the computer whose daemon answers at `via`, as Settings does on the paired device that
/// shows `pass`.
pub(crate) fn name_computer(via: &Via, pass: &str, name: &str) -> Res<()> {
    let body = serde_json::to_vec(&NameComputerRequest {
        name: Some(name.to_owned()),
    })?;
    let headers = [("authorization", pass)];
    let named = http::request(via, "POST", "/v1/computer/name", &headers, &body)?;
    if named.status != 204 {
        return Err(format!("a name answered {}: {}", named.status, named.text()).into());
    }
    Ok(())
}
