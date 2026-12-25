//! The task and assignment events after `task.created`, as the TypeScript store projected them: a
//! task finished, opened again, moved up to another owner, noted, set or linked, and an assignment
//! granted or ended. Ending one ends every assignment granted under it, however deep. Each is checked
//! against the work layer's rows, appended as the layer's event, then projected on those rows under its
//! id, all in the write's transaction.

use bazhen_core::task;
use bazhen_daemon::layer::LayerTx;
use bazhen_protocol::ids::{AgentId, Id, TaskId};
use bazhen_protocol::names::Role;
use bazhen_protocol::task_events::{
    AssignmentEnded, AssignmentGranted, LinkRemoved, OpenedAgain, TaskFinished, TaskNoted,
    TaskOwnerChanged, WaitsSet,
};
use bazhen_protocol::tasks::{AssignmentEndReason, AssignmentState, Link, TaskState};
use bazhen_store::{AppendError, Gated, LayerEvent, Recorded};
use rusqlite::OptionalExtension;
use rusqlite::types::Value;
use serde::Serialize;

use super::projects::labelled;
use super::tasks::agent_project;

/// A change to a task after its creation.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum TaskChange {
    Finished(TaskFinished),
    Reopened(OpenedAgain),
    OwnerChanged(TaskOwnerChanged),
    Noted(TaskNoted),
    Set(WaitsSet),
    Linked(Link),
    Unlinked(LinkRemoved),
}

/// A change to an assignment.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum AssignmentChange {
    Granted(AssignmentGranted),
    Ended(AssignmentEnded),
}

impl TaskChange {
    pub(crate) const fn name(&self) -> &'static str {
        match self {
            Self::Finished(_) => "task.finished",
            Self::Reopened(_) => "task.reopened",
            Self::OwnerChanged(_) => "task.owner_changed",
            Self::Noted(_) => "task.noted",
            Self::Set(_) => "task.set",
            Self::Linked(_) => "task.linked",
            Self::Unlinked(_) => "task.unlinked",
        }
    }

    fn payload(&self) -> Result<serde_json::Map<String, serde_json::Value>, AppendError> {
        match self {
            Self::Finished(p) => fields(p),
            Self::Reopened(p) => fields(p),
            Self::OwnerChanged(p) => fields(p),
            Self::Noted(p) => fields(p),
            Self::Set(p) => fields(p),
            Self::Linked(p) => fields(p),
            Self::Unlinked(p) => fields(p),
        }
    }
}

impl AssignmentChange {
    pub(crate) const fn name(&self) -> &'static str {
        match self {
            Self::Granted(_) => "assignment.granted",
            Self::Ended(_) => "assignment.ended",
        }
    }

    fn payload(&self) -> Result<serde_json::Map<String, serde_json::Value>, AppendError> {
        match self {
            Self::Granted(p) => fields(p),
            Self::Ended(p) => fields(p),
        }
    }
}

/// A payload's fields, as the event stream carries them.
pub(crate) fn fields(
    payload: &impl Serialize,
) -> Result<serde_json::Map<String, serde_json::Value>, AppendError> {
    match serde_json::to_value(payload)? {
        serde_json::Value::Object(fields) => Ok(fields),
        _ => Err(AppendError::Refused {
            event: "layer",
            reason: "a payload that isn't an object".to_owned(),
        }),
    }
}

/// An event's id as a column holds it.
pub(crate) fn int(id: u64) -> Result<i64, AppendError> {
    i64::try_from(id).map_err(|_| AppendError::Refused {
        event: "layer",
        reason: format!("event {id} is past what a column holds"),
    })
}

fn text(value: impl Into<String>) -> Value {
    Value::Text(value.into())
}

fn optional(value: Option<&str>) -> Value {
    value.map_or(Value::Null, text)
}

/// A row's `state`, or `None` when there is no such row.
fn state_of(gated: &Gated<'_>, table: &'static str, id: &str) -> rusqlite::Result<Option<String>> {
    gated
        .query_row(
            &format!("SELECT state FROM {table} WHERE id = ?"),
            [id],
            |row| row.get(0),
        )
        .optional()
}

