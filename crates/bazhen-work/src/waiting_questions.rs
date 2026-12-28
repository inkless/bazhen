//! The questions that waited for another agent when only the human came to be asked: the daemon's
//! start puts each before the human.

use bazhen_daemon::layer::{HookError, StartTx};
use bazhen_protocol::ids::AgentId;

use crate::attention::ESCALATION;
use crate::telling::reachable;

/// Asks the human each question still waiting, oldest first, and ends its waiting. One whose asker
/// is gone is passed over: nobody waits for its answer.
///
/// # Errors
///
/// `SQLite`'s, or a refusal of the item's event.
pub(crate) fn ask(tx: &StartTx<'_, '_>) -> Result<(), HookError> {
    let waiting = tx.query_map(
        "SELECT agent_id, text FROM questions
         WHERE attention_id IS NULL AND ended_at IS NULL ORDER BY id",
        (),
        |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
    )?;
    if waiting.is_empty() {
        return Ok(());
    }
    for (agent, text) in waiting {
        if let Some(agent) = AgentId::parse(&agent)
            && reachable(tx, &agent)?
        {
            tx.raise_asked(ESCALATION, &agent, &text, Vec::new())?;
        }
    }
    tx.execute(
        "UPDATE questions SET ended_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
         WHERE attention_id IS NULL AND ended_at IS NULL",
        (),
    )?;
    Ok(())
}

#[cfg(test)]
mod tests;
