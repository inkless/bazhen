//! What the agent's own server says happens on it, as its events come.

use std::io::{self, Read as _};
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::api::{Api, ApiError};

/// The most of one line of the events that is kept.
const LONGEST: usize = 64 << 10;

/// Which session `line` of the server's events says was made, or began a turn, by its id. An event
/// the server sends in more than one piece isn't read; these two are short.
pub fn session_in(line: &str) -> Option<String> {
    let event: Value = serde_json::from_str(line.trim_end().strip_prefix("data:")?).ok()?;
    let id = event.pointer("/data/sessionID")?.as_str()?;
    let is_one = matches!(
        event.get("type")?.as_str()?,
        "session.created" | "session.execution.started"
    );
    (is_one && is_id(id)).then(|| id.to_owned())
}

/// Far more than the ids opencode makes have.
const ID_MAX: usize = 128;

/// Whether `id` is one a server gives a session or a request: it goes into a path.
pub(crate) fn is_id(id: &str) -> bool {
    (1..=ID_MAX).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

/// The events of background jobs, which opencode calls experimental.
const JOBS: &str = "&types=experimental.job.updated";

/// Which events are followed: those at a path, and those of background jobs unless the server
/// doesn't know them, as it refuses all for one it doesn't know.
pub(crate) struct Followed {
    path: String,
    has_jobs: bool,
}

impl Followed {
    pub(crate) fn new(path: &str) -> Self {
        Self {
            path: path.to_owned(),
            has_jobs: true,
        }
    }

    pub(crate) fn path(&self) -> String {
        let jobs = if self.has_jobs { JOBS } else { "" };
        format!("{}{jobs}", self.path)
    }

    /// Whether the events `ended` as they were refused for those of the jobs, which are left out
    /// from then on.
    pub(crate) fn drops_jobs(&mut self, ended: &Result<(), ApiError>) -> bool {
        let refused = matches!(ended, Err(ApiError::Status { status: 400, .. }));
        self.has_jobs && refused && {
            self.has_jobs = false;
            true
        }
    }
}

/// How long after an event `read` is called once more: one may be sent before what it tells of can
/// be read.
const SETTLED: Duration = Duration::from_millis(500);

/// Calls `read` when the events at `path` begin, after each that comes, with the sessions it names,
/// and once more when none came for a while, until they end. A `read` that gives back a time is
/// called again after that long, whether anything comes or not. With `silence` it also ends once
/// nothing at all came for that long: a connection can be gone with no word of it.
pub(crate) fn watch(
    api: &Api,
    path: &str,
    silence: Option<Duration>,
    read: &mut dyn FnMut(Vec<String>) -> Result<Option<Duration>, ApiError>,
) -> Result<(), ApiError> {
    let events = api.stream(path)?;
    let mut some = vec![0; 64 << 10];
    let mut line = Vec::new();
    let mut settled = false;
    let mut again = read(Vec::new())?;
    let mut heard = Instant::now();
    loop {
        let quiet = silence.map(|most| most.saturating_sub(heard.elapsed()));
        if quiet.is_some_and(|left| left.is_zero()) {
            return Err(ApiError::Io(io::ErrorKind::TimedOut.into()));
        }
        let soon = if settled { again } else { Some(SETTLED) };
        let is_soon = soon.is_some_and(|soon| quiet.is_none_or(|left| soon <= left));
        let wait = if is_soon { soon } else { quiet };
        events.set_read_timeout(wait).map_err(ApiError::Io)?;
        let count = match (&*events).read(&mut some) {
            Ok(0) => return Ok(()),
            Ok(count) => count,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) if waited(&e) && is_soon => 0,
            Err(e) if waited(&e) => continue,
            Err(e) => return Err(ApiError::Io(e)),
        };
        settled = count == 0;
        if count > 0 {
            heard = Instant::now();
        }
        let mut named = Vec::new();
        for byte in some.iter().take(count) {
            if *byte == b'\n' {
                named.extend(std::str::from_utf8(&line).ok().and_then(session_in));
                line.clear();
            } else if line.len() < LONGEST {
                line.push(*byte);
            }
        }
        again = read(named)?;
    }
}

/// Whether nothing came in the time given.
fn waited(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
    )
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;
    use std::net::TcpListener;
    use std::sync::mpsc::channel;
    use std::thread;

    use super::*;

    /// How `watch` ends on events that begin with one and then only a sign of life, every so
    /// often, `signs` times. The connection stays open after them.
    fn watched(signs: u32, silence: Duration) -> (Result<(), ApiError>, Duration) {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let at = server.local_addr().unwrap();
        let (over, is_over) = channel::<()>();
        let serving = thread::spawn(move || {
            let (mut to, _) = server.accept().unwrap();
            to.write_all(b"HTTP/1.1 200 OK\r\n\r\ndata: {}\n").unwrap();
            for _ in 0..signs {
                thread::sleep(SETTLED);
                to.write_all(b":\n").unwrap();
            }
            let _ = is_over.recv();
        });
        let began = Instant::now();
        let ended = watch(&Api::open_at(at), "/", Some(silence), &mut |_| Ok(None));
        let took = began.elapsed();
        drop(over);
        serving.join().unwrap();
        (ended, took)
    }

    #[test]
    fn ends_when_nothing_came_for_too_long_and_not_while_there_are_signs_of_life() {
        let silence = SETTLED * 2;
        let (ended, took) = watched(4, silence);
        assert!(matches!(ended, Err(ApiError::Io(_))), "{ended:?}");
        assert!(took >= SETTLED * 4 + silence, "it ended after {took:?}");
        assert!(took < Duration::from_secs(6), "it ended after {took:?}");
    }
}
