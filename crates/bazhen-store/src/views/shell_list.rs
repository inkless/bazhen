//! `shells`: every shell not closed, standalone or linked to an agent, grouped by the folder it
//! was opened in, the newest opened as many as the app asks.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use bazhen_protocol::shells::Shell;
use bazhen_protocol::views::{
    ShellFolder, ShellListArgs, ShellListFields, ShellListLists, ShellListRow, ShellListView,
    ShellRow,
};
use sha2::{Digest as _, Sha256};

use super::ViewError;
use super::agent_list::row_text;
use crate::events::Reads;
use crate::snapshot::SnapshotView;

impl Reads<'_> {
    /// The `shells` view.
    ///
    /// # Errors
    ///
    /// A stored row that doesn't read as the protocol's.
    pub fn shell_list(
        self,
        args: ShellListArgs,
        snapshot: &SnapshotView,
    ) -> Result<ShellListView, ViewError> {
        let shells = crate::terminals::shells(self.0, snapshot)?;
        let shell_count = shells.len();
        let shown = usize::try_from(args.shown).unwrap_or(usize::MAX);
        let mut folders: BTreeMap<(String, String), Vec<_>> = BTreeMap::new();
        for shell in shells.into_iter().skip(shell_count.saturating_sub(shown)) {
            let label = row_text(folder_name(&shell.cwd));
            folders
                .entry((label, trimmed(&shell.cwd).to_owned()))
                .or_default()
                .push(shell);
        }
        let mut listed = Vec::new();
        let folders = folders
            .into_iter()
            .map(|((label, cwd), shells)| {
                let shell_ids = shells.iter().map(|shell| shell.id.clone()).collect();
                listed.extend(shells.into_iter().map(list_row));
                ShellFolder {
                    id: folder_id(&cwd),
                    label,
                    shell_ids,
                }
            })
            .collect();
        Ok(ShellListView {
            fields: ShellListFields {
                shell_count: u64::try_from(shell_count).unwrap_or(u64::MAX),
            },
            lists: ShellListLists {
                folders,
                shells: listed,
            },
        })
    }
}

/// `shell` as the list draws it, its text cut as [`row_text`] cuts.
fn list_row(shell: Shell) -> ShellListRow {
    let ShellRow {
        shell, label, busy, ..
    } = ShellRow::new(shell, None);
    ShellListRow {
        id: shell.id,
        environment_id: shell.environment_id,
        state: shell.state,
        generation: shell.generation,
        linked_agent_id: shell.linked_agent_id,
        name: shell.name.as_deref().map(row_text),
        label: row_text(&label),
        busy,
        cwd: row_text(&shell.cwd),
        current_cwd: shell.current_cwd.as_deref().map(row_text),
        needs_restart: shell.needs_restart.is_some(),
        opened_at: shell.opened_at,
        creating_since: shell.creating_since,
        started: shell.started,
        given_up: shell.given_up,
        retypeable: shell.retypeable,
    }
}

/// `cwd`'s last part, or `cwd` if it has none.
fn folder_name(cwd: &str) -> &str {
    cwd.trim_end_matches('/')
        .rsplit('/')
        .next()
        .filter(|part| !part.is_empty())
        .unwrap_or(cwd)
}

/// `cwd` with no trailing slash, which names the same folder; only the root is all slash.
fn trimmed(cwd: &str) -> &str {
    match cwd.trim_end_matches('/') {
        "" => "/",
        folder => folder,
    }
}

/// A folder's id: stable for the whole folder, a trailing slash or not, and saying nothing of it,
/// since ids may be logged.
pub(super) fn folder_id(cwd: &str) -> String {
    Sha256::digest(trimmed(cwd))
        .iter()
        .take(8)
        .fold(String::from("dir_"), |mut id, byte| {
            let _ = write!(id, "{byte:02x}");
            id
        })
}

#[cfg(test)]
pub(super) mod tests;
