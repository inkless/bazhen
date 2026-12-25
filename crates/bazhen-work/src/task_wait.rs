//! The wait on a task done, which the layer serves: `{ "on": "task", "taskId", "until": "done" }`.
//! Its answer names the task by its title, quoted, and its id, and carries the task.

use bazhen_daemon::layer::{LayerJudged, LayerVerdict, WaitCall, WaitKindSpec, WaitRefused};
use bazhen_protocol::ids::kind;
use bazhen_protocol::short_ids::Named;
use bazhen_protocol::tasks::TaskState;
use serde_json::Value;

use crate::store::short_ids::task_named;
use crate::store::task_reads::{TaskReadError, TaskReads};

/// The layer's kinds of wait.
pub(crate) const WAITS: &[WaitKindSpec] = &[WaitKindSpec {
    on: "task",
    judge: task_done,
}];

/// The task waited on done: once it is, which its last worker's own done makes it. With no one on
/// it, and the last agent on it closed or failed to start, it won't be until someone acts, so the
/// wait ends; left so otherwise, or not yet given out, it is waited on still.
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
    let unread = |_| WaitRefused::Failed("its task's assignments couldn't be read");
    if TaskReads(call.store).anyone_on(&id).map_err(unread)? {
        return judged(LayerVerdict::Pending, "is open, with someone on it");
    }
    if TaskReads(call.store).left_by_an_end(&id).map_err(unread)? {
        return judged(
            LayerVerdict::Never,
            "is open, and the last agent on it closed or failed to start",
        );
    }
    judged(LayerVerdict::Pending, "is open, with no one on it")
}
