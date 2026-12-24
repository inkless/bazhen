//! The daemon a run soaks: built beside this binary, laid out on a home of the run's own, and
//! started as the leader of a process group, which a restart kills outright, as a crash would.

use std::collections::VecDeque;
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{BufRead as _, BufReader, Read, Write as _};
use std::os::unix::fs::DirBuilderExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use bazhen_client::{Caller, Method};
use bazhen_host_guard::{Leads, SpawnedGroup};
use bazhen_protocol::agents::StateSnapshot;
use bazhen_testkit::port::{self, Start};
use rustix::process::Signal;
use serde::Serialize;
use serde::de::DeserializeOwned;

/// Past any start a daemon makes, its holders found again after a crash included.
const START: Duration = Duration::from_secs(60);
/// How long a killed daemon may take to be reaped.
const REAP: Duration = Duration::from_secs(10);
/// How many of the daemon's last lines are kept to read why a start failed.
const TAIL: usize = 32;

/// The config every soak daemon runs on: its terminals on holders.
const CONFIG: &str = "[runtime]\ndefault = \"holder\"\n";

/// The key Claude Code is given for the fake model.
const DUMMY_KEY: &str = "sk-ant-api-tests-00000000000000000000000000";
/// Where `pnpm install` puts Claude Code, from the repository's root, where a soak runs: the one
/// pinned beside the daemon's api tests.
const CLAUDE_BIN: &str = "crates/bazhen-daemon-bin/tests/api/node_modules/.bin";
/// What the daemon takes of the soak's own environment, as a login session would give it.
const LOGIN_ENV: [&str; 3] = ["USER", "LOGNAME", "LANG"];

/// Claude Code's config under `dir`: onboarding done, `trusted` trusted, the dummy key approved and
/// the default permission mode. Then the environment that points it there and at the model at
/// `model`, never at a real one.
fn claude_home(dir: &Path, trusted: &str, model: &str) -> Result<Vec<(String, String)>, String> {
    let made = |e: std::io::Error| format!("laying out {}: {e}", dir.display());
    fs::create_dir_all(dir).map_err(made)?;
    // A key is approved by its last 20 characters.
    let approved = DUMMY_KEY
        .get(DUMMY_KEY.len().saturating_sub(20)..)
        .unwrap_or(DUMMY_KEY);
    let config = serde_json::json!({
        "hasCompletedOnboarding": true,
        "hasSeenAutoDefaultNudge": true,
        "customApiKeyResponses": { "approved": [approved], "rejected": [] },
        // Trust is keyed by the real path.
        "projects": {
            trusted: { "hasTrustDialogAccepted": true, "hasCompletedProjectOnboarding": true },
        },
    });
    fs::write(dir.join(".claude.json"), config.to_string()).map_err(made)?;
    let settings = serde_json::json!({ "permissions": { "defaultMode": "default" } });
    fs::write(dir.join("settings.json"), settings.to_string()).map_err(made)?;
    Ok([
        ("CLAUDE_CONFIG_DIR", dir.display().to_string()),
        ("ANTHROPIC_API_KEY", DUMMY_KEY.to_owned()),
        ("ANTHROPIC_BASE_URL", model.to_owned()),
        ("DISABLE_AUTOUPDATER", "1".to_owned()),
        // Without this, Claude Code fetches feature flags where it has a network, and what it does
        // can change from one day to the next at the same version.
        ("DISABLE_GROWTHBOOK", "1".to_owned()),
        // Without it, a fresh config makes Claude Code fetch the official plugin marketplace in a
        // `git` child that can outlive the agent.
        (
            "CLAUDE_CODE_DISABLE_OFFICIAL_MARKETPLACE_AUTOINSTALL",
            "1".to_owned(),
        ),
        // Asks before tools run, whatever mode a machine's managed settings pick.
        ("BAZHEN_CLAUDE_PERMISSION_MODE", "default".to_owned()),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v))
    .collect())
}

/// The directory holding the `claude` that `pnpm install` put in the repository the soak runs in.
fn claude_bin() -> Result<PathBuf, String> {
    let dir = std::env::current_dir()
        .map_err(|e| format!("finding the repository: {e}"))?
        .join(CLAUDE_BIN);
    if dir.join("claude").is_file() {
        Ok(dir)
    } else {
        Err(format!(
            "no claude in {}: run the soak from the repository's root, after pnpm install",
            dir.display()
        ))
    }
}

