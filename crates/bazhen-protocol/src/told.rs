//! The text an agent was given at its launch.

use serde::{Deserialize, Serialize};

/// Whose words a part of the text an agent was given is: Bazhen's for every agent but a Plain one,
/// its preset's own with what the template around it says, where it keeps notes of its own, Bazhen's
/// few for a Plain agent, the user's own for every agent, or what there was to say of the worktree
/// it started in. The whole text is one part where that isn't known.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "lowercase")]
pub enum ToldOf {
    Whole,
    Shared,
    Preset,
    Folder,
    Plain,
    Own,
    Worktree,
}

impl ToldOf {
    /// The word it is on the wire, which that part of an agent's prompt is kept under too.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Whole => "whole",
            Self::Shared => "shared",
            Self::Preset => "preset",
            Self::Folder => "folder",
            Self::Plain => "plain",
            Self::Own => "own",
            Self::Worktree => "worktree",
        }
    }
}

/// A part of the text an agent was given. The parts one after another are that text, so a part has
/// the blank lines around it too.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "ToldPart")]
pub struct ToldPart {
    pub of: ToldOf,
    pub text: String,
}

/// Its text is what an agent was told: it shows only how long that is.
impl std::fmt::Debug for ToldPart {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ToldPart")
            .field("of", &self.of)
            .field("text", &self.text.len())
            .finish()
    }
}

/// How the text an agent was given, less what it was told of its worktree, compares with the one an
/// agent launched as it was would be given now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub enum TodaysText {
    Same,
    Different,
    /// It can't be said: the text was kept in one part, and holds more than today's.
    Unknown,
    /// There is none: what it was launched from is defined no more.
    Gone,
    /// It can't be made without the folder of the agent's project, which isn't there.
    NoFolder,
}

/// `GET /v1/agents/:id/told`: the text the agent was given at its launch, for the human alone. A
/// restart gives it again.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "AgentToldResponse", tag = "kind", rename_all = "lowercase")]
pub enum AgentToldResponse {
    Told {
        parts: Vec<ToldPart>,
        today: TodaysText,
        /// Whether it was launched as a Plain agent, told none of Bazhen's text for the others.
        plain: bool,
    },
    /// Bazhen told it nothing, but what there was to say of its worktree if it started in one.
    Nothing {
        #[serde(
            default,
            deserialize_with = "crate::nullable::optional",
            skip_serializing_if = "Option::is_none"
        )]
        #[cfg_attr(feature = "schema", schemars(with = "String"))]
        worktree: Option<String>,
    },
    /// It was launched before the text was kept.
    Unkept,
}

/// Its texts are what an agent was told: it shows only how long they are.
impl std::fmt::Debug for AgentToldResponse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Told {
                parts,
                today,
                plain,
            } => f
                .debug_struct("Told")
                .field("parts", parts)
                .field("today", today)
                .field("plain", plain)
                .finish(),
            Self::Nothing { worktree } => f
                .debug_struct("Nothing")
                .field("worktree", &worktree.as_ref().map(String::len))
                .finish(),
            Self::Unkept => f.write_str("Unkept"),
        }
    }
}

crate::object::objects!(ToldPart, AgentToldResponse);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::redaction::hides_the_secret;

    #[test]
    fn a_part_of_what_an_agent_was_given_is_named_as_it_is_on_the_wire() {
        for of in [
            ToldOf::Whole,
            ToldOf::Shared,
            ToldOf::Preset,
            ToldOf::Folder,
            ToldOf::Plain,
            ToldOf::Own,
            ToldOf::Worktree,
        ] {
            assert_eq!(serde_json::to_value(of).unwrap(), of.name());
        }
    }

    #[test]
    fn a_text_an_agent_was_told_shows_how_long_it_is_but_never_its_words() {
        let told = AgentToldResponse::Told {
            parts: vec![ToldPart {
                of: ToldOf::Whole,
                text: "export TOKEN=s3cret".to_owned(),
            }],
            today: TodaysText::Same,
            plain: false,
        };
        hides_the_secret(&told, &["text: 19", "Whole", "Same"]);
        let nothing = AgentToldResponse::Nothing {
            worktree: Some("export TOKEN=s3cret".to_owned()),
        };
        hides_the_secret(&nothing, &["Nothing", "19"]);
    }
}
