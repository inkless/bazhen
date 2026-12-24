//! The `bazhen` CLI as a process, against a fake daemon on the socket it looks for.

mod daemon;
pub(crate) mod fixtures;
mod holder;
mod matching;
mod running;

use std::fs::{self, DirBuilder};
use std::io::{Read, Write as _};
use std::os::unix::fs::{DirBuilderExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use rustix::fs::{FlockOperation, flock};

pub(crate) use daemon::{Calls, FakeDaemon, Received, Serve};
pub(crate) use holder::{FakeHolder, Heard};
pub(crate) use matching::{KEY, contains, masked};
pub(crate) use running::Running;

pub(crate) type Res<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

/// Past the longest call the CLI makes here, one that starts a harness, so a CLI that waits on a
/// call ends by its own bound and says so. It bounds a hang, not the CLI's speed: a run that
/// passes ends in milliseconds, and a loaded runner can stall one for tens of seconds.
const RUN: Duration = bazhen::START.saturating_add(Duration::from_secs(10));

/// The CLI under test: the build cargo made for these tests.
pub(crate) const CLI: &str = env!("CARGO_BIN_EXE_bazhen");

/// How a run of the CLI ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Ran {
    pub(crate) code: i32,
    pub(crate) stdout: String,
    pub(crate) stderr: String,
}

/// A fresh home with a fake daemon on its socket, and nothing of the test run's environment.
/// Its folder goes when it drops.
#[derive(Debug)]
pub(crate) struct Scene {
    /// A directory of the scene's own, holding the rest.
    pub(crate) root: PathBuf,
    /// `BAZHEN_HOME`, under which the CLI looks for the daemon's socket.
    pub(crate) home: PathBuf,
    /// A directory to run the CLI in and keep files the CLI reads.
    pub(crate) dir: PathBuf,
    pub(crate) daemon: FakeDaemon,
    /// Each call the scene's daemons received, for a run that overruns to say where it stood.
    calls: Calls,
    /// The socket the CLI finds from `home`, for a daemon that comes back.
    pub(crate) socket: PathBuf,
}

/// A directory under `/tmp` of this process's own: short, as a socket's path must be.
fn fresh_root() -> Res<PathBuf> {
    static MADE: AtomicU32 = AtomicU32::new(0);
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH)?.subsec_nanos();
    let root = PathBuf::from(format!(
        "/tmp/bz-cli-{}-{}-{nanos:x}",
        std::process::id(),
        MADE.fetch_add(1, Ordering::Relaxed)
    ));
    DirBuilder::new().mode(0o700).create(&root)?;
    Ok(fs::canonicalize(root)?)
}

impl Scene {
    pub(crate) fn new() -> Res<Self> {
        let root = fresh_root()?;
        let home = root.join("home");
        let dir = root.join("work");
        DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(home.join("run"))?;
        fs::create_dir(&dir)?;
        let socket = home.join("run/bazhen.sock");
        let calls = Calls::default();
        let daemon = match FakeDaemon::recording(&socket, &calls, |_| Ok(())) {
            Ok(daemon) => daemon,
            Err(e) => {
                let _ = fs::remove_dir_all(&root);
                return Err(e);
            }
        };
        Ok(Self {
            root,
            home,
            dir,
            daemon,
            calls,
            socket,
        })
    }

    /// The scene's own environment: a PATH, and HOME as its root.
    fn base_env(&self) -> Vec<(String, String)> {
        let path = std::env::var("PATH").unwrap_or_else(|_| "/usr/bin:/bin".into());
        vec![
            ("PATH".into(), path),
            ("HOME".into(), self.root.display().to_string()),
        ]
    }

    /// Starts `bazhen <args>` in `dir`, with the scene's environment, leaving it running.
    pub(crate) fn start(&self, args: &[&str]) -> Res<Running> {
        self.start_with(args, &[])
    }