/// A binary the workspace builds beside this one: the same profile's directory, or for the holder,
/// the `release-holder` profile's beside it.
fn built(name: &str) -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|e| format!("finding this binary: {e}"))?;
    let dir = exe.parent().ok_or("this binary is in no directory")?;
    let candidates = [
        dir.join(name),
        dir.with_file_name("release-holder").join(name),
    ];
    candidates
        .into_iter()
        .find(|path| path.is_file())
        .ok_or_else(|| {
            format!(
                "no {name} beside {}: make build-soak builds it",
                dir.display()
            )
        })
}

/// The run's lines of the daemon's output, each stamped as it arrived. A write that fails is told
/// once in the driver's log, by `failed`, and the rest dropped: the log can't end a run.
#[derive(Debug)]
struct Kept {
    file: Mutex<Option<File>>,
    /// The current daemon process's last `TAIL` lines.
    tail: Mutex<VecDeque<String>>,
}

impl Kept {
    fn line(&self, line: &str) {
        let mut tail = locked(&self.tail);
        if tail.len() == TAIL {
            tail.pop_front();
        }
        tail.push_back(line.to_owned());
        drop(tail);
        let mut file = self.file.lock().unwrap_or_else(PoisonError::into_inner);
        let stamp = jiff::Timestamp::now();
        if let Some(open) = file.as_mut()
            && writeln!(open, "{stamp} {line}").is_err()
        {
            *file = None;
        }
    }
}

/// Reads `from` a line at a time into `kept` on a thread of its own until it closes.
fn keep(kept: &Arc<Kept>, from: impl Read + Send + 'static) -> thread::JoinHandle<()> {
    let kept = Arc::clone(kept);
    thread::spawn(move || {
        let mut lines = BufReader::new(from);
        let mut line = Vec::new();
        while lines.read_until(b'\n', &mut line).is_ok_and(|n| n > 0) {
            let text = String::from_utf8_lossy(&line);
            kept.line(text.trim_end_matches('\n'));
            line.clear();
        }
    })
}

/// A daemon on a home of its own, started and restarted as the run asks.
#[derive(Debug)]
pub(crate) struct Daemon {
    pub(crate) home: PathBuf,
    binary: PathBuf,
    env: Vec<(String, String)>,
    group: Mutex<Option<SpawnedGroup>>,
    kept: Arc<Kept>,
    /// When the current daemon process started.
    started: Mutex<SystemTime>,
}

