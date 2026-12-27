//! What one start of an agent's opencode is given.

use std::fmt;

use serde::{Deserialize, Serialize};

/// One start: which program, on which session, and what that session may do.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Plan {
    /// opencode's program, by its path or its name on the `PATH`.
    pub program: String,
    /// The file whose lock a server is started under. Two servers that start at one moment on a
    /// new home both make its database, and one of them fails.
    pub lock: String,
    /// The session's id, which the caller makes.
    pub session: String,
    /// Whether the session is there already, to go on with; otherwise it is made.
    pub resume: bool,
    /// The title a new session gets.
    pub title: String,
    /// What the session may do unasked; none, and the person's own settings stand.
    pub rules: Option<Vec<Rule>>,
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

/// A title is a person's text: it shows only its length.
impl fmt::Debug for Plan {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Plan")
            .field("program", &self.program)
            .field("lock", &self.lock)
            .field("session", &self.session)
            .field("resume", &self.resume)
            .field("title", &self.title.len())
            .field("rules", &self.rules)
            .finish()
    }
}
