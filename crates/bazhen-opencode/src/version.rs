//! Which versions of opencode this works with.

use serde_json::Value;

use crate::StartError;
use crate::api::Api;

/// Whether `version` is of opencode 2, from 2.6 on: what is asked of the server is there since
/// 2.6, and another major version may read a session's rules another way.
pub fn fits(version: &str) -> bool {
    let mut parts = version.split(['.', '-', '+']);
    let mut number = || parts.next().and_then(|part| part.parse::<u32>().ok());
    matches!((number(), number()), (Some(2), Some(minor)) if minor >= 6)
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
