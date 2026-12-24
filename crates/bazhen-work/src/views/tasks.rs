//! `work.tasks`: the open tasks an agent holds, those none does, and those finished in the last
//! day. Which list a task is in is said here, since an app that worked it out from a list cut
//! short would take a held task for a free one.

use bazhen_daemon::layer::{JsonObject, LayerView, ViewError, ViewReads, row_text, view_args};
use bazhen_protocol::ids::{AgentId, TaskId};
use bazhen_protocol::tasks::TaskOutcome;
use serde::{Deserialize, Serialize};

use super::{TITLE_MAX_BYTES, id_at};

/// The view of the tasks.
pub const TASKS: &str = "work.tasks";

/// The most held tasks the view shows; its count has them all, as each list's does.
pub const HELD_SHOWN: usize = 100;

/// The most holders a held task's row names.
pub const HOLDERS_SHOWN: usize = 3;

/// The most tasks no agent holds that the view shows.
pub const AVAILABLE_SHOWN: usize = 100;

/// The most finished tasks the view shows.
pub const FINISHED_SHOWN: usize = 60;

pub(super) const VIEW: LayerView = LayerView {
    name: TASKS,
    args: view_args::<TasksArgs>,
    build: tasks,
};

/// The `work.tasks` view's args: it takes none.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct TasksArgs {}

/// The `work.tasks` view.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct TasksView {
    pub fields: TasksFields,
    pub lists: TasksLists,
}

/// How many tasks each list is of, shown or not.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct TasksFields {
    pub held_count: u64,
    pub available_count: u64,
    pub finished_count: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct TasksLists {
    /// The open tasks with an assignment in force, the oldest first.
    #[cfg_attr(feature = "schema", schemars(length(max = HELD_SHOWN)))]
    pub held: Vec<HeldTaskRow>,
    /// The open tasks with none, the oldest first.
    #[cfg_attr(feature = "schema", schemars(length(max = AVAILABLE_SHOWN)))]
    pub available: Vec<AvailableTaskRow>,
    /// The tasks done or cancelled in the last 24 hours, the newest finished first.
    #[cfg_attr(feature = "schema", schemars(length(max = FINISHED_SHOWN)))]
    pub finished: Vec<FinishedTaskRow>,
}

/// An open task agents hold.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct HeldTaskRow {
    #[cfg_attr(
        feature = "schema",
        schemars(schema_with = "super::id_schema::<bazhen_protocol::ids::kind::Task>")
    )]
    pub id: TaskId,
    /// The task's title, cut to [`TITLE_MAX_BYTES`] as [`row_text`] cuts it.
    pub title: String,
    /// The first of its assignments in force, as they were given.
    #[cfg_attr(feature = "schema", schemars(length(max = HOLDERS_SHOWN)))]
    pub holders: Vec<TaskHolder>,
    /// How many assignments of it are in force.
    pub holder_count: u64,
    /// The task it is a subtask of, shown here or not; left out for a task that is no subtask.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(
        feature = "schema",
        schemars(schema_with = "super::id_schema::<bazhen_protocol::ids::kind::Task>")
    )]
    pub parent_task_id: Option<TaskId>,
}

/// An agent holding a task, in a role.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct TaskHolder {
    #[cfg_attr(
        feature = "schema",
        schemars(schema_with = "super::id_schema::<bazhen_protocol::ids::kind::Agent>")
    )]
    pub agent_id: AgentId,
    pub role: String,
}

/// An open task no agent holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct AvailableTaskRow {
    #[cfg_attr(
        feature = "schema",
        schemars(schema_with = "super::id_schema::<bazhen_protocol::ids::kind::Task>")
    )]
    pub id: TaskId,
    /// The task's title, cut to [`TITLE_MAX_BYTES`] as [`row_text`] cuts it.
    pub title: String,
    /// The agent that owns it; none when the human does.
    #[cfg_attr(feature = "schema", schemars(schema_with = "owner_schema"))]
    pub owner_agent_id: Option<AgentId>,
    /// When it was made.
    #[cfg_attr(feature = "schema", schemars(schema_with = "timestamp_schema"))]
    pub created_at: String,
}

