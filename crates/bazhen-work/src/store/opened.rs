//! The pages of the notebook the human opened last. No event says so: it is nothing that happened in
//! the work.

use bazhen_daemon::layer::LayerTx;
use bazhen_store::Gated;
use jiff::{SignedDuration, Timestamp};
use rusqlite::OptionalExtension;

/// How many pages are kept, however long ago each was opened.
const KEPT: u32 = 200;

/// How soon a page opened again was opened once, as by two windows that go to it together.
const AGAIN: SignedDuration = SignedDuration::from_secs(2);

/// A page, and when it was last opened.
pub(crate) struct Opened {
    /// Its path in the notebook, as it was then.
    pub path: String,
    pub at: String,
}

/// Every page kept, the one opened last first.
pub(crate) fn all(gated: &Gated<'_>) -> rusqlite::Result<Vec<Opened>> {
    let read = "SELECT path, opened_at FROM notebook_opened ORDER BY nth DESC";
    let rows = gated.query_map(read, (), |row| {
        Ok(Opened {
            path: row.get(0)?,
            at: row.get(1)?,
        })
    })?;
    Ok(rows.into_iter().collect())
}

/// Puts the page at `path` first, opened at `now`, and leaves out what is past [`KEPT`].
pub(crate) fn open(tx: &LayerTx<'_>, path: &str, now: Timestamp) -> rusqlite::Result<()> {
    let first =
        "SELECT path = ?1 AND opened_at > ?2 FROM notebook_opened ORDER BY nth DESC LIMIT 1";
    let lately = format!("{:.3}", now - AGAIN);
    let is_open = tx.query_row(first, (path, lately), |row| row.get(0));
    if is_open.optional()? == Some(true) {
        return Ok(());
    }
    tx.execute(
        "INSERT OR REPLACE INTO notebook_opened (path, opened_at) VALUES (?1, ?2)",
        (path, format!("{now:.3}")),
    )?;
    tx.execute(
        "DELETE FROM notebook_opened WHERE nth <=
           (SELECT nth FROM notebook_opened ORDER BY nth DESC LIMIT 1 OFFSET ?1)",
        [KEPT],
    )?;
    Ok(())
}

pub(crate) fn clear(tx: &LayerTx<'_>) -> rusqlite::Result<()> {
    tx.execute("DELETE FROM notebook_opened", ())?;
    Ok(())
}
