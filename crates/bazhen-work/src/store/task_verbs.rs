//! The task verbs' writes: each once per idempotency key, by a caller that can act, on a task
//! whose checks let it.

use bazhen_core::task::{TaskRefused, check_note};
use bazhen_daemon::layer::{ActingCore, LayerTx, Unavailable};
use bazhen_protocol::ids::{AgentId, AssignmentId, TaskId};
use bazhen_protocol::names::Role;
use bazhen_protocol::task_events::{
    AssignmentEnded, AssignmentEndedReason, AssignmentGranted, LinkRemoved, OpenedAgain,
    TaskFinished, TaskNoted, TaskOwnerChanged, WaitsSet,
};
use bazhen_protocol::tasks::{Link, TaskCommandResponse, TaskOutcome};
use bazhen_store::{AppendError, OnceError};
use serde::Serialize;

use super::task_events::{AssignmentChange, TaskChange, change_assignment, change_task};
use super::task_reads::{TaskReadError, TaskReads};
use super::tasks::open;

/// A note the caller asks to add to a task, its text already held to the protocol's rules and
/// trimmed: the human's, or an agent's.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct NewNote {
    pub(crate) caller: Option<AgentId>,
    pub(crate) task: TaskId,
    pub(crate) key: String,
    pub(crate) text: String,
}

/// A note is text an agent wrote: it shows only how long it is.
impl std::fmt::Debug for NewNote {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NewNote")
            .field("caller", &self.caller)
            .field("task", &self.task)
            .field("key", &self.key)
            .field("text", &self.text.len())
            .finish()
    }
}

/// The note as the TypeScript daemon kept it under its key.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct KeptNote<'a> {
    caller: Option<&'a str>,
    task_id: &'a str,
    text: &'a str,
}

