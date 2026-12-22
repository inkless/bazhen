//! `shell`: one shell not closed, standalone or linked to an agent, as its page shows it.

use serde::{Deserialize, Serialize};

use super::ShellRow;
use crate::ids::TerminalId;

/// The view of one shell.
pub const SHELL: &str = "shell";

/// The `shell` view's args.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "ShellArgs")]
pub struct ShellArgs {
    pub id: TerminalId,
}

/// The `shell` view: what an app's page of one shell shows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "ShellPage")]
pub struct ShellPage {
    pub fields: ShellPageFields,
    pub lists: ShellPageLists,
}

/// The `shell` view's fields: it has none.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "ShellPageFields")]
pub struct ShellPageFields {}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "ShellPageLists")]
pub struct ShellPageLists {
    /// The shell: one row, its text whole but its label. The view is gone once it is closed.
    pub shell: Vec<ShellRow>,
}

crate::object::objects!(ShellArgs, ShellPage, ShellPageFields, ShellPageLists);
