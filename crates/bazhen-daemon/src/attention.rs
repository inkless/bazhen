//! The items for the human: what the human can do about each open one, and the routes that do it.
//! A reply reaches the agent as mail; a resend sends an undelivered message again; a dismissal
//! closes the item, and the layer that raised it may tell the agent so. Each closes its item in the
//! transaction that queues the mail, so no crash leaves a reply sent and its item open, or the item
//! closed with nothing sent.
//!
//! An answer to an approval goes to the hook its harness holds, or to the request of its harness's
//! server, once the item is claimed and the answer committed, in the one job on the store's writer
//! that claims it: that job runs to its end whether or not the route's caller stays, so an answer
//! recorded is an answer sent. A reply to a question a server asked is that request's answer, not
//! mail. A server's request is answered on the connection it came on, so only while that is open.

use std::sync::Arc;
use std::time::Duration;

use axum::Extension;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use bazhen_harness::{Answer, HarnessId, Harnesses, Pending, Resolution};
use bazhen_protocol::agents::AgentState;
use bazhen_protocol::daemon::ErrorCode;
use bazhen_protocol::edge::edge;
use bazhen_protocol::ids::{AgentId, AttentionId};
use bazhen_protocol::mail::{
    AnswerAttentionRequest, AnswerAttentionResponse, AttentionAction, AttentionKind,
    DismissAttentionRequest, DismissAttentionResponse, MailboxState, ReplyAttentionRequest,
    ReplyAttentionResponse, ResendAttentionRequest, ResendAttentionResponse,
};
use bazhen_protocol::mail_events::{ApprovalDecision, AttentionClosedReason};
use bazhen_protocol::text::trim;
use bazhen_store::{
    AppendError, AttentionItem, AttentionView, Kinds, NewMail, OnceError, OpenAttention,
    Writer as StoreWriter,
};
use sha2::{Digest as _, Sha256};

use crate::agents::Agents;
use crate::callers::{Caller, caller_of};
use crate::channel::rpc::Rpc;
use crate::devices::{control_or_format, whole};
use crate::hooks::approvals::{Approvals, Begun, Entry, Responder, ServerHold};
use crate::mail::{Queued, Sending, length, queue_written, refusal};
use crate::routes::{PathId, Shared, fail, internal};

/// Agents gone for good: mail can't reach them, so a reply can't either.
const GONE: [&str; 3] = ["closing", "closed", "failed"];

/// What `/v1/state` asks of the daemon about each open item, from the requests the hooks hold.
/// An approval read as held may be claimed by the time an answer comes, which is then refused.
pub(crate) struct Inbox(pub(crate) Arc<Approvals>, pub(crate) Arc<Kinds>);

impl AttentionView for Inbox {
    fn attention_actions(&self, item: &OpenAttention<'_>) -> Vec<AttentionAction> {
        actions(item.kind, item.agent_state, self.0.held(item.id), &self.1)
    }
}

/// What the human can do about an open item of `kind`, whose agent is in `state`. An approval or a
/// question is settled only through the harness request it stands behind, or in the agent's
/// terminal: an approval whose request is `held` takes allow or deny, a question whose request is
/// held takes the human's text, and one not held only the TUI. A layer's kind, in `kinds`, takes
/// what it was declared with, a reply only while its agent takes mail.
fn actions(
    kind: &AttentionKind,
    state: Option<&str>,
    held: bool,
    kinds: &Kinds,
) -> Vec<AttentionAction> {
    use AttentionAction::{Allow, Deny, Dismiss, Reply, Resend};
    let gone = state.is_none_or(|state| GONE.contains(&state));
    match kind {
        AttentionKind::Unknown(name) if let Some(spec) = kinds.attention(name) => spec
            .actions
            .iter()
            .copied()
            .filter(|action| !(gone && *action == Reply))
            .collect(),
        AttentionKind::Approval if held => vec![Allow, Deny],
        AttentionKind::Question if held => vec![Reply],
        AttentionKind::Approval | AttentionKind::Question => Vec::new(),
        // Only its terminal answers it; mail would wait behind the very dialog or turn it is about.
        AttentionKind::StuckStarting | AttentionKind::Quiet | AttentionKind::Unknown(_) => {
            vec![Dismiss]
        }
        _ if gone => vec![Dismiss],
        AttentionKind::Undeliverable => vec![Reply, Resend, Dismiss],
        _ => vec![Reply, Dismiss],
    }
}

