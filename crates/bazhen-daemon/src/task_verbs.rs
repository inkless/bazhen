//! The task verbs' routes: each body held to the protocol at the edge, then the verb run once per
//! key in the store, which checks the caller may.

use axum::Extension;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use bazhen_core::roles::RoleBook;
use bazhen_core::task::{
    ActiveAssignment, Finish, Refusal, Subtasks, TaskRefused, TasksHeld, check_delegate,
    check_finish, check_grant, check_unassign,
};
use bazhen_harness::Harnesses;
use bazhen_protocol::daemon::ErrorCode;
use bazhen_protocol::edge::edge;
use bazhen_protocol::ids::{AgentId, AssignmentId, TaskId};
use bazhen_protocol::mail::AttentionKind;
use bazhen_protocol::mail_events::AttentionOpened;
use bazhen_protocol::names::Role;
use bazhen_protocol::roles::RoleDefinition;
use bazhen_protocol::task_events::AssignmentEndedReason;
use bazhen_protocol::tasks::{
    AddTaskNoteRequest, AssignTaskRequest, AssignTaskResponse, BroadcastMessageRequest,
    BroadcastMessageResponse, CreateTaskResponse, FinishTaskRequest, Grant as TaskGrant, SentTo,
    Skipped, Task, TaskCommandResponse, TaskDetail, TaskOutcome, UnassignTaskRequest,
};
use bazhen_protocol::text::literal;
use bazhen_store::{
    AppendError, Assigning, CreateTaskError, NewGrant, NewNote, NewTask, OnceError, Reads,
    TaskReadError, TaskVerbError, Writer as StoreWriter,
};
use serde::Serialize;

use crate::callers::{Caller, caller_of};
use crate::mail::{
    CLOSED_CALLER, GONE, Queued, Said, Sending, Wording, bazhen, queue, refusal, send_in,
    send_under, send_written_under, within_limit, worded,
};
use crate::roles::RolesNow;
use crate::routes::{PathId, Shared, fail, internal};
use crate::task_lift::lift_stranded;
use crate::task_mail::{
    Agent, CANCELLED_WITH_PARENT, Handoff, Who, assigned_mail, cancelled_mail, completed_mail,
    completed_summary, done_summary, finished_mail, line_ended_mail, unassigned_mail,
};

/// What a verb answers when the store did nothing: the status the TypeScript daemon gave each.
fn refused(err: &TaskVerbError) -> Response {
    let (status, code) = match err {
        TaskVerbError::NoTask(_) | TaskVerbError::NoCaller(_) => {
            (StatusCode::NOT_FOUND, ErrorCode::NotFound)
        }
        TaskVerbError::Refused(refused) => match refused.refusal {
            Refusal::Forbidden => (StatusCode::FORBIDDEN, ErrorCode::Forbidden),
            Refusal::Conflict => (StatusCode::CONFLICT, ErrorCode::Conflict),
        },
        TaskVerbError::Once(OnceError::Conflict(key)) => {
            return fail(
                StatusCode::CONFLICT,
                ErrorCode::Conflict,
                &format!("idempotency key {key} was first used for a different request"),
            );
        }
        TaskVerbError::Once(_)
        | TaskVerbError::Append(_)
        | TaskVerbError::Read(_)
        | TaskVerbError::Json(_)
        | TaskVerbError::Sqlite(_) => return internal(err),
    };
    fail(status, code, &err.to_string())
}

fn no_task(id: &str) -> Response {
    fail(
        StatusCode::NOT_FOUND,
        ErrorCode::NotFound,
        &format!("no task {id}"),
    )
}

/// `POST /v1/tasks/:id/notes`: a note on the task from the human, its owner or an agent on it.
pub(crate) async fn note(
    State(shared): State<Shared>,
    caller: Option<Extension<Caller>>,
    PathId(id): PathId,
    body: Bytes,
) -> Response {
    let req = match edge::<AddTaskNoteRequest>(&body) {
        Ok(req) => req,
        Err(refused) => {
            return fail(
                StatusCode::BAD_REQUEST,
                ErrorCode::InvalidRequest,
                &refused.0,
            );
        }
    };
    let Some(task) = TaskId::parse(&id) else {
        return no_task(&id);
    };
    let note = NewNote {
        caller: caller_of(caller),
        task,
        key: req.idempotency_key,
        text: req.text,
        handoff: req.handoff == Some(true),
    };
    match shared.store.run(move |store| store.note_task(&note)).await {
        Ok(Ok(noted)) => axum::Json(noted).into_response(),
        Ok(Err(err)) => refused(&err),
        Err(err) => internal(&err),
    }
}

/// Why a verb that gives an agent work did nothing.
#[derive(Debug)]
pub(crate) enum Granting {
    NoTask(String),
    /// The calling agent is gone, or was never there.
    NoCaller(AgentId),
    NoRole(Role),
    /// The agent to be given the work is gone, or was never there.
    NoAgent(String),
    Refused(TaskRefused),
    /// The task wasn't made.
    Create(CreateTaskError),
    /// Its mail wasn't sent, nor anything else recorded, as a send's refusal says.
    Send(Sending),
    /// The agent it would go to wasn't launched, as a launch's refusal says.
    Launch(crate::agents::AgentError),
}

