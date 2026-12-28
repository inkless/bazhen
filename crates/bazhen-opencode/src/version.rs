//! Which versions of opencode this works with.

use std::process::{Command, Stdio};
use std::time::Duration;

use serde_json::Value;

use crate::StartError;
use crate::api::Api;
use crate::children;
use crate::server::lines;

/// Whether `version` is of opencode 2, from 2.6 on: what is asked of the server is there since
/// 2.6, and another major version may read a session's rules another way.
pub fn fits(version: &str) -> bool {
    let mut parts = version.split(['.', '-', '+']);
    let mut number = || parts.next().and_then(|part| part.parse::<u32>().ok());
    matches!((number(), number()), (Some(2), Some(minor)) if minor >= 6)
}

/// Whether `version` is of an opencode 2 that a session elsewhere may be opened on, from 2.5.1 on:
/// a session there is only made, read and shown, which that one does as 2.6 does.
pub(crate) fn joins(version: &str) -> bool {
    let mut parts = version.split(['.', '-', '+']);
    let mut number = || parts.next().and_then(|part| part.parse::<u32>().ok());
    matches!(
        (number(), number(), number()),
        (Some(2), Some(5), Some(1..)) | (Some(2), Some(6..), _)
    )
}

/// The version `program` says it is of, when this doesn't work with it. For a server that says
/// nothing: one of an older opencode doesn't know how it was asked to say where it listens. A
/// program that says none `within` that time is waited for no longer.
pub(crate) fn unfit(program: &str, within: Duration) -> Option<String> {
    let mut asked = Command::new(program);
    asked
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut child = children::start(&mut asked).ok()?;
    let version = lines(child.stdout.take()?).recv_timeout(within).ok()?;
    // What names no version at all is no reason to blame one.
    let numbered = version.starts_with(|c: char| c.is_ascii_digit());
    (numbered && !fits(&version)).then_some(version)
}

/// Refuses a server whose version doesn't fit, or that names none.
pub(crate) fn check(api: &Api) -> Result<(), StartError> {
    let info = api.get("/api/info")?;
    let version = info.get("version").and_then(Value::as_str);
    match version {
        Some(version) if fits(version) => Ok(()),
        found => Err(StartError::Version(
            found.unwrap_or("of no version it names").to_owned(),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joins_opencode_2_from_2_5_1_on() {
        for taken in ["2.5.1", "2.5.9", "2.6.0", "2.6.7", "2.10.0-beta.1"] {
            assert!(joins(taken), "{taken}");
        }
        for refused in ["2.5.0", "2.4.9", "1.19.6", "3.5.1", "2.5", "2", "", "local"] {
            assert!(!joins(refused), "{refused}");
        }
    }

    #[test]
    fn takes_opencode_2_from_2_6_on() {
        for taken in ["2.6.0", "2.6.6", "2.7.0-beta.1", "2.10.0"] {
            assert!(fits(taken), "{taken}");
        }
        for refused in [
            "2.5.9", "1.19.6", "3.0.0", "20.6.0", "2", "", "local", "v2.6.6",
        ] {
            assert!(!fits(refused), "{refused}");
        }
    }
}
