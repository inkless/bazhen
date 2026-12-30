//! Programs the human confirms: each is one file, named in `config.toml`, whose text a paired
//! device confirms before the daemon runs its own copy of it.

use std::fmt;

use serde::{Deserialize, Serialize};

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
    pub time_limit_seconds: u32,
    pub text: String,
}

/// The text is a file of the user's: it shows only how long it is.
impl fmt::Debug for ProgramText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProgramText")
            .field("file", &self.file)
            .field("time_limit_seconds", &self.time_limit_seconds)
            .field("text", &self.text.len())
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

crate::object::objects!(ProgramOffer, ProgramText, ConfirmProgramRequest,);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::redaction::hides_the_secret;

    #[test]
    fn an_offer_shows_lengths_but_never_the_text() {
        let text = || ProgramText {
            file: "~/bin/alert".to_owned(),
            time_limit_seconds: 10,
            text: "s3cret".to_owned(),
        };
        let offer = ProgramOffer {
            name: "notify".to_owned(),
            digest: "0".repeat(64),
            now: text(),
            confirmed: Some(text()),
            altered: false,
        };
        hides_the_secret(&offer, &["notify", "~/bin/alert", "6"]);
    }
}
