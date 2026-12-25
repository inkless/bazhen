//! The task verbs' routes: each body held to the protocol at the edge, then the verb run once per
//! key in one of the layer's writes, which checks the caller may.

use axum::Extension;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use bazhen_core::roles::RoleBook;
use bazhen_core::task::{
    ActiveAssignment, Finish, Refusal, Subtasks, TaskRefused, TasksHeld, check_delegate,
    check_finish, check_grant, check_unassign,
};
use bazhen_daemon::layer::{
    AppendError, Caller, LabelError, LayerTx, OnceError, PathId, Refused, RouteCore, Routes,
    Unavailable, Undelivered, fail, internal,
};
use bazhen_protocol::daemon::ErrorCode;
use bazhen_protocol::edge::edge;
use bazhen_protocol::ids::{AgentId, AssignmentId, TaskId, kind};
use bazhen_protocol::names::Role;
use bazhen_protocol::roles::RoleDefinition;
use bazhen_protocol::short_ids::{Named, called};
use bazhen_protocol::task_events::{AssignmentEndedReason, TaskNoted};
use bazhen_protocol::tasks::{
    AddTaskNoteRequest, AssignTaskRequest, AssignTaskResponse, BroadcastMessageRequest,
    BroadcastMessageResponse, CreateTaskResponse, FinishTaskRequest, Grant as TaskGrant, SentTo,
    Skipped, Task, TaskCommandResponse, TaskDetail, TaskOutcome, UnassignTaskRequest,
};
use bazhen_protocol::text::{TASK_NOTE_MAX_BYTES, literal, trim};
use bazhen_store::Gated;
use bazhen_work_config::{AgentMail, Snapshot};
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::roles::{NeedUnmet, check_needs, role_of, undefined};
use crate::store::short_ids::task_named;
use crate::store::task_reads::{TaskReadError, TaskReads};
use crate::store::task_verbs::{
    NewGrant, NewNote, TaskVerbError, add_note, end_assignment, finish_task, grant, note_task,
};
use crate::store::tasks::{Assigning, CreateTaskError, NewTask, create_task, open};
use crate::task_lift::{LiftError, lift_stranded};
use crate::task_mail::{
    Agent, CANCELLED_WITH_PARENT, Handoff, Opened, Who, assigned_mail, cancelled_mail,
    completed_mail, finished_mail, line_ended_mail, opened_mail, owner_told, unassigned_mail,
};
use crate::telling::{Tell, reachable, tell};

/// The layer's routes, each open to agents as well as the human where [`AGENT_OPEN`] lists it.
pub(crate) fn routes(core: RouteCore) -> Routes {
    Routes::default()
        .both(
            "/tasks",
            post(crate::tasks::create_task).with_state(core.clone()),
        )
        .both("/tasks/{id}", get(show).with_state(core.clone()))
        .both("/tasks/{id}/notes", post(note).with_state(core.clone()))
        .both("/tasks/{id}/assign", post(assign).with_state(core.clone()))
        .both(
            "/tasks/{id}/messages",
            post(broadcast).with_state(core.clone()),
        )
        .both(
            "/tasks/{id}/unassign",
            post(unassign).with_state(core.clone()),
        )
        .both("/tasks/{id}/finish", post(finish).with_state(core.clone()))
        .both("/tasks/{id}/reopen", post(reopen).with_state(core.clone()))
        .both("/tasks/{id}/set", post(set).with_state(core.clone()))
        .both("/tasks/delegate", post(delegate).with_state(core.clone()))
        .both("/escalations", post(escalate).with_state(core.clone()))
        .both(
            "/escalations/{id}/answer",
            post(escalate::answered).with_state(core.clone()),
        )
        .both(
            "/escalations/{id}/pass",
            post(escalate::passed).with_state(core.clone()),
        )
        .both(
            "/questions/asked",
            post(crate::asked::choose).with_state(core.clone()),
        )
        .both("/roles", get(crate::roles::roles).with_state(core.clone()))
        .both(
            "/roles/{id}/agents",
            post(crate::roles::launch).with_state(core.clone()),
        )
        .both(
            "/projects",
            post(crate::projects::create).with_state(core.clone()),
        )
        .both(
            "/projects/{id}/folder",
            post(crate::projects::change_folder).with_state(core.clone()),
        )
        .both(
            "/projects/{id}/prefix",
            post(crate::projects::choose_prefix).with_state(core.clone()),
        )
        .both(
            "/projects/{id}/forget",
            post(crate::projects::forget).with_state(core),
        )
}

