//! What one start of an agent's opencode is given.

use std::fmt;

use serde::{Deserialize, Serialize};

/// One start: which program, on which session, and what that session may do.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Plan {
    /// opencode's program, by its path or its name on the `PATH`.
    pub program: String,
    /// The file whose lock a server is started under, one for each opencode home. Two servers that
    /// start at one moment on a new home both make its database, and one of them fails.
    pub lock: String,
    /// The session's id, which the caller makes.
    pub session: String,
    /// Whether the session is there already, to go on with; otherwise it is made.
    pub resume: bool,
    /// The title a new session gets.
    pub title: String,
    /// What the session may do unasked; none, and the person's own settings stand.
    pub rules: Option<Vec<Rule>>,
    /// The model a new session is on; none, and the person's own setting stands.
    pub model: Option<Model>,
    /// How hard that model thinks, by one of the names opencode has for it, its variants; none, and
    /// the person's own setting stands.
    pub effort: Option<String>,
    /// Which of opencode's own agents a new session is on; none, and the person's own setting
    /// stands.
    pub agent: Option<String>,
    /// What the session is told beside opencode's own instructions; none, and it keeps what it has.
    pub instructions: Option<String>,
    /// The hook client as a shell command, which gets the event appended; none, and nothing is
    /// reported.
    pub hook: Option<String>,
    /// A folder of the person's skills, each in one of the name it goes by; none, and the plan doesn't
    /// speak of any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skills: Option<String>,
}

/// A model as opencode names it, `<provider>/<id>`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Model {
    pub provider: String,
    pub id: String,
}

impl Model {
    /// The model `name` names: its provider ends at the first slash. None where either is empty.
    pub fn parse(name: &str) -> Option<Self> {
        let (provider, id) = name.split_once('/')?;
        (!provider.is_empty() && !id.is_empty()).then(|| Self {
            provider: provider.to_owned(),
            id: id.to_owned(),
        })
    }
}

impl fmt::Display for Model {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.provider, self.id)
    }
}

/// One of a session's permission rules. The last that matches a request decides it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rule {
    pub action: String,
    pub resource: String,
    pub effect: Effect,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Effect {
    Allow,
    Ask,
    Deny,
}

/// A title and instructions are a person's text: they show only their length.
impl fmt::Debug for Plan {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Plan")
            .field("program", &self.program)
            .field("lock", &self.lock)
            .field("session", &self.session)
            .field("resume", &self.resume)
            .field("title", &self.title.len())
            .field("rules", &self.rules)
            .field("model", &self.model)
            .field("effort", &self.effort)
            .field("agent", &self.agent)
            .field("instructions", &self.instructions.as_ref().map(String::len))
            .field("hook", &self.hook)
            .field("skills", &self.skills)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_a_models_name_at_its_first_slash_and_takes_none_without_both_halves() {
        let read = |name| Model::parse(name).map(|model| (model.provider, model.id));
        let pair = |provider: &str, id: &str| Some((provider.to_owned(), id.to_owned()));
        assert_eq!(read("fake/two/large"), pair("fake", "two/large"));
        for name in ["fake", "/two", "fake/", ""] {
            assert_eq!(read(name), None, "{name}");
        }
    }
}
