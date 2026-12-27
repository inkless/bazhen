//! What the agent's own server says happens on it, as its events come.

use std::io::{self, Read as _};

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

/// Calls `read` when the events at `path` begin, and after each that comes, with the sessions it
/// names, until they end.
pub(crate) fn watch(
    api: &Api,
    path: &str,
    read: &mut dyn FnMut(Vec<String>) -> Result<(), ApiError>,
) -> Result<(), ApiError> {
    let mut events = api.stream(path)?;
    let mut some = vec![0; 64 << 10];
    let mut line = Vec::new();
    read(Vec::new())?;
    loop {
        let count = match events.read(&mut some) {
            Ok(0) => return Ok(()),
            Ok(count) => count,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(ApiError::Io(e)),
        };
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
