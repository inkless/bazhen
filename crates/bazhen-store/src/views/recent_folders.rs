//! `recent_folders`: the folders the human last started an agent or opened a shell in, the latest
//! first, each once. An agent on another computer started in none of this one's.

use bazhen_protocol::views::{
    RECENT_FOLDER_MAX_BYTES, RecentFolder, RecentFoldersArgs, RecentFoldersFields,
    RecentFoldersLists, RecentFoldersView,
};

use super::ViewError;
use super::shell_list::folder_id;
use crate::events::{Reads, unsigned};

/// The `?1` folders used last, the latest first, of those at most `?2` bytes long, each with how
/// many there are of those and of longer ones: one row with no folder where none is shown. A
/// folder is trimmed as the `shells` view trims it. A shell restarted is a new
/// terminal, so its opening is its last start.
const USED: &str = "
    WITH started AS (
      SELECT cwd, coalesce(last_started_event_id, created_event_id) AS event_id
        FROM agent_sessions WHERE launched_by IS NULL AND remote IS NULL
      UNION ALL
      SELECT cwd, created_event_id FROM terminals
        WHERE kind = 'shell' AND linked_agent_id IS NULL AND cwd IS NOT NULL
    ), uses AS (
      SELECT cwd, event_id FROM started
        WHERE cwd <> ?3 AND substr(cwd, 1, length(?3) + 1) <> ?3 || '/'
    ), folders AS MATERIALIZED (
      SELECT coalesce(nullif(rtrim(cwd, '/'), ''), '/') AS folder, max(event_id) AS event_id
      FROM uses GROUP BY folder
    ), counts AS (
      SELECT count(*) FILTER (WHERE octet_length(folder) <= ?2) AS fit,
        count(*) FILTER (WHERE octet_length(folder) > ?2) AS too_long
      FROM folders
    ), latest AS (
      SELECT folder, event_id FROM folders WHERE octet_length(folder) <= ?2
      ORDER BY event_id DESC LIMIT ?1
    )
    SELECT fit, too_long, folder, (SELECT ts FROM events WHERE id = event_id)
      FROM counts LEFT JOIN latest ORDER BY event_id DESC";

impl Reads<'_> {
    /// The `recent_folders` view, without `besides`, a folder's path, and what is below it.
    ///
    /// # Errors
    ///
    /// `SQLite`'s.
    pub fn recent_folders(
        self,
        args: RecentFoldersArgs,
        besides: &str,
    ) -> Result<RecentFoldersView, ViewError> {
        let mut fields = RecentFoldersFields {
            folder_count: 0,
            too_long_count: 0,
        };
        let mut folders = Vec::new();
        let mut used = self.0.prepare(USED)?;
        let longest = i64::try_from(RECENT_FOLDER_MAX_BYTES).unwrap_or(i64::MAX);
        let mut rows = used.query((args.shown, longest, besides))?;
        while let Some(row) = rows.next()? {
            fields.folder_count = unsigned(row, 0)?;
            fields.too_long_count = unsigned(row, 1)?;
            if let Some(folder) = row.get::<_, Option<String>>(2)? {
                folders.push(RecentFolder {
                    id: folder_id(&folder),
                    folder,
                    used_at: row.get(3)?,
                });
            }
        }
        Ok(RecentFoldersView {
            fields,
            lists: RecentFoldersLists { folders },
        })
    }
}

#[cfg(test)]
mod tests;
