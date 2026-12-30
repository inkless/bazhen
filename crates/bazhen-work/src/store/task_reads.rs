//! What the task verbs read of tasks and assignments to decide and to tell, as the TypeScript store
//! read them: a task as its checks see it, a task in full, and its open subtasks.
//!
//! The recursive walks end because a parent id only ever names a row that exists when its child
//! is written, and never changes after: no chain of parents can loop.

use bazhen_core::task::{ActiveAssignment, TaskView};
use bazhen_protocol::ids::{AgentId, TaskId};
use bazhen_protocol::names::Preset;
use bazhen_protocol::short_ids::{ShortId, called};
use bazhen_protocol::tasks::{Assignment, Finisher, Link, Task, TaskDetail};
use serde::Deserialize;

use bazhen_store::Gated;
use rusqlite::OptionalExtension as _;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

/// What the work layer reads of its own rows, through the gate.
#[derive(Debug, Clone, Copy)]
pub(crate) struct TaskReads<'a, 'c>(pub(crate) &'a Gated<'c>);

const ASSIGNMENT: &str =
    "SELECT id, task_id AS taskId, agent_session_id AS agentId, role AS preset,
    state, end_reason AS endReason FROM assignments";

const TASK: &str = "SELECT id, short_prefix || '-' || short_number AS shortId, title, state,
    nullif(created_by, 'human') AS createdBy, parent_task_id AS parentTaskId FROM tasks";

const NOTE: &str = "SELECT n.event_id AS eventId, n.task_id AS taskId,
    n.agent_session_id AS agentId, n.author_role AS preset, n.text, n.at
    FROM task_notes n";

/// The agent that was last on the task it is bound to, as [`TaskReads::last_on`] picks it. The
/// finish is the last change to its task and to each assignment it ended.
pub(crate) const LAST_ON: &str = "SELECT a.agent_session_id AS agent,
      CASE WHEN a.end_reason = 'task_finished' AND a.updated_event_id = t.updated_event_id THEN 0
           WHEN a.end_reason = 'completed' THEN 1
           ELSE 2 END AS standing
    FROM assignments a JOIN tasks t ON t.id = a.task_id WHERE t.id = ?
    ORDER BY standing, CASE standing WHEN 0 THEN a.created_event_id END, a.updated_event_id DESC
    LIMIT 1";

/// The order of links everywhere: the one last added, or given another name or other labels, first.
pub(crate) const LAST_CHANGED_FIRST: &str = "updated_event_id DESC, created_event_id DESC, id";

/// A row of `task_links` as the protocol's [`Link`], in JSON.
pub(crate) const LINK: &str = "json_patch(
    json_object('id', id, 'address', address, 'name', name, 'labels', json(labels)),
    json_object('notReadSince', not_read_since))";

/// A task read that failed.
#[derive(Debug, thiserror::Error)]
pub(crate) enum TaskReadError {
    #[error("a stored row doesn't read as the protocol's: {0}")]
    Json(#[from] bazhen_json::Unquoted),
    #[error(transparent)]
    Sqlite(#[from] rusqlite::Error),
}

impl From<serde_json::Error> for TaskReadError {
    fn from(err: serde_json::Error) -> Self {
        Self::Json(err.into())
    }
}

#[derive(Deserialize)]
struct AgentRow {
    agent: AgentId,
}

#[derive(Deserialize)]
struct TaskRow {
    id: TaskId,
}

/// A task's row with its brief, note, project and whether it is put off, read in the one statement.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DetailRow {
    #[serde(flatten)]
    task: Task,
    parent_short_id: Option<ShortId>,
    brief: String,
    note: Option<String>,
    finished_by: Option<String>,
    project: Option<String>,
    put_off: bool,
}

impl TaskReads<'_, '_> {
    /// Task `task` with its active assignments, for deciding whether a command on it is allowed,
    /// or `None` for no such task. Its reads are several statements, so a verb calls it inside
    /// the writer's transaction, where no other write lands between them.
    ///
    /// # Errors
    ///
    /// [`TaskReadError`] when a row doesn't read as the protocol's, or `SQLite` fails.
    pub(crate) fn task_view(self, task: &TaskId) -> Result<Option<TaskView>, TaskReadError> {
        let Some(row) = self.task(task)? else {
            return Ok(None);
        };
        let active: Vec<Assignment> = rows(
            self.0,
            &format!(
                "{ASSIGNMENT} WHERE task_id = ? AND state = 'active' ORDER BY created_event_id"
            ),
            [task.as_str()],
        )?;
        Ok(Some(TaskView {
            state: row.state,
            active: active.into_iter().map(active_of).collect(),
        }))
    }

