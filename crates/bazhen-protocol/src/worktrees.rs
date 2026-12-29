//! The git worktrees agents work in, as they are listed and taken away.

use serde::{Deserialize, Serialize};

/// `GET /v1/worktrees`: every worktree there is, by the name it was made for, or with
/// `?repository=<folder>` those of the repository whose worktrees share that folder of git's.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "WorktreesResponse", rename_all = "camelCase")]
pub struct WorktreesResponse {
    pub worktrees: Vec<ListedWorktree>,
    /// How many more there are, of other repositories than the one asked for.
    pub others: u64,
}

/// `GET /v1/worktrees/root`: the folder each is in, two below it, as `LK-214/shop`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "WorktreesRoot", rename_all = "camelCase")]
pub struct WorktreesRoot {
    pub folder: String,
}

/// One of them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "ListedWorktree", rename_all = "camelCase")]
pub struct ListedWorktree {
    /// What it was made for: its task's short id.
    pub name: String,
    pub folder: String,
    /// Its repository's main folder. Absent where that can't be told.
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub repository: Option<String>,
    /// The branch checked out in it. Absent where none is, or that can't be told.
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub branch: Option<String>,
    /// Why it can't go, each to show. None where it can.
    pub keeps: Vec<String>,
}

/// `POST /v1/worktrees/:name/remove`: takes away every worktree made for `name`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "RemoveWorktreeRequest", rename_all = "camelCase")]
pub struct RemoveWorktreeRequest {
    /// The human's alone: whatever is in it goes too, but never one somebody is in, nor a branch
    /// with commits that are nowhere else.
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "bool"))]
    pub force: Option<bool>,
}

/// What became of each.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "RemoveWorktreeResponse", rename_all = "camelCase")]
pub struct RemoveWorktreeResponse {
    /// What there is to say of each that is gone.
    pub removed: Vec<String>,
    /// Of each that stays, with why.
    pub kept: Vec<String>,
}

crate::object::objects!(
    WorktreesResponse,
    WorktreesRoot,
    ListedWorktree,
    RemoveWorktreeRequest,
    RemoveWorktreeResponse,
);