/// What of [`routes`] an agent may call: all of it but a launch in a role, which is the human's,
/// as the core's launch is, the projects, which are the human's to make, and who is asked first,
/// which is a paired device's to choose.
pub(crate) const AGENT_OPEN: &[(&str, &str)] = &[
    ("POST", "/tasks"),
    ("GET", "/tasks/{id}"),
    ("POST", "/tasks/{id}/notes"),
    ("POST", "/tasks/{id}/assign"),
    ("POST", "/tasks/{id}/messages"),
    ("POST", "/tasks/{id}/unassign"),
    ("POST", "/tasks/{id}/finish"),
    ("POST", "/tasks/{id}/reopen"),
    ("POST", "/tasks/{id}/set"),
    ("POST", "/tasks/delegate"),
    ("POST", "/escalations"),
    ("POST", "/escalations/{id}/answer"),
    ("POST", "/escalations/{id}/pass"),
    ("GET", "/roles"),
];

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
            return fail(StatusCode::CONFLICT, ErrorCode::Conflict, &conflict(key));
        }
        TaskVerbError::Once(_)
        | TaskVerbError::Append(_)
        | TaskVerbError::Read(_)
        | TaskVerbError::Json(_)
        | TaskVerbError::Sqlite(_)
        | TaskVerbError::Unavailable(_) => return internal(err),
    };
    fail(status, code, &err.to_string())
}

/// What a verb's path names a task by, one of its ids.
///
/// # Errors
///
/// [`Granting::NoTask`] for text that is neither.
fn given(id: &str) -> Result<Named<kind::Task>, Granting> {
    Named::parse(id).ok_or_else(|| Granting::NoTask(id.to_owned()))
}

/// The task `named`: a long id as it is, for the verb to look up.
///
/// # Errors
///
/// [`Granting::NoTask`] for a short id no task has.
fn task_of(gated: &Gated<'_>, named: &Named<kind::Task>) -> Result<TaskId, Granting> {
    task_named(gated, named)?.ok_or_else(|| Granting::NoTask(named.to_string()))
}

/// The task a request names as its key keeps it: by its long id, so a repeat by its other id is the
/// same request. One no task has is kept as it was given.
fn task_kept(gated: &Gated<'_>, given: Option<&str>) -> rusqlite::Result<Option<String>> {
    given
        .map(|id| {
            let named = Named::parse(id).map(|named| task_named(gated, &named));
            let task = named.transpose()?.flatten();
            Ok(task.map_or_else(|| id.to_owned(), |task| task.to_string()))
        })
        .transpose()
}

/// What a key first used for another request is refused with, `key` as its caller gave it.
pub(crate) fn conflict(key: &str) -> String {
    format!("idempotency key {key} was first used for a different request")
}

fn no_task(id: &str) -> Response {
    fail(
        StatusCode::NOT_FOUND,
        ErrorCode::NotFound,
        &format!("no task {id}"),
    )
}

/// `GET /v1/tasks/:id`: the task in full, to any caller: its brief and note, every assignment it
/// has had, its subtasks and its notes.
pub(crate) async fn show(State(core): State<RouteCore>, PathId(id): PathId) -> Response {
    let Some(named) = Named::parse(&id) else {
        return no_task(&id);
    };
    let read = core
        .read(move |gated| {
            Ok(task_named(gated, &named)?
                .map_or(Ok(None), |task| TaskReads(gated).task_detail(&task)))
        })
        .await;
    match read {
        Ok(Ok(Ok(Some(detail)))) => axum::Json(detail).into_response(),
        Ok(Ok(Ok(None))) => no_task(&id),
        Ok(Ok(Err(err))) => internal(&err),
        Ok(Err(err)) => internal(&err),
        Err(err) => internal(&err),
    }
}

/// `POST /v1/tasks/:id/notes`: a note on the task from the human, its owner or an agent on it.
pub(crate) async fn note(
    State(core): State<RouteCore>,
    Extension(caller): Extension<Caller>,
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
    let Some(named) = Named::parse(&id) else {
        return no_task(&id);
    };
    let task = match core.read(move |gated| task_named(gated, &named)).await {
        Ok(Ok(Some(task))) => task,
        Ok(Ok(None)) => return no_task(&id),
        Ok(Err(err)) => return internal(&err),
        Err(err) => return internal(&err),
    };
    let note = NewNote {
        caller: caller.agent().cloned(),
        task,
        key: req.idempotency_key,
        text: req.text,
        handoff: req.handoff == Some(true),
    };
    match note_task(&core.acting_for(&caller), note).await {
        Ok(noted) => axum::Json(noted).into_response(),
        Err(err) => refused(&err),
    }
}

/// Why a verb that gives an agent work did nothing.
#[derive(Debug)]
pub(crate) enum Granting {
    NoTask(String),
    NoQuestion(String),
    /// The calling agent is gone, or was never there.
    NoCaller(AgentId),
    /// Nothing defines the role; the one that took its place, if it was renamed.
    NoRole(Role, Option<Role>),
    /// The agent to be given the work is gone, or was never there.
    NoAgent(String),
    /// The agent to be given the role lacks what the role needs.
    AgentNeeds(AgentId, NeedUnmet),
    /// The agent a launch in the role would start lacks what the role needs.
    LaunchNeeds(NeedUnmet),
    Refused(TaskRefused),
    /// The task wasn't made.
    Create(CreateTaskError),
    /// Its mail wasn't sent, nor anything else recorded, as a send's refusal says.
    Send(Undelivered),
    /// The agent it would go to wasn't launched, as a launch's refusal says.
    Launch(Refused),
    /// The verb's key was first used for another request: the key as its caller gave it.
    Conflict(String),
    /// The daemon runs no terminals to launch an agent on.
    NoTerminals,
    /// What no verb expects, which its answer doesn't say.
    Internal(String),
}

