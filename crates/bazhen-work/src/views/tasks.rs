//! `work.tasks`: the open tasks an agent holds, those none does, those put off, and those finished
//! in the last day. Which list a task is in is said here, since an app that worked it out from a list cut
//! short would take a held task for a free one.

use std::collections::HashMap;

use bazhen_daemon::layer::{
    JsonObject, LayerView, VIEW_BUDGET_BYTES, ViewError, ViewReads, row_text, view_args,
};
use bazhen_protocol::ids::{AgentId, AssignmentId, Id, Kind, TaskId};
use bazhen_protocol::short_ids::ShortId;
use bazhen_protocol::tasks::TaskOutcome;
use serde::{Deserialize, Serialize};

use super::links::{FINISHED_CHIPS_MAX_BYTES, LinkChip, OPEN_CHIPS_MAX_BYTES, chips, links_of};
use super::{TITLE_MAX_BYTES, fitting, id_at, short_id_at};

/// The view of the tasks.
pub const TASKS: &str = "work.tasks";

/// The most held tasks the view shows, fewer if their rows are long; its count has them all, as
/// each list's does.
pub const HELD_SHOWN: usize = 100;

/// The most holders a held task's row names.
pub const HOLDERS_SHOWN: usize = 3;

/// The most available tasks the view shows.
pub const AVAILABLE_SHOWN: usize = 100;

/// The most of the open tasks one waits for that its row names.
pub const WAITS_SHOWN: usize = 3;

/// The most tasks put off that the view shows.
pub const PUT_OFF_SHOWN: usize = 60;

/// The most finished tasks the view shows.
pub const FINISHED_SHOWN: usize = 60;

/// What each list's rows may take, as JSON writes them, so long rows in one leave the others
/// theirs: together what a view may hold, less what is around the rows.
const HELD_MAX_BYTES: usize = 39 * 1024;
const AVAILABLE_MAX_BYTES: usize = 37 * 1024;
const PUT_OFF_MAX_BYTES: usize = 32 * 1024;
const FINISHED_MAX_BYTES: usize = 19 * 1024;
const _: () = assert!(
    HELD_MAX_BYTES + AVAILABLE_MAX_BYTES + PUT_OFF_MAX_BYTES + FINISHED_MAX_BYTES + 1024
        <= VIEW_BUDGET_BYTES
);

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
    pub put_off_count: u64,
    pub finished_count: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct TasksLists {
    /// The open tasks with an assignment in force, the oldest first.
    #[cfg_attr(feature = "schema", schemars(length(max = HELD_SHOWN)))]
    pub held: Vec<HeldTaskRow>,
    /// The open tasks with none that aren't put off: those that wait for no open task first, each
    /// the oldest first.
    #[cfg_attr(feature = "schema", schemars(length(max = AVAILABLE_SHOWN)))]
    pub available: Vec<AvailableTaskRow>,
    /// The open tasks put off, the oldest first.
    #[cfg_attr(feature = "schema", schemars(length(max = PUT_OFF_SHOWN)))]
    pub put_off: Vec<AvailableTaskRow>,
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
    /// Its short id; null only where the daemon couldn't give it one as it started.
    #[cfg_attr(feature = "schema", schemars(schema_with = "super::short_id_schema"))]
    pub short_id: Option<ShortId>,
    /// The task's title, cut to [`TITLE_MAX_BYTES`] as [`row_text`] cuts it.
    pub title: String,
    /// The first of its assignments in force, as they were given.
    #[cfg_attr(feature = "schema", schemars(length(max = HOLDERS_SHOWN)))]
    pub holders: Vec<TaskHolder>,
    /// How many assignments of it are in force.
    pub holder_count: u64,
    /// When the first of them was given.
    #[cfg_attr(feature = "schema", schemars(schema_with = "timestamp_schema"))]
    pub held_since: String,
    /// The task it is a subtask of, shown here or not; left out for a task that is no subtask.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(
        feature = "schema",
        schemars(schema_with = "super::id_schema::<bazhen_protocol::ids::kind::Task>")
    )]
    pub parent_task_id: Option<TaskId>,
    /// That task's short id; null with none.
    #[cfg_attr(feature = "schema", schemars(schema_with = "super::short_id_schema"))]
    pub parent_short_id: Option<ShortId>,
    /// The project it is part of, its name cut as a title is; none for one in no project.
    #[cfg_attr(feature = "schema", schemars(schema_with = "project_schema"))]
    pub project: Option<String>,
    /// The first of its links.
    #[cfg_attr(feature = "schema", schemars(length(max = super::LINKS_SHOWN)))]
    pub links: Vec<LinkChip>,
    /// How many links it has.
    pub link_count: u64,
}

