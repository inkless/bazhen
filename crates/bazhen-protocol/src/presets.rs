//! Presets, as their files define them.

use serde::{Deserialize, Serialize};

use crate::names::Preset;
use crate::tools::HarnessVerbs;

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

/// A preset, prompt or skill file that was skipped, or taken with a notice, and why. Agents may read it, so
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
    /// The config folder, which every file here is named from.
    pub folder: String,
    /// The files there that the user has beside presets, of those that change what agents are told,
    /// whether or not they can be used.
    pub files: Vec<String>,
}

/// Where an agent's text says the folder it may use beyond its own, which only its launch knows.
pub const FOLDER: &str = "{{folder}}";

/// Where an agent's text says the agent's name, which its launch settles.
pub const NAME: &str = "{{name}}";

/// What a start puts in an agent's text in place of a placeholder: the folder of its project in the
/// notebook, or its name; and, in what it is told of a worktree made for it, that worktree's folder,
/// the main worktree of the repository it is of, its branch, and what the branch starts from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "lowercase")]
pub enum FilledIn {
    Folder,
    Name,
    Worktree,
    Repository,
    Branch,
    Start,
}

impl FilledIn {
    /// What a launch puts in the text a config folder's files give.
    pub const AT_LAUNCH: [Self; 2] = [Self::Folder, Self::Name];

    /// What the making of a worktree puts in what its agent is told of it.
    pub const OF_A_WORKTREE: [Self; 4] =
        [Self::Worktree, Self::Repository, Self::Branch, Self::Start];

    /// What stands in a text where this goes.
    #[must_use]
    pub const fn placeholder(self) -> &'static str {
        match self {
            Self::Folder => FOLDER,
            Self::Name => NAME,
            Self::Worktree => "{{worktree}}",
            Self::Repository => "{{repository}}",
            Self::Branch => "{{branch}}",
            Self::Start => "{{start}}",
        }
    }
}

/// A piece of the text agents start with.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "TextPiece", tag = "kind", rename_all = "lowercase")]
pub enum TextPiece {
    /// The same for every agent.
    Words { text: String },
    /// Each agent's own, put in as it starts.
    Filled { with: FilledIn },
}

/// Its words are what agents are told: it shows only how long they are.
impl std::fmt::Debug for TextPiece {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Words { text } => f.debug_struct("Words").field("text", &text.len()).finish(),
            Self::Filled { with } => f.debug_struct("Filled").field("with", with).finish(),
        }
    }
}

/// `text` split at each placeholder of `filled`: any other stays in its words, as a start leaves
/// it there.
#[must_use]
pub fn pieces(text: &str, filled: &[FilledIn]) -> Vec<TextPiece> {
    let words = |text: &str| TextPiece::Words {
        text: text.to_owned(),
    };
    let mut found = Vec::new();
    let mut rest = text;
    while let Some((at, with)) = filled
        .iter()
        .filter_map(|with| Some((rest.find(with.placeholder())?, *with)))
        .min_by_key(|(at, _)| *at)
    {
        let (before, after) = rest.split_at(at);
        if !before.is_empty() {
            found.push(words(before));
        }
        found.push(TextPiece::Filled { with });
        rest = after.strip_prefix(with.placeholder()).unwrap_or_default();
    }
    if !rest.is_empty() {
        found.push(words(rest));
    }
    found
}

/// Whose words a part of an agent's text is: Bazhen's for every agent but a Minimal one, its preset's
/// own with what the template around it says, where it keeps notes of its own, or the user's own for
/// every agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "lowercase")]
pub enum PartOf {
    Shared,
    Preset,
    Folder,
    Own,
}

impl PartOf {
    /// The word it is on the wire, which the part of an agent's own prompt is kept under too.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Shared => "shared",
            Self::Preset => "preset",
            Self::Folder => "folder",
            Self::Own => "own",
        }
    }
}

/// A part of the text an agent of a preset starts with. The parts one after another, each piece
/// filled in, are that text, so a part has the blank lines around it too.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "TextPart")]
pub struct TextPart {
    pub of: PartOf,
    pub pieces: Vec<TextPiece>,
}

/// The text an agent of the preset `key` starts with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "StartText")]
pub struct StartText {
    pub key: Preset,
    pub parts: Vec<TextPart>,
}

