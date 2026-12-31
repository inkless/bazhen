//! An opencode server of one agent's own.

use std::collections::VecDeque;
use std::fmt::Write as _;
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{BufRead as _, BufReader, Read};
use std::net::SocketAddr;
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use crate::api::Api;
use crate::{StartError, children, skills, version};

/// How long the parts of one start may take, each from the start's own beginning but `silent`.
#[derive(Clone, Copy)]
struct Waits {
    /// How long a wait for another start goes on before the terminal says so.
    untold: Duration,
    /// How long it goes on at all, which leaves the server longer than one takes to say where it
    /// listens, on a new home and a busy machine.
    turn: Duration,
    /// How long a server may be silent before its program is asked its version.
    silent: Duration,
    /// How long that program may take to say it.
    version: Duration,
    /// By when the server has said where it listens.
    said: Duration,
    /// By when a server that never said so is gone, or is waited for no longer.
    whole: Duration,
}

const WAITS: Waits = Waits {
    untold: Duration::from_secs(1),
    turn: Duration::from_secs(60),
    silent: Duration::from_secs(10),
    version: Duration::from_secs(5),
    said: Duration::from_secs(110),
    whole: Duration::from_secs(120),
};

/// The most time given to read the last of what a server wrote, once it has ended.
const SAID: Duration = Duration::from_secs(2);

/// Longer than a server takes to end once its input has closed.
const ENDED: Duration = Duration::from_secs(2);

/// How many of the last lines a server wrote are kept, to say why it didn't start.
const SAID_LINES: usize = 20;

/// The most of one line that is read.
const LINE_MAX: u64 = 16 << 10;

/// Both names opencode reads its password by. It reads the first before the second, so one that
/// the person's environment sets would win over one set here alone. A server on `--stdio` keeps
/// both from the commands it runs.
const PASSWORD_NAMES: [&str; 2] = ["OPENCODE_PASSWORD", "OPENCODE_SERVER_PASSWORD"];

pub(crate) struct Server {
    child: Child,
    /// Held open: the server ends when it closes, also when this process is gone. Taken only to
    /// close it.
    input: Option<ChildStdin>,
    url: String,
    at: SocketAddr,
    password: String,
}

impl Server {
    /// Starts `program`'s server under the lock at `lock`, which is held until the server says where
    /// it listens. `settings`, where there are some, are what it is given in [`skills::SETTINGS`].
    /// `tell` is given a line for the person when that takes a while.
    pub(crate) fn start(
        program: &str,
        lock: &str,
        settings: Option<&str>,
        tell: &mut dyn FnMut(&str),
    ) -> Result<Self, StartError> {
        Self::within(WAITS, program, lock, settings, tell)
    }

