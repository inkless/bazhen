//! `POST /v1/tasks/delegate`: part of a task an agent coordinates or leads, handed to another
//! agent as a subtask the delegating agent owns.

use axum::Extension;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use bazhen_core::roles::RoleBook;
use bazhen_core::task::{Refusal, TaskRefused, check_delegate};
use bazhen_harness::Harnesses;
use bazhen_protocol::daemon::ErrorCode;
use bazhen_protocol::edge::edge;
use bazhen_protocol::ids::{AgentId, AssignmentId, TaskId};
use bazhen_protocol::names::Role;
use bazhen_protocol::tasks::{CreateTaskResponse, DelegateTaskRequest, Launch};
use bazhen_store::{NewTask, Reads, Writer as StoreWriter};
use serde::Serialize;

use super::{Grant, Granting, Under, check_caller, granting};
use crate::callers::{Caller, caller_of};
use crate::mail::{Queued, Sending};
use crate::routes::{Shared, fail};

/// What a delegation that asks for a launch is answered, until launching for one is served.
const NO_LAUNCH: &str =
    "launching an agent for a delegation isn't served yet: name a running agent";

/// The delegation as the TypeScript daemon keeps it under its key: the agent as resolved, and
/// no agent when it launches one.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct KeptDelegate<'a> {
    caller: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    from_task_id: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    agent_id: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    launch: Option<&'a Launch>,
    role: &'a str,
    title: &'a str,
    brief: &'a str,
}

/// `POST /v1/tasks/delegate`: makes a subtask the calling agent owns, under the task it names or
/// the one task it coordinates or leads, and gives it to the agent named, by name or id. Only an
/// agent delegates. A delegation that asks for a launch is refused before its key is read.
pub(crate) async fn delegate(
    State(shared): State<Shared>,
    caller: Option<Extension<Caller>>,
    body: Bytes,
) -> Response {
    let req = match edge::<DelegateTaskRequest>(&body) {
        Ok(req) => req,
        Err(refused) => return granting(Sending::Invalid(refused.0).into()),
    };
    if req.launch.is_some() {
        return fail(
            StatusCode::UNPROCESSABLE_ENTITY,
            ErrorCode::Unsupported,
            NO_LAUNCH,
        );
    }
    let delegated = async {
        let run = shared.agents.clone().ok_or(Sending::Unavailable)?;
        let caller = caller_of(caller);
        let roles = shared.roles.current();
        let response = shared
            .store
            .run(move |store| {
                // The edge takes a request only with an agent or a launch, and a launch was
                // answered above, so this refusal is never reached.
                let reference = req
                    .agent_id
                    .as_ref()
                    .ok_or_else(|| refused(Refusal::Conflict, "name the agent, or launch one"))?
                    .as_str();
                let agent = store
                    .reads()
                    .resolve_agent(reference)?
                    .ok_or_else(|| Sending::Unnamed(reference.to_owned()))?;
                let kept = serde_json::to_string(&KeptDelegate {
                    caller: caller.as_ref().map(AgentId::as_str),
                    from_task_id: req.from_task_id.as_deref(),
                    agent_id: Some(&agent),
                    launch: None,
                    role: req.role.as_str(),
                    title: &req.title,
                    brief: &req.brief,
                })?;
                let delegating = Delegating {
                    caller: caller.as_ref(),
                    from_task: req.from_task_id.as_deref(),
                    agent: &agent,
                    role: &req.role,
                    title: &req.title,
                    brief: &req.brief,
                    book: &roles.book,
                    key: &req.idempotency_key,
                };
                let mut queued = Vec::new();
                let response = store.once(&req.idempotency_key, &kept, |w| {
                    delegating.record(w, run.harnesses(), &mut queued)
                })?;
                // Committed: handed over here, as `assign` hands its mail over.
                run.hand(queued);
                Ok::<_, Granting>(response)
            })
            .await
            .map_err(|err| Sending::Internal(err.to_string()))??;
        Ok::<_, Granting>(response)
    };
    match delegated.await {
        Ok(response) => axum::Json(response).into_response(),
        Err(err) => granting(err),
    }
}

/// A subtask, as its delegating agent asks for it, and whom it goes to.
struct Delegating<'a> {
    caller: Option<&'a AgentId>,
    /// The parent asked for, which is otherwise the one task the caller coordinates or leads.
    from_task: Option<&'a str>,
    /// As resolved, which may still name no agent that can take a task.
    agent: &'a str,
    role: &'a Role,
    title: &'a str,
    brief: &'a str,
    book: &'a RoleBook,
    /// The verb's key, which the mail's keys are derived from.
    key: &'a str,
}