/// Why a verb did nothing.
#[derive(Debug)]
enum Refusal {
    Invalid(String),
    /// No item could be by that id.
    NotFound(String),
    /// The caller may not answer.
    Forbidden(String),
    /// The harness can't take the answer now: the request's server has gone.
    Gone,
    /// No item by that id is open.
    Closed(String),
    /// The item doesn't offer the action now.
    Refused {
        id: String,
        action: AttentionAction,
    },
    Mail(Sending),
    Unavailable,
    Internal(String),
}

impl From<Sending> for Refusal {
    fn from(err: Sending) -> Self {
        Self::Mail(err)
    }
}

impl From<OnceError> for Refusal {
    fn from(err: OnceError) -> Self {
        Self::Mail(Sending::from(err))
    }
}

impl From<rusqlite::Error> for Refusal {
    fn from(err: rusqlite::Error) -> Self {
        Self::Internal(err.to_string())
    }
}

impl From<AppendError> for Refusal {
    fn from(err: AppendError) -> Self {
        Self::Internal(err.to_string())
    }
}

/// The open item `id`, if it offers `action` now, with what the hooks hold in `approvals`.
fn offering(
    w: &StoreWriter<'_>,
    approvals: &Approvals,
    kinds: &Kinds,
    id: &str,
    action: AttentionAction,
) -> Result<AttentionItem, Refusal> {
    let item = w
        .reads()
        .attention_item(id)?
        .filter(|item| item.open)
        .ok_or_else(|| Refusal::Closed(id.to_owned()))?;
    let state = item.agent_state.map(AgentState::as_str);
    if !actions(&item.kind, state, approvals.held(&item.id), kinds).contains(&action) {
        return Err(Refusal::Refused {
            id: id.to_owned(),
            action,
        });
    }
    Ok(item)
}

/// The request a verb's key is kept for, as the inbox keeps it.
fn kept(id: &str, verb: &str, value: &serde_json::Value) -> String {
    serde_json::json!({ "attention": id, verb: value }).to_string()
}

/// How long a server may take over a denial's reason before the denial goes without it.
const TELL_WAIT: Duration = Duration::from_secs(3);

/// What an answer's key is kept for: its decision, and with a reason, a digest of it, since the
/// words are kept nowhere.
fn kept_answer(id: &str, req: &AnswerAttentionRequest) -> String {
    let decision = serde_json::to_value(req.decision).unwrap_or_default();
    let value = match &req.reason {
        None => decision,
        Some(reason) => {
            let digest = format!("{:x}", Sha256::digest(reason.as_bytes()));
            serde_json::json!({ "is": decision, "reasonSha256": digest })
        }
    };
    kept(id, "decision", &value)
}

/// The actor the answer of `caller`, as the guard read it on the socket or over HTTP, is recorded
/// by, where it may answer at all: the human may; an agent may not answer what it asks.
fn may_answer(caller: Option<&AgentId>) -> Result<&'static str, Refusal> {
    match caller {
        None => Ok("user"),
        Some(agent) => Err(Refusal::Forbidden(format!(
            "agent {agent} can't answer an attention item"
        ))),
    }
}

/// `POST /v1/attention/:id/answer`: the human's decision on an approval its harness waits on.
/// The reply is built before the item is claimed, from the agent's harness, and sent once the
/// answer commits; a repeat of the request answers what the first did and sends nothing.
pub(crate) async fn answer(
    State(shared): State<Shared>,
    PathId(id): PathId,
    caller: Option<Extension<Caller>>,
    body: Bytes,
) -> Response {
    let caller = caller_of(caller);
    let answer = match edge::<AnswerAttentionRequest>(&body) {
        Ok(req) => answered(&shared, id, caller.as_ref(), req).await,
        Err(refused) => Err(Refusal::Invalid(refused.0)),
    };
    respond(answer)
}