    /// Task `task` in full: its brief and note, every assignment it has had, its subtasks and its
    /// notes, oldest first; `None` for no such task. Its statements must read one snapshot: the
    /// writer may finish the task between two of them, which would show it open beside
    /// assignments its finish ended.
    ///
    /// # Errors
    ///
    /// [`TaskReadError`] when a row doesn't read as the protocol's, or `SQLite` fails.
    pub(crate) fn task_detail(self, task: &TaskId) -> Result<Option<TaskDetail>, TaskReadError> {
        detail(self.0, task)
    }

    /// Who wrote task `task`'s brief: the agent that made the task, or `None` for the human, who
    /// made it as `human`, as the core and the layer each name the human in a task. It is read
    /// from who made the task, since an earlier daemon moved a subtask to another owner.
    ///
    /// # Errors
    ///
    /// [`TaskReadError`] for no such task, for a maker that is neither the human nor an agent, or
    /// when `SQLite` fails.
    pub(crate) fn brief_author(self, task: &TaskId) -> Result<Option<AgentId>, TaskReadError> {
        let actor: String = self.0.query_row(
            "SELECT created_by FROM tasks WHERE id = ?",
            [task.as_str()],
            |row| row.get(0),
        )?;
        if actor == "human" {
            return Ok(None);
        }
        Ok(Some(serde_json::from_value(serde_json::Value::String(
            actor,
        ))?))
    }

    /// Task `task`'s links, in the order they were added.
    ///
    /// # Errors
    ///
    /// [`TaskReadError`] when a row doesn't read as the protocol's, or `SQLite` fails.
    pub(crate) fn links(self, task: &TaskId) -> Result<Vec<Link>, TaskReadError> {
        links(self.0, task.as_str())
    }

    /// Task `task`, as mail names it; `None` for no such task.
    ///
    /// # Errors
    ///
    /// [`TaskReadError`] when its row doesn't read as the protocol's, or `SQLite` fails.
    pub(crate) fn task(self, task: &TaskId) -> Result<Option<Task>, TaskReadError> {
        Ok(
            rows(self.0, &format!("{TASK} WHERE id = ?"), [task.as_str()])?
                .into_iter()
                .next(),
        )
    }

    /// What task `task` is called where a person or an agent reads it: its short id, or the long one
    /// where there is no such task.
    ///
    /// # Errors
    ///
    /// [`TaskReadError`].
    pub(crate) fn called(self, task: &TaskId) -> Result<String, TaskReadError> {
        let short = self.task(task)?.and_then(|task| task.short_id);
        Ok(called(short.as_ref(), task))
    }

    /// A task's open subtasks, however deep, the deepest first, so each can finish before its
    /// parent.
    ///
    /// # Errors
    ///
    /// [`TaskReadError`] when a row doesn't read as the protocol's, or `SQLite` fails.
    pub(crate) fn open_subtasks_under(self, task: &TaskId) -> Result<Vec<TaskId>, TaskReadError> {
        let rows: Vec<TaskRow> = rows(
            self.0,
            "WITH RECURSIVE work_down (id, depth) AS (
               SELECT id, 1 FROM tasks WHERE parent_task_id = ?
               UNION ALL
               SELECT t.id, work_down.depth + 1 FROM tasks t
                 JOIN work_down ON t.parent_task_id = work_down.id
             )
             SELECT d.id FROM work_down d JOIN tasks t ON t.id = d.id WHERE t.state = 'open'
             ORDER BY d.depth DESC, t.created_event_id",
            [task.as_str()],
        )?;
        Ok(rows.into_iter().map(|r| r.id).collect())
    }

