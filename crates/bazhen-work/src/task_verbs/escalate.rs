//! `POST /v1/escalations`: an agent's question or problem, asked of the agents the human's list
//! names, as whoever gave it its task, or put in the human's inbox; `POST /v1/escalations/:id/answer`, an agent's answer to one; and
//! `POST /v1/escalations/:id/pass`, which passes one on.

use axum::Extension;
use axum::body::Bytes;
use axum::extract::State;
use axum::response::Response;
use bazhen_core::task::{Refusal, TaskRefused};
use bazhen_daemon::layer::{
    Caller, LayerTx, PathId, RouteCore, SUMMARY_MAX, Undelivered, length, printable,
};
use bazhen_protocol::edge::{EdgeCheck, KEY_RULE, Refused, edge, is_key, message_body};
use bazhen_protocol::ids::{AgentId, TaskId};
use bazhen_protocol::mail::AttentionKind;
use bazhen_protocol::names::AgentRef;
use bazhen_protocol::tasks::{EscalateRequest, EscalateResponse, TaskCommandResponse, TaskState};
use rusqlite::OptionalExtension as _;
use serde::{Deserialize, Serialize};

use super::{Granting, answer, check_caller, given, once_in, task_kept, task_of};
use crate::asked::turns_for;
use crate::questions::{self, Asking, First};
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
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<&'a str>,
}

/// `POST /v1/escalations`: asks an agent's question of the first the human's list names, about one of
/// its own tasks when it names one, and otherwise puts it in the human's inbox. Only an agent
/// escalates; the human has nobody to escalate to. Asked of the human it sends no mail, so it
/// answers on a daemon that runs no agents.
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
            let task = task_kept(tx, req.task_id.as_deref())?;
            let kept = serde_json::to_string(&KeptEscalate {
                caller: by.as_ref().map(AgentId::as_str),
                summary: &req.summary,
                task_id: task.as_deref(),
                name: req.name.as_deref(),
            })?;
            once_in(tx, &req.idempotency_key, &kept, || {
                Escalating {
                    caller: by.as_ref(),
                    summary: &req.summary,
                    task_id: req.task_id.as_deref(),
                    name: req.name.as_deref(),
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
    name: Option<&'a str>,
}

impl Escalating<'_> {
    /// Checks it as the TypeScript daemon did, in its order, and raises it.
    fn record(&self, tx: &LayerTx<'_>) -> Result<EscalateResponse, Granting> {
        let Some(caller) = self.caller else {
            return Err(refused(Refusal::Forbidden, "only an agent escalates"));
        };
        check_caller(tx, Some(caller))?;
        let mut about = None;
        if let Some(task_id) = self.task_id {
            let task = task_of(tx, &given(task_id)?)?;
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
            about = Some(task);
        }
        let turns = turns_for(tx, caller, self.name)?;
        let first = questions::first(tx, caller, about.as_ref(), &turns)?;
        if let First::Agent(_, task) = &first {
            about.clone_from(task);
        }
        let on = about.as_ref().map(TaskId::as_str);
        let open: Vec<_> = tx
            .reads()
            .open_attention(caller.as_str())?
            .into_iter()
            .filter(|item| item.kind == AttentionKind::Escalation)
            .collect();
        for item in &open {
            // What the core raised kept its task on the item; what the layer raises, here.
            let its = match &item.task_id {
                Some(task) => Some(task.clone()),
                None => tx
                    .query_row(
                        "SELECT task_id FROM escalations WHERE attention_id = ?",
                        [item.id.as_str()],
                        |row| row.get::<_, String>(0),
                    )
                    .optional()?,
            };
            if its.as_deref() == on {
                let id = questions::known_as(tx, &item.id)?;
                return Err(refused(
                    Refusal::Conflict,
                    &format!("{id} already asks the human this; wait for its answer"),
                ));
            }
        }
        let waiting = questions::waiting(tx, caller)?;
        if let Some((id, _)) = waiting.iter().find(|(_, task)| task.as_deref() == on) {
            return Err(refused(
                Refusal::Conflict,
                &format!("{id} already asks this; wait for its answer"),
            ));
        }
        let open = open.len() + waiting.len();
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
        questions::ask(
            tx,
            &Asking {
                agent: caller,
                task: about.as_ref(),
                name: self.name,
                text: &text,
            },
            first,
        )
    }
}

/// `POST /v1/escalations/{id}/answer`: what the agent asked answers.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct AnswerEscalationRequest {
    #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 200)))]
    pub idempotency_key: String,
    #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 20000)))]
    pub body: String,
}