impl Granting {
    /// What its answer says, which an escalation about it quotes as well.
    pub(crate) fn message(&self) -> String {
        match self {
            Self::NoTask(id) => format!("no task {id}"),
            Self::NoCaller(agent) => format!("no agent {agent} that is open"),
            Self::NoRole(role) => format!("no role is defined as {role}: bazhen roles lists them"),
            Self::NoAgent(agent) => format!("no agent {agent} that can take a task"),
            Self::Refused(refused) => refused.to_string(),
            Self::Create(CreateTaskError::Once(OnceError::Conflict(key))) => {
                format!("idempotency key {key} was first used for a different request")
            }
            Self::Create(err) => err.to_string(),
            Self::Send(err) => err.to_string(),
            Self::Launch(err) => err.to_string(),
        }
    }
}

impl From<CreateTaskError> for Granting {
    fn from(err: CreateTaskError) -> Self {
        match err {
            CreateTaskError::Refused(refused) => Self::Refused(refused),
            err => Self::Create(err),
        }
    }
}

impl From<Sending> for Granting {
    fn from(err: Sending) -> Self {
        Self::Send(err)
    }
}

impl From<TaskRefused> for Granting {
    fn from(err: TaskRefused) -> Self {
        Self::Refused(err)
    }
}

impl From<OnceError> for Granting {
    fn from(err: OnceError) -> Self {
        Self::Send(Sending::Once(err))
    }
}

impl From<rusqlite::Error> for Granting {
    fn from(err: rusqlite::Error) -> Self {
        Self::Send(Sending::from(err))
    }
}

impl From<AppendError> for Granting {
    fn from(err: AppendError) -> Self {
        Self::Send(Sending::from(err))
    }
}

impl From<TaskReadError> for Granting {
    fn from(err: TaskReadError) -> Self {
        Self::Send(Sending::Internal(err.to_string()))
    }
}

impl From<serde_json::Error> for Granting {
    fn from(err: serde_json::Error) -> Self {
        Self::Send(Sending::Internal(err.to_string()))
    }
}

/// The protocol's error for a verb that gave no one work, in the TypeScript daemon's words.
fn granting(err: Granting) -> Response {
    let message = err.message();
    match err {
        Granting::NoTask(_)
        | Granting::NoCaller(_)
        | Granting::NoAgent(_)
        | Granting::Create(CreateTaskError::NoParent(_) | CreateTaskError::NoCaller(_)) => {
            fail(StatusCode::NOT_FOUND, ErrorCode::NotFound, &message)
        }
        Granting::NoRole(_) => fail(StatusCode::BAD_REQUEST, ErrorCode::InvalidRequest, &message),
        Granting::Refused(refused) => {
            let (status, code) = match refused.refusal {
                Refusal::Forbidden => (StatusCode::FORBIDDEN, ErrorCode::Forbidden),
                Refusal::Conflict => (StatusCode::CONFLICT, ErrorCode::Conflict),
            };
            fail(status, code, &message)
        }
        Granting::Create(CreateTaskError::ParentClosed(_)) => {
            fail(StatusCode::CONFLICT, ErrorCode::Conflict, &message)
        }
        Granting::Create(CreateTaskError::Once(err)) => refusal(&Sending::Once(err)),
        Granting::Create(err) => refusal(&Sending::Internal(err.to_string())),
        Granting::Send(err) => refusal(&err),
        Granting::Launch(err) => crate::agent_routes::refusal(&err),
    }
}

/// The assignment as the TypeScript daemon kept it under its key, its agent as resolved.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct KeptAssign<'a> {
    caller: Option<&'a str>,
    task_id: &'a str,
    agent_id: &'a str,
    role: &'a str,
}

/// `POST /v1/tasks/:id/assign`: a role on the task for an agent, which is mailed its brief. The
/// agent is named by its id or its live name, resolved before the key is replayed.
pub(crate) async fn assign(
    State(shared): State<Shared>,
    caller: Option<Extension<Caller>>,
    PathId(id): PathId,
    body: Bytes,
) -> Response {
    let assigned = async {
        let req =
            edge::<AssignTaskRequest>(&body).map_err(|refused| Sending::Invalid(refused.0))?;
        let run = shared.agents.clone().ok_or(Sending::Unavailable)?;
        let task = TaskId::parse(&id).ok_or_else(|| Granting::NoTask(id.clone()))?;
        let caller = caller_of(caller);
        let roles = shared.roles.current();
        let response = shared
            .store
            .run(move |store| {
                let reference = req.agent_id.as_str();
                let agent = store
                    .reads()
                    .resolve_agent(reference)?
                    .ok_or_else(|| Sending::Unnamed(reference.to_owned()))?;
                let kept = serde_json::to_string(&KeptAssign {
                    caller: caller.as_ref().map(AgentId::as_str),
                    task_id: task.as_str(),
                    agent_id: &agent,
                    role: req.role.as_str(),
                })?;
                let mut queued = Vec::new();
                let response = store.once(&req.idempotency_key, &kept, |w| {
                    check_caller(w.reads(), caller.as_ref())?;
                    if roles.book.get(&req.role).is_none() {
                        return Err(Granting::NoRole(req.role.clone()));
                    }
                    let grant = Grant {
                        caller: caller.as_ref(),
                        task: &task,
                        agent: &agent,
                        role: &req.role,
                        roles: &roles,
                        key: &req.idempotency_key,
                        under: Under::Checked,
                    };
                    grant.record(w, run.harnesses(), &mut queued)
                })?;
                // Committed: handed over here, so a caller gone before the answer leaves none
                // of its mail behind.
                run.hand(queued);
                Ok::<_, Granting>(response)
            })
            .await
            .map_err(|err| Sending::Internal(err.to_string()))??;
        Ok::<_, Granting>(response)
    };
    match assigned.await {
        Ok(response) => axum::Json(response).into_response(),
        Err(err) => granting(err),
    }
}

