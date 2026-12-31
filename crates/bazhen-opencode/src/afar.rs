//! What the daemon itself asks of a server elsewhere, for the tools it lends to the agents there.
//! Each asks on connections of its own, and has all its answers `by` a time or fails.

use std::net::SocketAddr;
use std::time::Instant;

use serde_json::{Value, json};

use crate::api::{Api, ApiError, encoded, is_there};
use crate::joined::is_same_folder;
use crate::kin::among;

/// The path of the socket on which a client lends the sessions in `folder` tools, as `name`.
pub fn lending_path(name: &str, folder: &str) -> String {
    format!(
        "/api/experimental/client-mcp?name={}&location[directory]={}",
        encoded(name),
        encoded(folder)
    )
}

/// Whether the server at `at` has `session`.
///
/// # Errors
///
/// When it doesn't say.
pub fn has(at: SocketAddr, session: &str, by: Instant) -> Result<bool, ApiError> {
    let said = Api::open_until(at, by).get(&format!("/api/session/{session}"));
    is_there(session, said)
}

/// Whether what is asked for in `folder` at `at` is done there. What leads there may name one folder
/// for all, and what is lent to another is then lent to that one.
///
/// # Errors
///
/// When the server doesn't name the folder it takes.
pub fn takes_folder(at: SocketAddr, folder: &str, by: Instant) -> Result<bool, ApiError> {
    let path = format!("/api/location?location[directory]={}", encoded(folder));
    let said = Api::open_until(at, by).get(&path)?;
    let named = said.get("directory").and_then(Value::as_str);
    let named = named.ok_or_else(|| ApiError::Failed("opencode names no folder".to_owned()))?;
    Ok(is_same_folder(folder, named))
}

/// Which of `sessions` the session `id` is, or was started by, over other sessions.
///
/// # Errors
///
/// When the server at `at` doesn't say.
pub fn started_by(
    at: SocketAddr,
    id: &str,
    sessions: &[String],
    by: Instant,
) -> Result<Option<String>, ApiError> {
    among(&Api::open_until(at, by), id, sessions)
}

fn entry(session: &str) -> String {
    format!("/api/experimental/session/{session}/instructions/entries/bazhen")
}

/// Has `words` stand among the instructions of `session`, in place of those Bazhen gave it before.
///
/// # Errors
///
/// When the server at `at` doesn't take them.
pub fn instruct(at: SocketAddr, session: &str, words: &str, by: Instant) -> Result<(), ApiError> {
    let words = json!({ "value": words });
    Api::open_until(at, by)
        .put(&entry(session), &words)
        .map(drop)
}

/// Takes Bazhen's words out of the instructions of `session` again.
///
/// # Errors
///
/// When the server at `at` doesn't.
pub fn uninstruct(at: SocketAddr, session: &str, by: Instant) -> Result<(), ApiError> {
    Api::open_until(at, by).delete(&entry(session)).map(drop)
}
