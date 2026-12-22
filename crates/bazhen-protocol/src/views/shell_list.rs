//! `shells`: every shell not closed, standalone or linked to an agent, grouped by the folder it
//! was opened in, the newest opened as many as the app asks.

use std::fmt;

use serde::{Deserialize, Serialize};

use super::stepped;
use crate::ids::{AgentId, EnvironmentId, TerminalId};
use crate::shells::TerminalState;

/// The view of the shells.
pub const SHELL_LIST: &str = "shells";

/// How many shells the `shells` view shows when its args don't say.
pub const SHELLS_LISTED: u32 = 100;

fn shells_listed() -> u32 {
    SHELLS_LISTED
}

/// The `shells` view's args.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "ShellListArgs")]
pub struct ShellListArgs {
    /// How many shells to show, the newest opened: 0 to 200, in steps of [`super::LIST_STEP`],
    /// [`SHELLS_LISTED`] when not given; read so or refused.
    #[serde(default = "shells_listed", deserialize_with = "stepped::<_, 200>")]
    #[cfg_attr(
        feature = "schema",
        schemars(range(max = 200), extend("x-bazhen-check" = "listStep"))
    )]
    pub shown: u32,
}

impl Default for ShellListArgs {
    fn default() -> Self {
        Self {
            shown: SHELLS_LISTED,
        }
    }
}

/// The `shells` view: what an app's list of shells shows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "ShellListView")]
pub struct ShellListView {
    pub fields: ShellListFields,
    pub lists: ShellListLists,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "ShellListFields", rename_all = "camelCase")]
pub struct ShellListFields {
    /// How many shells are not closed, all of them, of which `shells` shows as many as the
    /// view's `shown` args.
    pub shell_count: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "ShellListLists")]
pub struct ShellListLists {
    /// The folders the shown shells were opened in, by label.
    pub folders: Vec<ShellFolder>,
    /// The newest opened shells, as many as the view's `shown` args, in the order `folders`
    /// lists them.
    pub shells: Vec<ShellListRow>,
}

/// One shell, as a list of shells draws it. Its text is cut as [`super::ROW_TEXT_MAX_BYTES`]
/// says: a folder here is one to show, not one to open a shell in. It has no label for its linked
/// agent, which only [`super::ShellRow`] serves: one on every row would take a long list past its
/// size.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "ShellListRow", rename_all = "camelCase")]
pub struct ShellListRow {
    pub id: TerminalId,
    pub environment_id: EnvironmentId,
    pub state: TerminalState,
    /// Which of its PTYs it is on, as a close or a restart of it names, so one pressed on a row
    /// since replaced is refused.
    pub generation: u64,
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<AgentId>")
    )]
    pub linked_agent_id: Option<AgentId>,
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<String>"))]
    pub name: Option<String>,
    /// Its name, else its folder's last part; then ` · ` and the program it runs, while it runs
    /// one.
    pub label: String,
    /// Whether a program runs in its foreground.
    pub busy: bool,
    /// The folder it was opened in.
    pub cwd: String,
    /// The folder its shell was last seen in.
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<String>"))]
    pub current_cwd: Option<String>,
    /// Whether it runs on a holder this build can't fully serve.
    pub needs_restart: bool,
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<crate::schema::Timestamp>")
    )]
    pub opened_at: Option<String>,
    /// When it began opening, while it is still being opened; null otherwise.
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<crate::schema::Timestamp>")
    )]
    pub creating_since: Option<String>,
    /// Whether a holder was ever recorded for it, as [`crate::shells::Shell`] has it: null when
    /// the daemon doesn't say.
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<bool>"))]
    pub started: Option<bool>,
    /// Whether Bazhen gave up opening it: it is closing, never having started, on the daemon's
    /// own finding.
    pub given_up: bool,
    /// Whether a restart would type its last command back.
    pub retypeable: bool,
}

/// A label holds a folder's name and a command, and a shell its name and folders: this shows
/// none of them.
impl fmt::Debug for ShellListRow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ShellListRow")
            .field("id", &self.id)
            .field("state", &self.state)
            .field("busy", &self.busy)
            .field("needs_restart", &self.needs_restart)
            .finish_non_exhaustive()
    }
}

/// The shown shells opened in one folder.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "ShellFolder", rename_all = "camelCase")]
pub struct ShellFolder {
    /// Stable for the folder, and doesn't say it: an id may be logged.
    pub id: String,
    /// The folder's last part, cut as [`super::ROW_TEXT_MAX_BYTES`] says.
    pub label: String,
    /// The oldest opened first.
    pub shell_ids: Vec<TerminalId>,
}

/// A label is a folder's name: this shows the id and how many shells.
impl fmt::Debug for ShellFolder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ShellFolder")
            .field("id", &self.id)
            .field("shells", &self.shell_ids.len())
            .finish_non_exhaustive()
    }
}

crate::object::objects!(
    ShellListArgs,
    ShellListView,
    ShellListFields,
    ShellListLists,
    ShellListRow,
    ShellFolder,
);

#[cfg(test)]
mod tests;