    /// Whether any agent is on `task`.
    ///
    /// # Errors
    ///
    /// `SQLite`'s.
    pub(crate) fn anyone_on(self, task: &TaskId) -> rusqlite::Result<bool> {
        self.0.query_row(
            "SELECT EXISTS (SELECT 1 FROM assignments WHERE task_id = ? AND state = 'active')",
            [task.as_str()],
            |row| row.get(0),
        )
    }

    /// Whether the last to come off `task` did so because an agent ended, closed or failed to
    /// start.
    ///
    /// # Errors
    ///
    /// `SQLite`'s.
    pub(crate) fn left_by_an_end(self, task: &TaskId) -> rusqlite::Result<bool> {
        self.0.query_row(
            "SELECT EXISTS (SELECT 1 FROM assignments
               WHERE task_id = ?1 AND end_reason = 'agent_closed' AND updated_event_id =
                 (SELECT max(updated_event_id) FROM assignments WHERE task_id = ?1))",
            [task.as_str()],
            |row| row.get(0),
        )
    }

    /// Agent `agent`'s active assignments, oldest first: the presets it holds.
    ///
    /// # Errors
    ///
    /// [`TaskReadError`] when a row doesn't read as the protocol's, or `SQLite` fails.
    pub(crate) fn active_assignments_of(
        self,
        agent: &AgentId,
    ) -> Result<Vec<Assignment>, TaskReadError> {
        rows(
            self.0,
            &format!(
                "{ASSIGNMENT} WHERE agent_session_id = ? AND state = 'active'
                 ORDER BY created_event_id"
            ),
            [agent.as_str()],
        )
    }

    /// The agent `task` goes back to when it is given back: the one its finish took off it, the
    /// first given it where there were several; or, with none, the last to complete its part, or
    /// else to come off it. `None` when no agent was ever on it.
    ///
    /// # Errors
    ///
    /// [`TaskReadError`] when a row doesn't read as the protocol's, or `SQLite` fails.
    pub(crate) fn last_on(self, task: &TaskId) -> Result<Option<AgentId>, TaskReadError> {
        let rows: Vec<AgentRow> = rows(self.0, LAST_ON, [task.as_str()])?;
        Ok(rows.into_iter().next().map(|r| r.agent))
    }

    /// The preset `agent` last held on `task`, if it held one.
    ///
    /// # Errors
    ///
    /// [`TaskReadError`] when a row doesn't read as the protocol's, or `SQLite` fails.
    pub(crate) fn last_preset(
        self,
        task: &TaskId,
        agent: &AgentId,
    ) -> Result<Option<Preset>, TaskReadError> {
        let held: Vec<Assignment> = rows(
            self.0,
            &format!(
                "{ASSIGNMENT} WHERE task_id = ? AND agent_session_id = ?
                 ORDER BY created_event_id DESC LIMIT 1"
            ),
            [task.as_str(), agent.as_str()],
        )?;
        Ok(held.into_iter().next().and_then(|a| a.preset))
    }

    /// The project `task` is in, if there is such a task and it is in one.
    ///
    /// # Errors
    ///
    /// `SQLite`'s.
    pub(crate) fn project(self, task: &TaskId) -> rusqlite::Result<Option<String>> {
        self.0
            .query_row(
                "SELECT project FROM tasks WHERE id = ?",
                [task.as_str()],
                |row| row.get(0),
            )
            .optional()
            .map(Option::flatten)
    }
}

