//! Programs the human confirms: each is one file, named in `config.toml`, whose text a paired
//! device confirms before the daemon runs its own copy of it. `answers.toml`, the list of who is
//! asked, is confirmed the same way under that name, and never run.

use std::fmt;

use serde::{Deserialize, Serialize};

/// Who answered, as events name the automatic approver, which is asked first for each permission
/// request while its switch is on.
pub const APPROVER: &str = "approver";

/// The most characters a program's name holds.
pub const PROGRAM_NAME_MAX: usize = 32;

/// The most programs `config.toml` may name.
pub const PROGRAMS_MAX: usize = 16;

/// The largest file that can be confirmed, in bytes: a person reads all of it.
pub const PROGRAM_TEXT_MAX: usize = 64 * 1024;

/// How long a program may run when its entry doesn't say, and at most, in seconds.
pub const PROGRAM_SECONDS_DEFAULT: u32 = 10;
pub const PROGRAM_SECONDS_MAX: u32 = 120;

/// Whether `name` can name a program: 1 to [`PROGRAM_NAME_MAX`] of `a-z`, `0-9` and `-`.
#[must_use]
pub fn is_program_name(name: &str) -> bool {
    (1..=PROGRAM_NAME_MAX).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// Whether `digest` is written as a [`ProgramOffer`]'s is: SHA-256 in lowercase hex.
#[must_use]
pub fn is_digest(digest: &str) -> bool {
    digest.len() == 64
        && digest
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// `GET /v1/programs/:name/offer`: what confirming the program now would confirm, and what runs
/// until then.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "ProgramOffer")]
pub struct ProgramOffer {
    pub name: String,
    /// Of the name and everything in `now`: a confirmation carries it back.
    #[cfg_attr(feature = "schema", schemars(regex(pattern = "^[0-9a-f]{64}$")))]
    pub digest: String,
    pub now: ProgramText,
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<ProgramText>")
    )]
    pub confirmed: Option<ProgramText>,
    /// Whether the text held as confirmed was changed in the daemon's database: it doesn't run, and
    /// `confirmed` is null.
    #[serde(default)]
    pub altered: bool,
}

/// A program whole: all that a person confirms besides its name.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "ProgramText", rename_all = "camelCase")]
pub struct ProgramText {
    /// As `config.toml` names it.
    pub file: String,
    /// 0 for `answers.toml`, which is never run.
    pub time_limit_seconds: u32,
    pub text: String,
    /// What the list in `text` means, in words; none for a program.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<String>"))]
    pub means: Option<String>,
}

/// The text is a file of the user's: it shows only how long it is.
impl fmt::Debug for ProgramText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProgramText")
            .field("file", &self.file)
            .field("time_limit_seconds", &self.time_limit_seconds)
            .field("text", &self.text.len())
            .field("means", &self.means)
            .finish()
    }
}

/// `POST /v1/programs/:name/confirm`, from a paired device: `digest` is the offer's it read, and
/// anything changed since is a conflict.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "ConfirmProgramRequest")]
pub struct ConfirmProgramRequest {
    #[cfg_attr(feature = "schema", schemars(regex(pattern = "^[0-9a-f]{64}$")))]
    pub digest: String,
}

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

/// `POST /v1/programs/:name/try`, from a paired device: how one run of the confirmed copy ended. And
/// `POST /v1/approver/try`: what the automatic approver said of a sample request.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "TryProgramResponse", rename_all = "camelCase")]
pub struct TryProgramResponse {
    /// None where it didn't exit by itself, which `problem` then explains.
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<i32>"))]
    pub exit_code: Option<i32>,
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<String>"))]
    pub problem: Option<String>,
    /// The first 64 KiB it printed, as `stderr` is.
    pub stdout: String,
    pub stderr: String,
}

/// What a program printed may be anything: it shows only how long that is.
impl fmt::Debug for TryProgramResponse {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TryProgramResponse")
            .field("exit_code", &self.exit_code)
            .field("problem", &self.problem)
            .field("stdout", &self.stdout.len())
            .field("stderr", &self.stderr.len())
            .finish()
    }
}

crate::object::objects!(
    ProgramOffer,
    ProgramText,
    ConfirmProgramRequest,
    SwitchApproverRequest,
    SwitchApproverResponse,
    TryProgramResponse,
);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::redaction::hides_the_secret;

    #[test]
    fn an_offer_and_a_tried_programs_answer_show_lengths_but_never_the_text() {
        let text = || ProgramText {
            file: "~/bin/alert".to_owned(),
            time_limit_seconds: 10,
            text: "s3cret".to_owned(),
            means: None,
        };
        let offer = ProgramOffer {
            name: "notify".to_owned(),
            digest: "0".repeat(64),
            now: text(),
            confirmed: Some(text()),
            altered: false,
        };
        hides_the_secret(&offer, &["notify", "~/bin/alert", "6"]);
        let tried = TryProgramResponse {
            exit_code: Some(3),
            problem: None,
            stdout: "s3cret".to_owned(),
            stderr: "s3cret".to_owned(),
        };
        hides_the_secret(&tried, &["3", "6"]);
    }

    #[test]
    fn takes_only_short_plain_names() {
        for name in ["notify", "a", "find-box-2", &"x".repeat(PROGRAM_NAME_MAX)] {
            assert!(is_program_name(name), "{name}");
        }
        for name in ["", "Notify", "a_b", "a/b", "..", "é", &"x".repeat(33)] {
            assert!(!is_program_name(name), "{name}");
        }
    }
}