/// What a broadcast is kept under its key as, in the order the TypeScript daemon kept it, so a key
/// a broadcast used there is the same request here.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct KeptBroadcast<'a> {
    caller: Option<&'a str>,
    task_id: &'a str,
    body: &'a str,
}

/// `POST /v1/tasks/:id/messages`: one message to each of the task's active assignees but the
/// sender, as the sender's own send to each would be, under the request's key and the assignee's.
/// Whoever may send to each may send to them all: an agent need not be on the task. An assignee
/// that takes no mail now is skipped and named; any other refusal sends no one anything.
pub(crate) async fn broadcast(
    State(shared): State<Shared>,
    caller: Option<Extension<Caller>>,
    PathId(id): PathId,
    body: Bytes,
) -> Response {
    let sent = async {
        let req = edge::<BroadcastMessageRequest>(&body)
            .map_err(|refused| Sending::Invalid(refused.0))?;
        let run = shared.agents.clone().ok_or(Sending::Unavailable)?;
        let task = TaskId::parse(&id).ok_or_else(|| Granting::NoTask(id.clone()))?;
        let from = worded(&shared.mail, caller_of(caller)).await?;
        shared
            .store
            .run(move |store| {
                let kept = serde_json::to_string(&KeptBroadcast {
                    caller: from.as_ref().map(|from| from.caller.as_str()),
                    task_id: task.as_str(),
                    body: &req.body,
                })?;
                let mut fresh = Vec::new();
                let response = store.once(&req.idempotency_key, &kept, |w| {
                    broadcast_in(w, run.harnesses(), from.as_ref(), &task, &req, &mut fresh)
                })?;
                // Committed: handed over here, so a caller gone before the answer leaves none
                // of its mail behind.
                run.hand(fresh);
                Ok::<_, Granting>(response)
            })
            .await
            .map_err(|err| Sending::Internal(err.to_string()))?
    };
    match sent.await {
        Ok(response) => axum::Json(response).into_response(),
        Err(err) => granting(err),
    }
}

/// The broadcast `req` on `task` from the human, or from the agent `from`, in its write.
fn broadcast_in(
    w: &StoreWriter<'_>,
    harnesses: &Harnesses,
    from: Option<&Wording>,
    task: &TaskId,
    req: &BroadcastMessageRequest,
    fresh: &mut Vec<Queued>,
) -> Result<BroadcastMessageResponse, Granting> {
    let caller = from.map(|from| &from.caller);
    let reads = w.reads();
    check_caller(reads, caller)?;
    let no_task = || Granting::NoTask(task.as_str().to_owned());
    let view = reads.task_view(task)?.ok_or_else(no_task)?;
    // Each once, in the order they were given the task.
    let mut to: Vec<AgentId> = Vec::new();
    for active in view.active {
        if Some(&active.agent_id) != caller && !to.contains(&active.agent_id) {
            to.push(active.agent_id);
        }
    }
    if to.is_empty() {
        return Err(Granting::Refused(TaskRefused {
            refusal: Refusal::Conflict,
            message: format!("task {task} has no one else on it to send to"),
        }));
    }
    let named = reads.task(task)?.ok_or_else(no_task)?;
    // Said, so each reader knows the others on the task have it too, and answers once.
    let title = literal(&named.title);
    let told = format!(
        "To everyone on task {} ({title}):\n\n{}",
        named.id, req.body
    );
    let everyone = format!("to everyone on task {} ({title})", named.id);
    let mut answer = BroadcastMessageResponse {
        sent: Vec::new(),
        skipped: Vec::new(),
        event_ids: Vec::new(),
    };
    for agent in to {
        let key = format!("{}:{agent}", req.idempotency_key);
        let sent = match from {
            None => send_written_under(w, harnesses, &agent, &key, (&told, &req.body), fresh),
            Some(from) => {
                let said = Said {
                    caller: &from.caller,
                    body: &req.body,
                    to: Some(&everyone),
                };
                send_in(w, harnesses, &from.wording, &agent, &key, said, fresh)
            }
        };
        match sent {
            Ok(sent) => {
                answer.sent.push(SentTo {
                    agent_id: agent,
                    message_id: sent.message_id,
                });
                answer.event_ids.extend(sent.event_ids);
            }
            // Refused before anything was written for it (`send_in`), so the write goes on. A
            // caller the store has no record of to name its mail by is refused here for each
            // assignee, as the TypeScript daemon refused it, so every one is skipped.
            Err(err @ (Sending::NoAgent(_) | Sending::Gone { .. })) => {
                answer.skipped.push(Skipped {
                    agent_id: agent,
                    reason: err.to_string(),
                });
            }
            Err(err) => return Err(err.into()),
        }
    }
    Ok(answer)
}

