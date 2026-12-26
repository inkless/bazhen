//! What changed in the code where an agent works.

use serde::{Deserialize, Serialize};

/// `GET /v1/agents/:id/changes`: what changed since the work began, committed or not.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "AgentChangesResponse", rename_all = "camelCase")]
pub struct AgentChangesResponse {
    /// The folder the agent was started in.
    pub folder: String,
    /// Whether that folder is in a git repository.
    pub in_repository: bool,
    /// That folder's repository and those of its task's worktrees, each only where something
    /// changed or it couldn't be read.
    pub repositories: Vec<RepositoryChanges>,
}

/// One checkout of a repository.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "RepositoryChanges", rename_all = "camelCase")]
pub struct RepositoryChanges {
    /// What the repository is called.
    pub name: String,
    /// The topmost folder of the checkout.
    pub folder: String,
    /// By path.
    pub files: Vec<ChangedFile>,
    /// Why it couldn't be read, to show. Absent where it could.
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub failed: Option<String>,
}

/// One file of it.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "ChangedFile", rename_all = "camelCase")]
pub struct ChangedFile {
    pub path: String,
    /// The path a renamed one had.
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub from: Option<String>,
    pub change: FileChange,
    /// The lines added. Absent, as `removed` is, for a file that isn't text.
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "u64"))]
    pub added: Option<u64>,
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "u64"))]
    pub removed: Option<u64>,
    /// Its part of git's diff. Absent for a file that isn't text, or is too large to show.
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub text: Option<String>,
}

/// Shows how long the text is, never what it says.
impl std::fmt::Debug for ChangedFile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ChangedFile")
            .field("path", &self.path)
            .field("from", &self.from)
            .field("change", &self.change)
            .field("added", &self.added)
            .field("removed", &self.removed)
            .field("text", &self.text.as_ref().map(String::len))
            .finish()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "lowercase")]
pub enum FileChange {
    Added,
    Deleted,
    Modified,
    Renamed,
}

crate::object::objects!(AgentChangesResponse, RepositoryChanges, ChangedFile);
