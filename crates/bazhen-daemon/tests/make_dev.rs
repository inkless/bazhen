//! `make dev` as a developer's terminal runs it: in a pty, stopped with Ctrl-C. Linux only, for
//! /proc and util-linux `script`. It signals what make dev started, so it runs only in a sandbox,
//! and only in nextest's `make-dev` profile (`make test-api`), which builds the release daemon it
//! runs first: every other profile leaves it out.

#![cfg(target_os = "linux")]

use std::collections::BTreeSet;
use std::io::{Read as _, Write as _};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use bazhen_host_guard::{Leads, SpawnedGroup};

type Res<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

/// Waits until `done` holds, failing with `what` once `within` has passed.
fn wait_within(what: &str, within: Duration, mut done: impl FnMut() -> Res<bool>) -> Res<()> {
    let started = Instant::now();
    while !done()? {
        if started.elapsed() > within {
            return Err(format!("timed out waiting for {what}").into());
        }
        thread::sleep(Duration::from_millis(100));
    }
    Ok(())
}

/// The variables a login session gives a daemon, taken from this test's environment.
const LOGIN_ENV: [&str; 8] = [
    "PATH",
    "HOME",
    "USER",
    "LOGNAME",
    "SHELL",
    "LANG",
    "TMPDIR",
    "TMUX_TMPDIR",
];

/// Longer than make dev takes to start both apps, once what it builds is built.
const STARTED: Duration = Duration::from_secs(120);

/// Longer than both apps take to end on Ctrl-C.
const INTERRUPTED: Duration = Duration::from_secs(30);

/// Longer than what make dev started takes to go once its terminal does.
const GONE: Duration = Duration::from_secs(20);

const CTRL_C: u8 = 0x03;

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Two ports free on loopback when asked, one for each app. Both are held until both are drawn:
/// a port drawn and let go may be drawn again at once.
fn free_ports() -> Res<(u16, u16)> {
    let daemon = TcpListener::bind("127.0.0.1:0")?;
    let web = TcpListener::bind("127.0.0.1:0")?;
    Ok((daemon.local_addr()?.port(), web.local_addr()?.port()))
}

/// How many times make dev is started, each on ports drawn afresh, when a port it was given was
/// taken before its app could listen on it.
const PORT_TRIES: u32 = 3;

/// A home of the run's own under /tmp, by its real path.
fn fresh_home() -> Res<PathBuf> {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let home = Path::new("/tmp").join(format!("bz-dev-{}-{n}", std::process::id()));
    std::fs::create_dir(&home)?;
    Ok(home.canonicalize()?)
}

