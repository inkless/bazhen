//! The views the work layer serves the human beside the core's, each read through its gate: what
//! it shows of its own rows, joined to the core's by their ids in the app.

use bazhen_daemon::layer::{JsonObject, LayerView, ViewError, ViewReads, row_text, view_args};
use bazhen_protocol::ids::{AgentId, AssignmentId, Id, Kind, TaskId};
use bazhen_protocol::short_ids::ShortId;
use rusqlite::OptionalExtension;
use serde::{Deserialize, Serialize};

mod asked_pages;
mod links;
mod prefix;
mod projects;
mod task;
mod task_list;
mod tasks;

pub use asked_pages::{
    ASKED_DECISIONS_SHOWN, ASKED_PAGES, ASKED_PAGES_SHOWN, AskedDecisionRow, AskedPageRow,
    AskedPagesArgs, AskedPagesFields, AskedPagesLists, AskedPagesView,
};
pub use links::{LINK_LABELS_SHOWN, LINKS_SHOWN, LinkChip, TaskLinkRow};
pub use prefix::{PREFIX, PrefixArgs, PrefixFields, PrefixLists, PrefixView};
pub use projects::{
    PROJECTS, PROJECTS_SHOWN, ProjectRow, ProjectsArgs, ProjectsFields, ProjectsLists, ProjectsView,
};
pub use task::{
    BRIEF_MAX_BYTES, FINISH_NOTE_MAX_BYTES, NOTE_MAX_BYTES, OpenBelowRow, SUBTASKS_SHOWN,
    SubtaskRow, TASK, TASK_ROWS_SHOWN, TASK_TITLE_MAX_BYTES, TaskArgs, TaskCard, TaskHolderRow,
    TaskNoteRow, TaskPage, TaskPageFields, TaskPageLists, TaskPastRow,
};
pub use task_list::{FIND_MAX_CHARS, ListedTask, TASKS_PAGE, TaskList};
pub(crate) use task_list::{TAKEN, list};
pub use tasks::{
    AVAILABLE_SHOWN, AvailableTaskRow, FINISHED_SHOWN, FinishedTaskRow, HELD_SHOWN, HOLDERS_SHOWN,
    HeldTaskRow, PUT_OFF_SHOWN, TASKS, TaskHolder, TaskStands, TaskWait, TasksArgs, TasksFields,
    TasksLists, TasksView, WAITS_SHOWN,
};
pub(crate) use tasks::{finished_since, in_millis, minted_at};

/// The view of the assignments in force: who holds which task, in what preset.
pub const ASSIGNMENTS: &str = "work.assignments";

/// The most assignments the view shows; its count has them all.
pub const ASSIGNMENTS_SHOWN: usize = 200;

/// How long a task's title may be in a row, in bytes as JSON writes it.
pub const TITLE_MAX_BYTES: usize = 200;

/// The views the layer serves.
pub(crate) const VIEWS: &[LayerView] = &[
    LayerView {
        name: ASSIGNMENTS,
        args: view_args::<AssignmentsArgs>,
        build: assignments,
    },
    task::VIEW,
    tasks::VIEW,
    projects::VIEW,
    prefix::VIEW,
    asked_pages::VIEW,
];

/// The `work.assignments` view's args.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct AssignmentsArgs {
    /// The agent whose assignments are asked for; left out for every agent's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(
        feature = "schema",
        schemars(schema_with = "id_schema::<bazhen_protocol::ids::kind::Agent>")
    )]
    pub agent: Option<AgentId>,
}

/// The `work.assignments` view.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct AssignmentsView {
    pub fields: AssignmentsFields,
    pub lists: AssignmentsLists,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct AssignmentsFields {
    /// How many tasks are open, assigned or not.
    pub open_tasks: u64,
    /// How many of the assignments asked for are in force, of which `assignments` shows the first
    /// [`ASSIGNMENTS_SHOWN`].
    pub assignment_count: u64,
    /// The last assignment of the agent asked for, where it holds none and that one ended with its
    /// work: the agent finished its part, or the task was finished. Left out otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "TaskAssignmentRow"))]
    pub last: Option<TaskAssignmentRow>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct AssignmentsLists {
    /// The assignments in force, by agent, then by when each was given.
    #[cfg_attr(feature = "schema", schemars(length(max = ASSIGNMENTS_SHOWN)))]
    pub assignments: Vec<TaskAssignmentRow>,
}

/// The schema of an id of kind `K`, as the protocol's ids write theirs. The layer's `schema`
/// feature turns on only schemars, not the protocol's, which no feature may forward to, so a
/// build of the layer alone with every feature has no schema of the protocol's ids to derive.
#[cfg(feature = "schema")]
pub(crate) fn id_schema<K: Kind>(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({
        "type": "string",
        "pattern": format!("^{}_{}$", K::PREFIX, bazhen_protocol::ids::ID_BODY_PATTERN),
    })
}

/// What a request may name something of a kind by: its long id, or its short one in either case.
#[cfg(feature = "schema")]
pub(crate) fn named_schema<K: Kind>(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    let short = bazhen_protocol::short_ids::TYPED_SHORT_ID_PATTERN;
    schemars::json_schema!({
        "type": "string",
        "pattern": format!(
            "^{}_{}$|{short}",
            K::PREFIX,
            bazhen_protocol::ids::ID_BODY_PATTERN
        ),
    })
}

/// A short id, or null: required, as an `Option`'s own schema isn't.
#[cfg(feature = "schema")]
fn short_id_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({
        "anyOf": [
            { "type": "string", "pattern": bazhen_protocol::short_ids::SHORT_ID_PATTERN },
            { "type": "null" },
        ],
    })
}

