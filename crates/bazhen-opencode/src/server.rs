//! An opencode server of one agent's own.

use std::collections::VecDeque;
use std::fmt::Write as _;
use std::fs::{File, OpenOptions};
use std::io::{BufRead as _, BufReader, Read};
use std::net::SocketAddr;
use std::os::unix::fs::OpenOptionsExt as _;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use crate::api::Api;
use crate::{Plan, StartError};

/// Longer than a server takes to say where it listens, on a new home and a busy machine.
const UP: Duration = Duration::from_secs(60);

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
    /// Starts a server under the plan's lock, which is held until the server says where it listens.
    pub(crate) fn start(plan: &Plan) -> Result<Self, StartError> {
        let locked = |source| StartError::Lock {
            path: plan.lock.clone(),
            source,
        };
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .mode(0o600)
            .open(&plan.lock)
            .map_err(locked)?;
        lock.lock().map_err(locked)?;
        let password = password().map_err(StartError::Password)?;
        let failed = |source| StartError::Program {
            program: plan.program.clone(),
            source,
        };
        let mut child = given(Command::new(&plan.program), &password)
            .args(["serve", "--stdio", "--port", "0"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(failed)?;
        let (Some(input), Some(out), Some(err)) =
            (child.stdin.take(), child.stdout.take(), child.stderr.take())
        else {
            return Err(StartError::NoServer {
                said: String::new(),
            });
        };
        let said = lines(err);
        let printed = lines(out);
        let Some((url, at)) = listening(&printed, Instant::now() + UP) else {
            drop(input);
            return Err(StartError::NoServer { said: last(&said) });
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
        let by = Instant::now() + ENDED;
        while matches!(self.child.try_wait(), Ok(None)) && Instant::now() < by {
            thread::sleep(Duration::from_millis(5));
        }
    }
}

fn given(mut command: Command, password: &str) -> Command {
    for name in PASSWORD_NAMES {
        command.env(name, password);
    }
    command
}

/// 32 random bytes, in hex.
fn password() -> std::io::Result<String> {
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
fn lines(from: impl Read + Send + 'static) -> mpsc::Receiver<String> {
    let (tell, told) = mpsc::channel();
    thread::spawn(move || {
        let mut from = BufReader::new(from);
        let mut line = Vec::new();
        while matches!(from.by_ref().take(LINE_MAX).read_until(b'\n', &mut line), Ok(n) if n > 0) {
            // With no one to tell, the pipe is still read.
            let _ = tell.send(String::from_utf8_lossy(&line).trim_end().to_owned());
            line.clear();
        }
    });
    told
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

/// The last of the lines that have come.
fn last(said: &mpsc::Receiver<String>) -> String {
    let mut kept = VecDeque::new();
    while let Ok(line) = said.recv_timeout(Duration::from_millis(200)) {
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
    let url = said.get("url")?.as_str()?;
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
}