fn locked<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Daemon {
    /// The daemon and its holder laid out on a fresh home, as `make build` lays them out, not yet
    /// started, with Claude Code configured for the model at `model`; its lines go to `log`. The
    /// daemon starts holders from `release-holder` beside its own directory, and finds that from
    /// its own path, so a link to this build would find none.
    pub(crate) fn lay_out(log: &Path, model: &str) -> Result<Self, String> {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .subsec_nanos();
        // Short, as a socket's path must be.
        let home = PathBuf::from(format!("/tmp/bz-soak-{}-{nanos:x}", std::process::id()));
        let made = |e: std::io::Error| format!("laying out {}: {e}", home.display());
        DirBuilder::new().mode(0o700).create(&home).map_err(made)?;
        let home = fs::canonicalize(&home).map_err(made)?;
        let target = home.join("target");
        for dir in ["work", "config", "target/release", "target/release-holder"] {
            fs::create_dir_all(home.join(dir)).map_err(made)?;
        }
        fs::write(home.join("config/config.toml"), CONFIG).map_err(made)?;
        let binary = target.join("release/bazhen-daemon");
        fs::copy(built("bazhen-daemon")?, &binary).map_err(made)?;
        fs::copy(
            built("bazhen-holder")?,
            target.join("release-holder/bazhen-holder"),
        )
        .map_err(made)?;
        // Agents and shells report through the hook, where it was built.
        if let Ok(hook) = built("bazhen-hook") {
            fs::copy(hook, target.join("release/bazhen-hook")).map_err(made)?;
        }
        let log = OpenOptions::new()
            .create(true)
            .append(true)
            .open(log)
            .map_err(|e| format!("opening {}: {e}", log.display()))?;
        let path = format!(
            "{}:{}",
            claude_bin()?.display(),
            std::env::var("PATH").unwrap_or_else(|_| "/usr/bin:/bin".into())
        );
        let at = home.display().to_string();
        let claude = claude_home(
            &home.join("claude"),
            &home.join("work").display().to_string(),
            model,
        )?;
        let login = LOGIN_ENV
            .iter()
            .filter_map(|&k| Some((k.to_owned(), std::env::var(k).ok()?)));
        let env = [
            ("HOME", at.as_str()),
            ("BAZHEN_HOME", &at),
            ("PATH", &path),
            // Each worker is typed into a plain shell, which prints nothing of its own.
            ("SHELL", "/bin/sh"),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .chain(login)
        .chain(claude)
        .collect();
        Ok(Self {
            home,
            binary,
            env,
            group: Mutex::new(None),
            kept: Arc::new(Kept {
                file: Mutex::new(Some(log)),
                tail: Mutex::new(VecDeque::new()),
            }),
            started: Mutex::new(SystemTime::now()),
        })
    }

    pub(crate) fn work(&self) -> String {
        self.home.join("work").display().to_string()
    }

    /// The directory each holder binds its socket and writes its log in.
    pub(crate) fn holders(&self) -> PathBuf {
        bazhen_client::paths::holders_dir(
            &self.home.join("run"),
            rustix::process::getuid().as_raw(),
        )
    }

    pub(crate) fn holder_socket(&self, terminal: &str) -> PathBuf {
        self.holders().join(format!("{terminal}.sock"))
    }

    /// The daemon process's pid, while one runs.
    pub(crate) fn pid(&self) -> Option<u32> {
        let group = locked(&self.group);
        u32::try_from(group.as_ref()?.leader().as_raw_pid()).ok()
    }

    /// How long the current daemon process has run.
    pub(crate) fn age(&self) -> Duration {
        locked(&self.started).elapsed().unwrap_or_default()
    }

    /// Starts the daemon on its home, on a port of its own, and waits until it answers; started
    /// again on another port each time it finds its port taken.
    pub(crate) fn start(&self) -> Result<(), String> {
        if locked(&self.group).is_some() {
            return Err("the daemon is still running".to_owned());
        }
        let first = port::free().map_err(|e| format!("finding a free port: {e}"))?;
        port::retrying(first, |[port]| self.start_on(port))
    }

    /// `start` on `port`, once. A daemon that exited saying its port was taken is reaped, so
    /// another can start.
    fn start_on(&self, port: u16) -> Result<Start<()>, String> {
        let piped = |e: std::io::Error| format!("piping the daemon's output: {e}");
        // Both streams on one pipe, in the order the daemon wrote them.
        let (output, input) = std::io::pipe().map_err(piped)?;
        let mut command = Command::new(&self.binary);
        command
            .env_clear()
            .envs(self.env.iter().map(|(k, v)| (k, v)))
            .env("BAZHEN_PORT", port.to_string())
            .stdin(Stdio::null())
            .stdout(input.try_clone().map_err(piped)?)
            .stderr(input);
        let group = SpawnedGroup::spawn(&mut command, Leads::Group)
            .map_err(|e| format!("starting the daemon: {e}"))?;
        // The pipe's writing end is the daemon's alone, so its exit closes it.
        drop(command);
        locked(&self.kept.tail).clear();
        let reading = keep(&self.kept, output);
        *locked(&self.started) = SystemTime::now();
        *locked(&self.group) = Some(group);
        let refused = match self.answering() {
            Ok(()) => return Ok(Start::Started(())),
            Err(refused) if self.exited().is_some() => refused,
            Err(refused) => return Err(refused),
        };
        // Its last lines are all kept once its output closes, which its exit does.
        let asked = Instant::now();
        while !reading.is_finished() && asked.elapsed() < REAP {
            thread::sleep(Duration::from_millis(20));
        }
        let said = Vec::from(locked(&self.kept.tail).clone()).join("\n");
        if !port::taken(&said, port) {
            return Err(refused);
        }
        let group = locked(&self.group).take().ok_or("no daemon is running")?;
        reaped(group)?;
        Ok(Start::Taken(said))
    }

    /// Waits for the daemon to answer over its socket.
    fn answering(&self) -> Result<(), String> {
        let asked = Instant::now();
        loop {
            if let Some(why) = self.exited() {
                return Err(format!("the daemon {why} as it started"));
            }
            if bazhen_testkit::daemon::answers(&self.home) && self.get_raw("/v1/health").is_ok() {
                return Ok(());
            }
            if asked.elapsed() > START {
                return Err(format!("the daemon didn't answer in {START:?}"));
            }
            thread::sleep(Duration::from_millis(100));
        }
    }

    /// How the daemon process ended, once it has, unreaped; none while it runs.
    pub(crate) fn exited(&self) -> Option<String> {
        let status = locked(&self.group).as_ref()?.ended().ok()??;
        Some(match (status.exit_status(), status.terminating_signal()) {
            (Some(code), _) => format!("exited with {code}"),
            (None, Some(signal)) => format!("was killed by signal {signal}"),
            (None, None) => "ended".to_owned(),
        })
    }

    /// Kills the daemon outright, as a crash would; its holders run on.
    pub(crate) fn crash(&self) -> Result<(), String> {
        let group = locked(&self.group).take().ok_or("no daemon is running")?;
        group
            .signal(Signal::KILL)
            .map_err(|e| format!("killing the daemon: {e}"))?;
        reaped(group)
    }

    /// Stops the daemon as `bazhen stop` does, then closes every holder it left and removes its
    /// home. Every step is tried whatever an earlier one did.
    pub(crate) fn stop(&self) -> Result<(), String> {
        let mut failed = Vec::new();
        let running = locked(&self.group).take();
        if let Some(group) = running {
            if let Err(e) = bazhen_testkit::daemon::stop(&self.home) {
                failed.push(e.to_string());
            }
            // Given its time to stop, with its last lines; one that still hasn't is killed with
            // its group as it drops.
            if let Err(e) = reaped(group) {
                failed.push(e);
            }
        }
        if let Err(e) = bazhen_testkit::holders::close_holders_under(&self.home) {
            failed.push(e.to_string());
        }
        if let Err(e) = fs::remove_dir_all(&self.home) {
            failed.push(format!("removing {}: {e}", self.home.display()));
        }
        if failed.is_empty() {
            Ok(())
        } else {
            Err(failed.join("; "))
        }
    }

    fn get_raw(&self, path: &str) -> Result<Vec<u8>, String> {
        bazhen_testkit::daemon::call(&self.home, Method::Get, path, b"", &Caller::default())
            .map_err(|e| e.to_string())
    }

    /// A request over the socket, as the CLI makes one: its answer, or why there was none or the
    /// daemon refused it.
    pub(crate) fn call<T: DeserializeOwned>(
        &self,
        method: Method,
        path: &str,
        body: Option<&impl Serialize>,
    ) -> Result<T, String> {
        let body = body
            .map(serde_json::to_vec)
            .transpose()
            .map_err(|e| e.to_string())?
            .unwrap_or_default();
        let answer =
            bazhen_testkit::daemon::call(&self.home, method, path, &body, &Caller::default())
                .map_err(|e| e.to_string())?;
        serde_json::from_slice(&answer).map_err(|e| format!("{path} answered: {e}"))
    }

    pub(crate) fn state(&self) -> Result<StateSnapshot, String> {
        self.call(Method::Get, "/v1/state", None::<&()>)
    }
}

/// Reaps a group's leader that was asked or signalled to end, within `REAP`; one that doesn't end
/// in time is killed with its group as it drops.
fn reaped(group: SpawnedGroup) -> Result<(), String> {
    let asked = Instant::now();
    while group.ended().ok().flatten().is_none() {
        if asked.elapsed() > REAP {
            return Err(format!("the daemon didn't end within {REAP:?}"));
        }
        thread::sleep(Duration::from_millis(20));
    }
    group
        .reap()
        .map(drop)
        .map_err(|e| format!("reaping the daemon: {e}"))
}
