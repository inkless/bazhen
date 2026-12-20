//! `POST /v1/tasks/delegate`: part of a task an agent coordinates or leads, handed to another
//! agent as a subtask the delegating agent owns.

use std::sync::Arc;

use axum::Extension;
use axum::body::Bytes;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use bazhen_core::roles::RoleBook;
use bazhen_core::task::{Refusal, TaskRefused, check_delegate};
use bazhen_harness::Harnesses;
use bazhen_protocol::agents::{LaunchAgentRequest, PermissionMode};
use bazhen_protocol::edge::edge;
use bazhen_protocol::ids::{AgentId, AssignmentId, AttentionId, TaskId};
use bazhen_protocol::mail::AttentionKind;
use bazhen_protocol::mail_events::AttentionOpened;
use bazhen_protocol::names::Role;
use bazhen_protocol::tasks::{
    CreateTaskResponse, DelegateTaskRequest, Launch, TaskDetail, TaskState,
};
use bazhen_store::{NewTask, Reads, Store, Writer as StoreWriter};
use serde::Serialize;

use super::{Grant, Granting, Under, brief_of, check_caller, granting};
use crate::agents::{AgentError, Agents};
use crate::attention::printable;
use crate::callers::{Caller, caller_of};
use crate::failure::failure_detail;
use crate::mail::{CLOSED_CALLER, Queued, Sending};
use crate::roles::RolesNow;
use crate::routes::Shared;
use crate::task_mail::summary_title;

/// The delegation as the TypeScript daemon kept it under its key: the agent as resolved, and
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
/// the one task it coordinates or leads, and gives it to the agent named, by name or id, or to
/// one it launches for it. Only an agent delegates.
pub(crate) async fn delegate(
    State(shared): State<Shared>,
    caller: Option<Extension<Caller>>,
    body: Bytes,
) -> Response {
    let delegated = async {
        let req =
            edge::<DelegateTaskRequest>(&body).map_err(|refused| Sending::Invalid(refused.0))?;
        let run = shared.agents.clone().ok_or(Sending::Unavailable)?;
        let caller = caller_of(caller);
        match req.launch.clone() {
            Some(launch) => launch_and_delegate(shared.clone(), run, caller, req, launch).await,
            None => delegate_to_named(&shared, run, caller, req).await,
        }
    };
    match delegated.await {
        Ok(response) => axum::Json(response).into_response(),
        Err(err) => granting(err),
    }
}

