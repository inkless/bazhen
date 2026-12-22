//! The views the work layer serves the human beside the core's, each read through its gate: what
//! it shows of its own rows, joined to the core's by their ids in the app.

use bazhen_daemon::layer::{JsonObject, LayerView, ViewError, ViewReads, row_text, view_args};
use serde::{Deserialize, Serialize};

/// The view of the assignments in force: who holds which task, in what role.
pub(crate) const ASSIGNMENTS: &str = "work.assignments";

/// The most assignments the view shows; its count has them all.
pub(crate) const ASSIGNMENTS_SHOWN: usize = 200;

/// How long a task's title may be in a row, in bytes as JSON writes it.
pub(crate) const TITLE_MAX_BYTES: usize = 200;

/// The views the layer serves.
pub(crate) const VIEWS: &[LayerView] = &[LayerView {
    name: ASSIGNMENTS,
    args: view_args::<AssignmentsArgs>,
    build: assignments,
}];

/// The `work.assignments` view's args: it takes none.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub(crate) struct AssignmentsArgs {}

/// The `work.assignments` view.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct AssignmentsView {
    pub(crate) fields: AssignmentsFields,
    pub(crate) lists: AssignmentsLists,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AssignmentsFields {
    /// How many tasks are open, assigned or not.
    pub(crate) open_tasks: u64,
    /// How many assignments are in force, all of them, of which `assignments` shows the first
    /// [`ASSIGNMENTS_SHOWN`].
    pub(crate) assignment_count: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct AssignmentsLists {
    /// The assignments in force, by agent, then by when each was given.
    pub(crate) assignments: Vec<TaskAssignmentRow>,
}

/// An assignment in force: an agent holding a task in a role.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TaskAssignmentRow {
    /// The assignment's id.
    pub(crate) id: String,
    pub(crate) agent_id: String,
    pub(crate) task_id: String,
    /// The task's title, cut to [`TITLE_MAX_BYTES`] as [`row_text`] cuts it.
    pub(crate) title: String,
    /// The role the agent holds the task in.
    pub(crate) role: String,
}

/// The assignments in force, read through the layer's gate.
fn assignments(gated: ViewReads<'_, '_>, _: &JsonObject) -> Result<serde_json::Value, ViewError> {
    let open_tasks: i64 = gated.query_row(
        "SELECT count(*) FROM tasks WHERE state = 'open'",
        (),
        |row| row.get(0),
    )?;
    let count: i64 = gated.query_row(
        "SELECT count(*) FROM assignments WHERE state = 'active'",
        (),
        |row| row.get(0),
    )?;
    let shown = i64::try_from(ASSIGNMENTS_SHOWN).unwrap_or(i64::MAX);
    let assignments = gated.query_map(
        "SELECT a.id, a.agent_session_id, a.task_id, t.title, a.role
           FROM assignments a JOIN tasks t ON t.id = a.task_id
          WHERE a.state = 'active'
          ORDER BY a.agent_session_id, a.created_event_id, a.id
          LIMIT ?",
        [shown],
        |row| {
            Ok(TaskAssignmentRow {
                id: row.get(0)?,
                agent_id: row.get(1)?,
                task_id: row.get(2)?,
                title: row_text(&row.get::<_, String>(3)?, TITLE_MAX_BYTES),
                role: row.get(4)?,
            })
        },
    )?;
    let view = AssignmentsView {
        fields: AssignmentsFields {
            open_tasks: u64::try_from(open_tasks).unwrap_or(0),
            assignment_count: u64::try_from(count).unwrap_or(0),
        },
        lists: AssignmentsLists { assignments },
    };
    Ok(serde_json::to_value(view)?)
}
