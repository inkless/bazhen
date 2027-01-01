//! Which sessions of a server that others use are the agent's: its own, and those that one started.

use std::collections::HashMap;

use serde_json::Value;

use crate::api::{Api, ApiError};
use crate::events::is_id;
use crate::screen::active;

/// How many sessions may have started each other: far more than opencode's subagents do.
const DEEPEST: usize = 32;

pub(crate) struct Kin {
    session: String,
    /// Those seen so far, and whether each is the agent's: which one started it never changes.
    seen: HashMap<String, bool>,
}

impl Kin {
    pub(crate) fn new(session: &str) -> Self {
        Self {
            session: session.to_owned(),
            seen: HashMap::from([(session.to_owned(), true)]),
        }
    }

    /// The agent's sessions that are at work now.
    pub(crate) fn active(&mut self, api: &Api) -> Result<(Value, Vec<String>), ApiError> {
        // It is asked for each time: one that was deleted is at work no more, and nothing else
        // would say so.
        let root = api.get(&format!("/api/session/{}", self.session))?;
        let mut own = Vec::new();
        for id in active(api)? {
            if is_id(&id) && self.is_own(api, &id)? {
                own.push(id);
            }
        }
        Ok((root, own))
    }

    fn is_own(&mut self, api: &Api, id: &str) -> Result<bool, ApiError> {
        let mut line = Vec::new();
        let seen = &self.seen;
        let known = |id: &str| seen.get(id).copied();
        let own = match climb(api, id, &mut line, known) {
            Ok(own) => own.unwrap_or(false),
            Err(error @ ApiError::Io(_)) => return Err(error),
            // It was deleted meanwhile, or can't be read now: others' sessions are no reason to
            // know nothing of the agent's. It is asked for again the next time.
            Err(_) => return Ok(false),
        };
        self.seen.extend(line.into_iter().map(|id| (id, own)));
        Ok(own)
    }
}

/// What `known` says of the session `id`, or else of the nearest above it that it knows, going from
/// each to the one that started it. None where it knows none. Those asked for are put in `line`.
fn climb<T>(
    api: &Api,
    id: &str,
    line: &mut Vec<String>,
    known: impl Fn(&str) -> Option<T>,
) -> Result<Option<T>, ApiError> {
    let mut at = id.to_owned();
    loop {
        if let Some(found) = known(&at) {
            return Ok(Some(found));
        }
        let session = api.get(&format!("/api/session/{at}"))?;
        let parent = session.pointer("/data/parentID").and_then(Value::as_str);
        line.push(at);
        match parent {
            Some(parent) if is_id(parent) && line.len() < DEEPEST => at = String::from(parent),
            _ => return Ok(None),
        }
    }
}

/// Which of `sessions` the session `id` is, or was started by.
pub(crate) fn among(api: &Api, id: &str, sessions: &[String]) -> Result<Option<String>, ApiError> {
    if !is_id(id) {
        return Ok(None);
    }
    let known = |id: &str| sessions.iter().find(|one| *one == id).cloned();
    match climb(api, id, &mut Vec::new(), known) {
        // One that isn't there is none of them.
        Err(ApiError::Status { status: 404, .. }) => Ok(None),
        found => found,
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Read as _, Write as _};
    use std::net::{SocketAddr, TcpListener};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::thread;
    use std::time::{Duration, Instant};

    use super::*;

    /// A server whose session `ses_<n>` was started by the one that `above` gives for n, each answer
    /// `after` a time; and how often it was asked.
    fn server(above: fn(usize) -> usize, after: Duration) -> (SocketAddr, Arc<AtomicUsize>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let (at, asked) = (
            listener.local_addr().unwrap(),
            Arc::<AtomicUsize>::default(),
        );
        let count = Arc::clone(&asked);
        thread::spawn(move || {
            for stream in listener.incoming() {
                let (mut stream, mut seen) = (stream.unwrap(), [0; 4096]);
                let read = stream.read(&mut seen).unwrap();
                count.fetch_add(1, Ordering::Relaxed);
                let path = String::from_utf8_lossy(&seen[..read]).into_owned();
                let id = path.split(' ').nth(1).unwrap().rsplit('_').next().unwrap();
                let n: usize = id.parse().unwrap();
                thread::sleep(after);
                let body = format!(
                    r#"{{"data":{{"id":"ses_{n}","parentID":"ses_{}"}}}}"#,
                    above(n)
                );
                let length = body.len();
                // One that gave up has closed it.
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Length: {length}\r\n\r\n{body}"
                );
            }
        });
        (at, asked)
    }

    fn found(at: SocketAddr, id: &str, within: Duration) -> Result<Option<String>, ApiError> {
        among(
            &Api::open_until(at, Instant::now() + within),
            id,
            &["ses_0".to_owned()],
        )
    }

    #[test]
    fn goes_up_from_a_session_no_further_than_sessions_begin_each_other() {
        let long = Duration::from_secs(20);
        let (at, asked) = server(|n| n - 1, Duration::ZERO);
        let last = format!("ses_{}", DEEPEST - 1);
        assert_eq!(found(at, &last, long).unwrap().as_deref(), Some("ses_0"));
        assert_eq!(found(at, "ses_1000", long).unwrap(), None);
        assert_eq!(asked.load(Ordering::Relaxed), DEEPEST - 1 + DEEPEST);

        let (at, asked) = server(|n| if n == 1 { 2 } else { 1 }, Duration::ZERO);
        assert_eq!(found(at, "ses_1", long).unwrap(), None, "in a circle");
        assert_eq!(asked.load(Ordering::Relaxed), DEEPEST);
    }

    #[test]
    fn takes_no_answer_that_is_longer_than_a_session_is_told_in() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let at = listener.local_addr().unwrap();
        thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let _ = stream.read(&mut [0; 4096]).unwrap();
                let title = "x".repeat(1 << 20);
                let body = format!(r#"{{"data":{{"parentID":"ses_0","title":"{title}"}}}}"#);
                let length = body.len();
                // It is closed before all of it is read.
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Length: {length}\r\n\r\n{body}"
                );
            }
        });
        let found = found(at, "ses_1", Duration::from_secs(20));
        assert!(matches!(found, Err(ApiError::Failed(_))), "{found:?}");
    }

    #[test]
    fn gives_up_going_up_once_its_time_is_over() {
        let (at, asked) = server(|n| n - 1, Duration::from_millis(100));
        let began = Instant::now();
        let found = found(at, "ses_30", Duration::from_millis(450));
        assert!(matches!(found, Err(ApiError::Io(_))), "{found:?}");
        assert!(
            began.elapsed() < Duration::from_secs(2),
            "{:?}",
            began.elapsed()
        );
        assert!(asked.load(Ordering::Relaxed) <= 5);
    }
}