/// Makes a task for its caller, and grants the role `assign` asks for on it in the same write. The
/// agent is resolved by name or id before the key is replayed, as the TypeScript daemon's route
/// resolved it. An agent's subtask is granted under the assignment it was delegated from.
pub(crate) async fn create(shared: Shared, task: NewTask, assign: Option<TaskGrant>) -> Response {
    let made = async {
        let run = match assign {
            Some(_) => Some(shared.agents.clone().ok_or(Sending::Unavailable)?),
            None => None,
        };
        let roles = shared.roles.current();
        let response = shared
            .store
            .run(move |store| {
                let agent = match &assign {
                    Some(grant) => {
                        let reference = grant.agent_id.as_str();
                        let agent = store.reads().resolve_agent(reference)?;
                        Some(agent.ok_or_else(|| Sending::Unnamed(reference.to_owned()))?)
                    }
                    None => None,
                };
                let assigning =
                    assign
                        .as_ref()
                        .zip(agent.as_deref())
                        .map(|(grant, agent)| Assigning {
                            agent_id: agent,
                            role: grant.role.as_str(),
                        });
                let kept = task.request_text_assigning(assigning.as_ref())?;
                let mut queued = Vec::new();
                let response = store.once(&task.key, &kept, |w| {
                    let made = w.create_task(&task, &roles.book)?;
                    let (Some(grant), Some(agent), Some(run)) = (&assign, &agent, &run) else {
                        return Ok(CreateTaskResponse {
                            task_id: made.task_id,
                            assignment_id: None,
                            event_ids: vec![made.event],
                        });
                    };
                    if roles.book.get(&grant.role).is_none() {
                        return Err(Granting::NoRole(grant.role.clone()));
                    }
                    let granted = Grant {
                        caller: task.caller.as_ref(),
                        task: &made.task_id,
                        agent,
                        role: &grant.role,
                        roles: &roles,
                        key: &task.key,
                        under: match (&task.parent, &task.caller) {
                            (Some(parent), Some(by)) => Under::Delegated { parent, by },
                            _ => Under::Checked,
                        },
                    }
                    .record(w, run.harnesses(), &mut queued)?;
                    let mut event_ids = vec![made.event];
                    event_ids.extend(granted.event_ids);
                    Ok(CreateTaskResponse {
                        task_id: made.task_id,
                        assignment_id: Some(granted.assignment_id),
                        event_ids,
                    })
                })?;
                // Committed: handed over here, as `assign` hands its mail over.
                if let Some(run) = &run {
                    run.hand(queued);
                }
                Ok::<_, Granting>(response)
            })
            .await
            .map_err(|err| Sending::Internal(err.to_string()))??;
        Ok::<_, Granting>(response)
    };
    match made.await {
        Ok(response) => axum::Json(response).into_response(),
        Err(err) => granting(err),
    }
}

/// The unassign as the TypeScript daemon kept it under its key.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct KeptUnassign<'a> {
    caller: Option<&'a str>,
    task_id: &'a str,
    assignment_id: &'a str,
}

/// `POST /v1/tasks/:id/unassign`: takes an assignment away, and with it every one granted under
/// it. Its agent is told, and so is each agent under it; the subtasks it held move up.
pub(crate) async fn unassign(
    State(shared): State<Shared>,
    caller: Option<Extension<Caller>>,
    PathId(id): PathId,
    body: Bytes,
) -> Response {
    let unassigned = async {
        let req =
            edge::<UnassignTaskRequest>(&body).map_err(|refused| Sending::Invalid(refused.0))?;
        let run = shared.agents.clone().ok_or(Sending::Unavailable)?;
        let task = TaskId::parse(&id).ok_or_else(|| Granting::NoTask(id.clone()))?;
        let assignment = AssignmentId::parse(&req.assignment_id)
            .ok_or_else(|| Sending::Invalid(format!("no assignment {}", req.assignment_id)))?;
        let caller = caller_of(caller);
        let response = shared
            .store
            .run(move |store| {
                let kept = serde_json::to_string(&KeptUnassign {
                    caller: caller.as_ref().map(AgentId::as_str),
                    task_id: task.as_str(),
                    assignment_id: assignment.as_str(),
                })?;
                let mut queued = Vec::new();
                let response = store.once(&req.idempotency_key, &kept, |w| {
                    let taking = Taking {
                        caller: caller.as_ref(),
                        task: &task,
                        assignment: &assignment,
                    };
                    taking.record(w, run.harnesses(), &mut queued)
                })?;
                // Committed: handed over here, as `assign` hands its mail over.
                run.hand(queued);
                Ok::<_, Granting>(response)
            })
            .await
            .map_err(|err| Sending::Internal(err.to_string()))??;
        Ok::<_, Granting>(response)
    };
    match unassigned.await {
        Ok(response) => axum::Json(response).into_response(),
        Err(err) => granting(err),
    }
}

