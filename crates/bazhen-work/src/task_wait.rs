//! The wait on a task done, which the layer serves: `{ "on": "task", "taskId", "until": "done" }`.
//! Its answer names the task by its title, quoted, and its id, and carries the task.

use bazhen_daemon::layer::{LayerJudged, LayerVerdict, WaitCall, WaitKindSpec, WaitRefused};
use bazhen_protocol::ids::TaskId;
use bazhen_protocol::tasks::{AssignmentEndReason, AssignmentState, TaskState};
use serde_json::Value;

use crate::store::task_reads::TaskReads;

/// The layer's kinds of wait.
pub(crate) const WAITS: &[WaitKindSpec] = &[WaitKindSpec {
    on: "task",
    judge: task_done,
}];

/// The task waited on done: once it is, or once nobody is still on it and someone completed
/// their part. A worker's own done ends only its assignment, and leaves the task for whoever gave
/// it out.
///
/// # Errors
///
/// [`WaitRefused`]: fields that aren't a task's wait, a task that isn't there, or a read that
/// failed.
pub(crate) fn task_done(call: &WaitCall<'_>) -> Result<LayerJudged, WaitRefused> {
    let Some(id) = call
        .fields
        .get("taskId")
        .and_then(Value::as_str)
        .and_then(TaskId::parse)
    else {
        return Err(WaitRefused::Invalid("taskId names the task by its id"));
    };
    if call.fields.get("until").and_then(Value::as_str) != Some("done") {
        return Err(WaitRefused::Invalid(
            "until is done, what a task is waited on for",
        ));
    }
    let failed = |_| WaitRefused::Failed("its task couldn't be read");
    let Some(task) = TaskReads(call.store).task(&id).map_err(failed)? else {
        return Err(WaitRefused::Unknown("no such task"));
    };
    let judged = |verdict, said| {
        Ok(LayerJudged {
            verdict,
            said,
            subject: Some(id.as_str().to_owned()),
            named: Some(task.title.clone()),
            task: Some(task.clone()),
        })
    };
    match task.state {
        TaskState::Done => return judged(LayerVerdict::Met, "is done"),
        TaskState::Cancelled => {
            return judged(LayerVerdict::Never, "is cancelled, and can't be done now");
        }
        TaskState::Open => {}
    }
    let on_it: Vec<(String, Option<String>)> = call
        .store
        .query_map(
            "SELECT state, end_reason FROM assignments WHERE task_id = ?",
            [id.as_str()],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .map_err(|_| WaitRefused::Failed("its task's assignments couldn't be read"))?;
    let completed = Some(AssignmentEndReason::Completed.as_str());
    if on_it
        .iter()
        .any(|(state, _)| state == AssignmentState::Active.as_str())
    {
        judged(LayerVerdict::Pending, "is open, with someone on it")
    } else if on_it
        .iter()
        .any(|(_, reason)| reason.as_deref() == completed)
    {
        judged(LayerVerdict::Met, "is open, and the work on it is done")
    } else {
        judged(LayerVerdict::Pending, "is open, with no one on it")
    }
}