/// Task `task` in full, every statement on `db`, which reads them in one snapshot when it is a
/// transaction.
fn detail(db: &Gated<'_>, task: &TaskId) -> Result<Option<TaskDetail>, TaskReadError> {
    let id = task.as_str();
    let task_row = "SELECT id, short_prefix || '-' || short_number AS shortId, title, state,
        nullif(created_by, 'human') AS createdBy, finished_by AS finishedBy,
        parent_task_id AS parentTaskId, brief, note, project, put_off AS putOff,
        (SELECT p.short_prefix || '-' || p.short_number FROM tasks p
          WHERE p.id = tasks.parent_task_id) AS parentShortId
        FROM tasks WHERE id = ?";
    let Some(row) = rows::<DetailRow>(db, task_row, [id])?.into_iter().next() else {
        return Ok(None);
    };
    Ok(Some(TaskDetail {
        id: row.task.id,
        short_id: row.task.short_id,
        title: row.task.title,
        state: row.task.state,
        created_by: row.task.created_by,
        parent_task_id: row.task.parent_task_id,
        parent_short_id: row.parent_short_id,
        brief: row.brief,
        note: row.note,
        finished_by: row.finished_by.as_deref().map(finisher).transpose()?,
        assignments: rows(
            db,
            &format!("{ASSIGNMENT} WHERE task_id = ? ORDER BY created_event_id"),
            [id],
        )?,
        subtasks: rows(
            db,
            &format!("{TASK} WHERE parent_task_id = ? ORDER BY created_event_id"),
            [id],
        )?,
        notes: rows(
            db,
            &format!("{NOTE} WHERE n.task_id = ? ORDER BY n.event_id"),
            [id],
        )?,
        project: row.project,
        waits_on: rows(
            db,
            "SELECT t.id, t.short_prefix || '-' || t.short_number AS shortId, t.title, t.state,
               nullif(t.created_by, 'human') AS createdBy, t.parent_task_id AS parentTaskId
             FROM task_waits w JOIN tasks t ON t.id = w.waits_on WHERE w.task_id = ?
             ORDER BY w.place",
            [id],
        )?,
        put_off: row.put_off,
        folder: None,
        links: links(db, id)?,
    }))
}

/// Who a task's `finished_by` names: an agent, or the human as `human`.
fn finisher(by: &str) -> serde_json::Result<Finisher> {
    let agent = (by != "human").then(|| Value::String(by.to_owned()));
    Ok(Finisher {
        agent_id: agent.map(serde_json::from_value).transpose()?,
    })
}

/// The links on the task `id`, as [`LAST_CHANGED_FIRST`] has them.
fn links(db: &Gated<'_>, id: &str) -> Result<Vec<Link>, TaskReadError> {
    let read: Vec<String> = db.query_map(
        &format!("SELECT {LINK} FROM task_links WHERE task_id = ? ORDER BY {LAST_CHANGED_FIRST}"),
        [id],
        |row| row.get(0),
    )?;
    let links = read.iter().map(|link| serde_json::from_str(link));
    Ok(links.collect::<Result<_, _>>()?)
}

/// A column that holds a boolean as 0 or 1.
const BOOLEAN_COLUMNS: [&str; 1] = ["putOff"];

/// The columns a row leaves out where they are null, as the protocol does.
const OMITTED_NULL: [&str; 2] = ["shortId", "parentShortId"];

/// Each row `sql` reads, as the type its columns name; a column of `BOOLEAN_COLUMNS` is a boolean.
fn rows<T: DeserializeOwned>(
    db: &Gated<'_>,
    sql: &str,
    params: impl rusqlite::Params,
) -> Result<Vec<T>, TaskReadError> {
    let objects = db.query_map(sql, params, |row| {
        let statement = row.as_ref();
        let mut object = Map::new();
        for i in 0..statement.column_count() {
            let name = statement.column_name(i)?;
            let value = match row.get_ref(i)? {
                rusqlite::types::ValueRef::Integer(n) if BOOLEAN_COLUMNS.contains(&name) => {
                    (n == 1).into()
                }
                rusqlite::types::ValueRef::Integer(n) => n.into(),
                rusqlite::types::ValueRef::Text(t) => {
                    String::from_utf8_lossy(t).into_owned().into()
                }
                rusqlite::types::ValueRef::Real(r) => r.into(),
                rusqlite::types::ValueRef::Null | rusqlite::types::ValueRef::Blob(_) => Value::Null,
            };
            if !(value.is_null() && OMITTED_NULL.contains(&name)) {
                object.insert(name.to_owned(), value);
            }
        }
        Ok(Value::Object(object))
    })?;
    Ok(objects
        .into_iter()
        .map(serde_json::from_value)
        .collect::<Result<_, _>>()?)
}

fn active_of(a: Assignment) -> ActiveAssignment {
    ActiveAssignment {
        id: a.id,
        agent_id: a.agent_id,
        preset: a.preset,
    }
}

#[cfg(test)]
pub(crate) mod tests;