impl Granting {
    /// What its answer says, which an escalation about it quotes as well.
    pub(crate) fn message(&self) -> String {
        match self {
            Self::NoTask(id) => format!("no task {id}"),
            Self::NoQuestion(id) => format!("no question {id}"),
            Self::NoCaller(agent) => format!("no agent {agent} that is open"),
            Self::NoRole(role, now) => undefined(role.as_str(), now.as_ref()),
            Self::NoAgent(agent) => format!("no agent {agent} that can take a task"),
            Self::AgentNeeds(agent, NeedUnmet { role, need }) => {
                format!("the role {role} needs {need}, and agent {agent} is in none")
            }
            Self::LaunchNeeds(NeedUnmet { role, need }) => {
                format!(
                    "the role {role} needs {need}, and this launch is in none: name one, or \
                     launch it in a named folder"
                )
            }
            Self::Refused(refused) => refused.to_string(),
            Self::Create(err) => err.to_string(),
            Self::Send(err) => err.to_string(),
            Self::Launch(err) => err.to_string(),
            Self::Conflict(key) => conflict(key),
            Self::NoTerminals => "this daemon runs no terminals".to_owned(),
            Self::Internal(err) => err.clone(),
        }
    }
}

impl From<CreateTaskError> for Granting {
    fn from(err: CreateTaskError) -> Self {
        match err {
            CreateTaskError::Refused(refused) => Self::Refused(refused),
            CreateTaskError::Once(err) => err.into(),
            err => Self::Create(err),
        }
    }
}

impl From<Undelivered> for Granting {
    fn from(err: Undelivered) -> Self {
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
        match err {
            OnceError::Conflict(key) => Self::Conflict(key),
            err => Self::Internal(err.to_string()),
        }
    }
}

impl From<LiftError> for Granting {
    fn from(err: LiftError) -> Self {
        match err {
            LiftError::Undelivered(err) => Self::Send(err),
            err => Self::Internal(err.to_string()),
        }
    }
}

impl From<rusqlite::Error> for Granting {
    fn from(err: rusqlite::Error) -> Self {
        Self::Internal(err.to_string())
    }
}

impl From<AppendError> for Granting {
    fn from(err: AppendError) -> Self {
        Self::Internal(err.to_string())
    }
}

impl From<LabelError> for Granting {
    fn from(err: LabelError) -> Self {
        Self::Internal(err.to_string())
    }
}

impl From<TaskReadError> for Granting {
    fn from(err: TaskReadError) -> Self {
        Self::Internal(err.to_string())
    }
}

impl From<serde_json::Error> for Granting {
    fn from(err: serde_json::Error) -> Self {
        Self::Internal(err.to_string())
    }
}

impl From<Unavailable> for Granting {
    fn from(err: Unavailable) -> Self {
        Self::Internal(err.to_string())
    }
}

/// The protocol's error for a verb that gave no one work, in the TypeScript daemon's words.
pub(crate) fn granting(err: Granting) -> Response {
    let message = err.message();
    match err {
        Granting::NoTask(_)
        | Granting::NoQuestion(_)
        | Granting::NoCaller(_)
        | Granting::NoAgent(_)
        | Granting::Create(CreateTaskError::NoParent(_) | CreateTaskError::NoCaller(_)) => {
            fail(StatusCode::NOT_FOUND, ErrorCode::NotFound, &message)
        }
        Granting::NoRole(..) => fail(StatusCode::BAD_REQUEST, ErrorCode::InvalidRequest, &message),
        Granting::AgentNeeds(..) | Granting::LaunchNeeds(_) => {
            fail(StatusCode::CONFLICT, ErrorCode::NeedUnmet, &message)
        }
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
        Granting::Conflict(_) => fail(StatusCode::CONFLICT, ErrorCode::Conflict, &message),
        Granting::NoTerminals => fail(
            StatusCode::SERVICE_UNAVAILABLE,
            ErrorCode::Unavailable,
            &message,
        ),
        Granting::Create(err) => internal(&err),
        Granting::Internal(err) => internal(&err),
        Granting::Send(err) => err.response(),
        Granting::Launch(err) => err.response(),
    }
}

/// The verb's answer, or its refusal.
pub(crate) fn answer<R: Serialize>(answered: Result<R, Granting>) -> Response {
    match answered {
        Ok(response) => axum::Json(response).into_response(),
        Err(err) => granting(err),
    }
}