/// Sets `columns` on the row `id` of `table`, as changed by `event`.
fn update(
    gated: &Gated<'_>,
    event: u64,
    table: &str,
    id: &str,
    columns: &[(&'static str, Value)],
) -> Result<(), AppendError> {
    let mut set: Vec<String> = columns.iter().map(|(c, _)| format!("{c} = ?")).collect();
    set.push("updated_event_id = ?".to_owned());
    let mut values: Vec<Value> = columns.iter().map(|(_, v)| v.clone()).collect();
    values.push(Value::Integer(int(event)?));
    values.push(text(id));
    gated.execute(
        &format!("UPDATE {table} SET {} WHERE id = ?", set.join(", ")),
        rusqlite::params_from_iter(values),
    )?;
    Ok(())
}

/// Ends, for `reason`, each active assignment whose `column` is `id`, as changed by `event`.
pub(crate) fn end_assignments(
    gated: &Gated<'_>,
    event: u64,
    column: &'static str,
    id: &str,
    reason: &str,
) -> Result<(), AppendError> {
    gated.execute(
        &format!(
            "UPDATE assignments SET state = 'ended', end_reason = ?, updated_event_id = ?
             WHERE {column} = ? AND state = 'active'"
        ),
        (reason, int(event)?, id),
    )?;
    Ok(())
}

/// The project `task` is in once `agent` is given it: its own, else its parent's, else the agent's,
/// either if it is a project still.
pub(crate) fn project_given(
    gated: &Gated<'_>,
    task: &TaskId,
    agent: &AgentId,
) -> rusqlite::Result<Option<String>> {
    let (own, parents): (Option<String>, Option<String>) = gated.query_row(
        "SELECT t.project, (SELECT p.project FROM tasks p WHERE p.id = t.parent_task_id)
         FROM tasks t WHERE t.id = ?",
        [task.as_str()],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    if own.is_some() {
        return Ok(own);
    }
    match labelled(gated, parents)? {
        Some(project) => Ok(Some(project)),
        None => agent_project(gated, agent.as_str()),
    }
}

/// Has the task `granted` gives out no longer put off, and in a project if it was in none
/// ([`project_given`]). The subtasks under it in none, however deep, are then in it too.
/// None of them counts as changed by it, so the last change to a finished one stays its finish.
fn take_up(tx: &LayerTx<'_>, granted: &AssignmentGranted) -> Result<(), AppendError> {
    let task = granted.task_id.as_str();
    tx.execute(
        "UPDATE tasks SET put_off = 0, project = ?
         WHERE id = ? AND (put_off = 1 OR project IS NULL)",
        (
            project_given(tx, &granted.task_id, &granted.agent_id)?,
            task,
        ),
    )?;
    tx.execute(
        "WITH RECURSIVE work_under (id) AS (
           SELECT id FROM tasks WHERE parent_task_id = ?1 AND project IS NULL
           UNION
           SELECT t.id FROM tasks t JOIN work_under ON t.parent_task_id = work_under.id
             WHERE t.project IS NULL
         )
         UPDATE tasks SET project = (SELECT project FROM tasks WHERE id = ?1)
         WHERE id IN (SELECT id FROM work_under)",
        [task],
    )?;
    Ok(())
}

/// Ends each active assignment granted, however deep, under one `event` ended.
pub(crate) fn end_descendants(gated: &Gated<'_>, event: u64) -> Result<(), AppendError> {
    let event = int(event)?;
    gated.execute(
        "WITH RECURSIVE work_under (id) AS (
           SELECT a.id FROM assignments a JOIN assignments p ON a.parent_assignment_id = p.id
             WHERE p.updated_event_id = ? AND p.state = 'ended'
           UNION
           SELECT a.id FROM assignments a JOIN work_under ON a.parent_assignment_id = work_under.id
         )
         UPDATE assignments SET state = 'ended', end_reason = 'parent_ended', updated_event_id = ?
         WHERE state = 'active' AND id IN (SELECT id FROM work_under)",
        (event, event),
    )?;
    Ok(())
}

/// Records `change` to the task `id`, any note it carries being `author`'s; answers the event's id.
///
/// # Errors
///
/// [`AppendError::Refused`] for a task that isn't there, or a finish or an opening again its state
/// can't take, with nothing recorded.
pub(crate) fn change_task(
    tx: &LayerTx<'_>,
    id: &str,
    author: Option<&AgentId>,
    change: &TaskChange,
) -> Result<u64, AppendError> {
    let refuse = |reason: String| AppendError::Refused {
        event: change.name(),
        reason,
    };
    let state = state_of(tx, "tasks", id)?.ok_or_else(|| refuse(format!("no task {id}")))?;
    let was: TaskState = serde_json::from_value(serde_json::Value::String(state))?;
    let to = match change {
        TaskChange::Finished(p) => task::next(was, p.outcome),
        TaskChange::Reopened(_) => task::reopen(was),
        TaskChange::OwnerChanged(_)
        | TaskChange::Noted(_)
        | TaskChange::Set(_)
        | TaskChange::Linked(_)
        | TaskChange::Unlinked(_) => Ok(was),
    }
    .map_err(|e| refuse(e.to_string()))?;
    let recorded = tx.append(&LayerEvent {
        kind: change.name(),
        entity_id: id.to_owned(),
        payload: change.payload()?,
    })?;
    let event = recorded.id;
    match change {
        TaskChange::Reopened(p) => {
            update(
                tx,
                event,
                "tasks",
                id,
                &[
                    ("state", text(to.as_str())),
                    ("note", Value::Null),
                    ("finished_at", Value::Null),
                    (
                        "owner_agent_id",
                        optional(p.owner_agent_id.as_ref().map(Id::as_str)),
                    ),
                    (
                        "delegated_from",
                        optional(p.delegated_from.as_ref().map(Id::as_str)),
                    ),
                ],
            )?;
            if let Some(note) = &p.note {
                add_note(tx, &recorded, id, author, (None, note))?;
            }
        }
        TaskChange::OwnerChanged(p) => update(
            tx,
            event,
            "tasks",
            id,
            &[
                (
                    "owner_agent_id",
                    optional(p.owner_agent_id.as_ref().map(Id::as_str)),
                ),
                (
                    "delegated_from",
                    optional(p.delegated_from.as_ref().map(Id::as_str)),
                ),
            ],
        )?,
        TaskChange::Finished(p) => finish(tx, &recorded, id, to, p)?,
        TaskChange::Noted(p) => {
            add_note(tx, &recorded, id, author, (p.role.as_ref(), &p.text))?;
            if let Some(author) = author {
                tx.note_agent(recorded.id, author, id, &p.text)?;
            }
        }
        TaskChange::Set(p) => set_waits(tx, event, id, p)?,
        TaskChange::Linked(p) => set_link(tx, event, id, p)?,
        TaskChange::Unlinked(p) => {
            tx.execute("DELETE FROM task_links WHERE id = ?", [p.id.as_str()])?;
        }
    }
    Ok(event)
}

/// Keeps on the task `id` what it waits for, in place of what it did, and whether it is put off.
fn set_waits(tx: &LayerTx<'_>, event: u64, id: &str, set: &WaitsSet) -> Result<(), AppendError> {
    update(
        tx,
        event,
        "tasks",
        id,
        &[("put_off", Value::Integer(i64::from(set.put_off)))],
    )?;
    tx.execute("DELETE FROM task_waits WHERE task_id = ?", [id])?;
    for (place, on) in (0_i64..).zip(&set.waits_on) {
        tx.execute(
            "INSERT INTO task_waits (task_id, place, waits_on) VALUES (?, ?, ?)",
            (id, place, on.as_str()),
        )?;
    }
    Ok(())
}

/// Finishes the task `id` as `to`, and ends every assignment of it with all granted under each.
fn finish(
    gated: &Gated<'_>,
    recorded: &Recorded,
    id: &str,
    to: TaskState,
    finished: &TaskFinished,
) -> Result<(), AppendError> {
    let event = recorded.id;
    update(
        gated,
        event,
        "tasks",
        id,
        &[
            ("state", text(to.as_str())),
            ("note", optional(finished.note.as_deref())),
            ("finished_at", text(recorded.ts.as_str())),
            ("put_off", Value::Integer(0)),
        ],
    )?;
    let why = AssignmentEndReason::TaskFinished.as_str();
    end_assignments(gated, event, "task_id", id, why)?;
    end_descendants(gated, event)
}

/// Keeps `link` on the task `id`, in place of what it said before.
fn set_link(gated: &Gated<'_>, event: u64, id: &str, link: &Link) -> Result<(), AppendError> {
    gated.execute(
        "INSERT INTO task_links (id, task_id, address, name, labels,
           created_event_id, updated_event_id, not_read_since)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6, ?7)
         ON CONFLICT (id) DO UPDATE SET name = excluded.name, labels = excluded.labels,
           updated_event_id = excluded.updated_event_id,
           not_read_since = excluded.not_read_since,
           read_ms = CASE WHEN excluded.not_read_since IS NULL THEN NULL ELSE read_ms END",
        (
            link.id.as_str(),
            id,
            &link.address,
            link.name.as_deref(),
            serde_json::to_string(&link.labels)?,
            int(event)?,
            link.not_read_since.as_deref(),
        ),
    )?;
    Ok(())
}