    fn within(
        waits: Waits,
        program: &str,
        lock: &str,
        settings: Option<&str>,
        tell: &mut dyn FnMut(&str),
    ) -> Result<Self, StartError> {
        let began = Instant::now();
        let lock = turn(lock, waits, tell)?;
        let password = password().map_err(StartError::Password)?;
        let failed = |source| StartError::Program {
            program: program.to_owned(),
            source,
        };
        let mut server = given(Command::new(program), &password);
        if let Some(settings) = settings {
            server.env(skills::SETTINGS, settings);
        }
        server
            .args(["serve", "--stdio", "--port", "0"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = children::start(&mut server).map_err(failed)?;
        let (Some(input), Some(out), Some(err)) =
            (child.stdin.take(), child.stdout.take(), child.stderr.take())
        else {
            return Err(StartError::NoServer {
                said: String::new(),
            });
        };
        let said = lines(err);
        let printed = lines(out);
        let mut unfit = None;
        let by = began + waits.said;
        let heard = listening(&printed, by.min(Instant::now() + waits.silent)).or_else(|| {
            unfit = version::unfit(program, waits.version);
            if unfit.is_some() {
                return None;
            }
            listening(&printed, by)
        });
        let Some((url, at)) = heard else {
            // The next start waits until this server is gone: it may be making the database still.
            drop(input);
            gone(&mut child, began + waits.whole);
            drop(lock);
            return Err(match unfit {
                Some(found) => StartError::Version(found),
                None => StartError::NoServer { said: last(&said) },
            });
        };
        drop(lock);
        Ok(Self {
            child,
            input: Some(input),
            url,
            at,
            password,
        })
    }

    pub(crate) fn address(&self) -> &str {
        &self.url
    }

    pub(crate) fn api(&self) -> Api {
        Api::new(self.at, &self.password)
    }

    /// `command` with this server's password in its environment.
    pub(crate) fn with_password(&self, command: Command) -> Command {
        given(command, &self.password)
    }
}

impl Drop for Server {
    /// Closes the server's input, which ends it, and waits a moment until it has.
    fn drop(&mut self) {
        drop(self.input.take());
        gone(&mut self.child, Instant::now() + ENDED);
    }
}

/// Waits until `child` has ended, or until `by`.
fn gone(child: &mut Child, by: Instant) {
    while matches!(child.try_wait(), Ok(None)) && Instant::now() < by {
        thread::sleep(Duration::from_millis(5));
    }
}

/// The file at `path` to lock, made with its folder where they are missing.
fn open(path: &Path) -> std::io::Result<File> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .mode(0o600)
        .open(path)
}

/// The lock at `path`, once no other start holds it, telling the person when that takes a while.
fn turn(path: &str, waits: Waits, tell: &mut dyn FnMut(&str)) -> Result<File, StartError> {
    let locked = |source| StartError::Lock {
        path: path.to_owned(),
        source,
    };
    let lock = open(Path::new(path)).map_err(locked)?;
    let began = Instant::now();
    let mut told = false;
    loop {
        match lock.try_lock() {
            Ok(()) => return Ok(lock),
            Err(TryLockError::Error(source)) => return Err(locked(source)),
            Err(TryLockError::WouldBlock) => {}
        }
        let waited = began.elapsed();
        if waited >= waits.turn {
            return Err(StartError::Busy);
        }
        if !told && waited >= waits.untold {
            told = true;
            tell("Waiting for another opencode to start…");
        }
        thread::sleep(Duration::from_millis(20));
    }
}

/// `command` with `password` in its environment, for opencode to give or to ask for.
pub(crate) fn given(mut command: Command, password: &str) -> Command {
    for name in PASSWORD_NAMES {
        command.env(name, password);
    }
    command
}

/// 32 random bytes, in hex.
pub(crate) fn password() -> std::io::Result<String> {
    let mut bytes = [0u8; 32];
    File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    let mut text = String::new();
    for byte in bytes {
        // Writing to a String never fails.
        let _ = write!(text, "{byte:02x}");
    }
    Ok(text)
}

/// The lines `from` writes, read to its end on a thread of its own, so its writer never waits on a
/// full pipe. Once nothing takes them they are read and dropped.
pub(crate) fn lines(from: impl Read + Send + 'static) -> mpsc::Receiver<String> {
    let (tell, told) = mpsc::channel();
    each_line(from, move |line| {
        // With no one to tell, the pipe is still read.
        let _ = tell.send(line);
    });
    told
}

/// Gives `tell` each line `from` writes, on a thread of its own, to its end.
pub(crate) fn each_line(
    from: impl Read + Send + 'static,
    mut tell: impl FnMut(String) + Send + 'static,
) {
    thread::spawn(move || {
        let mut from = BufReader::new(from);
        let mut line = Vec::new();
        while matches!(from.by_ref().take(LINE_MAX).read_until(b'\n', &mut line), Ok(n) if n > 0) {
            tell(String::from_utf8_lossy(&line).trim_end().to_owned());
            line.clear();
        }
    });
}

/// The first address a line names before `by`; none when the lines end first.
fn listening(printed: &mpsc::Receiver<String>, by: Instant) -> Option<(String, SocketAddr)> {
    loop {
        let left = by.saturating_duration_since(Instant::now());
        if let Some(found) = address_in(&printed.recv_timeout(left).ok()?) {
            return Some(found);
        }
    }
}

/// The last lines of a server that has ended, or that still writes after [`SAID`].
fn last(said: &mpsc::Receiver<String>) -> String {
    let by = Instant::now() + SAID;
    let mut kept = VecDeque::new();
    while let Ok(line) = said.recv_timeout(by.saturating_duration_since(Instant::now())) {
        kept.push_back(line);
        if kept.len() > SAID_LINES {
            kept.pop_front();
        }
    }
    Vec::from(kept).join("\n")
}

/// The address a line of the server's says it listens on: its `url`, which is plain HTTP on this
/// machine's own loopback. Any other isn't taken, since the password is sent to it.
pub fn address_in(line: &str) -> Option<(String, SocketAddr)> {
    let said = bazhen_json::from_slice(line.as_bytes()).ok()?;
    loopback(said.get("url")?.as_str()?)
}

/// The address `url` names, when that is plain HTTP on this machine's own loopback.
pub(crate) fn loopback(url: &str) -> Option<(String, SocketAddr)> {
    let at: SocketAddr = url
        .strip_prefix("http://")?
        .trim_end_matches('/')
        .parse()
        .ok()?;
    (at.ip().is_loopback() && at.port() != 0).then(|| (format!("http://{at}"), at))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn takes_an_address_on_this_machines_loopback_and_no_other() {
        let at = |url: &str| address_in(&serde_json::json!({ "url": url }).to_string());
        let (url, addr) = at("http://127.0.0.1:4096/").unwrap();
        assert_eq!((url.as_str(), addr.port()), ("http://127.0.0.1:4096", 4096));
        assert!(at("http://[::1]:4096").is_some());
        for refused in [
            "http://192.0.2.1:4096",
            "http://127.0.0.1.example.com:4096",
            "https://127.0.0.1:4096",
            "http://127.0.0.1:0",
            "http://127.0.0.1",
        ] {
            assert_eq!(at(refused), None, "{refused}");
        }
        assert_eq!(address_in("listening on http://127.0.0.1:4096"), None);
    }

    const QUICK: Waits = Waits {
        untold: Duration::ZERO,
        turn: Duration::from_secs(30),
        silent: Duration::ZERO,
        version: Duration::from_secs(20),
        said: Duration::ZERO,
        whole: Duration::from_secs(30),
    };

    /// A folder with a program in it that runs the stand-in, whose server says nothing.
    struct Silent(PathBuf);

    impl Silent {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("bz-silent-{name}-{}", std::process::id()));
            fs::create_dir_all(&dir).unwrap();
            let stand_in = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/stand-in.sh");
            std::os::unix::fs::symlink(stand_in, dir.join("opencode")).unwrap();
            fs::write(dir.join("silent"), "").unwrap();
            Self(dir)
        }