/// Runs `job` in `tx` once for the verb's `key`, as the caller gave it, kept for `request`: a
/// repeat of the request answers what the first did without running it, and another request
/// under the key is refused, naming the key.
pub(crate) fn once_in<R: Serialize + DeserializeOwned>(
    tx: &LayerTx<'_>,
    key: &str,
    request: &str,
    job: impl FnOnce() -> Result<R, Granting>,
) -> Result<R, Granting> {
    let named = |err: OnceError| match err {
        OnceError::Conflict(_) => Granting::Conflict(key.to_owned()),
        err => err.into(),
    };
    if let Some(prior) = tx.replay(key, request).map_err(named)? {
        return Ok(prior);
    }
    let response = job()?;
    tx.answered(key, request, &response).map_err(named)?;
    Ok(response)
}

/// The roles in force, as the config folder defines them now.
async fn roles(core: &RouteCore) -> Result<std::sync::Arc<Snapshot>, Unavailable> {
    let config = crate::config::at(core.config());
    core.blocking(move || config.current()).await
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
    State(core): State<RouteCore>,
    Extension(caller): Extension<Caller>,
    PathId(id): PathId,
    body: Bytes,
) -> Response {
    answer(assigned(&core, &caller, &id, &body).await)
}

async fn assigned(
    core: &RouteCore,
    caller: &Caller,
    id: &str,
    body: &[u8],
) -> Result<AssignTaskResponse, Granting> {
    let req = edge::<AssignTaskRequest>(body).map_err(|refused| Undelivered::invalid(refused.0))?;
    let given = given(id)?;
    let by = caller.agent().cloned();
    let roles = roles(core).await?;
    core.acting_for(caller)
        .write(move |tx| {
            let task = task_of(tx, &given)?;
            let reference = req.agent_id.as_str();
            let agent = tx
                .reads()
                .resolve_agent(reference)?
                .ok_or_else(|| Undelivered::unnamed(reference))?;
            let kept = serde_json::to_string(&KeptAssign {
                caller: by.as_ref().map(AgentId::as_str),
                task_id: task.as_str(),
                agent_id: &agent,
                role: req.role.as_str(),
            })?;
            once_in(tx, &req.idempotency_key, &kept, || {
                check_caller(tx, by.as_ref())?;
                check_role(roles.book(), &req.role)?;
                Grant {
                    caller: by.as_ref(),
                    task: &task,
                    agent: &agent,
                    role: &req.role,
                    roles: &roles,
                    key: &req.idempotency_key,
                    under: Under::Checked,
                    reopening: None,
                }
                .record(tx)
            })
        })
        .await?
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
    State(core): State<RouteCore>,
    Extension(caller): Extension<Caller>,
    PathId(id): PathId,
    body: Bytes,
) -> Response {
    answer(broadcasted(&core, &caller, &id, &body).await)
}

async fn broadcasted(
    core: &RouteCore,
    caller: &Caller,
    id: &str,
    body: &[u8],
) -> Result<BroadcastMessageResponse, Granting> {
    let req =
        edge::<BroadcastMessageRequest>(body).map_err(|refused| Undelivered::invalid(refused.0))?;
    let given = given(id)?;
    let from = caller.agent().cloned();
    let wording = roles(core).await?;
    core.acting_for(caller)
        .write(move |tx| {
            let task = task_of(tx, &given)?;
            let kept = serde_json::to_string(&KeptBroadcast {
                caller: from.as_ref().map(AgentId::as_str),
                task_id: task.as_str(),
                body: &req.body,
            })?;
            once_in(tx, &req.idempotency_key, &kept, || {
                broadcast_in(tx, &wording, from.as_ref(), &task, &req)
            })
        })
        .await?
}