/// An assignment a verb takes away, from its task.
struct Taking<'a> {
    caller: Option<&'a AgentId>,
    task: &'a TaskId,
    assignment: &'a AssignmentId,
}

impl Taking<'_> {
    /// Ends the assignment, tells its agent and each agent whose assignment ended with it, then
    /// moves up the subtasks that leaves stranded (`unassign`).
    fn record(
        &self,
        w: &StoreWriter<'_>,
        harnesses: &Harnesses,
        queued: &mut Vec<Queued>,
    ) -> Result<TaskCommandResponse, Granting> {
        let reads = w.reads();
        check_caller(reads, self.caller)?;
        let no_task = || Granting::NoTask(self.task.as_str().to_owned());
        let view = reads.task_view(self.task)?.ok_or_else(no_task)?;
        let granters = reads.granters(self.assignment)?;
        check_unassign(&view, self.caller, self.assignment, &granters)?;
        let target = view
            .active
            .iter()
            .find(|a| a.id == *self.assignment)
            .map(|a| a.agent_id.clone());
        let under = reads.active_under(std::slice::from_ref(self.assignment))?;
        let ended = w.end_assignment(
            self.caller,
            self.assignment,
            AssignmentEndedReason::Unassigned,
        )?;
        let task = reads.task(self.task)?.ok_or_else(no_task)?;
        let caller_name = name_of(reads, self.caller)?;
        let from = self.caller.map(|id| Agent {
            id,
            name: &caller_name,
        });
        let mut to: Vec<Tell> = target
            .into_iter()
            .map(|agent| Tell {
                body: unassigned_mail(&task, from),
                agent,
            })
            .collect();
        for a in under {
            let on = reads.task(&a.task_id)?.ok_or_else(no_task)?;
            to.push(Tell {
                body: line_ended_mail(&on),
                agent: a.agent_id,
            });
        }
        let mut event_ids = vec![ended];
        event_ids.extend(tell(w, harnesses, to, self.caller, queued)?);
        let lifted = lift_stranded(w, harnesses, queued)?;
        if lifted.outran {
            return Err(Sending::Internal(
                "subtasks were still stranded after lifting every level".to_owned(),
            )
            .into());
        }
        event_ids.extend(lifted.event_ids);
        Ok(TaskCommandResponse { event_ids })
    }
}

/// The finish as the TypeScript daemon kept it under its key.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct KeptFinish<'a> {
    caller: Option<&'a str>,
    task_id: &'a str,
    outcome: TaskOutcome,
    note: Option<&'a str>,
    cascade: bool,
}

/// `POST /v1/tasks/:id/finish`: ends the task, and with it every assignment on it, or for a
/// worker only its own part. Who gave the work out and who was still on it are told; with
/// `cascade`, its open subtasks are cancelled with it. What that leaves stranded moves up.
pub(crate) async fn finish(
    State(shared): State<Shared>,
    caller: Option<Extension<Caller>>,
    PathId(id): PathId,
    body: Bytes,
) -> Response {
    let finished = async {
        let req =
            edge::<FinishTaskRequest>(&body).map_err(|refused| Sending::Invalid(refused.0))?;
        let run = shared.agents.clone().ok_or(Sending::Unavailable)?;
        let task = TaskId::parse(&id).ok_or_else(|| Granting::NoTask(id.clone()))?;
        let caller = caller_of(caller);
        let roles = shared.roles.current();
        let response = shared
            .store
            .run(move |store| {
                let cascade = req.cascade == Some(true);
                let kept = serde_json::to_string(&KeptFinish {
                    caller: caller.as_ref().map(AgentId::as_str),
                    task_id: task.as_str(),
                    outcome: req.outcome,
                    note: req.note.as_deref(),
                    cascade,
                })?;
                let mut queued = Vec::new();
                let response = store.once(&req.idempotency_key, &kept, |w| {
                    let finishing = Finishing {
                        caller: caller.as_ref(),
                        task: &task,
                        outcome: req.outcome,
                        note: req.note.as_deref(),
                        subtasks: if cascade {
                            Subtasks::CancelWithIt
                        } else {
                            Subtasks::Refuse
                        },
                        book: &roles.book,
                    };
                    finishing.record(w, run.harnesses(), &mut queued)
                })?;
                // Committed: handed over here, as `assign` hands its mail over.
                run.hand(queued);
                Ok::<_, Granting>(response)
            })
            .await
            .map_err(|err| Sending::Internal(err.to_string()))??;
        Ok::<_, Granting>(response)
    };
    match finished.await {
        Ok(response) => axum::Json(response).into_response(),
        Err(err) => granting(err),
    }
}

/// A task a verb finishes, as its caller asks.
struct Finishing<'a> {
    caller: Option<&'a AgentId>,
    task: &'a TaskId,
    outcome: TaskOutcome,
    note: Option<&'a str>,
    subtasks: Subtasks,
    book: &'a RoleBook,
}