/// Runs the answer on the agents' tracker, so it ends whether or not its caller stays.
async fn answered(
    shared: &Shared,
    id: String,
    caller: Option<&AgentId>,
    req: AnswerAttentionRequest,
) -> Result<AnswerAttentionResponse, Refusal> {
    let attention = AttentionId::parse(&id).ok_or_else(|| Refusal::NotFound(id.clone()))?;
    let actor = may_answer(caller)?;
    let agents = shared.agents.clone().ok_or(Refusal::Unavailable)?;
    let deciding = decided(shared.clone(), Arc::clone(&agents), attention, actor, req);
    agents
        .spawn(deciding)
        .await
        .map_err(|err| Refusal::Internal(format!("an answer {}", crate::joined::ended(&err))))?
}

/// The answer `req` gives the item `attention`: one at a time for an item, so nothing is said to
/// the agent for an answer another one beats. A repeat waits for the first, then answers as it did.
async fn decided(
    shared: Shared,
    agents: Arc<Agents>,
    attention: AttentionId,
    actor: &'static str,
    req: AnswerAttentionRequest,
) -> Result<AnswerAttentionResponse, Refusal> {
    let id = attention.as_str().to_owned();
    let action = match req.decision {
        ApprovalDecision::Allow => AttentionAction::Allow,
        ApprovalDecision::Deny => AttentionAction::Deny,
    };
    let approvals = Arc::clone(&shared.hooks.approvals);
    let kept = kept_answer(&id, &req);
    let _answering = loop {
        match approvals.begin(&attention, &req.idempotency_key) {
            Begun::Ours(answering) => break answering,
            Begun::Underway(done) => done.cancelled().await,
            Begun::Another => {
                let prior = replayed(&shared, &req.idempotency_key, &kept).await?;
                return prior.ok_or(Refusal::Refused { id, action });
            }
        }
    };
    let mut told_on = None;
    if let Some(reason) = &req.reason
        && approvals.held_by_server(&attention)
    {
        if let Some(prior) = replayed(&shared, &req.idempotency_key, &kept).await? {
            return Ok(prior);
        }
        told_on = told(&agents, &approvals, &attention, reason).await;
    }
    let kinds = shared.store.kinds();
    let with = Resolution::Decision(req.decision, req.reason.as_deref());
    let reply = built(&shared, &approvals, &attention, with).await?;
    let decision = req.decision;
    let reasoned = req.reason.is_some();
    let given = move |given: bool| reasoned.then_some(given);
    shared
        .store
        .run(move |store| {
            let (mut claimed, mut result) = (None, None);
            let outcome = store.once(&req.idempotency_key, &kept, |w| {
                let item = offering(w, &approvals, &kinds, &id, action)?;
                let refused = || Refusal::Refused {
                    id: id.clone(),
                    action,
                };
                let entry = approvals.claim(&attention).ok_or_else(refused)?;
                let entry = claimed.insert(entry);
                let (event, reason_given) = match &entry.responder {
                    // Only a hook whose reply was built before the claim is answered, and only
                    // while its agent runs to read it.
                    Some(Responder::Hook(hook))
                        if reply.is_some() && !hook.is_closed() && !ended(item.agent_state) =>
                    {
                        let given = given(true);
                        (
                            w.answer_attention(&attention, decision, given, actor)?,
                            given,
                        )
                    }
                    Some(Responder::Server(hold)) if hold.on.open() => {
                        let given = given(told_on.is_some_and(|on| on.same(&hold.on)));
                        let event = w.answer_attention(&attention, decision, given, actor)?;
                        // Last, as the harness forgets the request once it answers it.
                        let with = Resolution::Decision(decision, None);
                        let answered = server_result(&agents, entry, hold, with);
                        result = Some(answered.ok_or_else(refused)?);
                        (event, given)
                    }
                    _ => return Err(refused()),
                };
                Ok::<_, Refusal>(AnswerAttentionResponse {
                    event_ids: vec![event],
                    reason_given,
                })
            });
            match (claimed, &outcome) {
                (Some(entry), Ok(_)) => answer_held(entry, reply, result),
                (Some(entry), Err(_)) => approvals.put_back(attention, entry),
                (None, _) => {}
            }
            outcome
        })
        .await
        .map_err(|err| Refusal::Internal(err.to_string()))?
}