    /// As `start`, with `env` over the scene's environment.
    pub(crate) fn start_with(&self, args: &[&str], env: &[(&str, &str)]) -> Res<Running> {
        let mut all = self.base_env();
        all.push(("BAZHEN_HOME".into(), self.home.display().to_string()));
        all.extend(env.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())));
        Running::start(args, &all, &self.dir, &self.calls)
    }

    /// As `start`, with a terminal as the CLI's stderr.
    pub(crate) fn start_at_terminal(&self, args: &[&str]) -> Res<Running> {
        let mut all = self.base_env();
        all.push(("BAZHEN_HOME".into(), self.home.display().to_string()));
        Running::start_at_terminal(args, &all, &self.dir, &self.calls)
    }

    /// As `start_with`, with a stdin the test feeds and closes.
    pub(crate) fn start_fed(&self, args: &[&str], env: &[(&str, &str)]) -> Res<Running> {
        let mut all = self.base_env();
        all.push(("BAZHEN_HOME".into(), self.home.display().to_string()));
        all.extend(env.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())));
        Running::start_fed(args, &all, &self.dir, &self.calls)
    }

    /// A daemon listening on the scene's socket again, after the first stopped, answering as
    /// `set` says from its first call.
    pub(crate) fn daemon_back(&mut self, set: impl FnOnce(&FakeDaemon) -> Res<()>) -> Res<()> {
        self.daemon.stop();
        self.daemon = FakeDaemon::recording(&self.socket, &self.calls, set)?;
        Ok(())
    }

    /// Runs `bazhen <args>` in `dir`, with the scene's environment.
    pub(crate) fn bazhen(&self, args: &[&str]) -> Res<Ran> {
        self.bazhen_with(args, &[])
    }

    /// Runs `bazhen <args>` in `dir` with `env` over `PATH` and `HOME` alone: no `BAZHEN_HOME`, so the
    /// CLI looks for its daemon where a shell with none set finds it.
    pub(crate) fn bare(&self, args: &[&str], env: &[(&str, &str)]) -> Res<Ran> {
        self.run_of(Path::new(CLI), args, env)
    }

    /// Runs `binary <args>` in `dir`, as `bare` does.
    pub(crate) fn run_of(&self, binary: &Path, args: &[&str], env: &[(&str, &str)]) -> Res<Ran> {
        let mut all = self.base_env();
        all.extend(env.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())));
        run(binary, args, &all, &self.dir, Fed::Text(""), &self.calls)
    }

    /// Runs `bazhen <args>` in `dir`, with `env` over the scene's environment.
    pub(crate) fn bazhen_with(&self, args: &[&str], env: &[(&str, &str)]) -> Res<Ran> {
        self.bazhen_fed(args, env, "")
    }

    /// As `bazhen_with`, with `input` on the CLI's stdin.
    pub(crate) fn bazhen_fed(&self, args: &[&str], env: &[(&str, &str)], input: &str) -> Res<Ran> {
        let mut all = self.base_env();
        all.push(("BAZHEN_HOME".into(), self.home.display().to_string()));
        all.extend(env.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())));
        run(
            Path::new(CLI),
            args,
            &all,
            &self.dir,
            Fed::Text(input),
            &self.calls,
        )
    }

    /// As `bazhen_with`, with the file `stdin` as the CLI's stdin, as a shell's `<` gives it.
    pub(crate) fn bazhen_from(
        &self,
        args: &[&str],
        env: &[(&str, &str)],
        stdin: fs::File,
    ) -> Res<Ran> {
        let mut all = self.base_env();
        all.push(("BAZHEN_HOME".into(), self.home.display().to_string()));
        all.extend(env.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())));
        run(
            Path::new(CLI),
            args,
            &all,
            &self.dir,
            Fed::File(stdin),
            &self.calls,
        )
    }
}

/// What a run's stdin is.
enum Fed<'a> {
    /// A pipe that is given this text.
    Text(&'a str),
    File(fs::File),
}

impl Drop for Scene {
    fn drop(&mut self) {
        self.daemon.stop();
        let _ = fs::remove_dir_all(&self.root);
    }
}

/// Holds the start-up lock beside `socket` as a daemon does, exclusively, until it drops.
pub(crate) fn hold_lock(socket: &Path) -> Res<fs::File> {
    let mut lock = socket.as_os_str().to_owned();
    lock.push(".lock");
    let file = fs::File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(lock)?;
    flock(&file, FlockOperation::NonBlockingLockExclusive)?;
    Ok(file)
}

/// A copy of the CLI under test in `dir`, with `daemon`, a shell script, as the `bazhen-daemon`
/// beside it, or none, so `bazhen start` runs that instead of a daemon. Returns the copy's path.
pub(crate) fn cli_beside(dir: &Path, daemon: Option<&str>) -> Res<PathBuf> {
    fs::create_dir_all(dir)?;
    let binary = dir.join("bazhen");
    fs::copy(CLI, &binary)?;
    if let Some(script) = daemon {
        let path = dir.join("bazhen-daemon");
        fs::write(&path, script)?;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755))?;
    }
    Ok(binary)
}

/// Reads all of `from` on a thread of its own, sending it when the stream ends.
fn drain(mut from: impl Read + Send + 'static) -> mpsc::Receiver<String> {
    let (sent, got) = mpsc::channel();
    thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = from.read_to_end(&mut bytes);
        let _ = sent.send(String::from_utf8_lossy(&bytes).into_owned());
    });
    got
}

fn run(
    binary: &Path,
    args: &[&str],
    env: &[(String, String)],
    cwd: &Path,
    fed: Fed<'_>,
    calls: &Calls,
) -> Res<Ran> {
    let from = calls.len();
    let (stdin, input) = match fed {
        Fed::Text(input) => (Stdio::piped(), input),
        Fed::File(file) => (Stdio::from(file), ""),
    };
    let mut child = Command::new(binary)
        .args(args)
        .env_clear()
        .envs(env.iter().map(|(k, v)| (k, v)))
        .current_dir(cwd)
        .stdin(stdin)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    ended_by(&mut child, Instant::now() + RUN, input, args)
        .map_err(|e| format!("{e}; {}", calls.since(from)).into())
}

/// Feeds `input` to `child`, then waits for it to end and close its output, by `deadline`.
fn ended_by(child: &mut Child, deadline: Instant, input: &str, args: &[&str]) -> Res<Ran> {
    let stdout = drain(child.stdout.take().ok_or("no stdout")?);
    let stderr = drain(child.stderr.take().ok_or("no stderr")?);
    if let Some(mut stdin) = child.stdin.take() {
        let input = input.to_owned();
        // A CLI that doesn't read its stdin may exit before this lands; that is no failure of its.
        thread::spawn(move || {
            let _ = stdin.write_all(input.as_bytes());
        });
    }
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("bazhen {} ran past {RUN:?}", args.join(" ")).into());
        }
        thread::sleep(Duration::from_millis(5));
    };
    let left = deadline.saturating_duration_since(Instant::now());
    let stdout = stdout.recv_timeout(left)?;
    let stderr = stderr.recv_timeout(deadline.saturating_duration_since(Instant::now()))?;
    Ok(Ran {
        code: status
            .code()
            .ok_or_else(|| format!("bazhen {} ended by a signal: {status}", args.join(" ")))?,
        stdout,
        stderr,
    })
}
