//! The person's skills, which a start gives an agent as its harness's own.

use serde::{Deserialize, Serialize};

use crate::agents::HarnessId;
use crate::names::LauncherName;
use crate::presets::PresetProblem;

/// A skill, as a list shows it.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "ListedSkill")]
pub struct ListedSkill {
    /// Its folder's name.
    pub name: String,
    /// What it says it is for.
    pub description: String,
    /// The folder it is in, a full path.
    pub folder: String,
}

/// What a skill says is a person's text: it shows only how long it is.
impl std::fmt::Debug for ListedSkill {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ListedSkill")
            .field("name", &self.name)
            .field("description", &self.description.len())
            .field("folder", &self.folder)
            .finish()
    }
}

/// A harness that last started an agent without the skills, or left them out of its start.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "SkillsRefused")]
pub struct SkillsRefused {
    pub harness: HarnessId,
    /// The launcher its server is started through; null for its own command.
    #[serde(deserialize_with = "Option::deserialize")]
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<LauncherName>")
    )]
    pub launcher: Option<LauncherName>,
    /// Why, in words that follow the harness's name and a colon.
    pub why: String,
}

/// `GET /v1/skills`: the skills an agent started now is given.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "SkillsResponse")]
pub struct SkillsResponse {
    pub skills: Vec<ListedSkill>,
    /// Each file or folder that is no skill, and why: no agent is given it.
    pub problems: Vec<PresetProblem>,
    pub refused: Vec<SkillsRefused>,
    /// The folder they are in, a full path, whether or not it is there.
    pub folder: String,
}

/// `GET /v1/skills/{name}`: one skill, whole.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "SkillResponse")]
pub struct SkillResponse {
    pub name: String,
    pub description: String,
    /// The folder it is in, a full path, with whatever files stand beside its `SKILL.md`.
    pub folder: String,
    /// Its `SKILL.md`, as written.
    pub text: String,
}

/// Its text is what agents are told: it shows only how long it is.
impl std::fmt::Debug for SkillResponse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SkillResponse")
            .field("name", &self.name)
            .field("description", &self.description.len())
            .field("folder", &self.folder)
            .field("text", &self.text.len())
            .finish()
    }
}

crate::object::objects!(ListedSkill, SkillsRefused, SkillsResponse, SkillResponse);