/// What the request kept as `kept` was answered under `key`, if it was.
async fn replayed(
    shared: &Shared,
    key: &str,
    kept: &str,
) -> Result<Option<AnswerAttentionResponse>, Refusal> {
    let (key, kept) = (key.to_owned(), kept.to_owned());
    shared
        .store
        .run(move |store| store.write(|w| Ok(w.replay(&key, &kept)?)))
        .await
        .map_err(|err| Refusal::Internal(err.to_string()))?
}

/// Tells the agent the item `id` is of `reason`, why it is about to be denied, on the connection
/// its server asked on, which is given back once the server took it.
async fn told(
    agents: &Agents,
    approvals: &Approvals,
    id: &AttentionId,
    reason: &str,
) -> Option<Rpc> {
    let asked = approvals.asked(id)?;
    let to = Pending::ServerRequest {
        method: &asked.method,
        key: &asked.key,
    };
    let call = agents
        .harnesses()
        .get(asked.harness)?
        .tell_reason(&to, reason)?;
    match asked
        .on
        .request_within(call.method, call.params, TELL_WAIT)
        .await
    {
        Ok(_) => Some(asked.on),
        Err(err) => {
            tracing::warn!(
                "bazhen: an agent wasn't told why its request was denied: {}",
                err.unquoted()
            );
            None
        }
    }
}

/// Whether an agent in `state` has ended, so nothing reads what its hook is answered.
fn ended(state: Option<AgentState>) -> bool {
    use AgentState::{Closed, Closing, Exited, Failed, Lost, Running, Starting, Unknown};
    match state {
        None | Some(Exited | Lost | Closing | Closed | Failed) => true,
        Some(Starting | Running | Unknown) => false,
    }
}

/// Sends what answers the claimed `entry`, its answer committed: the hook's `reply`, or the
/// server's request's `result`.
fn answer_held(
    entry: Entry,
    reply: Option<bazhen_protocol::mail::HookReply>,
    result: Option<serde_json::Value>,
) {
    match (entry.responder, reply, result) {
        // Its client may have gone already, as the human answered in the TUI.
        (Some(Responder::Hook(hook)), Some(reply), _) => drop(hook.send(reply)),
        (Some(Responder::Server(hold)), _, Some(result)) => hold.on.respond(hold.id, result),
        _ => {}
    }
}

/// The result the harness of the server that asked `entry` answers its request `hold` with,
/// none when it can't, as for a request it no longer holds.
fn server_result(
    agents: &Agents,
    entry: &Entry,
    hold: &ServerHold,
    with: Resolution<'_>,
) -> Option<serde_json::Value> {
    let harness = agents.harnesses().get(entry.served?.harness)?;
    let to = Pending::ServerRequest {
        method: &hold.method,
        key: &entry.key,
    };
    match harness.answer(&to, with) {
        Answer::Rpc(result) => rpc_result(&result),
        Answer::Hook(_) | Answer::Unavailable => None,
    }
}

/// The result an `Answer::Rpc`'s JSON text holds.
fn rpc_result(text: &str) -> Option<serde_json::Value> {
    bazhen_json::from_slice(text.as_bytes()).ok()
}

