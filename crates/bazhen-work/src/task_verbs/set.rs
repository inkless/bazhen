//! `POST /v1/tasks/:id/set`: what a task waits for, and whether it is put off. It says how the
//! task stands to the others, and neither holds it back nor starts it.

use axum::Extension;
use axum::body::Bytes;
use axum::extract::State;
use axum::response::Response;
use bazhen_core::roles::RoleBook;
use bazhen_core::task::{Refusal, TaskRefused, granting_assignment};
use bazhen_daemon::layer::{Caller, LayerTx, PathId, RouteCore, Undelivered};
use bazhen_protocol::edge::{EdgeCheck, KEY_RULE, Refused, edge, is_key};
use bazhen_protocol::ids::{AgentId, TaskId, kind};
use bazhen_protocol::short_ids::Named;
use bazhen_protocol::task_events::WaitsSet;
use bazhen_protocol::tasks::{TaskCommandResponse, TaskState};
use bazhen_store::Gated;
use serde::{Deserialize, Serialize};

use super::{Granting, answer, check_caller, given, no_such, once_in, roles, task_of};
use crate::store::task_reads::TaskReads;
use crate::store::task_verbs::set_task;

/// The most tasks one may wait for.
pub const WAITS_ON_MAX: usize = 20;

/// `POST /v1/tasks/{id}/set`: what a task waits for, whether it is put off, or both.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct SetTaskRequest {
    #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 200)))]
    pub idempotency_key: String,
    /// Every task it waits for from now on, none for an empty list. Without it, what it waits for
    /// stays.
    #[serde(
        default,
        deserialize_with = "bazhen_protocol::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(schema_with = "waits_on_schema"))]
    pub waits_on: Option<Vec<Named<kind::Task>>>,
    /// Whether it is put off. Without it, that stays as it is.
    #[serde(
        default,
        deserialize_with = "bazhen_protocol::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "bool"))]
    pub put_off: Option<bool>,
}

#[cfg(feature = "schema")]
fn waits_on_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({
        "type": "array",
        "items": crate::views::named_schema::<kind::Task>(generator),
        "maxItems": WAITS_ON_MAX,
    })
}

impl EdgeCheck for SetTaskRequest {
    fn checked(mut self) -> Result<Self, Refused> {
        if !is_key(&self.idempotency_key) {
            return Err(Refused(KEY_RULE.to_owned()));
        }
        if self.waits_on.is_none() && self.put_off.is_none() {
            return Err(Refused(
                "say what the task waits for, whether it is put off, or both".to_owned(),
            ));
        }
        if let Some(waits_on) = &mut self.waits_on {
            if waits_on.len() > WAITS_ON_MAX {
                return Err(Refused(format!(
                    "a task waits for {WAITS_ON_MAX} others at most"
                )));
            }
            let mut once = Vec::new();
            for named in waits_on.drain(..) {
                if !once.contains(&named) {
                    once.push(named);
                }
            }
            *waits_on = once;
        }
        Ok(self)
    }
}

/// What the verb's key is kept for.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct KeptSet<'a> {
    caller: Option<&'a str>,
    task_id: &'a str,
    waits_on: Option<&'a [TaskId]>,
    put_off: Option<bool>,
}

/// `POST /v1/tasks/:id/set`: says what the task waits for and whether it is put off, for whoever
/// may start an agent on it.
pub(crate) async fn set(
    State(core): State<RouteCore>,
    Extension(caller): Extension<Caller>,
    PathId(id): PathId,
    body: Bytes,
) -> Response {
    answer(was_set(&core, &caller, &id, &body).await)
}

async fn was_set(
    core: &RouteCore,
    caller: &Caller,
    id: &str,
    body: &[u8],
) -> Result<TaskCommandResponse, Granting> {
    let req = edge::<SetTaskRequest>(body).map_err(|refused| Undelivered::invalid(refused.0))?;
    let given = given(id)?;
    let by = caller.agent().cloned();
    let roles = roles(core).await?;
    core.acting_for(caller)
        .write(move |tx| {
            let task = task_of(tx, &given)?;
            let waits_on = match &req.waits_on {
                Some(waits_on) => Some(each_once(tx, waits_on)?),
                None => None,
            };
            let kept = serde_json::to_string(&KeptSet {
                caller: by.as_ref().map(AgentId::as_str),
                task_id: task.as_str(),
                waits_on: waits_on.as_deref(),
                put_off: req.put_off,
            })?;
            once_in(tx, &req.idempotency_key, &kept, || {
                Setting {
                    caller: by.as_ref(),
                    task: &task,
                    waits_on: waits_on.as_deref(),
                    put_off: req.put_off,
                    book: roles.book(),
                }
                .record(tx)
            })
        })
        .await?
}

/// The tasks `given`, each once, however often and by whichever of its ids it is named.
fn each_once(gated: &Gated<'_>, given: &[Named<kind::Task>]) -> Result<Vec<TaskId>, Granting> {
    let mut once: Vec<TaskId> = Vec::new();
    for named in given {
        let task = task_of(gated, named)?;
        if !once.contains(&task) {
            once.push(task);
        }
    }
    Ok(once)
}

/// A task a verb sets, as its caller asks.
struct Setting<'a> {
    caller: Option<&'a AgentId>,
    task: &'a TaskId,
    waits_on: Option<&'a [TaskId]>,
    put_off: Option<bool>,
    book: &'a RoleBook,
}

impl Setting<'_> {
    fn record(&self, tx: &LayerTx<'_>) -> Result<TaskCommandResponse, Granting> {
        check_caller(tx, self.caller)?;
        let reads = TaskReads(tx);
        let view = reads
            .task_view(self.task)?
            .ok_or_else(|| no_such(self.task))?;
        if view.state != TaskState::Open {
            return Err(conflict(format!("the task is {}", view.state.as_str())));
        }
        granting_assignment(&view, self.caller, self.book).map_err(|refused| {
            Granting::Refused(TaskRefused {
                message: "only the task's lead or owner can set it".to_owned(),
                ..refused
            })
        })?;
        for on in self.waits_on.unwrap_or_default() {
            if on == self.task {
                return Err(conflict("a task can't wait for itself".to_owned()));
            }
            reads.task_view(on)?.ok_or_else(|| no_such(on))?;
        }
        if self.put_off == Some(true) && !view.active.is_empty() {
            return Err(conflict(format!(
                "an agent is on task {}: only a task nobody is on can be put off",
                reads.called(self.task)?
            )));
        }
        let stands = reads
            .task_detail(self.task)?
            .ok_or_else(|| no_such(self.task))?;
        let set = WaitsSet {
            waits_on: self.waits_on.map_or_else(
                || stands.waits_on.into_iter().map(|on| on.id).collect(),
                <[TaskId]>::to_vec,
            ),
            put_off: self.put_off.unwrap_or(stands.put_off),
        };
        Ok(TaskCommandResponse {
            event_ids: vec![set_task(tx, self.task, set)?],
        })
    }
}

fn conflict(message: String) -> Granting {
    Granting::Refused(TaskRefused {
        refusal: Refusal::Conflict,
        message,
    })
}
