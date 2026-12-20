//! `POST /v1/escalations`: an agent's question or problem, put in the human's inbox.

use axum::Extension;
use axum::body::Bytes;
use axum::extract::State;
use axum::response::Response;
use bazhen_core::task::{Refusal, TaskRefused};
use bazhen_daemon::layer::{Caller, LayerTx, RouteCore, Undelivered, printable};
use bazhen_protocol::edge::edge;
use bazhen_protocol::ids::{AgentId, TaskId};
use bazhen_protocol::mail::AttentionKind;
use bazhen_protocol::tasks::{EscalateRequest, EscalateResponse, TaskState};
use rusqlite::OptionalExtension as _;
use serde::Serialize;

use super::{Granting, answer, check_caller, once_in};
use crate::attention::ESCALATION;
use crate::store::task_reads::TaskReads;

/// How many of an agent's escalations may wait for the human at once.
const OPEN_ESCALATIONS: usize = 5;

/// The escalation as the TypeScript daemon kept it under its key.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct KeptEscalate<'a> {
    caller: Option<&'a str>,
    summary: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    task_id: Option<&'a str>,
}

/// `POST /v1/escalations`: puts an agent's question or problem in the human's inbox, about one
/// of its own tasks when it names one. Only an agent escalates; the human has nobody to escalate
/// to. It sends no mail, so it answers on a daemon that runs no agents.
pub(crate) async fn escalate(
    State(core): State<RouteCore>,
    Extension(caller): Extension<Caller>,
    body: Bytes,
) -> Response {
    answer(escalated(&core, &caller, &body).await)
}

async fn escalated(
    core: &RouteCore,
    caller: &Caller,
    body: &[u8],
) -> Result<EscalateResponse, Granting> {
    let req = edge::<EscalateRequest>(body).map_err(|refused| Undelivered::invalid(refused.0))?;
    let by = caller.agent().cloned();
    core.acting_for(caller)
        .write(move |tx| {
            let kept = serde_json::to_string(&KeptEscalate {
                caller: by.as_ref().map(AgentId::as_str),
                summary: &req.summary,
                task_id: req.task_id.as_deref(),
            })?;
            once_in(tx, &req.idempotency_key, &kept, || {
                Escalating {
                    caller: by.as_ref(),
                    summary: &req.summary,
                    task_id: req.task_id.as_deref(),
                }
                .record(tx)
            })
        })
        .await?
}

/// An escalation, as its caller asks it.
struct Escalating<'a> {
    caller: Option<&'a AgentId>,
    summary: &'a str,
    task_id: Option<&'a str>,
}

impl Escalating<'_> {
    /// Checks it as the TypeScript daemon did, in its order, and raises it.
    fn record(&self, tx: &LayerTx<'_>) -> Result<EscalateResponse, Granting> {
        let Some(caller) = self.caller else {
            return Err(refused(Refusal::Forbidden, "only an agent escalates"));
        };
        check_caller(tx, Some(caller))?;
        if let Some(task_id) = self.task_id {
            let task =
                TaskId::parse(task_id).ok_or_else(|| Granting::NoTask(task_id.to_owned()))?;
            let view = TaskReads(tx)
                .task_view(&task)?
                .ok_or_else(|| Granting::NoTask(task_id.to_owned()))?;
            if view.state != TaskState::Open {
                return Err(refused(
                    Refusal::Conflict,
                    &format!("{task_id} is {}", view.state.as_str()),
                ));
            }
            let owned = view.owner_holds && view.owner_agent_id.as_ref() == Some(caller);
            if !owned && !view.active.iter().any(|a| a.agent_id == *caller) {
                return Err(refused(
                    Refusal::Forbidden,
                    &format!("{task_id} is not one of your tasks"),
                ));
            }
        }
        let open: Vec<_> = tx
            .reads()
            .open_attention(caller.as_str())?
            .into_iter()
            .filter(|item| item.kind == AttentionKind::Escalation)
            .collect();
        for item in &open {
            // What the core raised kept its task on the item; what the layer raises, here.
            let about = match &item.task_id {
                Some(task) => Some(task.clone()),
                None => tx
                    .query_row(
                        "SELECT task_id FROM escalations WHERE attention_id = ?",
                        [item.id.as_str()],
                        |row| row.get::<_, String>(0),
                    )
                    .optional()?,
            };
            if about.as_deref() == self.task_id {
                return Err(refused(
                    Refusal::Conflict,
                    &format!(
                        "{} already asks the human this; wait for its answer",
                        item.id
                    ),
                ));
            }
        }
        if open.len() >= OPEN_ESCALATIONS {
            return Err(refused(
                Refusal::Conflict,
                &format!(
                    "{} of your escalations wait for answers already",
                    open.len()
                ),
            ));
        }
        let summary = printable(self.summary);
        if summary.is_empty() {
            return Err(Undelivered::invalid(
                "the summary has nothing printable: say what the human should know".to_owned(),
            )
            .into());
        }
        let attention_id = tx.raise(ESCALATION, caller, &summary)?;
        if let Some(task) = self.task_id {
            tx.execute(
                "INSERT INTO escalations (attention_id, task_id) VALUES (?, ?)",
                (attention_id.as_str(), task),
            )?;
        }
        Ok(EscalateResponse { attention_id })
    }
}

fn refused(refusal: Refusal, message: &str) -> Granting {
    Granting::Refused(TaskRefused {
        refusal,
        message: message.to_owned(),
    })
}