impl Finishing<'_> {
    /// Finishes the task, or the caller's part in it, then moves up the subtasks that leaves
    /// stranded, all in one write: a step that fails undoes the finish, which its caller can try
    /// again, so no giver goes untold of a finish that was recorded (`finish`).
    fn record(
        &self,
        w: &StoreWriter<'_>,
        harnesses: &Harnesses,
        queued: &mut Vec<Queued>,
    ) -> Result<TaskCommandResponse, Granting> {
        let reads = w.reads();
        check_caller(reads, self.caller)?;
        let view = reads
            .task_view(self.task)?
            .ok_or_else(|| no_such(self.task))?;
        let finish = check_finish(&view, self.caller, self.outcome, self.subtasks, self.book)?;
        let task = reads.task(self.task)?.ok_or_else(|| no_such(self.task))?;
        let caller_name = name_of(reads, self.caller)?;
        let from = self.caller.map(|id| Agent {
            id,
            name: &caller_name,
        });
        within_limit(&finished_mail(&task, self.outcome, from, self.note))?;
        let mut event_ids = match finish {
            Finish::Assignment(own) => {
                let giver = reads.granters(&own.id)?.into_iter().next();
                let giver = giver.or_else(|| view.owner_agent_id.clone());
                self.complete(w, harnesses, &task, own, giver, queued)?
            }
            Finish::Task => self.end_with_subtasks(w, harnesses, from, queued)?,
        };
        let lifted = lift_stranded(w, harnesses, queued)?;
        if lifted.outran {
            return Err(Sending::Internal(
                "subtasks were still stranded after lifting every level".to_owned(),
            )
            .into());
        }
        event_ids.extend(lifted.event_ids);
        Ok(TaskCommandResponse { event_ids })
    }

    /// A worker's part done: its assignment ends, and with it those granted under it, who are
    /// told their line has ended. Whoever gave the part out hears; the human, through the inbox.
    fn complete(
        &self,
        w: &StoreWriter<'_>,
        harnesses: &Harnesses,
        task: &Task,
        own: &ActiveAssignment,
        giver: Option<AgentId>,
        queued: &mut Vec<Queued>,
    ) -> Result<Vec<u64>, Granting> {
        let reads = w.reads();
        let worker_name = name_of(reads, Some(&own.agent_id))?;
        let worker = Agent {
            id: &own.agent_id,
            name: &worker_name,
        };
        let body = completed_mail(task, worker, self.note);
        within_limit(&body)?;
        let under = reads.active_under(std::slice::from_ref(&own.id))?;
        let ended = w.end_assignment(self.caller, &own.id, AssignmentEndedReason::Completed)?;
        let mut to = Vec::new();
        match giver {
            Some(agent) => to.push(Tell { agent, body }),
            None => task_done(
                w,
                &own.agent_id,
                &task.id,
                completed_summary(task, worker, self.note),
            )?,
        }
        for a in under {
            let on = reads.task(&a.task_id)?.ok_or_else(|| no_such(&a.task_id))?;
            to.push(Tell {
                body: line_ended_mail(&on),
                agent: a.agent_id,
            });
        }
        let mut event_ids = vec![ended];
        event_ids.extend(tell(w, harnesses, to, self.caller, queued)?);
        Ok(event_ids)
    }

    /// The task finished, its open subtasks cancelled first when the caller asked, deepest
    /// first, so each finishes before its parent. No agent cancels a subtask the human owns.
    fn end_with_subtasks(
        &self,
        w: &StoreWriter<'_>,
        harnesses: &Harnesses,
        from: Who<'_>,
        queued: &mut Vec<Queued>,
    ) -> Result<Vec<u64>, Granting> {
        let reads = w.reads();
        let subtasks = match self.subtasks {
            Subtasks::CancelWithIt => reads.open_subtasks_under(self.task)?,
            Subtasks::Refuse => Vec::new(),
        };
        if self.caller.is_some() {
            let mut human = Vec::new();
            for id in &subtasks {
                let sub = reads.task(id)?.ok_or_else(|| no_such(id))?;
                if sub.owner_agent_id.is_none() {
                    human.push(id.as_str());
                }
            }
            if !human.is_empty() {
                return Err(Granting::Refused(TaskRefused {
                    refusal: Refusal::Forbidden,
                    message: format!(
                        "subtasks {} are the human's: only the human cancels them",
                        human.join(", ")
                    ),
                }));
            }
        }
        let mut event_ids = Vec::new();
        for id in &subtasks {
            let cancelled = Ended {
                task: id,
                outcome: TaskOutcome::Cancelled,
                note: Some(CANCELLED_WITH_PARENT),
            };
            event_ids.extend(self.end(w, harnesses, &cancelled, from, queued)?);
        }
        let own = Ended {
            task: self.task,
            outcome: self.outcome,
            note: self.note,
        };
        event_ids.extend(self.end(w, harnesses, &own, from, queued)?);
        Ok(event_ids)
    }

    /// One task finished, and the agents that gave it out and that were still on it told
    /// (`end`): who gave it out is read before the finish ends their assignments.
    fn end(
        &self,
        w: &StoreWriter<'_>,
        harnesses: &Harnesses,
        ended: &Ended<'_>,
        from: Who<'_>,
        queued: &mut Vec<Queued>,
    ) -> Result<Vec<u64>, Granting> {
        let reads = w.reads();
        let view = reads
            .task_view(ended.task)?
            .ok_or_else(|| no_such(ended.task))?;
        let task = reads.task(ended.task)?.ok_or_else(|| no_such(ended.task))?;
        let mut givers: Vec<AgentId> = view.owner_agent_id.iter().cloned().collect();
        for a in &view.active {
            if let Some(giver) = reads.granters(&a.id)?.into_iter().next()
                && !givers.contains(&giver)
            {
                givers.push(giver);
            }
        }
        let workers: Vec<AgentId> = view
            .active
            .iter()
            .map(|a| a.agent_id.clone())
            .filter(|agent| !givers.contains(agent))
            .collect();
        let finished = w.finish_task(self.caller, ended.task, ended.outcome, ended.note)?;
        // The human's task, done by an agent: the human hears through the inbox, not mail.
        if let Some(caller) = self.caller
            && ended.outcome == TaskOutcome::Done
            && view.owner_agent_id.is_none()
        {
            task_done(w, caller, ended.task, done_summary(&task, ended.note))?;
        }
        let told = finished_mail(&task, ended.outcome, from, ended.note);
        let stop = match ended.outcome {
            TaskOutcome::Cancelled => cancelled_mail(&task, from),
            TaskOutcome::Done => told.clone(),
        };
        let mut to: Vec<Tell> = givers
            .into_iter()
            .map(|agent| Tell {
                agent,
                body: told.clone(),
            })
            .collect();
        to.extend(workers.into_iter().map(|agent| Tell {
            agent,
            body: stop.clone(),
        }));
        let mut event_ids = vec![finished];
        event_ids.extend(tell(w, harnesses, to, self.caller, queued)?);
        Ok(event_ids)
    }
}

