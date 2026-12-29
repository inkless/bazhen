//! A store with two agents to tell apart by their tokens.

use std::path::Path;

use bazhen_store::Store;

use super::Failed;
use crate::tokens::hash_of;

/// The live agent of [`try_store`].
pub const LIVE: &str = "agent_0190a1b2c3d47abc8def0123456789ab";
/// Its closed one.
pub const CLOSED: &str = "agent_0190a1b2c3d47abc8def0123456789ac";
/// One it doesn't know.
pub const UNKNOWN: &str = "agent_0190a1b2c3d47abc8def0123456789ad";
/// The live agent's token.
pub const TOKEN: &str = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";

/// A store in `dir` holding a live agent on `TOKEN` and a closed one on another.
///
/// # Errors
///
/// Opening the store, or writing the agents.
pub fn try_store(dir: &Path) -> Result<Store, Failed> {
    let path = dir.join("bazhen.db");
    let store = Store::open(&path)?;
    let db = rusqlite::Connection::open(&path)?;
    db.execute_batch(&format!(
        "INSERT INTO events (host_id, ts, type, entity_type, entity_id, actor, payload)
           SELECT id, '2026-11-20T00:00:00.000Z', 'x', 'x', 'x', 'system', '{{}}' FROM host;
         INSERT INTO environments (id, kind, created_event_id) VALUES ('env_local', 'local', 1);
         INSERT INTO agent_sessions (id, environment_id, harness, project, cwd, state,
           token_hash, created_event_id, updated_event_id) VALUES
           ('{LIVE}', 'env_local', 'claude-code', 'p', '/', 'running', '{}', 1, 1),
           ('{CLOSED}', 'env_local', 'claude-code', 'p', '/', 'closed', '{}', 1, 1);",
        hash_of(TOKEN),
        hash_of(&TOKEN.replace('A', "B")),
    ))?;
    Ok(store)
}