/// The delegation to the running agent the request names.
async fn delegate_to_named(
    shared: &Shared,
    run: Arc<Agents>,
    caller: Option<AgentId>,
    req: DelegateTaskRequest,
) -> Result<CreateTaskResponse, Granting> {
    let roles = shared.roles.current();
    shared
        .store
        .run(move |store| {
            // The edge takes a request only with an agent or a launch, and one with a launch
            // is delegated elsewhere, so this refusal is never reached.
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
                roles: &roles,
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
        .map_err(|err| Sending::Internal(err.to_string()))?
}

/// The delegation to an agent launched for it. A key already answered is answered so before any
/// check. Every refusal the delegation can be read for is answered before anything starts. The
/// launch, the delegation and any escalation then run to their end on the daemon's tasks, whether
/// or not the caller waits.
async fn launch_and_delegate(
    shared: Shared,
    run: Arc<Agents>,
    caller: Option<AgentId>,
    req: DelegateTaskRequest,
    launch: Launch,
) -> Result<CreateTaskResponse, Granting> {
    let roles = shared.roles.current();
    let kept = serde_json::to_string(&KeptDelegate {
        caller: caller.as_ref().map(AgentId::as_str),
        from_task_id: req.from_task_id.as_deref(),
        agent_id: None,
        launch: Some(&launch),
        role: req.role.as_str(),
        title: &req.title,
        brief: &req.brief,
    })?;
    let prepared = {
        let (req, launch, kept, roles) = (
            req.clone(),
            launch.clone(),
            kept.clone(),
            Arc::clone(&roles),
        );
        shared
            .store
            .run(move |store| {
                let prior = store.write(|w| {
                    Ok::<_, Granting>(w.replay::<CreateTaskResponse>(&req.idempotency_key, &kept)?)
                })?;
                if let Some(prior) = prior {
                    return Ok(Err(prior));
                }
                Ok::<_, Granting>(Ok(prepare(
                    store.reads(),
                    caller.as_ref(),
                    &req,
                    &launch,
                    &roles.book,
                )?))
            })
            .await
            .map_err(|err| Sending::Internal(err.to_string()))??
    };
    let Prepared { by, cwd, mode } = match prepared {
        Ok(prepared) => prepared,
        Err(prior) => return Ok(prior),
    };
    let request = LaunchAgentRequest {
        idempotency_key: format!("{}:launch:{by}", req.idempotency_key),
        harness: launch.harness,
        cwd,
        project: None,
        theme: None,
        name: launch.name.clone(),
        role: Some(req.role.clone()),
        compact_window_tokens: None,
        model: None,
        permission_mode: mode,
        session: None,
    };
    let launched = Launched {
        shared,
        roles,
        req,
        kept,
        by,
        request,
    };
    run.completing(
        move |agents| async move { Ok::<_, AgentError>(launched.delegate(agents).await) },
    )
    .await
    .map_err(Granting::Launch)?
}

/// What a launching delegation is launched with, after each refusal that can be read before a
/// launch, so nothing starts for a delegation refused anyway.
fn prepare(
    reads: Reads<'_>,
    caller: Option<&AgentId>,
    req: &DelegateTaskRequest,
    launch: &Launch,
    book: &RoleBook,
) -> Result<Prepared, Granting> {
    if book.get(&req.role).is_none() {
        return Err(Granting::NoRole(req.role.clone()));
    }
    let Delegation { by, parent, .. } =
        check_delegation(reads, caller, req.from_task_id.as_deref(), &req.role, book)?;
    // The subtask as its grant will tell it. Its id is as long as the one it will get, and names
    // no task the store has, so no handoff note is read for it.
    let subtask = TaskDetail {
        id: TaskId::mint(0, [0; 16]),
        title: req.title.clone(),
        state: TaskState::Open,
        owner_agent_id: Some(by.clone()),
        parent_task_id: Some(parent),
        brief: req.brief.clone(),
        note: None,
        assignments: Vec::new(),
        subtasks: Vec::new(),
        notes: Vec::new(),
    };
    brief_of(reads, &subtask, &req.role, book, Some(by), Some(by))?;
    let delegator = reads.agent_launch(by.as_str())?;
    let mode = delegator.as_ref().and_then(|d| d.permission_mode);
    if let Some(mode) = mode
        && !mode.fits(launch.harness)
    {
        return Err(Granting::Launch(AgentError::Invalid(format!(
            "{by} runs in permission mode {}, which {} doesn't take, so it can't delegate to a \
             launch on it",
            mode.as_str(),
            launch.harness.as_str()
        ))));
    }
    let cwd = match (&launch.cwd, delegator) {
        (Some(cwd), _) => cwd.clone(),
        (None, Some(delegator)) => delegator.cwd,
        (None, None) => return Err(Sending::Unnamed(by.as_str().to_owned()).into()),
    };
    Ok(Prepared {
        by: by.clone(),
        cwd,
        mode,
    })
}

/// Whom a launching delegation is by, the directory its agent is launched in, and the permission
/// mode it is launched in: the delegator's own, so no agent widens what it may do by delegating.
struct Prepared {
    by: AgentId,
    cwd: String,
    mode: Option<PermissionMode>,
}

/// A delegation whose agent is yet to be launched.
struct Launched {
    shared: Shared,
    roles: Arc<RolesNow>,
    req: DelegateTaskRequest,
    kept: String,
    by: AgentId,
    request: LaunchAgentRequest,
}

impl Launched {
    /// Launches the agent, settled, and delegates to it. A delegation refused leaves the agent
    /// running with no work, so the human is told of it, once per launch.
    async fn delegate(self, agents: Arc<Agents>) -> Result<CreateTaskResponse, Granting> {
        let launched = agents
            .launch_by(&self.request, &self.by)
            .await
            .map_err(Granting::Launch)?;
        let agent = launched.agent_id;
        let delegated = {
            let (req, kept, by, agent, roles, agents) = (
                self.req.clone(),
                self.kept,
                self.by.clone(),
                agent.clone(),
                Arc::clone(&self.roles),
                Arc::clone(&agents),
            );
            self.shared
                .store
                .run(move |store| {
                    let delegating = Delegating {
                        caller: Some(&by),
                        from_task: req.from_task_id.as_deref(),
                        agent: agent.as_str(),
                        role: &req.role,
                        title: &req.title,
                        brief: &req.brief,
                        roles: &roles,
                        key: &req.idempotency_key,
                    };
                    let mut queued = Vec::new();
                    let response = store.once(&req.idempotency_key, &kept, |w| {
                        delegating.record(w, agents.harnesses(), &mut queued)
                    })?;
                    agents.hand(queued);
                    Ok::<_, Granting>(response)
                })
                .await
                .map_err(|err| Sending::Internal(err.to_string()))?
        };
        let Err(err) = delegated else {
            return delegated;
        };
        let unworked = Unworked::of(
            &self.request.idempotency_key,
            agent,
            self.by,
            self.req.title,
            &err,
        );
        match self
            .shared
            .store
            .run(move |store| unworked.raise(store))
            .await
        {
            Ok(Ok(())) => {}
            Ok(Err(raising)) => {
                tracing::warn!(
                    "bazhen: an unworked agent's escalation failed: {}",
                    raising.message()
                );
            }
            Err(raising) => {
                tracing::warn!("bazhen: an unworked agent's escalation failed: {raising}");
            }
        }
        Err(err)
    }
}

/// An agent launched for a delegation that was then refused.
pub(super) struct Unworked {
    /// The key it is raised under, once per launch.
    key: String,
    agent: AgentId,
    by: AgentId,
    title: String,
    why: String,
}

impl Unworked {
    /// `agent`, which `by` launched under `launch_key` to delegate `title` to, the delegation then
    /// refused as `err` says. The reason is told as a failure's detail is: a store's or a
    /// runtime's error can carry a secret.
    pub(super) fn of(
        launch_key: &str,
        agent: AgentId,
        by: AgentId,
        title: String,
        err: &Granting,
    ) -> Self {
        Self {
            key: format!("{launch_key}:refused"),
            agent,
            by,
            title,
            why: failure_detail(&err.message()),
        }
    }

    /// Puts the agent in the human's inbox, once per launch, while it runs with no work: it
    /// would otherwise run on unseen. One closing or gone, or given work since, isn't raised.
    pub(super) fn raise(self, store: &mut Store) -> Result<(), Granting> {
        let summary = printable(&format!(
            "{} launched this agent to delegate {} to it, but the delegation was then refused \
             ({}). Close it if it isn't needed.",
            self.by,
            summary_title(&self.title),
            self.why
        ));
        store.once(&self.key, "{}", |w| {
            let reads = w.reads();
            let open = reads
                .agent_state(self.agent.as_str())?
                .is_some_and(|state| !CLOSED_CALLER.contains(&state.as_str()));
            if !open || !reads.active_assignments_of(&self.agent)?.is_empty() {
                return Ok(None::<AttentionId>);
            }
            let (id, _) = w.open_attention(AttentionOpened {
                agent_id: self.agent.clone(),
                summary,
                kind: Some(AttentionKind::Escalation),
                task_id: None,
                message_id: None,
                tool_use_id: None,
                main_agent: true,
                detail: None,
            })?;
            Ok::<_, Granting>(Some(id))
        })?;
        Ok(())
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
    roles: &'a RolesNow,
    /// The verb's key, which the mail's keys are derived from.
    key: &'a str,
}

impl Delegating<'_> {
    /// Checks it as the TypeScript daemon did, in its order, makes the subtask its caller owns
    /// and grants the role on it, under the assignment the caller delegates from.
    fn record(
        &self,
        w: &StoreWriter<'_>,
        harnesses: &Harnesses,
        queued: &mut Vec<Queued>,
    ) -> Result<CreateTaskResponse, Granting> {
        if self.roles.book.get(self.role).is_none() {
            return Err(Granting::NoRole(self.role.clone()));
        }
        let reads = w.reads();
        let Delegation { by, parent, from } = check_delegation(
            reads,
            self.caller,
            self.from_task,
            self.role,
            &self.roles.book,
        )?;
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
            &self.roles.book,
        )?;
        let granted = Grant {
            caller: Some(by),
            task: &made.task_id,
            agent: self.agent,
            role: self.role,
            roles: self.roles,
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
/// coordinates or leads. It reads only, so a launch can be refused by it before an agent is
/// started.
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
/// task is part of.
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
