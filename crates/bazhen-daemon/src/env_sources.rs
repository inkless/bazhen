//! What the system's own programs print of the person and their desktop session.

use std::collections::BTreeMap;
use std::ffi::OsString;

use serde::Deserialize;

/// The session's variables, from what `busctl` prints of them, or none where it isn't that.
#[must_use]
pub fn session_of(printed: &str) -> Option<BTreeMap<OsString, OsString>> {
    #[derive(Deserialize)]
    struct Property {
        data: Vec<String>,
    }
    let read: Property = serde_json::from_str(printed).ok()?;
    let env: BTreeMap<OsString, OsString> = read
        .data
        .iter()
        .filter_map(|entry| entry.split_once('='))
        .filter(|(name, _)| !name.is_empty())
        .map(|(name, value)| (name.into(), value.into()))
        .collect();
    (!env.is_empty()).then_some(env)
}

/// The last field of the one line a user's entry is, which is their shell.
#[must_use]
pub fn shell_of(entry: &str) -> Option<OsString> {
    let shell = entry.trim_end().rsplit(':').next()?;
    shell.starts_with('/').then(|| shell.into())
}