/// `text` without its escape sequences: CSI and OSC ones, and any other escape with its one byte.
fn without_escapes(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\u{1b}' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('[') => {
                for c in chars.by_ref() {
                    if ('\u{40}'..='\u{7e}').contains(&c) {
                        break;
                    }
                }
            }
            Some(']') => {
                while let Some(c) = chars.next() {
                    if c == '\u{07}' || (c == '\u{1b}' && chars.next_if_eq(&'\\').is_some()) {
                        break;
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// A process's parent, group and its terminal's foreground group, from /proc/<pid>/stat; `None`
/// once it has exited.
fn stat(pid: u32) -> Option<(u32, i64, i64)> {
    let text = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // The command name is in parentheses and may hold spaces; the fields after it are fixed.
    let after = text.get(text.rfind(')')? + 2..)?;
    let fields: Vec<&str> = after.split(' ').collect();
    Some((
        fields.get(1)?.parse().ok()?,
        fields.get(2)?.parse().ok()?,
        fields.get(5)?.parse().ok()?,
    ))
}

/// Every process below `root`, nearest first, each generation by pid.
fn descendants(root: u32) -> Vec<u32> {
    let all: Vec<(u32, u32)> = std::fs::read_dir("/proc")
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| entry.file_name().to_str()?.parse::<u32>().ok())
        .filter_map(|pid| Some((pid, stat(pid)?.0)))
        .collect();
    let mut found = Vec::new();
    let mut frontier = vec![root];
    while !frontier.is_empty() {
        let mut next: Vec<u32> = all
            .iter()
            .filter(|(_, ppid)| frontier.contains(ppid))
            .map(|(pid, _)| *pid)
            .collect();
        next.sort_unstable();
        found.extend(&next);
        frontier = next;
    }
    found
}

fn link(path: &str) -> Option<String> {
    Some(
        std::fs::read_link(path)
            .ok()?
            .to_string_lossy()
            .into_owned(),
    )
}

fn command_line(pid: u32) -> String {
    std::fs::read(format!("/proc/{pid}/cmdline")).map_or_else(
        |_| format!("{pid} (exited)"),
        |bytes| {
            String::from_utf8_lossy(&bytes)
                .replace('\0', " ")
                .trim()
                .to_owned()
        },
    )
}

/// What `pids` read as their input, each once.
fn inputs_of(pids: &[u32]) -> BTreeSet<String> {
    pids.iter()
        .map(|pid| link(&format!("/proc/{pid}/fd/0")).unwrap_or_else(|| format!("{pid} (exited)")))
        .collect()
}

fn alive(pid: u32) -> bool {
    Path::new(&format!("/proc/{pid}")).exists()
}

/// The builds make dev's `daemon-dev` runs before the daemon starts: the daemon and hook client,
/// the CLI, and the holder.
const MAKE_DEV_BUILDS: [&[&str]; 3] = [
    &["--release", "-p", "bazhen-daemon", "-p", "bazhen-hook"],
    &["--release", "-p", "bazhen"],
    &["--profile", "release-holder", "-p", "bazhen-holder"],
];

/// Runs make dev's builds, in the environment make dev gets, before its clock starts, and says on
/// stderr how long each took and what cargo said, `--quiet` left out. make test-api's own builds
/// run in its whole environment, which cargo builds apart from this one, so the first make dev of
/// a run rebuilds: here, with the reason `--verbose` gives for each crate, rather than as a start
/// that never came.
fn build_what_make_dev_builds() -> Res<()> {
    for args in MAKE_DEV_BUILDS {
        let begun = Instant::now();
        let built = Command::new("cargo")
            .args(["build", "--locked", "--verbose"])
            .args(args)
            .current_dir(repo())
            .env_clear()
            .envs(
                LOGIN_ENV
                    .iter()
                    .filter_map(|k| Some((k, std::env::var_os(k)?))),
            )
            .stdin(Stdio::null())
            .output()?;
        let said: String = String::from_utf8_lossy(&built.stderr)
            .lines()
            .filter(|line| {
                let line = line.trim_start();
                !line.starts_with("Fresh ") && !line.starts_with("Running `")
            })
            .flat_map(|line| [line, "\n"])
            .collect();
        let named = args.join(" ");
        writeln!(
            std::io::stderr(),
            "cargo build {named} took {:.1} s and said:\n{said}",
            begun.elapsed().as_secs_f64()
        )?;
        if !built.status.success() {
            return Err(format!("cargo build {named} failed:\n{said}").into());
        }
    }
    Ok(())
}

/// Whether make reported a recipe that failed: one app's, which leaves make waiting on the other.
fn failed_recipe(text: &str) -> bool {
    text.lines()
        .any(|line| line.contains("*** [") && line.contains("] Error"))
}

/// Whether an app said the port it was given is taken: the daemon by `Address already in use`,
/// vite by `Port <n> is already in use`.
fn port_taken(text: &str) -> bool {
    text.contains("already in use")
}

/// How a launch of make dev ended, short of an error.
enum Launched {
    Started(DevRun),
    /// An app found the port it was given taken, with what the terminal showed.
    PortTaken(String),
}

/// Each app's processes: the daemon's binary and vite's node.
struct Apps {
    daemon: Vec<u32>,
    web: Vec<u32>,
}

/// `make dev` on a fresh home and free ports, in the pty of a `script` that leads a session of this
/// run's own. Ctrl-C goes in through `script`'s stdin, as a key would. Dropped, it ends the
/// whole tree and removes the home once every process the run started has gone.
struct DevRun {
    home: PathBuf,
    script: Option<SpawnedGroup>,
    keys: std::io::PipeWriter,
    output: Arc<Mutex<Vec<u8>>>,
    /// Everything the run started, kept so the drop can wait for processes reparented away.
    seen: BTreeSet<u32>,
}

impl DevRun {
    /// Started, once the daemon listens and vite is ready, on ports drawn afresh each time an app
    /// finds one taken, `PORT_TRIES` in all.
    fn start() -> Res<Self> {
        build_what_make_dev_builds()?;
        let mut tried = 1;
        loop {
            match Self::launch(free_ports()?)? {
                Launched::Started(run) => return Ok(run),
                Launched::PortTaken(text) if tried == PORT_TRIES => {
                    return Err(format!(
                        "make dev found a port taken on each of {PORT_TRIES} tries; the terminal \
                         showed:\n{text}"
                    )
                    .into());
                }
                Launched::PortTaken(text) => {
                    writeln!(
                        std::io::stderr(),
                        "make dev found a port taken; starting it on others. The terminal \
                         showed:\n{text}"
                    )?;
                    tried += 1;
                }
            }
        }
    }

    /// make dev with the daemon on `daemon_port` and vite on `web_port`, once both apps are up,
    /// or once make has exited or reported a failed recipe.
    fn launch((daemon_port, web_port): (u16, u16)) -> Res<Launched> {
        let home = fresh_home()?;
        let (keys_out, keys) = std::io::pipe()?;
        let (shown, shown_in) = std::io::pipe()?;
        let mut command = Command::new("script");
        // The same environment as the builds before it, so make dev's own find them built.
        // `exec`, so the status is make's: a non-interactive sh left in between dies of the Ctrl-C.
        command
            .args(["-qefc", "exec make dev", "/dev/null"])
            .current_dir(repo())
            .env_clear()
            .envs(
                LOGIN_ENV
                    .iter()
                    .filter_map(|k| Some((k, std::env::var_os(k)?))),
            )
            .env("BAZHEN_HOME", &home)
            .env("TERM", "xterm-256color")
            .env("BAZHEN_PORT", daemon_port.to_string())
            .env("BAZHEN_WEB_PORT", web_port.to_string())
            .stdin(keys_out)
            .stdout(shown_in.try_clone()?)
            .stderr(shown_in);
        let script = SpawnedGroup::spawn(&mut command, Leads::Session)?;
        // The pipes' far ends are `script`'s alone, so its exit closes them.
        drop(command);
        let output = Arc::new(Mutex::new(Vec::new()));
        let kept = Arc::clone(&output);
        thread::spawn(move || {
            let mut shown = shown;
            let mut chunk = [0u8; 4096];
            while let Ok(n @ 1..) = shown.read(&mut chunk) {
                kept.lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .extend(chunk.iter().take(n));
            }
        });
        let mut run = Self {
            home,
            script: Some(script),
            keys,
            output,
            seen: BTreeSet::new(),
        };
        let started = wait_within("make dev to start", STARTED, || {
            run.record();
            let text = run.text();
            Ok(run.exited()?
                || failed_recipe(&text)
                || (text.contains("listening on") && text.contains("ready in")))
        });
        let text = run.text();
        if let Err(e) = started {
            return Err(format!("{e}; the terminal showed:\n{text}").into());
        }
        if run.exited()? || failed_recipe(&text) {
            if port_taken(&text) {
                return Ok(Launched::PortTaken(text));
            }
            return Err(format!("make dev failed at start:\n{text}").into());
        }
        Ok(Launched::Started(run))
    }

    fn exited(&self) -> Res<bool> {
        match &self.script {
            Some(script) => Ok(script.ended()?.is_some()),
            None => Ok(true),
        }
    }

    /// What the pty showed, without escape sequences.
    fn text(&self) -> String {
        let output = self.output.lock().unwrap_or_else(PoisonError::into_inner);
        without_escapes(&String::from_utf8_lossy(&output))
    }

    /// The processes below `script` now, each kept in `seen`.
    fn record(&mut self) -> Vec<u32> {
        let below = self.script.as_ref().map_or_else(Vec::new, |script| {
            descendants(script.leader().as_raw_pid().unsigned_abs())
        });
        self.seen.extend(&below);
        below
    }

    /// Each app's processes, by app. The make that runs both is left out: it reads nothing, and
    /// holds the terminal it was given.
    fn apps(&mut self) -> Apps {
        let below = self.record();
        let of = |program: &str, marker: Option<&str>| -> Vec<u32> {
            below
                .iter()
                .copied()
                .filter(|pid| {
                    let line = command_line(*pid);
                    let ran = line.split(' ').next().is_some_and(|p| p.ends_with(program));
                    ran && marker.is_none_or(|m| line.contains(m))
                })
                .collect()
        };
        Apps {
            daemon: of("target/release/bazhen-daemon", None),
            web: of("node", Some("vite/bin/vite.js")),
        }
    }

    /// The command lines of the processes under `make dev` that hold its terminal on stdin,
    /// stdout or stderr from outside the foreground process group, which the shell doesn't wait
    /// for.
    fn background_holders(&mut self) -> Vec<String> {
        let below = self.record();
        let Some((make, rest)) = below.split_first() else {
            return Vec::new();
        };
        let terminal = link(&format!("/proc/{make}/fd/0"));
        rest.iter()
            .copied()
            .filter(|pid| {
                let holds = (0..3).any(|fd| link(&format!("/proc/{pid}/fd/{fd}")) == terminal);
                holds && stat(*pid).is_some_and(|(_, pgrp, tpgid)| pgrp != tpgid)
            })
            .map(command_line)
            .collect()
    }

    /// Presses Ctrl-C and waits for `make dev` to end; its exit status, as `script -e` reports
    /// it: make's, or 128 + the signal that ended it.
    fn interrupt(&mut self) -> Res<Option<i32>> {
        self.record();
        self.keys.write_all(&[CTRL_C])?;
        wait_within("make dev to exit", INTERRUPTED, || self.exited())?;
        let script = self.script.take().ok_or("make dev was already reaped")?;
        Ok(script.reap()?.code())
    }
}

impl Drop for DevRun {
    /// Presses Ctrl-C, as a user ends make dev, and then drops `script`'s group, which kills it.
    /// The pty's hangup alone left make and vite running in the sandbox. Nothing is removed until every process the run started has gone.
    fn drop(&mut self) {
        self.record();
        if self.script.is_some() && self.keys.write_all(&[CTRL_C]).is_ok() {
            let _ = wait_within("make dev to exit", INTERRUPTED, || self.exited());
        }
        drop(self.script.take());
        let seen = std::mem::take(&mut self.seen);
        let gone = wait_within("every process of make dev to exit", GONE, || {
            Ok(!seen.iter().any(|pid| alive(*pid)))
        });
        if gone.is_ok() {
            let _ = std::fs::remove_dir_all(&self.home);
        }
    }
}

/// The command lines of `pids` still running once they have all ended or `within` has passed:
/// none, when they end in time.
fn survivors(pids: &[u32], within: Duration) -> Vec<String> {
    let _ = wait_within("the apps to exit", within, || {
        Ok(!pids.iter().any(|pid| alive(*pid)))
    });
    pids.iter()
        .copied()
        .filter(|pid| alive(*pid))
        .map(command_line)
        .collect()
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn leaves_the_terminal_only_to_the_foreground_job() -> Res<()> {
    bazhen_test_signal::require_sandbox()?;
    let mut dev = DevRun::start()?;
    assert_eq!(dev.background_holders(), Vec::<String>::new());
    Ok(())
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn gives_neither_app_the_terminals_input_so_vite_takes_no_key_as_a_shortcut() -> Res<()> {
    bazhen_test_signal::require_sandbox()?;
    let mut dev = DevRun::start()?;
    let Apps { daemon, web } = dev.apps();
    let null = BTreeSet::from(["/dev/null".to_owned()]);
    assert_eq!((inputs_of(&daemon), inputs_of(&web)), (null.clone(), null));
    Ok(())
}

// The Ctrl-C reaches both apps from the terminal, as they run in its foreground process group with
// make, which waits for them to end. make then says which targets it interrupted and dies of the
// SIGINT itself, as a shell expects of an interrupted program: 128 + 2. The apps are waited for
// here too, as one may have left a process of its own behind.
#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn ends_both_apps_on_ctrl_c_says_it_was_interrupted_and_dies_of_the_sigint() -> Res<()> {
    bazhen_test_signal::require_sandbox()?;
    let mut dev = DevRun::start()?;
    let Apps { daemon, web } = dev.apps();
    assert_eq!((daemon.is_empty(), web.is_empty()), (false, false));
    assert_eq!(dev.interrupt()?, Some(130));
    let text = dev.text();
    assert!(
        text.lines()
            .any(|line| line.contains("*** [") && line.contains("dev] Interrupt")),
        "{text}"
    );
    let apps: Vec<u32> = daemon.into_iter().chain(web).collect();
    assert_eq!(
        survivors(&apps, Duration::from_secs(10)),
        Vec::<String>::new()
    );
    Ok(())
}