/// The reply the hook held for the item `id` gives for the decision `with`, from its agent's harness; none
/// when no hook holds it, as for an item answered, settled, never held, or held by a server, whose
/// result is built once the item is claimed.
async fn built(
    shared: &Shared,
    approvals: &Approvals,
    id: &AttentionId,
    with: Resolution<'_>,
) -> Result<Option<bazhen_protocol::mail::HookReply>, Refusal> {
    let held = approvals.held(id) && !approvals.held_by_server(id);
    let Some(agent) = approvals.agent_of(id).filter(|_| held) else {
        return Ok(None);
    };
    let agents = shared.agents.clone().ok_or(Refusal::Unavailable)?;
    let binding = shared
        .store
        .run(move |store| store.reads().agent_binding(agent.as_str()))
        .await
        .map_err(|err| Refusal::Internal(err.to_string()))??;
    let harness = binding
        .and_then(|binding| HarnessId::parse(&binding.harness))
        .and_then(|harness| agents.harnesses().get(harness));
    let Some(harness) = harness else {
        return Ok(None);
    };
    match harness.answer(&Pending::Approval, with) {
        Answer::Hook(output) => Ok(Some(bazhen_protocol::mail::HookReply {
            exit_code: output.exit_code,
            stdout: output.stdout,
            stderr: output.stderr,
            offered: Vec::new(),
        })),
        Answer::Unavailable => Err(Refusal::Gone),
        Answer::Rpc(_) => Err(Refusal::Internal(
            "the harness answered a held hook with a server's result".to_owned(),
        )),
    }
}

/// `POST /v1/attention/:id/reply`: mail to the item's agent, which closes it; for a question its
/// harness's server holds, that request's answer, the human's text, and no mail.
pub(crate) async fn reply(
    State(shared): State<Shared>,
    PathId(id): PathId,
    caller: Option<Extension<Caller>>,
    body: Bytes,
) -> Response {
    let caller = caller_of(caller);
    let replied = async {
        let req =
            edge::<ReplyAttentionRequest>(&body).map_err(|refused| Refusal::Invalid(refused.0))?;
        let actor = may_answer(caller.as_ref())?;
        let agents = shared.agents.clone().ok_or(Refusal::Unavailable)?;
        let approvals = Arc::clone(&shared.hooks.approvals);
        let kinds = shared.store.kinds();
        shared
            .store
            .run(move |store| {
                let mut queued = Vec::new();
                let kept = kept(&id, "reply", &req.body.clone().into());
                let (mut claimed, mut result) = (None, None);
                let response = store.once(&req.idempotency_key, &kept, |w| {
                    let item = offering(w, &approvals, &kinds, &id, AttentionAction::Reply)?;
                    if item.kind == AttentionKind::Question {
                        let refused = || Refusal::Refused {
                            id: id.clone(),
                            action: AttentionAction::Reply,
                        };
                        let entry = approvals.claim(&item.id).ok_or_else(refused)?;
                        let entry = claimed.insert((item.id.clone(), entry));
                        let Some(Responder::Server(hold)) = &entry.1.responder else {
                            return Err(refused());
                        };
                        if !hold.on.open() {
                            return Err(refused());
                        }
                        let replied = AttentionClosedReason::Replied;
                        let event = w.close_attention(&item.id, replied, actor)?;
                        // Last, as the harness forgets the question once it answers it.
                        let with = Resolution::Text(&req.body);
                        result =
                            Some(server_result(&agents, &entry.1, hold, with).ok_or_else(refused)?);
                        return Ok(ReplyAttentionResponse {
                            message_id: None,
                            event_ids: vec![event],
                        });
                    }
                    let (message_id, event_ids) = mail(
                        w,
                        agents.harnesses(),
                        &item,
                        NewMail::human(&req.body),
                        AttentionClosedReason::Replied,
                        &mut queued,
                    )?;
                    Ok::<_, Refusal>(ReplyAttentionResponse {
                        message_id: Some(message_id),
                        event_ids,
                    })
                });
                match (claimed, &response) {
                    (Some((_, entry)), Ok(_)) => answer_held(entry, None, result),
                    (Some((item, entry)), Err(_)) => approvals.put_back(item, entry),
                    (None, _) => {}
                }
                let response = response?;
                // Committed: handed over here, so a caller gone before the answer leaves none
                // of its mail behind.
                agents.hand(queued);
                Ok::<_, Refusal>(response)
            })
            .await
            .map_err(|err| Refusal::Internal(err.to_string()))?
    };
    respond(replied.await)
}

