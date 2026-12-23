//! Roles, as their files define them.

use serde::{Deserialize, Serialize};

use crate::names::Role;

/// The roles Bazhen ships a definition of, in the order a client lists them. A user's file may
/// replace any, but none goes away.
pub const BUILTIN_ROLES: [&str; 3] = ["lead", "worker", "reviewer"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "lowercase")]
pub enum RoleSource {
    Builtin,
    User,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "RoleDefinition", rename_all = "camelCase")]
pub struct RoleDefinition {
    pub key: Role,
    pub title: String,
    pub description: String,
    pub grants: Vec<Role>,
    pub single_per_task: bool,
    /// Null for no limit.
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<u64>", range(min = 1))
    )]
    pub max_active_tasks: Option<u64>,
    /// What an agent launched in it must be given, such as `project`, in words the role's file may
    /// use. A client that doesn't know a word ignores it.
    pub needs: Vec<String>,
    pub prompt: String,
    pub source: RoleSource,
}

/// A role's prompt is text an agent is told: it shows only how long it is.
impl std::fmt::Debug for RoleDefinition {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RoleDefinition")
            .field("key", &self.key)
            .field("title", &self.title)
            .field("description", &self.description)
            .field("grants", &self.grants)
            .field("single_per_task", &self.single_per_task)
            .field("max_active_tasks", &self.max_active_tasks)
            .field("needs", &self.needs)
            .field("prompt", &self.prompt.len())
            .field("source", &self.source)
            .finish()
    }
}

/// A role or prompt file that was skipped, or taken with a notice, and why. Agents may read it, so
/// it names a file, a line and a fixed kind of problem, and never quotes what a person wrote.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "RoleProblem")]
pub struct RoleProblem {
    pub file: String,
    pub problem: String,
}

/// `GET /v1/roles`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "RolesResponse")]
pub struct RolesResponse {
    pub roles: Vec<RoleDefinition>,
    /// Each file that wasn't taken, and why.
    pub problems: Vec<RoleProblem>,
    /// Each file taken as written that a human may not have meant to write so.
    pub notices: Vec<RoleProblem>,
}

crate::object::objects!(RoleDefinition, RoleProblem, RolesResponse,);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::redaction::hides_the_secret;

    #[test]
    fn a_role_shows_how_long_its_prompt_is_but_never_the_prompt() {
        let value: RoleDefinition = serde_json::from_str(
            r#"{
                "key": "lead",
                "title": "Lead",
                "description": "Runs the task.",
                "grants": [],
                "singlePerTask": true,
                "maxActiveTasks": null,
                "needs": [],
                "prompt": "export TOKEN=s3cret",
                "source": "user"
            }"#,
        )
        .unwrap();
        hides_the_secret(&value, &["prompt: 19", "\"Lead\""]);
    }
}