/// Tells the human, through an item raised on `agent`, that the work on `task` is done.
fn task_done(
    w: &StoreWriter<'_>,
    agent: &AgentId,
    task: &TaskId,
    summary: String,
) -> Result<(), Granting> {
    w.open_attention(AttentionOpened {
        agent_id: agent.clone(),
        summary,
        kind: Some(AttentionKind::TaskDone),
        task_id: Some(task.as_str().to_owned()),
        message_id: None,
        tool_use_id: None,
        main_agent: true,
        detail: None,
    })?;
    Ok(())
}

/// A task a finish ends: the one asked for, or a subtask cancelled with it.
struct Ended<'a> {
    task: &'a TaskId,
    outcome: TaskOutcome,
    note: Option<&'a str>,
}

fn no_such(task: &TaskId) -> Granting {
    Granting::NoTask(task.as_str().to_owned())
}

/// Mail a verb sends one agent.
pub(crate) struct Tell {
    pub(crate) agent: AgentId,
    pub(crate) body: String,
}

/// Mails each agent but the caller its body, in the verb's write: a retry of the verb replays its
/// answer and sends nothing again, so the mail needs no key of its own, and a later write that
/// tells the same agent the same thing tells it again. An agent that can't take mail now, gone or
/// one whose harness takes none, goes untold: the verb already happened, and the dashboard shows
/// it. Mail past the limit refuses the verb, whoever it is for.
pub(crate) fn tell(
    w: &StoreWriter<'_>,
    harnesses: &Harnesses,
    to: Vec<Tell>,
    caller: Option<&AgentId>,
    fresh: &mut Vec<Queued>,
) -> Result<Vec<u64>, Sending> {
    let mut event_ids = Vec::new();
    for one in to {
        if caller == Some(&one.agent) {
            continue;
        }
        match queue(w, harnesses, &one.agent, bazhen(&one.body), fresh) {
            Ok(sent) => event_ids.extend(sent.event_ids),
            Err(Sending::NoAgent(_) | Sending::Gone { .. }) => {}
            Err(err) => return Err(err),
        }
    }
    Ok(event_ids)
}

/// Refuses an agent caller that is gone, or was never there.
fn check_caller(reads: Reads<'_>, caller: Option<&AgentId>) -> Result<(), Granting> {
    let Some(caller) = caller else {
        return Ok(());
    };
    match reads.agent_state(caller.as_str())? {
        Some(state) if !CLOSED_CALLER.contains(&state.as_str()) => Ok(()),
        _ => Err(Granting::NoCaller(caller.clone())),
    }
}

/// A role on a task for an agent, as a verb asks for it, its role defined.
struct Grant<'a> {
    caller: Option<&'a AgentId>,
    task: &'a TaskId,
    /// As resolved, which may still name no agent that can take a task.
    agent: &'a str,
    role: &'a Role,
    roles: &'a RolesNow,
    /// The verb's key, which the mail's keys are derived from.
    key: &'a str,
    under: Under<'a>,
}

/// The assignment a grant is made under.
enum Under<'a> {
    /// The one the caller grants from, as the grant is checked.
    Checked,
    /// An agent's subtask's, made under `parent`: the assignment on the parent it was delegated
    /// from, or none, made as the parent's owner. The role must be one its standing on the parent
    /// grants, as delegating it would be: it owns the new task, where it would grant more.
    Delegated { parent: &'a TaskId, by: &'a AgentId },
}