/// Keeps a note on the task `id` as `recorded` brought it: its author, the role they wrote it in,
/// and its text.
fn add_note(
    gated: &Gated<'_>,
    recorded: &Recorded,
    id: &str,
    author: Option<&AgentId>,
    (role, text): (Option<&Role>, &str),
) -> Result<(), AppendError> {
    gated.execute(
        "INSERT INTO task_notes (event_id, task_id, agent_session_id, author_role, text,
           at)
         VALUES (?, ?, ?, ?, ?, ?)",
        (
            int(recorded.id)?,
            id,
            author.map(Id::as_str),
            role.map(Role::as_str),
            text,
            &recorded.ts,
        ),
    )?;
    Ok(())
}

/// Records `change` to the assignment `id`; answers the event's id. A task given to an agent is no
/// longer put off, and one in no project is from then on in its parent's, else in the agent's.
///
/// # Errors
///
/// [`AppendError::Refused`] for an end of an assignment that isn't there or whose state can't
/// take it, with nothing recorded.
pub(crate) fn change_assignment(
    tx: &LayerTx<'_>,
    id: &str,
    change: &AssignmentChange,
) -> Result<u64, AppendError> {
    let refuse = |reason: String| AppendError::Refused {
        event: change.name(),
        reason,
    };
    let ended = match change {
        AssignmentChange::Granted(_) => None,
        AssignmentChange::Ended(p) => {
            let state = state_of(tx, "assignments", id)?
                .ok_or_else(|| refuse(format!("no assignment {id}")))?;
            let was: AssignmentState = serde_json::from_value(serde_json::Value::String(state))?;
            let reason = p.reason.reason();
            let to = task::next_assignment(was, reason).map_err(|e| refuse(e.to_string()))?;
            Some((to, reason))
        }
    };
    let event = tx
        .append(&LayerEvent {
            kind: change.name(),
            entity_id: id.to_owned(),
            payload: change.payload()?,
        })?
        .id;
    match (change, ended) {
        (AssignmentChange::Granted(p), _) => {
            tx.execute(
                "INSERT INTO assignments (id, task_id, agent_session_id, role,
                   parent_assignment_id, state, created_event_id, updated_event_id)
                 VALUES (?, ?, ?, ?, ?, 'active', ?, ?)",
                (
                    id,
                    p.task_id.as_str(),
                    p.agent_id.as_str(),
                    p.role.as_str(),
                    p.parent_assignment_id.as_ref().map(Id::as_str),
                    int(event)?,
                    int(event)?,
                ),
            )?;
            take_up(tx, p)?;
        }
        (AssignmentChange::Ended(_), Some((to, reason))) => {
            update(
                tx,
                event,
                "assignments",
                id,
                &[
                    ("state", text(to.as_str())),
                    ("end_reason", text(reason.as_str())),
                ],
            )?;
            end_descendants(tx, event)?;
        }
        (AssignmentChange::Ended(_), None) => {}
    }
    Ok(event)
}
