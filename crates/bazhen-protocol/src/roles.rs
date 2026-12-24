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

/// The picture a client may draw beside an agent started in a role.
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
    /// Where a client lists the role's agents among the others: the higher, the nearer the top.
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
            .field("priority", &self.priority)
            .field("icon", &self.icon)
            .field("color", &self.color)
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
        let role = |listed: &str| {
            let text = format!(
                r#"{{"key": "lead", "title": "Lead", "description": "", "grants": [],
                "singlePerTask": true, "maxActiveTasks": null, "needs": [], {listed}
                "prompt": "Lead it.", "source": "user"}}"#
            );
            let role: RoleDefinition = serde_json::from_str(&text).unwrap();
            (role.priority, role.icon, role.color)
        };
        assert_eq!(role(""), (0, None, None));
        assert_eq!(
            role(r#""priority": 5, "icon": "rocket", "color": "teal","#),
            (5, Some("rocket".to_owned()), Some("teal".to_owned()))
        );
    }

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
