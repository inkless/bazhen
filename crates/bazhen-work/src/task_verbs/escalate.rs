//! `POST /v1/escalations`: an agent's question or problem, put in the human's inbox.

use axum::Extension;
use axum::body::Bytes;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use bazhen_core::task::{Refusal, TaskRefused};
use bazhen_protocol::edge::edge;
use bazhen_protocol::ids::{AgentId, TaskId};
use bazhen_protocol::mail::AttentionKind;
use bazhen_protocol::mail_events::AttentionOpened;
use bazhen_protocol::tasks::{EscalateRequest, EscalateResponse, TaskState};
use bazhen_store::Writer as StoreWriter;
use serde::Serialize;

use super::{Granting, check_caller, granting};
use crate::attention::printable;
use crate::callers::{Caller, caller_of};
use crate::mail::Sending;
use crate::routes::Shared;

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
    State(shared): State<Shared>,
    caller: Option<Extension<Caller>>,
    body: Bytes,
) -> Response {
    let escalated = async {
        let req = edge::<EscalateRequest>(&body).map_err(|refused| Sending::Invalid(refused.0))?;
        let caller = caller_of(caller);
        shared
            .store
            .run(move |store| {
                let kept = serde_json::to_string(&KeptEscalate {
                    caller: caller.as_ref().map(AgentId::as_str),
                    summary: &req.summary,
                    task_id: req.task_id.as_deref(),
                })?;
                let escalating = Escalating {
                    caller: caller.as_ref(),
                    summary: &req.summary,
                    task_id: req.task_id.as_deref(),
                };
                store.once(&req.idempotency_key, &kept, |w| escalating.record(w))
            })
            .await
            .map_err(|err| Sending::Internal(err.to_string()))?
    };
    match escalated.await {
        Ok(response) => axum::Json(response).into_response(),
        Err(err) => granting(err),
    }
}

/// An escalation, as its caller asks it.
struct Escalating<'a> {
    caller: Option<&'a AgentId>,
    summary: &'a str,
    task_id: Option<&'a str>,
}

impl Escalating<'_> {
    /// Checks it as the TypeScript daemon did, in its order, and raises it.
    fn record(&self, w: &StoreWriter<'_>) -> Result<EscalateResponse, Granting> {
        let Some(caller) = self.caller else {
            return Err(refused(Refusal::Forbidden, "only an agent escalates"));
        };
        let reads = w.reads();
        check_caller(reads, Some(caller))?;
        if let Some(task_id) = self.task_id {
            let task =
                TaskId::parse(task_id).ok_or_else(|| Granting::NoTask(task_id.to_owned()))?;
            let view = reads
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
        let open: Vec<_> = reads
            .open_attention(caller.as_str())?
            .into_iter()
            .filter(|item| item.kind == AttentionKind::Escalation)
            .collect();
        if let Some(same) = open
            .iter()
            .find(|item| item.task_id.as_deref() == self.task_id)
        {
            return Err(refused(
                Refusal::Conflict,
                &format!(
                    "{} already asks the human this; wait for its answer",
                    same.id
                ),
            ));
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
            return Err(Sending::Invalid(
                "the summary has nothing printable: say what the human should know".to_owned(),
            )
            .into());
        }
        let (attention_id, _) = w.open_attention(AttentionOpened {
            agent_id: caller.clone(),
            summary,
            kind: Some(AttentionKind::Escalation),
            task_id: self.task_id.map(str::to_owned),
            message_id: None,
            tool_use_id: None,
            main_agent: true,
            detail: None,
        })?;
        Ok(EscalateResponse { attention_id })
    }
}

fn refused(refusal: Refusal, message: &str) -> Granting {
    Granting::Refused(TaskRefused {
        refusal,
        message: message.to_owned(),
    })
}
