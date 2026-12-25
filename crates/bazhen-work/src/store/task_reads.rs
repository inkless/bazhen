//! What the task verbs read of tasks and assignments to decide and to tell, as the TypeScript store
//! read them: a task as its checks see it, a task in full, the line an assignment was granted
//! under, what is active under one, what stands above a task, its open subtasks, and the subtasks
//! whose owner no longer holds them.
//!
//! The recursive walks end because a parent id only ever names a row that exists when its child
//! is written, and never changes after: no chain of parents can loop.

use bazhen_core::roles::RoleBook;
use bazhen_core::task::{ActiveAssignment, TaskView};
use bazhen_protocol::ids::{AgentId, AssignmentId, TaskId};
use bazhen_protocol::names::Role;
use bazhen_protocol::short_ids::{ShortId, called};
use bazhen_protocol::tasks::{Assignment, Task, TaskDetail, TaskNote, TaskState};
use serde::Deserialize;

use bazhen_store::Gated;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

/// What the work layer reads of its own rows, through the gate.
#[derive(Debug, Clone, Copy)]
pub(crate) struct TaskReads<'a, 'c>(pub(crate) &'a Gated<'c>);

/// An open subtask whose agent owner no longer holds what made it the owner: the assignment it
/// was delegated under ended, or, delegated as the parent's owner, the parent is no longer its.
const STRANDED: &str = "t.state = 'open' AND t.owner_agent_id IS NOT NULL
  AND t.parent_task_id IS NOT NULL
  AND (
    (t.delegated_from IS NOT NULL
      AND (SELECT state FROM assignments WHERE id = t.delegated_from) = 'ended')
    OR (t.delegated_from IS NULL AND t.owner_agent_id IS NOT
      (SELECT owner_agent_id FROM tasks WHERE id = t.parent_task_id))
  )";

const ASSIGNMENT: &str = "SELECT id, task_id AS taskId, agent_session_id AS agentId, role,
    parent_assignment_id AS parentAssignmentId, state, end_reason AS endReason FROM assignments";

const TASK: &str = "SELECT id, short_prefix || '-' || short_number AS shortId, title, state, owner_agent_id AS ownerAgentId,
    parent_task_id AS parentTaskId FROM tasks";

const NOTE: &str = "SELECT n.event_id AS eventId, n.task_id AS taskId,
    n.agent_session_id AS agentId, n.author_role AS role, n.text, n.handoff, n.at
    FROM task_notes n";

/// The agent that was last on the task it is bound to, as [`TaskReads::last_on`] picks it. The
/// finish is the last change to its task and to each assignment it ended.
pub(crate) const LAST_ON: &str = "SELECT a.agent_session_id AS agent,
      CASE WHEN a.end_reason = 'task_finished' AND a.updated_event_id = t.updated_event_id THEN 0
           WHEN a.end_reason = 'completed' THEN 1
           ELSE 2 END AS standing,
      EXISTS (SELECT 1 FROM assignments g WHERE g.id = a.parent_assignment_id
                AND g.task_id = a.task_id) AS givenOnIt
    FROM assignments a JOIN tasks t ON t.id = a.task_id WHERE t.id = ?
    ORDER BY standing, CASE standing WHEN 0 THEN givenOnIt END,
      CASE standing WHEN 0 THEN a.created_event_id ELSE a.updated_event_id END DESC
    LIMIT 1";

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

/// A subtask whose owner no longer holds it, with the owner it moves up to: its parent's, and
/// what made that one the parent's owner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Stranded {
    pub(crate) task_id: TaskId,
    pub(crate) owner_agent_id: Option<AgentId>,
    pub(crate) delegated_from: Option<AssignmentId>,
}

/// A stranded row as stored, its parent's `delegated_from` not yet read as an assignment's id.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct StrandedRow {
    task_id: TaskId,
    owner_agent_id: Option<AgentId>,
    delegated_from: Option<String>,
}

#[derive(Deserialize)]
struct AgentRow {
    agent: AgentId,
}

/// An agent on a task: its role, or none for the task's owner.
#[derive(Deserialize)]
struct StandingRow {
    agent: AgentId,
    role: Option<Role>,
}