/// `POST /v1/attention/:id/resend`: the undelivered message's text again, as a new message to the
/// same agent, which closes the item.
pub(crate) async fn resend(
    State(shared): State<Shared>,
    PathId(id): PathId,
    body: Bytes,
) -> Response {
    let resent = async {
        let req =
            edge::<ResendAttentionRequest>(&body).map_err(|refused| Refusal::Invalid(refused.0))?;
        let agents = shared.agents.clone().ok_or(Refusal::Unavailable)?;
        let approvals = Arc::clone(&shared.hooks.approvals);
        let kinds = shared.store.kinds();
        shared
            .store
            .run(move |store| {
                let mut queued = Vec::new();
                let kept = kept(&id, "resend", &true.into());
                let response = store.once(&req.idempotency_key, &kept, |w| {
                    let item = offering(w, &approvals, &kinds, &id, AttentionAction::Resend)?;
                    let refused = || Refusal::Refused {
                        id: id.clone(),
                        action: AttentionAction::Resend,
                    };
                    let message = item.message_id.as_ref().ok_or_else(refused)?;
                    let given_up = w
                        .reads()
                        .message(message.as_str())?
                        .filter(|m| m.state == MailboxState::Undeliverable)
                        .ok_or_else(refused)?;
                    // Sent again as it was, from whoever sent it.
                    let again = NewMail {
                        body: &given_up.body,
                        sender: given_up.sender,
                        words: given_up.words.as_deref(),
                    };
                    let (message_id, event_ids) = mail(
                        w,
                        agents.harnesses(),
                        &item,
                        again,
                        AttentionClosedReason::Resent,
                        &mut queued,
                    )?;
                    Ok::<_, Refusal>(ResendAttentionResponse {
                        message_id,
                        event_ids,
                    })
                })?;
                // Committed: handed over here, as `reply` hands its mail over.
                agents.hand(queued);
                Ok::<_, Refusal>(response)
            })
            .await
            .map_err(|err| Refusal::Internal(err.to_string()))?
    };
    respond(resent.await)
}

/// `POST /v1/attention/:id/dismiss`: closes the item with no answer, and runs the hook of the layer
/// that raised it. The dismissal stands where the hook fails.
pub(crate) async fn dismiss(
    State(shared): State<Shared>,
    PathId(id): PathId,
    body: Bytes,
) -> Response {
    let dismissed = async {
        let req = edge::<DismissAttentionRequest>(&body)
            .map_err(|refused| Refusal::Invalid(refused.0))?;
        let approvals = Arc::clone(&shared.hooks.approvals);
        let kinds = shared.store.kinds();
        let (agents, on_items) = (shared.agents.clone(), shared.on_items.clone());
        shared
            .store
            .run(move |store| {
                let mut queued = Vec::new();
                let kept = kept(&id, "dismiss", &true.into());
                let response = store.once(&req.idempotency_key, &kept, |w| {
                    let item = offering(w, &approvals, &kinds, &id, AttentionAction::Dismiss)?;
                    let closed =
                        w.close_attention(&item.id, AttentionClosedReason::Dismissed, "user")?;
                    let mut event_ids = vec![closed];
                    if let Some(agents) = &agents {
                        let item = AttentionItem {
                            open: false,
                            ..item
                        };
                        let turn = (crate::layer::AttentionTurn::Dismissed, closed);
                        let harnesses = agents.harnesses();
                        event_ids.extend(on_items.run(w, harnesses, &item, turn, &mut queued)?);
                    }
                    Ok::<_, Refusal>(DismissAttentionResponse { event_ids })
                })?;
                // Committed: handed over here, as `reply` hands its mail over.
                if let Some(agents) = agents {
                    agents.hand(queued);
                }
                Ok::<_, Refusal>(response)
            })
            .await
            .map_err(|err| Refusal::Internal(err.to_string()))?
    };
    respond(dismissed.await)
}