/// A task done or cancelled.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct FinishedTaskRow {
    #[cfg_attr(
        feature = "schema",
        schemars(schema_with = "super::id_schema::<bazhen_protocol::ids::kind::Task>")
    )]
    pub id: TaskId,
    /// The task's title, cut to [`TITLE_MAX_BYTES`] as [`row_text`] cuts it.
    pub title: String,
    #[cfg_attr(feature = "schema", schemars(schema_with = "outcome_schema"))]
    pub outcome: TaskOutcome,
    #[cfg_attr(feature = "schema", schemars(schema_with = "timestamp_schema"))]
    pub finished_at: String,
}

/// An agent's id, or null: required, as an `Option`'s own schema isn't.
#[cfg(feature = "schema")]
pub(super) fn owner_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({
        "anyOf": [
            super::id_schema::<bazhen_protocol::ids::kind::Agent>(generator),
            { "type": "null" },
        ],
    })
}

#[cfg(feature = "schema")]
pub(super) fn timestamp_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({
        "type": "string",
        "pattern": bazhen_protocol::time::TIMESTAMP_PATTERN,
    })
}

#[cfg(feature = "schema")]
fn outcome_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({
        "type": "string",
        "enum": TaskOutcome::ALL.map(TaskOutcome::as_str),
    })
}

/// When the task `id` was minted, which is when it was made: the milliseconds a `UUIDv7` starts
/// with. None for one past what a timestamp holds.
pub(super) fn minted_at(id: &TaskId) -> Option<String> {
    let (_, body) = id.as_str().split_once('_')?;
    let ms = i64::from_str_radix(body.get(..12)?, 16).ok()?;
    let at = jiff::Timestamp::from_millisecond(ms).ok()?;
    Some(format!("{at:.3}"))
}

/// What a column that reads as no value of its kind answers.
pub(super) fn unreadable(at: usize, what: &'static str) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(at, rusqlite::types::Type::Text, what.into())
}

pub(super) fn limit(shown: usize) -> i64 {
    i64::try_from(shown).unwrap_or(i64::MAX)
}

/// How many tasks `which` picks, its placeholders bound to `with`.
fn count(
    gated: ViewReads<'_, '_>,
    which: &str,
    with: impl rusqlite::Params,
) -> rusqlite::Result<u64> {
    let count: i64 = gated.query_row(
        &format!("SELECT count(*) FROM tasks t WHERE {which}"),
        with,
        |row| row.get(0),
    )?;
    Ok(u64::try_from(count).unwrap_or(0))
}

const HELD: &str = "t.state = 'open'
    AND EXISTS (SELECT 1 FROM assignments h WHERE h.task_id = t.id AND h.state = 'active')";

const AVAILABLE: &str = "t.state = 'open'
    AND NOT EXISTS (SELECT 1 FROM assignments h WHERE h.task_id = t.id AND h.state = 'active')";

/// The tasks finished after the time it is bound to.
const FINISHED: &str = "t.state IN ('done', 'cancelled') AND t.finished_at > ?";

/// How far back a task may have finished and still be listed.
const FINISHED_WITHIN: jiff::SignedDuration = jiff::SignedDuration::from_hours(24);