impl Grant<'_> {
    /// Grants the role, then mails the brief, last, so a refused send leaves nothing recorded
    /// (`grant`). An agent new to the role is sent its prompt first.
    fn record(
        &self,
        w: &StoreWriter<'_>,
        harnesses: &Harnesses,
        queued: &mut Vec<Queued>,
    ) -> Result<AssignTaskResponse, Granting> {
        let reads = w.reads();
        let agent = match AgentId::parse(self.agent) {
            Some(agent) if reachable(reads, &agent)? => agent,
            _ => return Err(Granting::NoAgent(self.agent.to_owned())),
        };
        let no_task = || Granting::NoTask(self.task.as_str().to_owned());
        let view = reads.task_view(self.task)?.ok_or_else(no_task)?;
        let detail = w.task_detail(self.task)?.ok_or_else(no_task)?;
        let author = reads.brief_author(self.task)?;
        let body = brief_of(
            reads,
            &detail,
            self.role,
            &self.roles.book,
            self.caller,
            author.as_ref(),
        )?;
        // Read before the grant is recorded, which would count as having held the role.
        let new_role = new_role(reads, &agent, self.role, &self.roles.book)?;
        let held = reads
            .active_assignments_of(&agent)?
            .iter()
            .filter(|a| a.role == *self.role)
            .count();
        let held = TasksHeld(u64::try_from(held).unwrap_or(u64::MAX));
        let delegated = match self.under {
            Under::Checked => None,
            Under::Delegated { parent, by } => {
                let parent = reads.task_view(parent)?.ok_or_else(no_task)?;
                Some(check_delegate(&parent, by, self.role, &self.roles.book)?)
            }
        };
        let checked = check_grant(
            &view,
            self.caller,
            &agent,
            self.role,
            &self.roles.book,
            held,
        )?;
        let parent = delegated.unwrap_or(checked);
        let (assignment_id, granted) = w.grant(&NewGrant {
            caller: self.caller,
            task: self.task,
            agent: &agent,
            role: self.role,
            parent,
        })?;
        let mut event_ids = vec![granted];
        if let Some(definition) = new_role {
            let key = format!("{}:role", self.key);
            let told = send_under(
                w,
                harnesses,
                &agent,
                &key,
                &(self.roles.mail)(detail.id.as_str(), definition),
                queued,
            )?;
            event_ids.extend(told.event_ids);
        }
        let key = format!("{}:assigned", self.key);
        let sent = send_under(w, harnesses, &agent, &key, &body, queued)?;
        event_ids.extend(sent.event_ids);
        Ok(AssignTaskResponse {
            assignment_id,
            event_ids,
        })
    }
}

/// The mail that gives `detail` to an agent in the role, from `caller`, its brief written by
/// `author` (`Reads::brief_author`), with the task's pending handoff note; refused past the limit,
/// so nothing is granted that couldn't be told.
fn brief_of(
    reads: Reads<'_>,
    detail: &TaskDetail,
    role: &Role,
    book: &RoleBook,
    caller: Option<&AgentId>,
    author: Option<&AgentId>,
) -> Result<String, Granting> {
    let grants = book.rules(role).grants;
    let caller_name = name_of(reads, caller)?;
    let from = caller.map(|id| Agent {
        id,
        name: &caller_name,
    });
    let note = reads.pending_handoff(&detail.id)?;
    let writer_name = name_of(reads, note.as_ref().and_then(|n| n.agent_id.as_ref()))?;
    let handoff = note.as_ref().map(|note| Handoff {
        text: &note.text,
        at: &note.at,
        by: note.agent_id.as_ref().map(|id| Agent {
            id,
            name: &writer_name,
        }),
        role: note.role.as_ref(),
    });
    let author_name = name_of(reads, author)?;
    let brief_by = author.map(|id| Agent {
        id,
        name: &author_name,
    });
    let body = assigned_mail(detail, role, grants, from, brief_by, handoff);
    within_limit(&body)?;
    Ok(body)
}

/// Whether the agent can be given a task: one the store knows that isn't gone (`reachable`).
pub(crate) fn reachable(reads: Reads<'_>, agent: &AgentId) -> rusqlite::Result<bool> {
    Ok(reads
        .agent_state(agent.as_str())?
        .is_some_and(|state| !GONE.contains(&state.as_str())))
}

/// An agent's name as mail gives it, empty for none; empty for the human too, whom mail names
/// by no name.
fn name_of(reads: Reads<'_>, agent: Option<&AgentId>) -> rusqlite::Result<String> {
    let Some(agent) = agent else {
        return Ok(String::new());
    };
    Ok(reads
        .agent_name_and_state(agent.as_str())?
        .and_then(|(name, _)| name)
        .unwrap_or_default())
}

/// The role's definition, when the agent wasn't launched in it and holds it for the first time:
/// it is then sent the role's prompt, once.
fn new_role<'b>(
    reads: Reads<'_>,
    agent: &AgentId,
    role: &Role,
    book: &'b RoleBook,
) -> rusqlite::Result<Option<&'b RoleDefinition>> {
    let launched = reads.agent_launch(agent.as_str())?;
    if launched.is_some_and(|launch| launch.role.as_ref() == Some(role)) {
        return Ok(None);
    }
    if reads.has_held(agent, role)? {
        return Ok(None);
    }
    Ok(book.get(role))
}

mod delegate;
mod escalate;

pub(crate) use delegate::delegate;
pub(crate) use escalate::escalate;

#[cfg(test)]
mod tests;