/// Queues `body` for the item's agent and closes the item for `reason`, answering the message's
/// id and the events'.
fn mail(
    w: &StoreWriter<'_>,
    harnesses: &Harnesses,
    item: &AttentionItem,
    body: NewMail<'_>,
    reason: AttentionClosedReason,
    queued: &mut Vec<Queued>,
) -> Result<(bazhen_protocol::ids::MessageId, Vec<u64>), Refusal> {
    let sent = queue_written(w, harnesses, &item.agent, body, queued)?;
    let closed = w.close_attention(&item.id, reason, "user")?;
    let mut events = sent.event_ids;
    events.push(closed);
    Ok((sent.message_id, events))
}

/// Closes as stale the approvals and questions the daemon before this one left open: the harness
/// requests they stood behind went with its sockets.
pub(crate) async fn close_abandoned(store: &crate::writer::Writer) {
    let closed = store
        .run(|store| {
            store.write(|w| {
                let closed = w.close_abandoned()?;
                Ok::<_, AppendError>(closed)
            })
        })
        .await
        .map_err(|err| err.to_string())
        .and_then(|closed| closed.map_err(|err| err.to_string()));
    match closed {
        Ok(0) => {}
        Ok(closed) => tracing::info!("bazhen: closed {closed} items the last daemon left open"),
        Err(err) => tracing::warn!("bazhen: couldn't close the items the last daemon left: {err}"),
    }
}

fn respond<T: serde::Serialize>(answer: Result<T, Refusal>) -> Response {
    match answer {
        Ok(response) => axum::Json(response).into_response(),
        Err(Refusal::Invalid(message)) => {
            fail(StatusCode::BAD_REQUEST, ErrorCode::InvalidRequest, &message)
        }
        Err(Refusal::NotFound(id)) => fail(
            StatusCode::NOT_FOUND,
            ErrorCode::NotFound,
            &format!("no attention item can be {id}"),
        ),
        Err(Refusal::Forbidden(message)) => {
            fail(StatusCode::FORBIDDEN, ErrorCode::Forbidden, &message)
        }
        Err(Refusal::Gone) => fail(
            StatusCode::SERVICE_UNAVAILABLE,
            ErrorCode::Unavailable,
            "the request's server has gone",
        ),
        Err(Refusal::Closed(id)) => fail(
            StatusCode::CONFLICT,
            ErrorCode::Conflict,
            &format!("attention item {id} is not open"),
        ),
        Err(Refusal::Refused { id, action }) => {
            let action = serde_json::to_value(action).unwrap_or_default();
            let action = action.as_str().unwrap_or_default();
            fail(
                StatusCode::CONFLICT,
                ErrorCode::Conflict,
                &format!("attention item {id} can't be answered with {action}"),
            )
        }
        Err(Refusal::Mail(err)) => refusal(&err),
        Err(Refusal::Unavailable) => fail(
            StatusCode::SERVICE_UNAVAILABLE,
            ErrorCode::Unavailable,
            "this daemon runs no terminals",
        ),
        Err(Refusal::Internal(err)) => internal(&err),
    }
}

/// The most UTF-16 units an item for the human sums its news in.
pub const SUMMARY_MAX: usize = 500;

/// `text` as one line the inbox can show: each run of control and format characters, and of the
/// line and paragraph separators, a space, trimmed, and cut short with an ellipsis past
/// [`SUMMARY_MAX`]. TypeScript's `printable` kept the separators.
pub fn printable(text: &str) -> String {
    let mut clean = String::with_capacity(text.len());
    let mut run = false;
    for c in text.chars() {
        if control_or_format(c) || matches!(c, '\u{2028}' | '\u{2029}') {
            if !run {
                clean.push(' ');
            }
            run = true;
        } else {
            clean.push(c);
            run = false;
        }
    }
    let clean = trim(&clean);
    if length(clean) > SUMMARY_MAX {
        format!("{}…", whole(clean, SUMMARY_MAX - 1))
    } else {
        clean.to_owned()
    }
}

#[cfg(test)]
mod tests;