/// An agent holding a task, from a preset.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct TaskHolder {
    #[cfg_attr(
        feature = "schema",
        schemars(schema_with = "super::id_schema::<bazhen_protocol::ids::kind::Agent>")
    )]
    pub agent_id: AgentId,
    #[cfg_attr(
        feature = "schema",
        schemars(schema_with = "super::nullable_string_schema")
    )]
    pub preset: Option<String>,
}

/// An open task no agent holds, put off or not.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct AvailableTaskRow {
    #[cfg_attr(
        feature = "schema",
        schemars(schema_with = "super::id_schema::<bazhen_protocol::ids::kind::Task>")
    )]
    pub id: TaskId,
    /// Its short id; null only where the daemon couldn't give it one as it started.
    #[cfg_attr(feature = "schema", schemars(schema_with = "super::short_id_schema"))]
    pub short_id: Option<ShortId>,
    /// The task's title, cut to [`TITLE_MAX_BYTES`] as [`row_text`] cuts it.
    pub title: String,
    /// The agent that made it; none when the human did.
    #[cfg_attr(feature = "schema", schemars(schema_with = "maybe_agent_schema"))]
    pub created_by: Option<AgentId>,
    /// When it was made.
    #[cfg_attr(feature = "schema", schemars(schema_with = "timestamp_schema"))]
    pub created_at: String,
    /// The task it is a subtask of; left out for a task that is no subtask.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(
        feature = "schema",
        schemars(schema_with = "super::id_schema::<bazhen_protocol::ids::kind::Task>")
    )]
    pub parent_task_id: Option<TaskId>,
    /// That task's short id; left out where it has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(
        feature = "schema",
        schemars(schema_with = "crate::notebook_file::short_id_schema")
    )]
    pub parent_short_id: Option<ShortId>,
    /// The project it is part of, its name cut as a title is; none for one in no project.
    #[cfg_attr(feature = "schema", schemars(schema_with = "project_schema"))]
    pub project: Option<String>,
    /// The first of the open tasks it waits for, in the order said.
    #[cfg_attr(feature = "schema", schemars(length(max = WAITS_SHOWN)))]
    pub waits_on: Vec<TaskWait>,
    /// How many open tasks it waits for.
    pub waits_on_count: u64,
    /// The first of its links.
    #[cfg_attr(feature = "schema", schemars(length(max = super::LINKS_SHOWN)))]
    pub links: Vec<LinkChip>,
    /// How many links it has.
    pub link_count: u64,
}

/// An open task another waits for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct TaskWait {
    #[cfg_attr(
        feature = "schema",
        schemars(schema_with = "super::id_schema::<bazhen_protocol::ids::kind::Task>")
    )]
    pub id: TaskId,
    /// Its short id; null only where the daemon couldn't give it one as it started.
    #[cfg_attr(feature = "schema", schemars(schema_with = "super::short_id_schema"))]
    pub short_id: Option<ShortId>,
    /// The task's title, cut to [`TITLE_MAX_BYTES`] as [`row_text`] cuts it.
    pub title: String,
    pub stands: TaskStands,
}

/// Which of the view's lists an open task is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum TaskStands {
    Held,
    Available,
    PutOff,
}

impl TaskStands {
    /// Where an open task is, by whether an agent holds it and whether it is put off.
    pub(super) fn of(held: bool, put_off: bool) -> Self {
        match (held, put_off) {
            (true, _) => Self::Held,
            (false, false) => Self::Available,
            (false, true) => Self::PutOff,
        }
    }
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
    /// Its short id; null only where the daemon couldn't give it one as it started.
    #[cfg_attr(feature = "schema", schemars(schema_with = "super::short_id_schema"))]
    pub short_id: Option<ShortId>,
    /// The task's title, cut to [`TITLE_MAX_BYTES`] as [`row_text`] cuts it.
    pub title: String,
    #[cfg_attr(feature = "schema", schemars(schema_with = "outcome_schema"))]
    pub outcome: TaskOutcome,
    /// Null for one finished before the daemon kept when, which `work.tasks` never lists.
    #[cfg_attr(
        feature = "schema",
        schemars(schema_with = "super::task::finished_at_schema")
    )]
    pub finished_at: Option<String>,
    /// The task it is a subtask of; left out for a task that is no subtask.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(
        feature = "schema",
        schemars(schema_with = "super::id_schema::<bazhen_protocol::ids::kind::Task>")
    )]
    pub parent_task_id: Option<TaskId>,
    /// That task's short id; left out where it has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(
        feature = "schema",
        schemars(schema_with = "crate::notebook_file::short_id_schema")
    )]
    pub parent_short_id: Option<ShortId>,
    /// The project it is part of, its name cut as a title is; none for one in no project.
    #[cfg_attr(feature = "schema", schemars(schema_with = "project_schema"))]
    pub project: Option<String>,
    /// The first of its links.
    #[cfg_attr(feature = "schema", schemars(length(max = super::LINKS_SHOWN)))]
    pub links: Vec<LinkChip>,
    /// How many links it has.
    pub link_count: u64,
}