impl Delegating<'_> {
    /// Checks it as the TypeScript daemon does, in its order, makes the subtask its caller owns
    /// and grants the role on it, under the assignment the caller delegates from.
    fn record(
        &self,
        w: &StoreWriter<'_>,
        harnesses: &Harnesses,
        queued: &mut Vec<Queued>,
    ) -> Result<CreateTaskResponse, Granting> {
        if self.book.get(self.role).is_none() {
            return Err(Granting::NoRole(self.role.clone()));
        }
        let reads = w.reads();
        let Delegation { by, parent, from } =
            check_delegation(reads, self.caller, self.from_task, self.role, self.book)?;
        if self.agent == by.as_str() {
            return Err(refused(
                Refusal::Forbidden,
                "an agent can't delegate to itself",
            ));
        }
        let mut above = match &from {
            Some(from) => reads.granters(from)?,
            None => Vec::new(),
        };
        above.extend(reads.above_on_tree(&parent)?);
        if above.iter().any(|agent| agent.as_str() == self.agent) {
            return Err(refused(
                Refusal::Forbidden,
                &format!(
                    "{} gave you this work: delegate down, to an agent below you",
                    self.agent
                ),
            ));
        }
        let made = w.create_task(
            &NewTask {
                caller: Some(by.clone()),
                key: self.key.to_owned(),
                title: self.title.to_owned(),
                brief: self.brief.to_owned(),
                parent: Some(parent.clone()),
            },
            self.book,
        )?;
        let granted = Grant {
            caller: Some(by),
            task: &made.task_id,
            agent: self.agent,
            role: self.role,
            book: self.book,
            key: self.key,
            under: Under::Delegated {
                parent: &parent,
                by,
            },
        }
        .record(w, harnesses, queued)?;
        let mut event_ids = vec![made.event];
        event_ids.extend(granted.event_ids);
        Ok(CreateTaskResponse {
            task_id: made.task_id,
            assignment_id: Some(granted.assignment_id),
            event_ids,
        })
    }
}

/// Whom a delegation is by, the parent it is part of, and the assignment it hands on from.
struct Delegation<'a> {
    by: &'a AgentId,
    parent: TaskId,
    from: Option<AssignmentId>,
}

/// Checks that `caller` may delegate the role from `from_task`, or from the one task it
/// coordinates or leads (`checkDelegation`). It reads only, so a launch can be refused by it
/// before an agent is started.
fn check_delegation<'a>(
    reads: Reads<'_>,
    caller: Option<&'a AgentId>,
    from_task: Option<&str>,
    role: &Role,
    book: &RoleBook,
) -> Result<Delegation<'a>, Granting> {
    let Some(by) = caller else {
        return Err(refused(Refusal::Forbidden, "only an agent delegates"));
    };
    check_caller(reads, Some(by))?;
    let parent = match from_task {
        Some(id) => TaskId::parse(id).ok_or_else(|| Granting::NoTask(id.to_owned()))?,
        None => delegating_task(reads, by, book)?,
    };
    let view = reads
        .task_view(&parent)?
        .ok_or_else(|| Granting::NoTask(parent.as_str().to_owned()))?;
    let from = check_delegate(&view, by, role, book)?;
    Ok(Delegation { by, parent, from })
}

/// The one task `agent` holds a role on that grants anything, which a delegation that names no
/// task is part of (`delegatingTask`).
fn delegating_task(reads: Reads<'_>, agent: &AgentId, book: &RoleBook) -> Result<TaskId, Granting> {
    let mut held: Vec<TaskId> = Vec::new();
    for assignment in reads.active_assignments_of(agent)? {
        if !book.rules(&assignment.role).grants.is_empty() && !held.contains(&assignment.task_id) {
            held.push(assignment.task_id);
        }
    }
    let which = match held.as_slice() {
        [only] => return Ok(only.clone()),
        [] => "it coordinates or leads no task".to_owned(),
        more => format!(
            "name one of {}",
            more.iter()
                .map(TaskId::as_str)
                .collect::<Vec<_>>()
                .join(", ")
        ),
    };
    Err(refused(
        Refusal::Conflict,
        &format!("say which task to delegate from: {which}"),
    ))
}

fn refused(refusal: Refusal, message: &str) -> Granting {
    Granting::Refused(TaskRefused {
        refusal,
        message: message.to_owned(),
    })
}