/// What an agent told Bazhen's words is sent at a moment of its memory.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "ReminderText", tag = "kind", rename_all = "lowercase")]
pub enum ReminderText {
    Sent {
        text: String,
    },
    /// The user's file for it is blank, so nothing is sent.
    Off,
    /// The user's file for it can't be sent, so nothing is, and why.
    Unusable {
        why: String,
    },
}

/// Its text is what agents are told: it shows only how long that is.
impl std::fmt::Debug for ReminderText {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Sent { text } => f.debug_struct("Sent").field("text", &text.len()).finish(),
            Self::Off => f.write_str("Off"),
            Self::Unusable { why } => f.debug_struct("Unusable").field("why", why).finish(),
        }
    }
}

/// The reminders an agent told Bazhen's words is sent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "Reminders", rename_all = "camelCase")]
pub struct Reminders {
    /// As its memory is nearly full.
    pub nearly_full: ReminderText,
    /// Once its memory was shortened.
    pub shortened: ReminderText,
}

/// `GET /v1/presets/texts`: what an agent started now would be told, for the human alone.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "StartTextsResponse")]
pub struct StartTextsResponse {
    /// Bazhen's own text, which an agent of no preset starts with.
    pub shared: Vec<TextPiece>,
    /// Bazhen's few words for a Minimal agent, or the user's in their place: empty where they say
    /// nothing.
    pub minimal: String,
    /// What the user's own file for every agent says, told after all else and as it is written: empty
    /// where it says nothing.
    pub own: String,
    pub presets: Vec<StartText>,
    /// What an agent in a worktree made for it is told after its text, a blank line between.
    pub worktree: Vec<TextPiece>,
    pub reminders: Reminders,
    /// What agents on each harness run without asking.
    pub tools: Vec<HarnessVerbs>,
}

/// Its words are what agents are told: it shows only how long they are.
impl std::fmt::Debug for StartTextsResponse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StartTextsResponse")
            .field("shared", &self.shared)
            .field("minimal", &self.minimal.len())
            .field("own", &self.own.len())
            .field("presets", &self.presets)
            .field("worktree", &self.worktree)
            .field("reminders", &self.reminders)
            .field("tools", &self.tools)
            .finish()
    }
}

crate::object::objects!(
    PresetDefinition,
    PresetProblem,
    PresetsResponse,
    TextPiece,
    TextPart,
    StartText,
    ReminderText,
    Reminders,
    StartTextsResponse,
);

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
    fn a_part_is_named_as_it_is_on_the_wire_and_as_a_part_of_an_agent_s_own_prompt() {
        for of in [PartOf::Shared, PartOf::Preset, PartOf::Folder] {
            assert_eq!(serde_json::to_value(of).unwrap(), of.name());
            let told: crate::told::ToldOf = serde_json::from_value(of.name().into()).unwrap();
            assert_eq!(serde_json::to_value(told).unwrap(), of.name());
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

    #[test]
    fn splits_a_text_at_each_placeholder_asked_for_and_keeps_any_other_in_its_words() {
        let words = |text: &str| TextPiece::Words {
            text: text.to_owned(),
        };
        let filled = |with| TextPiece::Filled { with };
        assert_eq!(
            pieces(
                "{{folder}}/a/{{name}} on {{branch}}, {{folder}}{{name}}",
                &FilledIn::AT_LAUNCH
            ),
            [
                filled(FilledIn::Folder),
                words("/a/"),
                filled(FilledIn::Name),
                words(" on {{branch}}, "),
                filled(FilledIn::Folder),
                filled(FilledIn::Name),
            ]
        );
        assert_eq!(pieces("", &FilledIn::AT_LAUNCH), []);
    }

    #[test]
    fn a_text_agents_are_told_shows_how_long_it_is_but_never_its_words() {
        let shown = format!(
            "{:?}",
            (
                pieces("s3cret {{name}}", &FilledIn::AT_LAUNCH),
                ReminderText::Sent {
                    text: "s3cret".to_owned()
                }
            )
        );
        assert_eq!(
            shown,
            "([Words { text: 7 }, Filled { with: Name }], Sent { text: 6 })"
        );
    }
}
