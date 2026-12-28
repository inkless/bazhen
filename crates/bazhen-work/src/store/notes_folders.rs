//! The folders set on agents to keep notes of their own in, each by its path in the notebook. No
//! event says so: it is nothing that happened in the work.

use std::path::PathBuf;

use bazhen_daemon::layer::LayerTx;
use bazhen_store::Gated;
use rusqlite::OptionalExtension;

use crate::notebook::SetFolders;

/// The folder set on `agent`, if one is.
pub(crate) fn of(gated: &Gated<'_>, agent: &str) -> rusqlite::Result<Option<String>> {
    let read = "SELECT path FROM agent_notes_folders WHERE agent_id = ?";
    gated.query_row(read, [agent], |row| row.get(0)).optional()
}

/// Every folder set on an agent, one that has ended too: what it wrote is there still.
pub(crate) fn all(gated: &Gated<'_>) -> rusqlite::Result<SetFolders> {
    let read = "SELECT path FROM agent_notes_folders";
    let paths = gated.query_map(read, (), |row| row.get::<_, String>(0))?;
    Ok(paths.into_iter().map(PathBuf::from).collect())
}

/// Sets `path` on `agent` in place of any other, or none.
pub(crate) fn set(tx: &LayerTx<'_>, agent: &str, path: Option<&str>) -> rusqlite::Result<()> {
    match path {
        Some(path) => tx.execute(
            "INSERT OR REPLACE INTO agent_notes_folders (agent_id, path) VALUES (?, ?)",
            (agent, path),
        )?,
        None => tx.execute(
            "DELETE FROM agent_notes_folders WHERE agent_id = ?",
            [agent],
        )?,
    };
    Ok(())
}
