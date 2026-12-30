//! The automatic approver: Claude Code or Codex, asked about each permission request before the human
//! is, while its switch is on.

use std::fmt;

use serde::{Deserialize, Serialize};

/// Who answered, as events name the automatic approver, which is asked first for each permission
/// request while its switch is on.
pub const APPROVER: &str = "approver";

/// `POST /v1/approver`: the automatic approver's switch. Only a paired device turns it on, and anyone
/// turns it off, an agent too.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "SwitchApproverRequest")]
pub struct SwitchApproverRequest {
    pub on: bool,
}

/// `POST /v1/approver`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "SwitchApproverResponse")]
pub struct SwitchApproverResponse {}

/// `POST /v1/approver/try`, from a paired device: what the automatic approver said of a sample
/// request. And how one run of a confirmed copy ended.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "TryApproverResponse", rename_all = "camelCase")]
pub struct TryApproverResponse {
    /// None where it didn't exit by itself, which `problem` then explains.
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<i32>"))]
    pub exit_code: Option<i32>,
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<String>"))]
    pub problem: Option<String>,
    /// The first 64 KiB it printed, as `stderr` is.
    pub stdout: String,
    pub stderr: String,
}

/// What was printed may be anything: it shows only how long that is.
impl fmt::Debug for TryApproverResponse {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TryApproverResponse")
            .field("exit_code", &self.exit_code)
            .field("problem", &self.problem)
            .field("stdout", &self.stdout.len())
            .field("stderr", &self.stderr.len())
            .finish()
    }
}

crate::object::objects!(
    SwitchApproverRequest,
    SwitchApproverResponse,
    TryApproverResponse,
);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::redaction::hides_the_secret;

    #[test]
    fn a_try_shows_lengths_but_never_what_was_said() {
        let tried = TryApproverResponse {
            exit_code: Some(3),
            problem: None,
            stdout: "s3cret".to_owned(),
            stderr: "s3cret".to_owned(),
        };
        hides_the_secret(&tried, &["3", "6"]);
    }
}