/// A string, or null: required, as an `Option`'s own schema isn't.
#[cfg(feature = "schema")]
fn nullable_string_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({ "type": ["string", "null"] })
}

/// The short id in columns `at` and `at + 1` of `row`, its prefix and its number; none for a null.
pub(crate) fn short_id_at(row: &rusqlite::Row<'_>, at: usize) -> rusqlite::Result<Option<ShortId>> {
    let prefix: Option<String> = row.get(at)?;
    let number: Option<u32> = row.get(at + 1)?;
    Ok(prefix
        .zip(number)
        .and_then(|(prefix, number)| ShortId::new(&prefix, number)))
}

/// An assignment: an agent holding a task from a preset, or the last it held.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct TaskAssignmentRow {
    /// The assignment's id.
    #[cfg_attr(
        feature = "schema",
        schemars(schema_with = "id_schema::<bazhen_protocol::ids::kind::Assignment>")
    )]
    pub id: AssignmentId,
    #[cfg_attr(
        feature = "schema",
        schemars(schema_with = "id_schema::<bazhen_protocol::ids::kind::Agent>")
    )]
    pub agent_id: AgentId,
    #[cfg_attr(
        feature = "schema",
        schemars(schema_with = "id_schema::<bazhen_protocol::ids::kind::Task>")
    )]
    pub task_id: TaskId,
    /// The task's short id; null only where the daemon couldn't give it one as it started.
    #[cfg_attr(feature = "schema", schemars(schema_with = "short_id_schema"))]
    pub short_id: Option<ShortId>,
    /// The task's title, cut to [`TITLE_MAX_BYTES`] as [`row_text`] cuts it.
    pub title: String,
    /// The preset the agent holds the task in; null for none.
    #[cfg_attr(feature = "schema", schemars(schema_with = "nullable_string_schema"))]
    pub preset: Option<String>,
}

/// The first of `rows`, as many as `most` bytes hold, as JSON writes them.
fn fitting<T: Serialize>(mut rows: Vec<T>, most: usize) -> serde_json::Result<Vec<T>> {
    let mut bytes = 0;
    let mut fit = 0;
    for row in &rows {
        bytes += serde_json::to_string(row)?.len() + 1;
        if bytes > most {
            break;
        }
        fit += 1;
    }
    rows.truncate(fit);
    Ok(rows)
}

/// The id in column `at` of `row`, or a conversion error if what is stored there isn't one.
pub(crate) fn id_at<K: Kind>(row: &rusqlite::Row<'_>, at: usize) -> rusqlite::Result<Id<K>> {
    let text: String = row.get(at)?;
    Id::parse(&text).ok_or_else(|| {
        rusqlite::Error::FromSqlConversionFailure(
            at,
            rusqlite::types::Type::Text,
            "not an id".into(),
        )
    })
}

/// The columns [`assignment`] reads.
const ASSIGNMENT: &str = "SELECT a.id, a.agent_session_id, a.task_id, t.title, a.role,
    t.short_prefix, t.short_number FROM assignments a JOIN tasks t ON t.id = a.task_id";

fn assignment(row: &rusqlite::Row<'_>) -> rusqlite::Result<TaskAssignmentRow> {
    Ok(TaskAssignmentRow {
        id: id_at(row, 0)?,
        agent_id: id_at(row, 1)?,
        task_id: id_at(row, 2)?,
        title: row_text(&row.get::<_, String>(3)?, TITLE_MAX_BYTES),
        preset: row.get(4)?,
        short_id: short_id_at(row, 5)?,
    })
}

/// The assignment of `agent` that ended last, if it ended with the work.
fn last_worked(
    gated: ViewReads<'_, '_>,
    agent: &AgentId,
) -> rusqlite::Result<Option<TaskAssignmentRow>> {
    gated
        .query_row(
            &format!(
                "{ASSIGNMENT} WHERE a.end_reason IN ('completed', 'task_finished') AND a.id =
                   (SELECT id FROM assignments WHERE agent_session_id = ? AND state = 'ended'
                     ORDER BY updated_event_id DESC, created_event_id DESC, id LIMIT 1)"
            ),
            [agent.as_str()],
            assignment,
        )
        .optional()
}

/// The assignments in force, read through the layer's gate.
fn assignments(
    gated: ViewReads<'_, '_>,
    args: &JsonObject,
) -> Result<Option<serde_json::Value>, ViewError> {
    let AssignmentsArgs { agent } = serde_json::from_value(args.clone().into())?;
    let open_tasks: i64 = gated.query_row(
        "SELECT count(*) FROM tasks WHERE state = 'open'",
        (),
        |row| row.get(0),
    )?;
    let only = agent.as_ref().map(Id::as_str);
    let count: i64 = gated.query_row(
        "SELECT count(*) FROM assignments
          WHERE state = 'active' AND (?1 IS NULL OR agent_session_id = ?1)",
        [only],
        |row| row.get(0),
    )?;
    let assignments = gated.query_map(
        &format!(
            "{ASSIGNMENT} WHERE a.state = 'active' AND (?1 IS NULL OR a.agent_session_id = ?1)
              ORDER BY a.agent_session_id, a.created_event_id, a.id LIMIT ?2"
        ),
        (only, i64::try_from(ASSIGNMENTS_SHOWN).unwrap_or(i64::MAX)),
        assignment,
    )?;
    let last = match &agent {
        Some(agent) if count == 0 => last_worked(gated, agent)?,
        _ => None,
    };
    let view = AssignmentsView {
        fields: AssignmentsFields {
            open_tasks: u64::try_from(open_tasks).unwrap_or(0),
            assignment_count: u64::try_from(count).unwrap_or(0),
            last,
        },
        lists: AssignmentsLists { assignments },
    };
    Ok(Some(serde_json::to_value(view)?))
}
