//! `shell`: one shell not closed, standalone or linked to an agent, as its page shows it.

use bazhen_protocol::views::{ShellArgs, ShellPage, ShellPageFields, ShellPageLists, ShellRow};

use super::ViewError;
use super::agent_list::row_text;
use crate::events::Reads;
use crate::snapshot::SnapshotView;

impl Reads<'_> {
    /// The `shell` view of `args.id`; none if the store has no such shell, or it is closed. Its
    /// name, last command and folders are whole, each bounded as it is stored: a person renames
    /// the shell from its name, and a cut folder is another folder.
    ///
    /// # Errors
    ///
    /// A stored row that doesn't read as the protocol's.
    pub fn shell_page(
        self,
        args: &ShellArgs,
        snapshot: &SnapshotView,
    ) -> Result<Option<ShellPage>, ViewError> {
        let shell = crate::terminals::shell_of(self.0, snapshot, args.id.as_str())?;
        let Some(shell) = shell else {
            return Ok(None);
        };
        let agent = self.linked_label(&shell)?;
        let mut row = ShellRow::new(shell, agent);
        row.label = row_text(&row.label);
        Ok(Some(ShellPage {
            fields: ShellPageFields {},
            lists: ShellPageLists { shell: vec![row] },
        }))
    }
}

#[cfg(test)]
mod tests;
