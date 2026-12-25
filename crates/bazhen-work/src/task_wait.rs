//! The wait on a task done, which the layer serves: `{ "on": "task", "taskId", "until": "done" }`.
//! Its answer names the task by its title, quoted, and its id, and carries the task.

use bazhen_daemon::layer::{LayerJudged, LayerVerdict, WaitCall, WaitKindSpec, WaitRefused};
use bazhen_protocol::ids::kind;
use bazhen_protocol::short_ids::Named;
use bazhen_protocol::tasks::{AssignmentState, TaskState};
use serde_json::Value;

use crate::store::short_ids::task_named;
use crate::store::task_reads::{TaskReadError, TaskReads};

/// The layer's kinds of wait.
pub(crate) const WAITS: &[WaitKindSpec] = &[WaitKindSpec {
    on: "task",
    judge: task_done,
}];

/// The task waited on done: once it is, which its last worker's own done makes it.
///
/// # Errors
///
/// [`WaitRefused`]: fields that aren't a task's wait, a task that isn't there, or a read that
/// failed.
pub(crate) fn task_done(call: &WaitCall<'_>) -> Result<LayerJudged, WaitRefused> {
    let Some(named) = call
        .fields
        .get("taskId")
        .and_then(Value::as_str)
        .and_then(Named::<kind::Task>::parse)
    else {
        return Err(WaitRefused::Invalid("taskId names the task by its id"));
    };
    if call.fields.get("until").and_then(Value::as_str) != Some("done") {
        return Err(WaitRefused::Invalid(
            "until is done, what a task is waited on for",
        ));
    }
    let failed = |_: TaskReadError| WaitRefused::Failed("its task couldn't be read");
    let unknown = || WaitRefused::Unknown("no such task");
    let id = task_named(call.store, &named)
        .map_err(|err| failed(err.into()))?
        .ok_or_else(unknown)?;
    let task = TaskReads(call.store)
        .task(&id)
        .map_err(failed)?
        .ok_or_else(unknown)?;
    let judged = |verdict, said| {
        Ok(LayerJudged {
            verdict,
            said,
            subject: Some(id.as_str().to_owned()),
            named: Some(task.title.clone()),
        })
    };
    match task.state {
        TaskState::Done => return judged(LayerVerdict::Met, "is done"),
        TaskState::Cancelled => return judged(LayerVerdict::Never, "is cancelled"),
        TaskState::Open => {}
    }
    let on_it: bool = call
        .store
        .query_row(
            "SELECT EXISTS (SELECT 1 FROM assignments WHERE task_id = ? AND state = ?)",
            [id.as_str(), AssignmentState::Active.as_str()],
            |row| row.get(0),
        )
        .map_err(|_| WaitRefused::Failed("its task's assignments couldn't be read"))?;
    let said = if on_it {
        "is open, with someone on it"
    } else {
        "is open, with no one on it"
    };
    judged(LayerVerdict::Pending, said)
}