/// The held tasks shown, read as one row an assignment.
fn held(gated: ViewReads<'_, '_>) -> rusqlite::Result<Vec<HeldTaskRow>> {
    let assignments = gated.query_map(
        &format!(
            "SELECT t.id, t.title, a.agent_session_id, a.role, t.parent_task_id
               FROM tasks t JOIN assignments a ON a.task_id = t.id AND a.state = 'active'
              WHERE t.id IN (SELECT t.id FROM tasks t WHERE {HELD}
                              ORDER BY t.created_event_id, t.id LIMIT ?)
              ORDER BY t.created_event_id, t.id, a.created_event_id, a.id"
        ),
        [limit(HELD_SHOWN)],
        |row| {
            let id: TaskId = id_at(row, 0)?;
            let holder = TaskHolder {
                agent_id: id_at(row, 2)?,
                role: row.get(3)?,
            };
            let parent = row.get::<_, Option<String>>(4)?;
            let parent: Option<TaskId> = parent.is_some().then(|| id_at(row, 4)).transpose()?;
            Ok((id, row.get::<_, String>(1)?, holder, parent))
        },
    )?;
    let mut rows: Vec<HeldTaskRow> = Vec::new();
    for (id, title, holder, parent_task_id) in assignments {
        if let Some(row) = rows.last_mut().filter(|row| row.id == id) {
            row.holder_count += 1;
            if row.holders.len() < HOLDERS_SHOWN {
                row.holders.push(holder);
            }
            continue;
        }
        rows.push(HeldTaskRow {
            id,
            title: row_text(&title, TITLE_MAX_BYTES),
            holders: vec![holder],
            holder_count: 1,
            parent_task_id,
        });
    }
    Ok(rows)
}

fn available(gated: ViewReads<'_, '_>) -> rusqlite::Result<Vec<AvailableTaskRow>> {
    gated.query_map(
        &format!(
            "SELECT t.id, t.title, t.owner_agent_id FROM tasks t WHERE {AVAILABLE}
              ORDER BY t.created_event_id, t.id LIMIT ?"
        ),
        [limit(AVAILABLE_SHOWN)],
        |row| {
            let id: TaskId = id_at(row, 0)?;
            let owner: Option<String> = row.get(2)?;
            Ok(AvailableTaskRow {
                created_at: minted_at(&id).ok_or_else(|| unreadable(0, "minted at no time"))?,
                id,
                title: row_text(&row.get::<_, String>(1)?, TITLE_MAX_BYTES),
                owner_agent_id: owner.is_some().then(|| id_at(row, 2)).transpose()?,
            })
        },
    )
}

fn finished(gated: ViewReads<'_, '_>, after: &str) -> rusqlite::Result<Vec<FinishedTaskRow>> {
    gated.query_map(
        &format!(
            "SELECT t.id, t.title, t.state, t.finished_at FROM tasks t WHERE {FINISHED}
              ORDER BY t.finished_at DESC, t.updated_event_id DESC, t.id LIMIT ?"
        ),
        (after, limit(FINISHED_SHOWN)),
        |row| {
            let state: String = row.get(2)?;
            Ok(FinishedTaskRow {
                id: id_at(row, 0)?,
                title: row_text(&row.get::<_, String>(1)?, TITLE_MAX_BYTES),
                outcome: TaskOutcome::ALL
                    .into_iter()
                    .find(|outcome| outcome.as_str() == state)
                    .ok_or_else(|| unreadable(2, "not an outcome"))?,
                finished_at: row.get(3)?,
            })
        },
    )
}

/// The tasks, read through the layer's gate.
fn tasks(gated: ViewReads<'_, '_>, _: &JsonObject) -> Result<Option<serde_json::Value>, ViewError> {
    // Read once, so a task at the edge is both counted and listed, or neither. Written as the store
    // writes a time, so the two compare as text.
    let after = format!("{:.3}", jiff::Timestamp::now() - FINISHED_WITHIN);
    let view = TasksView {
        fields: TasksFields {
            held_count: count(gated, HELD, ())?,
            available_count: count(gated, AVAILABLE, ())?,
            finished_count: count(gated, FINISHED, [&after])?,
        },
        lists: TasksLists {
            held: held(gated)?,
            available: available(gated)?,
            finished: finished(gated, &after)?,
        },
    };
    Ok(Some(serde_json::to_value(view)?))
}