/// A project's name, or null: required, as an `Option`'s own schema isn't.
#[cfg(feature = "schema")]
pub(super) fn project_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({ "type": ["string", "null"] })
}

/// An agent's id, or null: required, as an `Option`'s own schema isn't.
#[cfg(feature = "schema")]
pub(super) fn maybe_agent_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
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

/// When `id` was minted, which is when what it names was made: the milliseconds a `UUIDv7` starts
/// with. None for one past what a timestamp holds.
pub(crate) fn minted_at<K: Kind>(id: &Id<K>) -> Option<String> {
    let (_, body) = id.as_str().split_once('_')?;
    in_millis(body.get(..12)?)
}

/// The time `hex` milliseconds are. None past what a timestamp holds.
pub(crate) fn in_millis(hex: &str) -> Option<String> {
    let ms = i64::from_str_radix(hex, 16).ok()?;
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
pub(super) fn count(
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

pub(super) const HELD: &str = "t.state = 'open'
    AND EXISTS (SELECT 1 FROM assignments h WHERE h.task_id = t.id AND h.state = 'active')";

pub(super) const AVAILABLE: &str = "t.state = 'open' AND t.put_off = 0
    AND NOT EXISTS (SELECT 1 FROM assignments h WHERE h.task_id = t.id AND h.state = 'active')";

pub(super) const PUT_OFF: &str = "t.state = 'open' AND t.put_off = 1
    AND NOT EXISTS (SELECT 1 FROM assignments h WHERE h.task_id = t.id AND h.state = 'active')";

/// Whether a task waits for an open one.
pub(super) const WAITS: &str =
    "EXISTS (SELECT 1 FROM task_waits w JOIN tasks o ON o.id = w.waits_on
      WHERE w.task_id = t.id AND o.state = 'open')";

pub(super) const OLDEST_FIRST: &str = "t.created_event_id, t.id";

/// The tasks finished after the time it is bound to.
const FINISHED: &str = "t.state IN ('done', 'cancelled') AND t.finished_at > ?";

const NEWEST_FINISHED: &str = "t.finished_at DESC, t.updated_event_id DESC, t.id";

/// How far back a task may have finished and still be listed.
const FINISHED_WITHIN: jiff::SignedDuration = jiff::SignedDuration::from_hours(24);

/// The time a task must have finished after to be listed now.
pub(crate) fn finished_since() -> String {
    format!("{:.3}", jiff::Timestamp::now() - FINISHED_WITHIN)
}

/// The ids of the first tasks `which` picks, in `order`: as many as it is bound to.
fn picked(which: &str, order: &str) -> String {
    format!("SELECT t.id FROM tasks t WHERE {which} ORDER BY {order} LIMIT ?")
}

/// The held tasks among those whose ids `picked` gives, read as one row an assignment, the oldest
/// first. `picked` is SQL, its placeholders bound to what `with` makes, as in the two below.
pub(super) fn held<P: rusqlite::Params>(
    gated: ViewReads<'_, '_>,
    picked: &str,
    with: impl Fn() -> P,
) -> rusqlite::Result<Vec<HeldTaskRow>> {
    let assignments = gated.query_map(
        &format!(
            "SELECT t.id, t.title, a.agent_session_id, a.role, t.parent_task_id, t.project,
                    t.short_prefix, t.short_number, p.short_prefix, p.short_number, a.id
               FROM tasks t JOIN assignments a ON a.task_id = t.id AND a.state = 'active'
               LEFT JOIN tasks p ON p.id = t.parent_task_id
              WHERE t.id IN ({picked})
              ORDER BY t.created_event_id, t.id, a.created_event_id, a.id"
        ),
        with(),
        |row| {
            let id: TaskId = id_at(row, 0)?;
            let holder = TaskHolder {
                agent_id: id_at(row, 2)?,
                preset: row.get(3)?,
            };
            let given: AssignmentId = id_at(row, 10)?;
            let since = minted_at(&given).ok_or_else(|| unreadable(10, "minted at no time"))?;
            Ok((
                id,
                row.get::<_, String>(1)?,
                (holder, since),
                (parent_at(row, 4)?, project_at(row, 5)?),
                (short_id_at(row, 6)?, short_id_at(row, 8)?),
            ))
        },
    )?;
    let mut links = links_of(gated, picked, with())?;
    let mut rows: Vec<HeldTaskRow> = Vec::new();
    for (id, title, (holder, held_since), (parent_task_id, project), (short_id, parent_short_id)) in
        assignments
    {
        if let Some(row) = rows.last_mut().filter(|row| row.id == id) {
            row.holder_count += 1;
            if row.holders.len() < HOLDERS_SHOWN {
                row.holders.push(holder);
            }
            continue;
        }
        let (links, link_count) = chips(links.remove(&id), OPEN_CHIPS_MAX_BYTES)?;
        rows.push(HeldTaskRow {
            id,
            short_id,
            title: row_text(&title, TITLE_MAX_BYTES),
            holders: vec![holder],
            holder_count: 1,
            held_since,
            parent_task_id,
            parent_short_id,
            project,
            links,
            link_count,
        });
    }
    Ok(rows)
}

/// The id in `row`'s column `at` of the task it is a subtask of; none for a null.
fn parent_at(row: &rusqlite::Row<'_>, at: usize) -> rusqlite::Result<Option<TaskId>> {
    let parent: Option<String> = row.get(at)?;
    parent.is_some().then(|| id_at(row, at)).transpose()
}

/// The project's name in `row`'s column `at`, cut as a title is.
pub(super) fn project_at(row: &rusqlite::Row<'_>, at: usize) -> rusqlite::Result<Option<String>> {
    let name: Option<String> = row.get(at)?;
    Ok(name.map(|name| row_text(&name, TITLE_MAX_BYTES)))
}

/// The open tasks nobody holds among those `picked` gives, in `order`.
pub(super) fn unheld<P: rusqlite::Params>(
    gated: ViewReads<'_, '_>,
    picked: &str,
    order: &str,
    with: impl Fn() -> P,
) -> rusqlite::Result<Vec<AvailableTaskRow>> {
    let mut waits = waits_of(gated, picked, with())?;
    let mut links = links_of(gated, picked, with())?;
    gated.query_map(
        &format!(
            "SELECT t.id, t.title, nullif(t.created_by, 'human'), t.project, t.short_prefix,
                    t.short_number, t.parent_task_id, p.short_prefix, p.short_number
               FROM tasks t LEFT JOIN tasks p ON p.id = t.parent_task_id
              WHERE t.id IN ({picked}) AND t.state = 'open' AND NOT ({HELD})
              ORDER BY {order}"
        ),
        with(),
        |row| {
            let id: TaskId = id_at(row, 0)?;
            let maker: Option<String> = row.get(2)?;
            let (waits_on, waits_on_count) = waits.remove(&id).unwrap_or_default();
            let (links, link_count) = chips(links.remove(&id), OPEN_CHIPS_MAX_BYTES)?;
            Ok(AvailableTaskRow {
                created_at: minted_at(&id).ok_or_else(|| unreadable(0, "minted at no time"))?,
                id,
                short_id: short_id_at(row, 4)?,
                title: row_text(&row.get::<_, String>(1)?, TITLE_MAX_BYTES),
                created_by: maker.is_some().then(|| id_at(row, 2)).transpose()?,
                parent_task_id: parent_at(row, 6)?,
                parent_short_id: short_id_at(row, 7)?,
                project: project_at(row, 3)?,
                waits_on,
                waits_on_count,
                links,
                link_count,
            })
        },
    )
}

/// The open tasks each task whose id `ids` gives waits for: the first few, and how many. `ids` is
/// SQL, its placeholders bound to `with`.
pub(super) fn waits_of(
    gated: ViewReads<'_, '_>,
    ids: &str,
    with: impl rusqlite::Params,
) -> rusqlite::Result<HashMap<TaskId, (Vec<TaskWait>, u64)>> {
    let open = gated.query_map(
        &format!(
            "SELECT w.task_id, t.id, t.title, {HELD}, t.put_off, t.short_prefix, t.short_number
               FROM task_waits w JOIN tasks t ON t.id = w.waits_on AND t.state = 'open'
              WHERE w.task_id IN ({ids})
              ORDER BY w.task_id, w.place"
        ),
        with,
        |row| {
            Ok((
                id_at(row, 0)?,
                TaskWait {
                    id: id_at(row, 1)?,
                    short_id: short_id_at(row, 5)?,
                    title: row_text(&row.get::<_, String>(2)?, TITLE_MAX_BYTES),
                    stands: TaskStands::of(row.get(3)?, row.get(4)?),
                },
            ))
        },
    )?;
    let mut waits: HashMap<TaskId, (Vec<TaskWait>, u64)> = HashMap::new();
    for (task, on) in open {
        let (first, count) = waits.entry(task).or_default();
        *count += 1;
        if first.len() < WAITS_SHOWN {
            first.push(on);
        }
    }
    Ok(waits)
}

/// The finished tasks among those `picked` gives, the newest first.
pub(super) fn finished<P: rusqlite::Params>(
    gated: ViewReads<'_, '_>,
    picked: &str,
    with: impl Fn() -> P,
) -> rusqlite::Result<Vec<FinishedTaskRow>> {
    let mut links = links_of(gated, picked, with())?;
    gated.query_map(
        &format!(
            "SELECT t.id, t.title, t.state, t.finished_at, t.project, t.short_prefix,
                    t.short_number, t.parent_task_id, p.short_prefix, p.short_number
               FROM tasks t LEFT JOIN tasks p ON p.id = t.parent_task_id
              WHERE t.id IN ({picked}) AND t.state <> 'open'
              ORDER BY {NEWEST_FINISHED}"
        ),
        with(),
        |row| {
            let state: String = row.get(2)?;
            let id: TaskId = id_at(row, 0)?;
            let (links, link_count) = chips(links.remove(&id), FINISHED_CHIPS_MAX_BYTES)?;
            Ok(FinishedTaskRow {
                id,
                short_id: short_id_at(row, 5)?,
                title: row_text(&row.get::<_, String>(1)?, TITLE_MAX_BYTES),
                outcome: TaskOutcome::ALL
                    .into_iter()
                    .find(|outcome| outcome.as_str() == state)
                    .ok_or_else(|| unreadable(2, "not an outcome"))?,
                finished_at: row.get(3)?,
                parent_task_id: parent_at(row, 7)?,
                parent_short_id: short_id_at(row, 8)?,
                project: project_at(row, 4)?,
                links,
                link_count,
            })
        },
    )
}

/// The tasks, read through the layer's gate.
fn tasks(gated: ViewReads<'_, '_>, _: &JsonObject) -> Result<Option<serde_json::Value>, ViewError> {
    // Read once, so a task at the edge is both counted and listed, or neither. Written as the store
    // writes a time, so the two compare as text.
    let after = finished_since();
    let ready_first = format!("{WAITS}, {OLDEST_FIRST}");
    let free = |which: &str, order: &str, shown: usize| {
        unheld(gated, &picked(which, order), order, || [limit(shown)])
    };
    let view = TasksView {
        fields: TasksFields {
            held_count: count(gated, HELD, ())?,
            available_count: count(gated, AVAILABLE, ())?,
            put_off_count: count(gated, PUT_OFF, ())?,
            finished_count: count(gated, FINISHED, [&after])?,
        },
        lists: TasksLists {
            held: fitting(
                held(gated, &picked(HELD, OLDEST_FIRST), || [limit(HELD_SHOWN)])?,
                HELD_MAX_BYTES,
            )?,
            available: fitting(
                free(AVAILABLE, &ready_first, AVAILABLE_SHOWN)?,
                AVAILABLE_MAX_BYTES,
            )?,
            put_off: fitting(
                free(PUT_OFF, OLDEST_FIRST, PUT_OFF_SHOWN)?,
                PUT_OFF_MAX_BYTES,
            )?,
            finished: fitting(
                finished(gated, &picked(FINISHED, NEWEST_FINISHED), || {
                    (&after, limit(FINISHED_SHOWN))
                })?,
                FINISHED_MAX_BYTES,
            )?,
        },
    };
    Ok(Some(serde_json::to_value(view)?))
}
