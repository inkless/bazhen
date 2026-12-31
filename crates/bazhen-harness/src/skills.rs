//! The person's skills as a harness is given them: folders of links, laid out as each harness reads
//! skills of its own. Whoever keeps the folders takes the layout from here.

use std::sync::{Mutex, PoisonError};

use crate::LauncherFile;

/// What the skills go by in every harness: `bazhen:<name>`.
pub const SKILLS_OF: &str = "bazhen";

/// The folders the skills are in now, given to a start only while there is a skill.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillFolders {
    /// A plugin's folder, which holds [`skills_manifest`] and each skill as `skills/<name>`. A Codex
    /// thread keeps its path, so it stays the same.
    pub plugin: String,
    /// A folder that holds each skill as `bazhen:<name>`, for a harness that calls one by its
    /// folder's name.
    pub named: String,
}

/// Where the skill `name` is in [`SkillFolders::plugin`] and in [`SkillFolders::named`].
#[must_use]
pub fn skill_links(name: &str) -> [String; 2] {
    [format!("skills/{name}"), format!("{SKILLS_OF}:{name}")]
}

/// The file that makes [`SkillFolders::plugin`] a plugin.
#[must_use]
pub fn skills_manifest() -> LauncherFile {
    LauncherFile {
        path: ".claude-plugin/plugin.json",
        text: format!(
            r#"{{"name":"{SKILLS_OF}","description":"Your skills, given by Bazhen","version":"1.0.0"}}"#
        ),
    }
}

/// Why a harness last didn't take the skills, for a person, in words of Bazhen's alone.
#[derive(Debug, Default)]
pub(crate) struct Refusal(Mutex<Option<&'static str>>);

impl Refusal {
    pub(crate) fn is(&self, why: Option<&'static str>) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = why;
    }

    pub(crate) fn now(&self) -> Option<&'static str> {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
