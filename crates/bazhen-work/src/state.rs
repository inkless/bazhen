//! What the work layer adds to `/v1/state`: its tasks and its assignments, each in the order it
//! was made, read through its gate in the snapshot's own transaction.

use bazhen_daemon::layer::{JsonObject, LayerState, StateRows, ViewError, ViewReads};
use rusqlite::types::ValueRef;
use serde_json::{Map, Value};

/// The sections of `/v1/state` the layer fills.
pub(crate) const STATE: LayerState = LayerState {
    sections: &["tasks", "assignments"],
    rows: state,
};

/// The layer's tasks and assignments, as `/v1/state` gives them.
fn state(reads: ViewReads<'_, '_>) -> Result<StateRows, ViewError> {
    Ok(StateRows::from([
        (
            "tasks",
            rows(
                reads,
                "SELECT id, short_prefix || '-' || short_number AS shortId, title, state,
                   owner_agent_id AS ownerAgentId,
                   parent_task_id AS parentTaskId FROM tasks ORDER BY created_event_id",
            )?,
        ),
        (
            "assignments",
            rows(
                reads,
                "SELECT id, task_id AS taskId, agent_session_id AS agentId, role,
                   parent_assignment_id AS parentAssignmentId, state, end_reason AS endReason
                 FROM assignments ORDER BY created_event_id",
            )?,
        ),
    ]))
}

/// Each row `sql` reads, as an object of its columns by name.
fn rows(reads: ViewReads<'_, '_>, sql: &str) -> Result<Vec<JsonObject>, ViewError> {
    Ok(reads.query_map(sql, (), |row| {
        let mut object = Map::new();
        for at in 0..row.as_ref().column_count() {
            let value = match row.get_ref(at)? {
                ValueRef::Text(text) => Value::String(String::from_utf8_lossy(text).into_owned()),
                ValueRef::Integer(n) => n.into(),
                ValueRef::Real(r) => r.into(),
                ValueRef::Null | ValueRef::Blob(_) => Value::Null,
            };
            let name = row.as_ref().column_name(at)?;
            if !(value.is_null() && name == "shortId") {
                object.insert(name.to_owned(), value);
            }
        }
        Ok(object)
    })?)
}
