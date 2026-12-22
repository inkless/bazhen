//! The notes agents wrote on tasks before the layer filed each one with the core as it was
//! written: a migration kept them aside, and the daemon's start files them.

use bazhen_daemon::layer::{EarlierNote, HookError, StartTx};

/// Files each note kept aside with the core, as [`StartTx::file_earlier_notes`] does, and keeps
/// none aside after.
///
/// # Errors
///
/// `SQLite`'s, from the layer's reads or the core's write.
pub(crate) fn file(tx: &StartTx<'_, '_>) -> Result<(), HookError> {
    let notes = tx.query_map(
        "SELECT event_id, agent_session_id, task_id, text, at FROM agent_notes_to_file
         ORDER BY event_id",
        (),
        |row| {
            let event_id: i64 = row.get(0)?;
            Ok(EarlierNote {
                event_id: u64::try_from(event_id)
                    .map_err(|_| rusqlite::Error::IntegralValueOutOfRange(0, event_id))?,
                agent: row.get(1)?,
                about: row.get(2)?,
                text: row.get(3)?,
                at: row.get(4)?,
            })
        },
    )?;
    if notes.is_empty() {
        return Ok(());
    }
    tx.file_earlier_notes(&notes)?;
    tx.execute("DELETE FROM agent_notes_to_file", ())?;
    Ok(())
}

#[cfg(test)]
mod tests;
