//! `POST /v1/escalations`: an agent's question or problem, put in the human's inbox.

use axum::Extension;
use axum::body::Bytes;
use axum::extract::State;
use axum::response::Response;
use bazhen_core::task::{Refusal, TaskRefused};
use bazhen_daemon::layer::{
    Caller, LayerTx, RouteCore, SUMMARY_MAX, Undelivered, length, printable,
};
use bazhen_protocol::edge::edge;
use bazhen_protocol::ids::AgentId;
use bazhen_protocol::mail::AttentionKind;
use bazhen_protocol::tasks::{EscalateRequest, EscalateResponse};
use serde::Serialize;

use super::{Granting, answer, check_caller, once_in};
use crate::attention::ESCALATION;

/// How many of an agent's escalations may wait for the human at once.
const OPEN_ESCALATIONS: usize = 5;

/// The escalation as the TypeScript daemon kept it under its key.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct KeptEscalate<'a> {
    caller: Option<&'a str>,
    summary: &'a str,
}

/// `POST /v1/escalations`: puts an agent's question in the human's inbox. Only an agent escalates; the human has nobody to escalate to. It sends
/// no mail, so it answers on a daemon that runs no agents.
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
            })?;
            once_in(tx, &req.idempotency_key, &kept, || {
                Escalating {
                    caller: by.as_ref(),
                    summary: &req.summary,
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
}

impl Escalating<'_> {
    /// Checks it as the TypeScript daemon did, in its order, and raises it.
    fn record(&self, tx: &LayerTx<'_>) -> Result<EscalateResponse, Granting> {
        let Some(caller) = self.caller else {
            return Err(refused(Refusal::Forbidden, "only an agent escalates"));
        };
        check_caller(tx, Some(caller))?;
        let open = tx
            .reads()
            .open_attention(caller.as_str())?
            .into_iter()
            .filter(|item| item.kind == AttentionKind::Escalation)
            .count();
        if open >= OPEN_ESCALATIONS {
            return Err(refused(
                Refusal::Conflict,
                &format!("{open} of your escalations wait for answers already"),
            ));
        }
        let length = length(self.summary);
        if length > SUMMARY_MAX {
            return Err(Undelivered::invalid(format!(
                "the question is {length} characters, over the {SUMMARY_MAX} one may be: put it in \
                 a note on the task (bazhen tasks note) and ask about that"
            ))
            .into());
        }
        let text = printable(self.summary);
        if text.is_empty() {
            return Err(Undelivered::invalid(
                "the summary has nothing printable: say what the human should know".to_owned(),
            )
            .into());
        }
        let attention_id = tx.raise(ESCALATION, caller, &text)?;
        Ok(EscalateResponse { attention_id })
    }
}

fn refused(refusal: Refusal, message: &str) -> Granting {
    Granting::Refused(TaskRefused {
        refusal,
        message: message.to_owned(),
    })
}