/// An answer is mail: it shows only how long it is.
impl std::fmt::Debug for AnswerEscalationRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AnswerEscalationRequest")
            .field("idempotency_key", &self.idempotency_key)
            .field("body", &self.body.len())
            .finish()
    }
}

impl EdgeCheck for AnswerEscalationRequest {
    fn checked(self) -> Result<Self, Refused> {
        if !is_key(&self.idempotency_key) {
            return Err(Refused(KEY_RULE.to_owned()));
        }
        message_body(&self.body)?;
        Ok(self)
    }
}

/// An answer as it is kept under its key.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct KeptAnswer<'a> {
    caller: &'a str,
    question: &'a str,
    body: &'a str,
}

/// `POST /v1/escalations/:id/answer`: the agent a question was asked of answers it. The human
/// answers its item in the inbox instead.
pub(crate) async fn answered(
    State(core): State<RouteCore>,
    Extension(caller): Extension<Caller>,
    PathId(id): PathId,
    body: Bytes,
) -> Response {
    answer(answer_to(&core, &caller, id, &body).await)
}

async fn answer_to(
    core: &RouteCore,
    caller: &Caller,
    id: String,
    body: &[u8],
) -> Result<TaskCommandResponse, Granting> {
    let req =
        edge::<AnswerEscalationRequest>(body).map_err(|refused| Undelivered::invalid(refused.0))?;
    let Some(by) = caller.agent().cloned() else {
        return Err(refused(
            Refusal::Forbidden,
            "only the agent asked answers here: the human answers in the inbox",
        ));
    };
    core.acting_for(caller)
        .write(move |tx| {
            let kept = serde_json::to_string(&KeptAnswer {
                caller: by.as_str(),
                question: &id,
                body: &req.body,
            })?;
            once_in(tx, &req.idempotency_key, &kept, || {
                check_caller(tx, Some(&by))?;
                let event_ids = questions::answer(tx, &id, &by, &req.body)?;
                Ok(TaskCommandResponse { event_ids })
            })
        })
        .await?
}

/// `POST /v1/escalations/{id}/pass`: the agent asked passes the question on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct PassEscalationRequest {
    #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 200)))]
    pub idempotency_key: String,
    /// The agent to pass it to. Without it, the human.
    #[serde(
        default,
        deserialize_with = "bazhen_protocol::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub agent_id: Option<AgentRef>,
}

impl EdgeCheck for PassEscalationRequest {
    fn checked(self) -> Result<Self, Refused> {
        if !is_key(&self.idempotency_key) {
            return Err(Refused(KEY_RULE.to_owned()));
        }
        Ok(self)
    }
}

/// A question passed on as it is kept under its key: the agent as resolved, and none for the human.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct KeptPass<'a> {
    caller: &'a str,
    question: &'a str,
    passed_to: Option<&'a str>,
}

/// `POST /v1/escalations/:id/pass`: the agent a question was asked of passes it to another agent,
/// named by its name or id, or to the human.
pub(crate) async fn passed(
    State(core): State<RouteCore>,
    Extension(caller): Extension<Caller>,
    PathId(id): PathId,
    body: Bytes,
) -> Response {
    answer(pass_to(&core, &caller, id, &body).await)
}

async fn pass_to(
    core: &RouteCore,
    caller: &Caller,
    id: String,
    body: &[u8],
) -> Result<TaskCommandResponse, Granting> {
    let req =
        edge::<PassEscalationRequest>(body).map_err(|refused| Undelivered::invalid(refused.0))?;
    let Some(by) = caller.agent().cloned() else {
        return Err(refused(
            Refusal::Forbidden,
            "only the agent asked passes a question on",
        ));
    };
    core.acting_for(caller)
        .write(move |tx| {
            let to = match &req.agent_id {
                Some(reference) => {
                    let agent = tx.reads().resolve_agent(reference.as_str())?;
                    let agent = agent.as_deref().and_then(AgentId::parse);
                    Some(agent.ok_or_else(|| Undelivered::unnamed(reference.as_str()))?)
                }
                None => None,
            };
            let kept = serde_json::to_string(&KeptPass {
                caller: by.as_str(),
                question: &id,
                passed_to: to.as_ref().map(AgentId::as_str),
            })?;
            once_in(tx, &req.idempotency_key, &kept, || {
                check_caller(tx, Some(&by))?;
                let event_ids =
                    questions::pass_on(tx, &id, &by, to.as_ref(), &req.idempotency_key)?;
                Ok(TaskCommandResponse { event_ids })
            })
        })
        .await?
}

fn refused(refusal: Refusal, message: &str) -> Granting {
    Granting::Refused(TaskRefused {
        refusal,
        message: message.to_owned(),
    })
}
