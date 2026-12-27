//! What the agent's own server says happens on it, as its events come.

use std::io::{self, Read as _};
use std::time::Duration;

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
    // It goes into a path.
    let is_id = !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
    (is_one && is_id).then(|| id.to_owned())
}

/// How long after an event `read` is called once more: one may be sent before what it tells of can
/// be read.
const SETTLED: Duration = Duration::from_millis(500);

/// Calls `read` when the events at `path` begin, after each that comes, with the sessions it names,
/// and once more when none came for a while, until they end.
pub(crate) fn watch(
    api: &Api,
    path: &str,
    read: &mut dyn FnMut(Vec<String>) -> Result<(), ApiError>,
) -> Result<(), ApiError> {
    let mut events = api.stream(path)?;
    let mut some = vec![0; 64 << 10];
    let mut line = Vec::new();
    let mut settled = false;
    read(Vec::new())?;
    loop {
        let wait = (!settled).then_some(SETTLED);
        events.set_read_timeout(wait).map_err(ApiError::Io)?;
        let count = match events.read(&mut some) {
            Ok(0) => return Ok(()),
            Ok(count) => count,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) if !settled && waited(&e) => 0,
            Err(e) => return Err(ApiError::Io(e)),
        };
        settled = count == 0;
        let mut named = Vec::new();
        for byte in some.iter().take(count) {
            if *byte == b'\n' {
                named.extend(std::str::from_utf8(&line).ok().and_then(session_in));
                line.clear();
            } else if line.len() < LONGEST {
                line.push(*byte);
            }
        }
        read(named)?;
    }
}

/// Whether nothing came in the time given.
fn waited(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
    )
}
