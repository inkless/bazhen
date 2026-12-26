//! Presets, as their files define them.

use serde::{Deserialize, Serialize};

use crate::names::Preset;

/// The presets Bazhen ships a definition of, in the order a client lists them. A user's file may
/// replace any, but none goes away.
pub const BUILTIN_PRESETS: [&str; 3] = ["lead", "worker", "reviewer"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "lowercase")]
pub enum PresetSource {
    Builtin,
    User,
}

/// The picture a client may draw beside an agent started from a preset.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "lowercase")]
pub enum AgentIcon {
    Flag,
    Hammer,
    Eye,
    Compass,
    Flask,
    Bug,
    Book,
    Pen,
    Shield,
    Star,
}

impl AgentIcon {
    pub const ALL: [Self; 10] = [
        Self::Flag,
        Self::Hammer,
        Self::Eye,
        Self::Compass,
        Self::Flask,
        Self::Bug,
        Self::Book,
        Self::Pen,
        Self::Shield,
        Self::Star,
    ];

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Flag => "flag",
            Self::Hammer => "hammer",
            Self::Eye => "eye",
            Self::Compass => "compass",
            Self::Flask => "flask",
            Self::Bug => "bug",
            Self::Book => "book",
            Self::Pen => "pen",
            Self::Shield => "shield",
            Self::Star => "star",
        }
    }
}

/// The color of an [`AgentIcon`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "lowercase")]
pub enum AgentColor {
    Purple,
    Pink,
    Cyan,
}

impl AgentColor {
    pub const ALL: [Self; 3] = [Self::Purple, Self::Pink, Self::Cyan];

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Purple => "purple",
            Self::Pink => "pink",
            Self::Cyan => "cyan",
        }
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "PresetDefinition", rename_all = "camelCase")]
pub struct PresetDefinition {
    pub key: Preset,
    pub title: String,
    pub description: String,
    /// Where a client lists the preset's agents among the others: the higher, the nearer the top.
    #[serde(default)]
    #[cfg_attr(
        feature = "schema",
        schemars(range(min = -9_007_199_254_740_991_i64, max = 9_007_199_254_740_991_i64))
    )]
    pub priority: i64,
    /// An [`AgentIcon`]'s name; null for none. A client that doesn't know the name draws none.
    #[serde(default)]
    pub icon: Option<String>,
    /// An [`AgentColor`]'s name, for the icon; null for the text's own color, which a client that
    /// doesn't know the name draws it in.
    #[serde(default)]
    pub color: Option<String>,
    /// The folder its agents keep notes of their own in, below their project's in the notebook, with
    /// `{{name}}` for the name an agent was launched with; null for none.
    #[serde(default)]
    pub notes_folder: Option<String>,
    pub prompt: String,
    pub source: PresetSource,
}

/// A preset's prompt is text an agent is told: it shows only how long it is.
impl std::fmt::Debug for PresetDefinition {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PresetDefinition")
            .field("key", &self.key)
            .field("title", &self.title)
            .field("description", &self.description)
            .field("priority", &self.priority)
            .field("icon", &self.icon)
            .field("color", &self.color)
            .field("notes_folder", &self.notes_folder)
            .field("prompt", &self.prompt.len())
            .field("source", &self.source)
            .finish()
    }
}

/// A preset or prompt file that was skipped, or taken with a notice, and why. Agents may read it, so
/// it names a file, a line and a fixed kind of problem, and never quotes what a person wrote.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "PresetProblem")]
pub struct PresetProblem {
    pub file: String,
    pub problem: String,
}

/// `GET /v1/presets`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "PresetsResponse")]
pub struct PresetsResponse {
    pub presets: Vec<PresetDefinition>,
    /// Each file that wasn't taken, and why.
    pub problems: Vec<PresetProblem>,
    /// Each file taken as written that a human may not have meant to write so.
    pub notices: Vec<PresetProblem>,
}

crate::object::objects!(PresetDefinition, PresetProblem, PresetsResponse,);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::redaction::hides_the_secret;

    #[test]
    fn an_icon_and_a_color_are_named_as_they_are_on_the_wire() {
        for icon in AgentIcon::ALL {
            assert_eq!(serde_json::to_value(icon).unwrap(), icon.name());
        }
        for color in AgentColor::ALL {
            assert_eq!(serde_json::to_value(color).unwrap(), color.name());
        }
    }

    #[test]
    fn reads_a_role_whose_priority_icon_or_color_is_missing_or_from_another_version() {
        let preset = |listed: &str| {
            let text = format!(
                r#"{{"key": "lead", "title": "Lead", "description": "", {listed}
                "prompt": "Lead it.", "source": "user"}}"#
            );
            let preset: PresetDefinition = serde_json::from_str(&text).unwrap();
            (preset.priority, preset.icon, preset.color)
        };
        assert_eq!(preset(""), (0, None, None));
        assert_eq!(
            preset(r#""priority": 5, "icon": "rocket", "color": "teal","#),
            (5, Some("rocket".to_owned()), Some("teal".to_owned()))
        );
    }

    #[test]
    fn a_role_shows_how_long_its_prompt_is_but_never_the_prompt() {
        let value: PresetDefinition = serde_json::from_str(
            r#"{
                "key": "lead",
                "title": "Lead",
                "description": "Runs the task.",
                "priority": 0,
                "icon": null,
                "color": null,
                "prompt": "export TOKEN=s3cret",
                "source": "user"
            }"#,
        )
        .unwrap();
        hides_the_secret(&value, &["prompt: 19", "\"Lead\""]);
    }
}