#[derive(Deserialize)]
struct TaskRow {
    id: TaskId,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ViewRow {
    state: TaskState,
    owner_agent_id: Option<AgentId>,
    stranded: Option<i64>,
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
        let sql = format!(
            "SELECT t.state, t.owner_agent_id AS ownerAgentId, ({STRANDED}) AS stranded
             FROM tasks t WHERE t.id = ?"
        );
        let Some(row) = rows::<ViewRow>(self.0, &sql, [task.as_str()])?
            .into_iter()
            .next()
        else {
            return Ok(None);
        };
        let open_subtasks: Vec<TaskRow> = rows(
            self.0,
            "SELECT id FROM tasks WHERE parent_task_id = ? AND state = 'open'
             ORDER BY created_event_id",
            [task.as_str()],
        )?;
        let active: Vec<Assignment> = rows(
            self.0,
            &format!(
                "{ASSIGNMENT} WHERE task_id = ? AND state = 'active' ORDER BY created_event_id"
            ),
            [task.as_str()],
        )?;
        Ok(Some(TaskView {
            state: row.state,
            owner_agent_id: row.owner_agent_id,
            owner_holds: row.stranded != Some(1),
            active: active.into_iter().map(active_of).collect(),
            open_subtasks: open_subtasks.into_iter().map(|t| t.id).collect(),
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
    /// from who made the task, since the task's owner moves when a subtask moves up, and falls to
    /// no one when it reaches the human.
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

    /// The latest handoff note on the task written since it was last granted, which the brief of
    /// the next grant carries. One written before that grant was for that assignee, and is not
    /// handed on to every later one.
    ///
    /// # Errors
    ///
    /// [`TaskReadError`] when a row doesn't read as the protocol's, or `SQLite` fails.
    pub(crate) fn pending_handoff(self, task: &TaskId) -> Result<Option<TaskNote>, TaskReadError> {
        let notes: Vec<TaskNote> = rows(
            self.0,
            &format!(
                "{NOTE} WHERE n.task_id = ?1 AND n.handoff = 1 AND n.event_id > coalesce(
                   (SELECT max(created_event_id) FROM assignments WHERE task_id = ?1), 0)
                 ORDER BY n.event_id DESC LIMIT 1"
            ),
            [task.as_str()],
        )?;
        Ok(notes.into_iter().next())
    }

    /// The open subtasks whose owner no longer holds them, oldest first, each with the owner it
    /// moves up to.
    ///
    /// # Errors
    ///
    /// [`TaskReadError`] when a row doesn't read as the protocol's, or `SQLite` fails.
    pub(crate) fn stranded(self) -> Result<Vec<Stranded>, TaskReadError> {
        let stranded: Vec<StrandedRow> = rows(
            self.0,
            &format!(
                "SELECT t.id AS taskId, p.owner_agent_id AS ownerAgentId,
                        p.delegated_from AS delegatedFrom
                 FROM tasks t JOIN tasks p ON p.id = t.parent_task_id WHERE {STRANDED}
                 ORDER BY t.created_event_id"
            ),
            (),
        )?;
        // A `delegated_from` that names no assignment moves up as none, as `isId("asgn", ..)`
        // keeps it, rather than leaving every subtask stranded behind one row.
        Ok(stranded
            .into_iter()
            .map(|row| Stranded {
                task_id: row.task_id,
                owner_agent_id: row.owner_agent_id,
                delegated_from: row.delegated_from.as_deref().and_then(AssignmentId::parse),
            })
            .collect())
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

    /// How many tasks are open, which bounds how many levels a subtask can move up.
    ///
    /// # Errors
    ///
    /// When `SQLite` fails.
    pub(crate) fn open_task_count(self) -> rusqlite::Result<u64> {
        let count: i64 = self.0.query_row(
            "SELECT count(*) FROM tasks WHERE state = 'open'",
            [],
            |row| row.get(0),
        )?;
        Ok(u64::try_from(count).unwrap_or(0))
    }

    /// The agents with standing on a task or any task above it: each one's owner,
    /// and whoever holds a role on it that grants anything. Delegating to one of them would hand work back up.
    ///
    /// # Errors
    ///
    /// [`TaskReadError`] when a row doesn't read as the protocol's, or `SQLite` fails.
    pub(crate) fn above_on_tree(
        self,
        task: &TaskId,
        book: &RoleBook,
    ) -> Result<Vec<AgentId>, TaskReadError> {
        let rows: Vec<StandingRow> = rows(
            self.0,
            "WITH RECURSIVE work_up (id, parent) AS (
               SELECT id, parent_task_id FROM tasks WHERE id = ?
               UNION ALL
               SELECT t.id, t.parent_task_id FROM tasks t JOIN work_up ON t.id = work_up.parent
             )
             SELECT owner_agent_id AS agent, NULL AS role FROM tasks WHERE id IN (SELECT id FROM work_up)
               AND owner_agent_id IS NOT NULL
             UNION
             SELECT agent_session_id, role FROM assignments
               WHERE task_id IN (SELECT id FROM work_up) AND state = 'active'",
            [task.as_str()],
        )?;
        let stands = |r: &StandingRow| {
            r.role
                .as_ref()
                .is_none_or(|role| !book.rules(role).grants.is_empty())
        };
        Ok(rows.into_iter().filter(stands).map(|r| r.agent).collect())
    }

    /// The agents assignment `assignment` was granted under, nearest first, up through every
    /// task.
    ///
    /// # Errors
    ///
    /// [`TaskReadError`] when a row doesn't read as the protocol's, or `SQLite` fails.
    pub(crate) fn granters(self, assignment: &AssignmentId) -> Result<Vec<AgentId>, TaskReadError> {
        let rows: Vec<AgentRow> = rows(
            self.0,
            "WITH RECURSIVE work_up (id, parent, agent, depth) AS (
               SELECT id, parent_assignment_id, agent_session_id, 0 FROM assignments WHERE id = ?
               UNION ALL
               SELECT a.id, a.parent_assignment_id, a.agent_session_id, work_up.depth + 1
                 FROM assignments a JOIN work_up ON a.id = work_up.parent
             )
             SELECT agent FROM work_up WHERE depth > 0 ORDER BY depth",
            [assignment.as_str()],
        )?;
        Ok(rows.into_iter().map(|r| r.agent).collect())
    }

    /// The agents that ever gave `agent` work, over or not: each that held the assignment one of
    /// its own was granted under, or else owned or made the task.
    ///
    /// # Errors
    ///
    /// [`TaskReadError`] when a row doesn't read as the protocol's, or `SQLite` fails.
    pub(crate) fn gave_work_to(self, agent: &AgentId) -> Result<Vec<AgentId>, TaskReadError> {
        let rows: Vec<AgentRow> = rows(
            self.0,
            "SELECT p.agent_session_id AS agent FROM assignments a
               JOIN assignments p ON p.id = a.parent_assignment_id WHERE a.agent_session_id = ?1
             UNION
             SELECT t.owner_agent_id FROM assignments a JOIN tasks t ON t.id = a.task_id
               WHERE a.agent_session_id = ?1 AND a.parent_assignment_id IS NULL
                 AND t.owner_agent_id IS NOT NULL
             UNION
             SELECT t.created_by FROM assignments a JOIN tasks t ON t.id = a.task_id
               WHERE a.agent_session_id = ?1 AND a.parent_assignment_id IS NULL
                 AND t.created_by <> 'human'",
            [agent.as_str()],
        )?;
        Ok(rows.into_iter().map(|r| r.agent).collect())
    }

    /// The active assignments granted under any of `assignments`, however deep, oldest first.
    ///
    /// # Errors
    ///
    /// [`TaskReadError`] when a row doesn't read as the protocol's, or `SQLite` fails.
    pub(crate) fn active_under(
        self,
        assignments: &[AssignmentId],
    ) -> Result<Vec<Assignment>, TaskReadError> {
        if assignments.is_empty() {
            return Ok(Vec::new());
        }
        let marks = vec!["?"; assignments.len()].join(", ");
        rows(
            self.0,
            &format!(
                "WITH RECURSIVE work_under (id) AS (
                   SELECT id FROM assignments WHERE parent_assignment_id IN ({marks})
                   UNION
                   SELECT a.id FROM assignments a
                     JOIN work_under ON a.parent_assignment_id = work_under.id
                 )
                 {ASSIGNMENT} WHERE state = 'active' AND id IN (SELECT id FROM work_under)
                 ORDER BY created_event_id"
            ),
            rusqlite::params_from_iter(assignments.iter().map(AssignmentId::as_str)),
        )
    }

    /// The assignments `event` ended as granted under one it ended, oldest first: those whose line
    /// it ended.
    ///
    /// # Errors
    ///
    /// [`TaskReadError`] when a row doesn't read as the protocol's, or `SQLite` fails.
    pub(crate) fn ended_under(self, event: u64) -> Result<Vec<Assignment>, TaskReadError> {
        rows(
            self.0,
            &format!(
                "{ASSIGNMENT} WHERE updated_event_id = ? AND end_reason = 'parent_ended'
                 ORDER BY created_event_id"
            ),
            [i64::try_from(event).unwrap_or(i64::MAX)],
        )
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

    /// Agent `agent`'s active assignments, oldest first: the roles it holds, which a role's limit
    /// counts.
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

    /// The agent the finished task `task` goes back to: the one its finish took off it, one given
    /// the task from outside it before one given it on it, then the latest given it; or, with
    /// none, the last to complete its part, or else to come off it. `None` when no agent was ever
    /// on it.
    ///
    /// # Errors
    ///
    /// [`TaskReadError`] when a row doesn't read as the protocol's, or `SQLite` fails.
    pub(crate) fn last_on(self, task: &TaskId) -> Result<Option<AgentId>, TaskReadError> {
        let rows: Vec<AgentRow> = rows(self.0, LAST_ON, [task.as_str()])?;
        Ok(rows.into_iter().next().map(|r| r.agent))
    }

    /// The role `agent` last held on `task`, if it held one.
    ///
    /// # Errors
    ///
    /// [`TaskReadError`] when a row doesn't read as the protocol's, or `SQLite` fails.
    pub(crate) fn last_role(
        self,
        task: &TaskId,
        agent: &AgentId,
    ) -> Result<Option<Role>, TaskReadError> {
        let held: Vec<Assignment> = rows(
            self.0,
            &format!(
                "{ASSIGNMENT} WHERE task_id = ? AND agent_session_id = ?
                 ORDER BY created_event_id DESC LIMIT 1"
            ),
            [task.as_str(), agent.as_str()],
        )?;
        Ok(held.into_iter().next().map(|a| a.role))
    }

    /// Whether agent `agent` has held `role` on any task, now or before: one that has is sent
    /// the role's prompt only the first time.
    ///
    /// # Errors
    ///
    /// `SQLite`'s.
    pub(crate) fn has_held(self, agent: &AgentId, role: &Role) -> rusqlite::Result<bool> {
        self.0.query_row(
            "SELECT EXISTS (SELECT 1 FROM assignments WHERE agent_session_id = ? AND role = ?)",
            [agent.as_str(), role.as_str()],
            |row| row.get(0),
        )
    }
}

/// Task `task` in full, every statement on `db`, which reads them in one snapshot when it is a
/// transaction.
fn detail(db: &Gated<'_>, task: &TaskId) -> Result<Option<TaskDetail>, TaskReadError> {
    let id = task.as_str();
    let task_row = "SELECT id, short_prefix || '-' || short_number AS shortId, title, state, owner_agent_id AS ownerAgentId,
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
        owner_agent_id: row.task.owner_agent_id,
        parent_task_id: row.task.parent_task_id,
        parent_short_id: row.parent_short_id,
        brief: row.brief,
        note: row.note,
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
               t.owner_agent_id AS ownerAgentId, t.parent_task_id AS parentTaskId
             FROM task_waits w JOIN tasks t ON t.id = w.waits_on WHERE w.task_id = ?
             ORDER BY w.place",
            [id],
        )?,
        put_off: row.put_off,
    }))
}

/// A column that holds a boolean as 0 or 1.
const BOOLEAN_COLUMNS: [&str; 2] = ["handoff", "putOff"];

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
        role: a.role,
        parent_assignment_id: a.parent_assignment_id,
    }
}

#[cfg(test)]
pub(crate) mod tests;
