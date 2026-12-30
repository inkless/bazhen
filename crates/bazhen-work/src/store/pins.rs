//! The files of the notebook the human pinned. No event says so: it is nothing that happened in the
//! work.

use bazhen_daemon::layer::LayerTx;
use bazhen_store::Gated;

/// The path of every file pinned, as it was then, in the order they were.
pub(crate) fn all(gated: &Gated<'_>) -> rusqlite::Result<Vec<String>> {
    let read = "SELECT path FROM notebook_pinned ORDER BY nth";
    let rows = gated.query_map(read, (), |row| row.get(0))?;
    Ok(rows.into_iter().collect())
}

/// Pins the file at `path` after those pinned, or leaves it in its place where it is one.
pub(crate) fn pin(tx: &LayerTx<'_>, path: &str) -> rusqlite::Result<()> {
    tx.execute(
        "INSERT OR IGNORE INTO notebook_pinned (path) VALUES (?1)",
        [path],
    )?;
    Ok(())
}

pub(crate) fn unpin(tx: &LayerTx<'_>, path: &str) -> rusqlite::Result<()> {
    tx.execute("DELETE FROM notebook_pinned WHERE path = ?1", [path])?;
    Ok(())
}