        fn lock(&self) -> String {
            self.0.join("lock").display().to_string()
        }

        /// Why its server didn't start.
        fn why(&self, waits: Waits) -> String {
            let program = self.0.join("opencode").display().to_string();
            match Server::within(waits, &program, &self.lock(), None, &mut |_| {}) {
                Ok(_) => "it started".to_owned(),
                Err(error) => error.to_string(),
            }
        }
    }

    impl Drop for Silent {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn asks_the_program_of_a_silent_server_its_version_and_blames_an_old_one() {
        let silent = Silent::new("old");
        assert_eq!(silent.why(QUICK), "opencode's server did not start");
        fs::write(silent.0.join("version"), "1.19.6").unwrap();
        assert_eq!(
            silent.why(QUICK),
            "this is opencode 1.19.6; Bazhen works with opencode 2 from 2.6 on"
        );
    }

    #[test]
    fn waits_no_longer_for_a_program_that_never_says_its_version() {
        let silent = Silent::new("hangs");
        fs::write(silent.0.join("hangs"), "").unwrap();
        let waits = Waits {
            version: Duration::from_millis(100),
            ..QUICK
        };
        let began = Instant::now();
        assert_eq!(silent.why(waits), "opencode's server did not start");
        assert!(began.elapsed() < Duration::from_secs(20));
    }

    #[test]
    fn lets_no_other_start_begin_while_a_server_that_failed_is_still_going() {
        let silent = Silent::new("going");
        thread::scope(|s| {
            for _ in 0..3 {
                s.spawn(|| silent.why(QUICK));
            }
        });
        let served = fs::read_to_string(silent.0.join("served")).unwrap();
        assert_eq!(served.lines().count(), 3);
        assert!(!silent.0.join("clashed").exists());
    }

    #[test]
    fn tells_that_it_waits_for_another_start_and_gives_up_in_time() {
        let silent = Silent::new("turn");
        let path = silent.lock();
        let mut quiet = Vec::new();
        let held = turn(&path, QUICK, &mut |line| quiet.push(line.to_owned())).unwrap();
        assert_eq!(quiet, [""; 0]);
        let mut told = Vec::new();
        let waits = Waits {
            turn: Duration::from_millis(100),
            ..QUICK
        };
        let gave_up = turn(&path, waits, &mut |line| told.push(line.to_owned()));
        assert!(matches!(gave_up, Err(StartError::Busy)));
        assert_eq!(told, ["Waiting for another opencode to start…"]);
        let taken = open(Path::new(&path)).unwrap();
        assert!(matches!(taken.try_lock(), Err(TryLockError::WouldBlock)));
        drop(held);
        assert!(turn(&path, waits, &mut |_| {}).is_ok());
    }
}