/// Why a task verb did nothing.
#[derive(Debug, thiserror::Error)]
pub(crate) enum TaskVerbError {
    #[error("no task {0}")]
    NoTask(TaskId),
    /// The calling agent is gone, or was never there.
    #[error("no agent {0} that is open")]
    NoCaller(AgentId),
    /// The task's checks refuse the caller this.
    #[error(transparent)]
    Refused(#[from] TaskRefused),
    #[error(transparent)]
    Once(#[from] OnceError),
    #[error(transparent)]
    Append(#[from] AppendError),
    #[error(transparent)]
    Read(#[from] TaskReadError),
    #[error(transparent)]
    Json(#[from] bazhen_json::Unquoted),
    #[error(transparent)]
    Sqlite(#[from] rusqlite::Error),
    #[error(transparent)]
    Unavailable(#[from] Unavailable),
}

impl From<serde_json::Error> for TaskVerbError {
    fn from(err: serde_json::Error) -> Self {
        Self::Json(err.into())
    }
}

/// Notes the task for its caller, through `acting`, the caller's handle, or answers what its key
/// was first answered. The note carries the role its agent holds on the task, if any. A key first
/// used for another note is refused naming the key as the caller gave it.
///
/// # Errors
///
/// [`TaskVerbError`]; nothing is recorded then.
pub(crate) async fn note_task(
    acting: &ActingCore,
    note: NewNote,
) -> Result<TaskCommandResponse, TaskVerbError> {
    let kept = serde_json::to_string(&KeptNote {
        caller: note.caller.as_ref().map(AgentId::as_str),
        task_id: note.task.as_str(),
        text: &note.text,
    })?;
    let key = note.key.clone();
    acting
        .once(&key, &kept, move |tx| {
            let caller = note.caller.as_ref();
            if let Some(agent) = caller
                && !open(tx, agent)?
            {
                return Err(TaskVerbError::NoCaller(agent.clone()));
            }
            let view = TaskReads(tx)
                .task_view(&note.task)?
                .ok_or_else(|| TaskVerbError::NoTask(note.task.clone()))?;
            check_note(&view, caller)?;
            let role = caller
                .and_then(|agent| view.active.iter().find(|a| a.agent_id == *agent))
                .map(|a| a.role.clone());
            let noted = TaskNoted {
                text: note.text.clone(),
                role,
            };
            let noted = add_note(tx, &note.task, caller, noted)?;
            Ok(TaskCommandResponse {
                event_ids: vec![noted],
            })
        })
        .await?
        .map_err(|err| match err {
            // The key as the caller gave it, as the core named it, not as the layer keeps it.
            TaskVerbError::Once(OnceError::Conflict(_)) => OnceError::Conflict(key).into(),
            err => err,
        })
}

/// Adds the note to `task` in `tx`, by `by`, the human as `None`.
///
/// # Errors
///
/// [`AppendError`]; nothing is recorded then.
pub(crate) fn add_note(
    tx: &LayerTx<'_>,
    task: &TaskId,
    by: Option<&AgentId>,
    note: TaskNoted,
) -> Result<u64, AppendError> {
    change_task(tx, task.as_str(), by, &TaskChange::Noted(note))
}

/// A role on a task that a verb gives an agent, its checks already passed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NewGrant<'a> {
    pub(crate) task: &'a TaskId,
    pub(crate) agent: &'a AgentId,
    pub(crate) role: &'a Role,
    /// The assignment it is granted under: none when the human or the task's owner grants it.
    pub(crate) parent: Option<AssignmentId>,
}

/// Records the grant in `tx`, answering the new assignment's id and its event's.
///
/// # Errors
///
/// [`AppendError`]; nothing is recorded then.
pub(crate) fn grant(
    tx: &LayerTx<'_>,
    grant: &NewGrant<'_>,
) -> Result<(AssignmentId, u64), AppendError> {
    let id: AssignmentId = tx.mint()?;
    let granted = change_assignment(
        tx,
        id.as_str(),
        &AssignmentChange::Granted(AssignmentGranted {
            task_id: grant.task.clone(),
            agent_id: grant.agent.clone(),
            role: grant.role.clone(),
            parent_assignment_id: grant.parent.clone(),
        }),
    )?;
    Ok((id, granted))
}

/// Ends `assignment` for `reason` in `tx`, and with it every one granted under it.
///
/// # Errors
///
/// [`AppendError`]: an assignment not active is refused.
pub(crate) fn end_assignment(
    tx: &LayerTx<'_>,
    assignment: &AssignmentId,
    reason: AssignmentEndedReason,
) -> Result<u64, AppendError> {
    change_assignment(
        tx,
        assignment.as_str(),
        &AssignmentChange::Ended(AssignmentEnded { reason }),
    )
}

/// Finishes `task` as `outcome`, with `note`, in `tx`: every assignment on it ends, and with each
/// every one granted under it.
///
/// # Errors
///
/// [`AppendError`]: a task already finished is refused.
pub(crate) fn finish_task(
    tx: &LayerTx<'_>,
    task: &TaskId,
    outcome: TaskOutcome,
    note: Option<&str>,
) -> Result<u64, AppendError> {
    change_task(
        tx,
        task.as_str(),
        None,
        &TaskChange::Finished(TaskFinished {
            outcome,
            note: note.map(str::to_owned),
        }),
    )
}

/// Opens the finished `task` again in `tx`, as `reopened` says, for `by`, the human as `None`: what
/// they said to change is kept as their note on it.
///
/// # Errors
///
/// [`AppendError`]: an open task is refused.
pub(crate) fn reopen_task(
    tx: &LayerTx<'_>,
    task: &TaskId,
    by: Option<&AgentId>,
    reopened: OpenedAgain,
) -> Result<u64, AppendError> {
    change_task(tx, task.as_str(), by, &TaskChange::Reopened(reopened))
}

/// Records in `tx` what `task` waits for and whether it is put off, as `set` says.
///
/// # Errors
///
/// [`AppendError`].
pub(crate) fn set_task(tx: &LayerTx<'_>, task: &TaskId, set: WaitsSet) -> Result<u64, AppendError> {
    change_task(tx, task.as_str(), None, &TaskChange::Set(set))
}

/// Records in `tx` that `link` is on `task`, as it stands from now on.
///
/// # Errors
///
/// [`AppendError`].
pub(crate) fn link_task(tx: &LayerTx<'_>, task: &TaskId, link: Link) -> Result<u64, AppendError> {
    change_task(tx, task.as_str(), None, &TaskChange::Linked(link))
}

/// Records in `tx` that `link` is off `task`.
///
/// # Errors
///
/// [`AppendError`].
pub(crate) fn unlink_task(tx: &LayerTx<'_>, task: &TaskId, link: Link) -> Result<u64, AppendError> {
    let removed = TaskChange::Unlinked(LinkRemoved {
        id: link.id,
        address: link.address,
    });
    change_task(tx, task.as_str(), None, &removed)
}

/// Moves `task` to `owner`, the human as `None`, delegated from `delegated_from`, in `tx`, as a
/// subtask moves up when its owner no longer holds it: the doing of whoever `tx` writes for, whose
/// act stranded it, or the system's at start or when an agent closes.
///
/// # Errors
///
/// [`AppendError`].
pub(crate) fn change_owner(
    tx: &LayerTx<'_>,
    task: &TaskId,
    owner: Option<AgentId>,
    delegated_from: Option<AssignmentId>,
) -> Result<u64, AppendError> {
    change_task(
        tx,
        task.as_str(),
        None,
        &TaskChange::OwnerChanged(TaskOwnerChanged {
            owner_agent_id: owner,
            delegated_from,
        }),
    )
}

#[cfg(test)]
mod tests;