/// The broadcast `req` on `task` from the human, or from the agent `from`, in its write, which
/// words an agent's message by `wording`.
fn broadcast_in(
    tx: &LayerTx<'_>,
    wording: &Snapshot,
    from: Option<&AgentId>,
    task: &TaskId,
    req: &BroadcastMessageRequest,
) -> Result<BroadcastMessageResponse, Granting> {
    check_caller(tx, from)?;
    let reads = TaskReads(tx);
    let no_task = || Granting::NoTask(task.as_str().to_owned());
    let view = reads.task_view(task)?.ok_or_else(no_task)?;
    // Each once, in the order they were given the task.
    let mut to: Vec<AgentId> = Vec::new();
    for active in view.active {
        if Some(&active.agent_id) != from && !to.contains(&active.agent_id) {
            to.push(active.agent_id);
        }
    }
    if to.is_empty() {
        return Err(Granting::Refused(TaskRefused {
            refusal: Refusal::Conflict,
            message: format!(
                "task {} has no one else on it to send to",
                reads.called(task)?
            ),
        }));
    }
    let named = reads.task(task)?.ok_or_else(no_task)?;
    // Said, so each reader knows the others on the task have it too, and answers once.
    let title = literal(&named.title);
    let called = called(named.short_id.as_ref(), &named.id);
    let text = match from {
        None => format!("To everyone on task {called} ({title}):\n\n{}", req.body),
        Some(from) => {
            let everyone = format!("to everyone on task {called} ({title})");
            agent_words(tx, wording, from, &everyone, &req.body)?
        }
    };
    let mut answer = BroadcastMessageResponse {
        sent: Vec::new(),
        skipped: Vec::new(),
        event_ids: Vec::new(),
    };
    for agent in to {
        let key = format!("{}:{agent}", req.idempotency_key);
        match tx.send(&agent, &key, &req.body, &text) {
            Ok(sent) => {
                answer.sent.push(SentTo {
                    agent_id: agent,
                    message_id: sent.message_id,
                });
                answer.event_ids.extend(sent.event_ids);
            }
            // Refused before anything was written for it, so the write goes on.
            Err(err) if err.to_no_one() => {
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

/// `body`, the agent `from`'s own words `to` others, worded as agents' mail to each other is,
/// under its name, harness and directory.
fn agent_words(
    gated: &Gated<'_>,
    wording: &Snapshot,
    from: &AgentId,
    to: &str,
    body: &str,
) -> Result<String, Granting> {
    let reads = gated.reads();
    let name = reads
        .agent_name_and_state(from.as_str())?
        .and_then(|(name, _)| name)
        .unwrap_or_default();
    let launched = reads
        .launched_with(from.as_str())?
        .ok_or_else(|| Granting::NoCaller(from.clone()))?;
    Ok(wording.agent_mail(&AgentMail {
        from: from.as_str(),
        name: &name,
        harness: launched.harness.as_str(),
        cwd: &launched.cwd,
        to: Some(to),
        body,
    }))
}

/// Makes a task for its caller, and grants the role `assign` asks for on it in the same write. The
/// agent is resolved by name or id before the key is replayed, as the TypeScript daemon's route
/// resolved it. An agent's subtask is granted under the assignment it was delegated from.
pub(crate) async fn create(
    core: &RouteCore,
    caller: &Caller,
    task: NewTask,
    assign: Option<TaskGrant>,
) -> Response {
    let roles = match roles(core).await {
        Ok(roles) => roles,
        Err(gone) => return granting(gone.into()),
    };
    let made = core
        .acting_for(caller)
        .write(move |tx| {
            let agent = match &assign {
                Some(grant) => {
                    let reference = grant.agent_id.as_str();
                    let agent = tx.reads().resolve_agent(reference)?;
                    Some(agent.ok_or_else(|| Undelivered::unnamed(reference))?)
                }
                None => None,
            };
            let parent = task.parent_in(tx)?;
            let task = NewTask {
                parent: parent.clone().map(Named::Long),
                ..task
            };
            let assigning = assign
                .as_ref()
                .zip(agent.as_deref())
                .map(|(grant, agent)| Assigning {
                    agent_id: agent,
                    role: grant.role.as_str(),
                });
            let kept = task.request_text_assigning(assigning.as_ref())?;
            once_in(tx, &task.key, &kept, || {
                let made = create_task(tx, &task, agent.as_deref(), roles.book())?;
                let (Some(grant), Some(agent)) = (&assign, &agent) else {
                    return Ok(CreateTaskResponse {
                        task_id: made.task_id,
                        short_id: Some(made.short_id),
                        assignment_id: None,
                        event_ids: vec![made.event],
                    });
                };
                check_role(roles.book(), &grant.role)?;
                let granted = Grant {
                    caller: task.caller.as_ref(),
                    task: &made.task_id,
                    agent,
                    role: &grant.role,
                    roles: &roles,
                    key: &task.key,
                    under: match (&parent, &task.caller) {
                        (Some(parent), Some(by)) => Under::Delegated { parent, by },
                        _ => Under::Checked,
                    },
                    reopening: None,
                }
                .record(tx)?;
                let mut event_ids = vec![made.event];
                event_ids.extend(granted.event_ids);
                Ok(CreateTaskResponse {
                    task_id: made.task_id,
                    short_id: Some(made.short_id),
                    assignment_id: Some(granted.assignment_id),
                    event_ids,
                })
            })
        })
        .await;
    answer(made.map_err(Granting::from).and_then(|made| made))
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
    State(core): State<RouteCore>,
    Extension(caller): Extension<Caller>,
    PathId(id): PathId,
    body: Bytes,
) -> Response {
    answer(unassigned(&core, &caller, &id, &body).await)
}

async fn unassigned(
    core: &RouteCore,
    caller: &Caller,
    id: &str,
    body: &[u8],
) -> Result<TaskCommandResponse, Granting> {
    let req =
        edge::<UnassignTaskRequest>(body).map_err(|refused| Undelivered::invalid(refused.0))?;
    let given = given(id)?;
    let assignment = AssignmentId::parse(&req.assignment_id)
        .ok_or_else(|| Undelivered::invalid(format!("no assignment {}", req.assignment_id)))?;
    let by = caller.agent().cloned();
    core.acting_for(caller)
        .write(move |tx| {
            let task = task_of(tx, &given)?;
            let kept = serde_json::to_string(&KeptUnassign {
                caller: by.as_ref().map(AgentId::as_str),
                task_id: task.as_str(),
                assignment_id: assignment.as_str(),
            })?;
            once_in(tx, &req.idempotency_key, &kept, || {
                Taking {
                    caller: by.as_ref(),
                    task: &task,
                    assignment: &assignment,
                }
                .record(tx)
            })
        })
        .await?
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
    fn record(&self, tx: &LayerTx<'_>) -> Result<TaskCommandResponse, Granting> {
        check_caller(tx, self.caller)?;
        let reads = TaskReads(tx);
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
        let ended = end_assignment(tx, self.assignment, AssignmentEndedReason::Unassigned)?;
        let task = reads.task(self.task)?.ok_or_else(no_task)?;
        let caller_name = name_of(tx, self.caller)?;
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
        event_ids.extend(tell(tx, ended, to, self.caller)?);
        event_ids.extend(lifted(tx)?);
        Ok(TaskCommandResponse { event_ids })
    }
}

/// Moves up what a verb left stranded, refusing the verb if any is still stranded after.
fn lifted(tx: &LayerTx<'_>) -> Result<Vec<u64>, Granting> {
    let lifted = lift_stranded(tx)?;
    if lifted.outran {
        return Err(Granting::Internal(
            "subtasks were still stranded after lifting every level".to_owned(),
        ));
    }
    Ok(lifted.event_ids)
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
/// worker, while others are on it, only its own part. Who gave the work out and who was still on
/// it are told; with `cascade`, its open subtasks are cancelled with it. What that leaves stranded
/// moves up.
pub(crate) async fn finish(
    State(core): State<RouteCore>,
    Extension(caller): Extension<Caller>,
    PathId(id): PathId,
    body: Bytes,
) -> Response {
    answer(finished(&core, &caller, &id, &body).await)
}

async fn finished(
    core: &RouteCore,
    caller: &Caller,
    id: &str,
    body: &[u8],
) -> Result<TaskCommandResponse, Granting> {
    let req = edge::<FinishTaskRequest>(body).map_err(|refused| Undelivered::invalid(refused.0))?;
    let given = given(id)?;
    let by = caller.agent().cloned();
    let roles = roles(core).await?;
    core.acting_for(caller)
        .write(move |tx| {
            let task = task_of(tx, &given)?;
            let cascade = req.cascade == Some(true);
            let kept = serde_json::to_string(&KeptFinish {
                caller: by.as_ref().map(AgentId::as_str),
                task_id: task.as_str(),
                outcome: req.outcome,
                note: req.note.as_deref(),
                cascade,
            })?;
            once_in(tx, &req.idempotency_key, &kept, || {
                Finishing {
                    caller: by.as_ref(),
                    task: &task,
                    outcome: req.outcome,
                    note: req.note.as_deref(),
                    subtasks: if cascade {
                        Subtasks::CancelWithIt
                    } else {
                        Subtasks::Refuse
                    },
                    book: roles.book(),
                }
                .record(tx)
            })
        })
        .await?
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
    fn record(&self, tx: &LayerTx<'_>) -> Result<TaskCommandResponse, Granting> {
        check_caller(tx, self.caller)?;
        let reads = TaskReads(tx);
        let view = reads
            .task_view(self.task)?
            .ok_or_else(|| no_such(self.task))?;
        let finish = check_finish(&view, self.caller, self.outcome, self.subtasks, self.book)?;
        let task = reads.task(self.task)?.ok_or_else(|| no_such(self.task))?;
        let caller_name = name_of(tx, self.caller)?;
        let from = self.caller.map(|id| Agent {
            id,
            name: &caller_name,
        });
        let mut event_ids = match finish {
            Finish::Assignment(own) => {
                let giver = reads.granters(&own.id)?.into_iter().next();
                let giver = giver.or_else(|| view.owner_agent_id.clone());
                self.complete(tx, &task, own, giver)?
            }
            Finish::Task => {
                Undelivered::within_limit(&finished_mail(&task, self.outcome, from, self.note))?;
                self.end_with_subtasks(tx, from)?
            }
        };
        event_ids.extend(lifted(tx)?);
        Ok(TaskCommandResponse { event_ids })
    }

    /// A worker's part done while others are on the task: its note is kept on the task, and its
    /// assignment ends, and with it those granted under it, who are told their line has ended. The
    /// agent that gave the part out hears.
    fn complete(
        &self,
        tx: &LayerTx<'_>,
        task: &Task,
        own: &ActiveAssignment,
        giver: Option<AgentId>,
    ) -> Result<Vec<u64>, Granting> {
        let reads = TaskReads(tx);
        let worker_name = name_of(tx, Some(&own.agent_id))?;
        let worker = Agent {
            id: &own.agent_id,
            name: &worker_name,
        };
        let note = self.note.map(trim).filter(|note| !note.is_empty());
        let mut event_ids = Vec::new();
        if let Some(text) = note {
            part_note_fits(text)?;
            let noted = TaskNoted {
                text: text.to_owned(),
                handoff: false,
                role: Some(own.role.clone()),
            };
            event_ids.push(add_note(tx, self.task, Some(&own.agent_id), noted)?);
        }
        let under = reads.active_under(std::slice::from_ref(&own.id))?;
        let ended = end_assignment(tx, &own.id, AssignmentEndedReason::Completed)?;
        event_ids.push(ended);
        let mut to: Vec<Tell> = giver
            .into_iter()
            .map(|agent| Tell {
                body: completed_mail(task, worker, note),
                agent,
            })
            .collect();
        for a in under {
            let on = reads.task(&a.task_id)?.ok_or_else(|| no_such(&a.task_id))?;
            to.push(Tell {
                body: line_ended_mail(&on),
                agent: a.agent_id,
            });
        }
        event_ids.extend(tell(tx, ended, to, self.caller)?);
        Ok(event_ids)
    }

    /// The task finished, its open subtasks cancelled first when the caller asked, deepest
    /// first, so each finishes before its parent. No agent cancels a subtask the human owns.
    fn end_with_subtasks(&self, tx: &LayerTx<'_>, from: Who<'_>) -> Result<Vec<u64>, Granting> {
        let reads = TaskReads(tx);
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
            event_ids.extend(self.end(tx, &cancelled, from)?);
        }
        let own = Ended {
            task: self.task,
            outcome: self.outcome,
            note: self.note,
        };
        event_ids.extend(self.end(tx, &own, from)?);
        Ok(event_ids)
    }

    /// One task finished, and the agents that gave it out and that were still on it told
    /// (`end`): who gave it out is read before the finish ends their assignments.
    fn end(
        &self,
        tx: &LayerTx<'_>,
        ended: &Ended<'_>,
        from: Who<'_>,
    ) -> Result<Vec<u64>, Granting> {
        let reads = TaskReads(tx);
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
        let finished = finish_task(tx, ended.task, ended.outcome, ended.note)?;
        let told = finished_mail(&task, ended.outcome, from, ended.note);
        let stop = match ended.outcome {
            TaskOutcome::Cancelled => cancelled_mail(&task, from),
            TaskOutcome::Done => told.clone(),
        };
        let mut to: Vec<Tell> = givers
            .into_iter()
            .map(|agent| Tell {
                body: if view.owner_agent_id.as_ref() == Some(&agent) {
                    owner_told(&task, ended.outcome, from, ended.note)
                } else {
                    told.clone()
                },
                agent,
            })
            .collect();
        to.extend(workers.into_iter().map(|agent| Tell {
            agent,
            body: stop.clone(),
        }));
        let mut event_ids = vec![finished];
        event_ids.extend(tell(tx, finished, to, self.caller)?);
        Ok(event_ids)
    }
}

/// Refuses what a worker says of its part when it is longer than a note on the task may be: a
/// finish's own note may be longer, so the worker is told the limit it met and what to do.
fn part_note_fits(note: &str) -> Result<(), Undelivered> {
    if note.len() <= TASK_NOTE_MAX_BYTES {
        return Ok(());
    }
    Err(Undelivered::invalid(format!(
        "the note is {} bytes, and may be {TASK_NOTE_MAX_BYTES} at most while others are still on \
         the task: shorten it and finish again. Nothing was recorded",
        note.len()
    )))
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

/// Refuses an agent caller that is gone, or was never there.
pub(crate) fn check_caller(gated: &Gated<'_>, caller: Option<&AgentId>) -> Result<(), Granting> {
    match caller {
        Some(caller) if !open(gated, caller)? => Err(Granting::NoCaller(caller.clone())),
        _ => Ok(()),
    }
}

/// A role on a task for an agent, as a verb asks for it, its role defined.
pub(crate) struct Grant<'a> {
    pub(crate) caller: Option<&'a AgentId>,
    pub(crate) task: &'a TaskId,
    /// As resolved, which may still name no agent that can take a task.
    pub(crate) agent: &'a str,
    pub(crate) role: &'a Role,
    pub(crate) roles: &'a Snapshot,
    /// The verb's key, which the mail's keys are derived from.
    pub(crate) key: &'a str,
    pub(crate) under: Under<'a>,
    /// Set when the task was finished and is given back.
    pub(crate) reopening: Option<Reopening<'a>>,
}

/// What an agent given a finished task back is told of it, besides who opened it again.
#[derive(Clone, Copy)]
pub(crate) struct Reopening<'a> {
    /// What to change, if the one who opened it said.
    pub(crate) note: Option<&'a str>,
    /// The note it was finished with, which opening it clears.
    pub(crate) said: Option<&'a str>,
}

/// Refuses a role nothing defines.
fn check_role(book: &RoleBook, role: &Role) -> Result<(), Granting> {
    if book.get(role).is_some() {
        return Ok(());
    }
    let now = book.renamed(role).map(|r| r.key.clone());
    Err(Granting::NoRole(role.clone(), now))
}

/// The assignment a grant is made under.
pub(crate) enum Under<'a> {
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
    pub(crate) fn record(&self, tx: &LayerTx<'_>) -> Result<AssignTaskResponse, Granting> {
        let agent = match AgentId::parse(self.agent) {
            Some(agent) if reachable(tx, &agent)? => agent,
            _ => return Err(Granting::NoAgent(self.agent.to_owned())),
        };
        let book = self.roles.book();
        let reads = TaskReads(tx);
        let no_task = || Granting::NoTask(self.task.as_str().to_owned());
        let view = reads.task_view(self.task)?.ok_or_else(no_task)?;
        let detail = reads.task_detail(self.task)?.ok_or_else(no_task)?;
        let author = reads.brief_author(self.task)?;
        let by = (self.caller, author.as_ref());
        let body = brief_of(tx, &detail, self.role, book, by, self.reopening)?;
        // Read before the grant is recorded, which would count as having held the role.
        let new_role = new_role(tx, &agent, self.role, book)?;
        let held = reads
            .active_assignments_of(&agent)?
            .iter()
            .filter(|a| book.holds(&a.role, self.role))
            .count();
        let held = TasksHeld(u64::try_from(held).unwrap_or(u64::MAX));
        let delegated = match self.under {
            Under::Checked => None,
            Under::Delegated { parent, by } => {
                let parent = reads.task_view(parent)?.ok_or_else(no_task)?;
                Some(check_delegate(&parent, by, self.role, book)?)
            }
        };
        let checked = check_grant(&view, self.caller, &agent, self.role, book, held)?;
        check_needs(tx, book, self.role, &agent)?
            .map_err(|unmet| Granting::AgentNeeds(agent.clone(), unmet))?;
        let parent = delegated.unwrap_or(checked);
        let (assignment_id, granted) = grant(
            tx,
            &NewGrant {
                task: self.task,
                agent: &agent,
                role: self.role,
                parent,
            },
        )?;
        let mut event_ids = vec![granted];
        if let Some(definition) = new_role {
            let key = format!("{}:role", self.key);
            let prompt = self
                .roles
                .role_mail(&called(detail.short_id.as_ref(), &detail.id), definition);
            event_ids.extend(tx.deliver(&agent, &key, &prompt)?.event_ids);
        }
        let key = format!("{}:assigned", self.key);
        event_ids.extend(tx.deliver(&agent, &key, &body)?.event_ids);
        Ok(AssignTaskResponse {
            assignment_id,
            event_ids,
        })
    }
}

/// The mail that gives `detail` to an agent in the role, from `caller`, its brief written by
/// `author` (`TaskReads::brief_author`), with what `reopening` says of a finished task given back
/// and the task's pending handoff note; refused past the limit, so nothing is granted that couldn't
/// be told.
fn brief_of(
    gated: &Gated<'_>,
    detail: &TaskDetail,
    role: &Role,
    book: &RoleBook,
    (caller, author): (Option<&AgentId>, Option<&AgentId>),
    reopening: Option<Reopening<'_>>,
) -> Result<String, Granting> {
    let grants = book.rules(role).grants;
    let caller_name = name_of(gated, caller)?;
    let from = caller.map(|id| Agent {
        id,
        name: &caller_name,
    });
    let note = TaskReads(gated).pending_handoff(&detail.id)?;
    let writer_name = name_of(gated, note.as_ref().and_then(|n| n.agent_id.as_ref()))?;
    let handoff = note.as_ref().map(|note| Handoff {
        text: &note.text,
        at: &note.at,
        by: note.agent_id.as_ref().map(|id| Agent {
            id,
            name: &writer_name,
        }),
        role: note.role.as_ref(),
    });
    let author_name = name_of(gated, author)?;
    let brief_by = author.map(|id| Agent {
        id,
        name: &author_name,
    });
    let body = match reopening {
        Some(Reopening { note, said }) => {
            let opened = Opened {
                by: from,
                note,
                said,
            };
            opened_mail(detail, role, grants, brief_by, handoff, opened)
        }
        None => assigned_mail(detail, role, grants, from, brief_by, handoff),
    };
    Undelivered::within_limit(&body)?;
    Ok(body)
}

/// An agent's name as mail gives it, empty for none; empty for the human too, whom mail names
/// by no name.
pub(crate) fn name_of(gated: &Gated<'_>, agent: Option<&AgentId>) -> rusqlite::Result<String> {
    let Some(agent) = agent else {
        return Ok(String::new());
    };
    Ok(gated
        .reads()
        .agent_name_and_state(agent.as_str())?
        .and_then(|(name, _)| name)
        .unwrap_or_default())
}

/// The role's definition, when the agent wasn't launched in it and holds it for the first time:
/// it is then sent the role's prompt, once.
fn new_role<'b>(
    gated: &Gated<'_>,
    agent: &AgentId,
    role: &Role,
    book: &'b RoleBook,
) -> rusqlite::Result<Option<&'b RoleDefinition>> {
    let launched = gated.reads().launched_with(agent.as_str())?;
    if launched.is_some_and(|launch| role_of(&launch.labels).as_ref() == Some(role)) {
        return Ok(None);
    }
    if TaskReads(gated).has_held(agent, role)? {
        return Ok(None);
    }
    Ok(book.get(role))
}

mod delegate;
pub(crate) mod escalate;
pub(crate) mod reopen;
pub(crate) mod set;

use delegate::delegate;
use escalate::escalate;
use reopen::reopen;
use set::set;

#[cfg(test)]
mod tests;
