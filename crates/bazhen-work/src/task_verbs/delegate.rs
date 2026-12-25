//! `POST /v1/tasks/delegate`: part of a task an agent leads, handed to another
//! agent as a subtask the delegating agent owns.

use std::collections::BTreeMap;
use std::sync::Arc;

use axum::Extension;
use axum::body::Bytes;
use axum::extract::State;
use axum::response::Response;
use bazhen_core::roles::RoleBook;
use bazhen_core::task::{Refusal, TaskRefused, check_delegate};
use bazhen_daemon::layer::{
    Caller, LabelWord, Launch, LaunchError, LayerTx, RouteCore, Undelivered,
};
use bazhen_protocol::agents::{AgentState, PermissionMode};
use bazhen_protocol::edge::edge;
use bazhen_protocol::ids::{AgentId, AssignmentId, TaskId};
use bazhen_protocol::names::{NameOrNone, Role};
use bazhen_protocol::short_ids::{Named, ShortId};
use bazhen_protocol::tasks::{
    CreateTaskResponse, DelegateTaskRequest, Launch as Launching, TaskDetail, TaskState,
};
use bazhen_store::Gated;
use bazhen_work_config::Snapshot;
use rusqlite::OptionalExtension as _;
use serde::Serialize;

use super::{
    Grant, Granting, Under, answer, brief_of, check_caller, check_role, given, once_in, roles,
    task_kept, task_of,
};
use crate::roles::role_labels;
use crate::store::task_reads::TaskReads;
use crate::store::tasks::{NewTask, create_task};

/// The label key of the task an agent was launched for.
const TASK_LABEL: &str = "task";

/// The labels of an agent launched for `task`.
fn task_labels(task: &TaskId) -> Result<BTreeMap<LabelWord, LabelWord>, Granting> {
    let word = |text: &str| {
        LabelWord::parse(text)
            .ok_or_else(|| Granting::Internal(format!("{text} isn't a label word")))
    };
    Ok(BTreeMap::from([(word(TASK_LABEL)?, word(task.as_str())?)]))
}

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
    launch: Option<&'a Launching>,
    role: &'a str,
    title: &'a str,
    brief: &'a str,
}

/// `POST /v1/tasks/delegate`: makes a subtask the calling agent owns, under the task it names or
/// the one task it leads, and gives it to the agent named, by name or id, or to
/// one it launches for it. Only an agent delegates.
pub(crate) async fn delegate(
    State(core): State<RouteCore>,
    Extension(caller): Extension<Caller>,
    body: Bytes,
) -> Response {
    answer(delegated(&core, &caller, &body).await)
}

async fn delegated(
    core: &RouteCore,
    caller: &Caller,
    body: &[u8],
) -> Result<CreateTaskResponse, Granting> {
    let req =
        edge::<DelegateTaskRequest>(body).map_err(|refused| Undelivered::invalid(refused.0))?;
    match req.launch.clone() {
        Some(launch) => launch_and_delegate(core, caller, req, launch).await,
        None => delegate_to_named(core, caller, req).await,
    }
}

/// The delegation to the running agent the request names.
async fn delegate_to_named(
    core: &RouteCore,
    caller: &Caller,
    req: DelegateTaskRequest,
) -> Result<CreateTaskResponse, Granting> {
    let roles = roles(core).await?;
    let by = caller.agent().cloned();
    core.acting_for(caller)
        .write(move |tx| {
            // The edge takes a request only with an agent or a launch, and one with a launch
            // is delegated elsewhere, so this refusal is never reached.
            let reference = req
                .agent_id
                .as_ref()
                .ok_or_else(|| refused(Refusal::Conflict, "name the agent, or launch one"))?
                .as_str();
            let agent = tx
                .reads()
                .resolve_agent(reference)?
                .ok_or_else(|| Undelivered::unnamed(reference))?;
            let from_task = task_kept(tx, req.from_task_id.as_deref())?;
            let kept = serde_json::to_string(&KeptDelegate {
                caller: by.as_ref().map(AgentId::as_str),
                from_task_id: from_task.as_deref(),
                agent_id: Some(&agent),
                launch: None,
                role: req.role.as_str(),
                title: &req.title,
                brief: &req.brief,
            })?;
            once_in(tx, &req.idempotency_key, &kept, || {
                Delegating {
                    caller: by.as_ref(),
                    from_task: req.from_task_id.as_deref(),
                    agent: &agent,
                    role: &req.role,
                    title: &req.title,
                    brief: &req.brief,
                    roles: &roles,
                    key: &req.idempotency_key,
                }
                .record(tx)
            })
        })
        .await?
}

/// The delegation to an agent launched for it, in the write that records the launch: a
/// delegation refused launches nothing. A key already answered is answered so before any check,
/// and every refusal the delegation can be read for is answered before anything starts.
async fn launch_and_delegate(
    core: &RouteCore,
    caller: &Caller,
    req: DelegateTaskRequest,
    launch: Launching,
) -> Result<CreateTaskResponse, Granting> {
    let roles = roles(core).await?;
    let by = caller.agent().cloned();
    let acting = core.acting_for(caller);
    let prepared = {
        let (req, launch, roles) = (req.clone(), launch.clone(), Arc::clone(&roles));
        acting
            .write(move |tx| {
                let from_task = task_kept(tx, req.from_task_id.as_deref())?;
                let kept = serde_json::to_string(&KeptDelegate {
                    caller: by.as_ref().map(AgentId::as_str),
                    from_task_id: from_task.as_deref(),
                    agent_id: None,
                    launch: Some(&launch),
                    role: req.role.as_str(),
                    title: &req.title,
                    brief: &req.brief,
                })?;
                if let Some(prior) = replayed(tx, &req.idempotency_key, &kept)?
                    && settled(tx, &prior)?
                {
                    return Ok::<_, Granting>(Err(prior));
                }
                let prepared = prepare(tx, by.as_ref(), &req, &launch, roles.book())?;
                Ok(Ok((prepared, kept)))
            })
            .await??
    };
    let (
        Prepared {
            by,
            cwd,
            project,
            mode,
        },
        kept,
    ) = match prepared {
        Ok(prepared) => prepared,
        Err(prior) => return Ok(prior),
    };
    let agent = Launch {
        idempotency_key: format!("delegate:{}", req.idempotency_key),
        harness: launch.harness,
        cwd,
        project: Some(project),
        name: launch.name.clone(),
        theme: None,
        cols: None,
        rows: None,
        compact_window_tokens: None,
        model: None,
        permission_mode: mode,
        session: None,
        launcher: launch.launcher.clone(),
        launcher_digest: None,
        prompt: roles.launch_prompt(Some(&req.role)),
        labels: role_labels(&req.role).map_err(|err| Granting::Internal(err.to_owned()))?,
        by: Some(by.clone()),
    };
    let (key, again) = (req.idempotency_key.clone(), kept.clone());
    let delegator = by.clone();
    let launched = acting
        .launch(agent, move |tx, agent| {
            once_in(tx, &req.idempotency_key, &kept, || {
                let made = Delegating {
                    caller: Some(&by),
                    from_task: req.from_task_id.as_deref(),
                    agent: agent.as_str(),
                    role: &req.role,
                    title: &req.title,
                    brief: &req.brief,
                    roles: &roles,
                    key: &req.idempotency_key,
                }
                .record(tx)?;
                tx.label_launched(&task_labels(&made.task_id)?)?;
                Ok(made)
            })
        })
        .await;
    match launched {
        Ok((_, Some(response))) => Ok(response),
        // A launch its key already made, by a request like this one that ran beside it: what
        // that request's delegation answered.
        Ok((_, None)) => acting
            .write(move |tx| replayed(tx, &key, &again))
            .await??
            .ok_or_else(|| Granting::Internal("a repeated launch left no delegation".to_owned())),
        // The agent it names was undone with its launch, and lacks only what its delegator does.
        Err(LaunchError::Also(Granting::AgentNeeds(_, unmet))) => {
            Err(Granting::AgentNeeds(delegator, unmet))
        }
        Err(LaunchError::Also(err)) => Err(err),
        Err(LaunchError::Refused(err)) => Err(Granting::Launch(err)),
        Err(LaunchError::Unavailable) => Err(Granting::NoTerminals),
    }
}

/// Whether the delegation `prior` answered stands as answered: its agent's launch isn't still on
/// its way, nor failed. One whose agent is, a repeat asks its launch again under the same key, which
/// the core answers once the start has settled, as it settled.
fn settled(tx: &LayerTx<'_>, prior: &CreateTaskResponse) -> Result<bool, Granting> {
    let Some(assignment) = &prior.assignment_id else {
        return Ok(true);
    };
    let agent: Option<String> = tx
        .query_row(
            "SELECT agent_session_id FROM assignments WHERE id = ?",
            [assignment.as_str()],
            |row| row.get(0),
        )
        .optional()?;
    let Some(agent) = agent else {
        return Ok(true);
    };
    let failed = tx.reads().agent_state(&agent)?.as_deref() == Some(AgentState::Failed.as_str());
    Ok(!failed && !tx.reads().agent_launching(&agent)?)
}

/// What the delegation under `key` first answered, if it was asked as `kept`.
fn replayed(
    tx: &LayerTx<'_>,
    key: &str,
    kept: &str,
) -> Result<Option<CreateTaskResponse>, Granting> {
    tx.replay(key, kept).map_err(|err| match err {
        bazhen_daemon::layer::OnceError::Conflict(_) => Granting::Conflict(key.to_owned()),
        err => err.into(),
    })
}

/// What a launching delegation is launched with, after each refusal that can be read before a
/// launch, so nothing starts for a delegation refused anyway.
fn prepare(
    gated: &Gated<'_>,
    caller: Option<&AgentId>,
    req: &DelegateTaskRequest,
    launch: &Launching,
    book: &RoleBook,
) -> Result<Prepared, Granting> {
    check_role(book, &req.role)?;
    let Delegation { by, parent, .. } =
        check_delegation(gated, caller, req.from_task_id.as_deref(), &req.role, book)?;
    // The subtask as its grant will tell it. Its ids are as long as any it can get, and name no
    // task the store has, so no handoff note is read for it.
    let subtask = TaskDetail {
        id: TaskId::mint(0, [0; 16]),
        short_id: ShortId::new("TTTT", 999_999_999),
        title: req.title.clone(),
        state: TaskState::Open,
        owner_agent_id: Some(by.clone()),
        parent_task_id: Some(parent),
        parent_short_id: ShortId::new("TTTT", 999_999_999),
        brief: req.brief.clone(),
        note: None,
        assignments: Vec::new(),
        subtasks: Vec::new(),
        notes: Vec::new(),
        project: None,
        waits_on: Vec::new(),
        put_off: false,
    };
    brief_of(gated, &subtask, &req.role, book, (Some(by), Some(by)), None)?;
    let delegator = gated
        .reads()
        .launched_with(by.as_str())?
        .ok_or_else(|| Undelivered::unnamed(by.as_str()))?;
    let mode = delegator.permission_mode;
    if let Some(mode) = mode
        && !mode.fits(launch.harness)
    {
        return Err(Undelivered::invalid(format!(
            "{by} runs in permission mode {}, which {} doesn't take, so it can't delegate to a \
             launch on it",
            mode.as_str(),
            launch.harness.as_str()
        ))
        .into());
    }
    Ok(Prepared {
        by: by.clone(),
        cwd: launch.cwd.clone().unwrap_or(delegator.cwd),
        project: if delegator.project.is_empty() {
            NameOrNone::None
        } else {
            NameOrNone::Name(delegator.project)
        },
        mode,
    })
}

/// Whom a launching delegation is by, and what its agent is launched in: its directory, and the
/// delegator's own project and permission mode, so no agent widens what it may do by delegating.
struct Prepared {
    by: AgentId,
    cwd: String,
    project: NameOrNone,
    mode: Option<PermissionMode>,
}

/// A subtask, as its delegating agent asks for it, and whom it goes to.
struct Delegating<'a> {
    caller: Option<&'a AgentId>,
    /// The parent asked for, which is otherwise the one task the caller leads.
    from_task: Option<&'a str>,
    /// As resolved, which may still name no agent that can take a task.
    agent: &'a str,
    role: &'a Role,
    title: &'a str,
    brief: &'a str,
    roles: &'a Snapshot,
    /// The verb's key, which the mail's keys are derived from.
    key: &'a str,
}

impl Delegating<'_> {
    /// Checks it as the TypeScript daemon did, in its order, makes the subtask its caller owns
    /// and grants the role on it, under the assignment the caller delegates from.
    fn record(&self, tx: &LayerTx<'_>) -> Result<CreateTaskResponse, Granting> {
        let book = self.roles.book();
        check_role(book, self.role)?;
        let Delegation { by, parent, from } =
            check_delegation(tx, self.caller, self.from_task, self.role, book)?;
        check_hands_down(tx, by, self.agent, &parent, from.as_ref(), book)?;
        let made = create_task(
            tx,
            &NewTask {
                caller: Some(by.clone()),
                key: self.key.to_owned(),
                title: self.title.to_owned(),
                brief: self.brief.to_owned(),
                parent: Some(Named::Long(parent.clone())),
            },
            Some(self.agent),
            book,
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
    }
}

/// Refuses to hand part of `parent`, which `by` hands on from its assignment `from`, to `by`
/// itself or to an agent above it.
pub(super) fn check_hands_down(
    gated: &Gated<'_>,
    by: &AgentId,
    agent: &str,
    parent: &TaskId,
    from: Option<&AssignmentId>,
    book: &RoleBook,
) -> Result<(), Granting> {
    if agent == by.as_str() {
        return Err(refused(
            Refusal::Forbidden,
            "an agent can't delegate to itself",
        ));
    }
    let reads = TaskReads(gated);
    let mut above = match from {
        Some(from) => reads.granters(from)?,
        None => Vec::new(),
    };
    above.extend(reads.above_on_tree(parent, book)?);
    if above.iter().any(|above| above.as_str() == agent) {
        return Err(refused(
            Refusal::Forbidden,
            &format!("{agent} gave you this work: delegate down, to an agent below you"),
        ));
    }
    Ok(())
}

/// Whom a delegation is by, the parent it is part of, and the assignment it hands on from.
struct Delegation<'a> {
    by: &'a AgentId,
    parent: TaskId,
    from: Option<AssignmentId>,
}

/// Checks that `caller` may delegate the role from `from_task`, or from the one task it
/// leads. It reads only, so a launch can be refused by it before an agent is
/// started.
fn check_delegation<'a>(
    gated: &Gated<'_>,
    caller: Option<&'a AgentId>,
    from_task: Option<&str>,
    role: &Role,
    book: &RoleBook,
) -> Result<Delegation<'a>, Granting> {
    let Some(by) = caller else {
        return Err(refused(Refusal::Forbidden, "only an agent delegates"));
    };
    check_caller(gated, Some(by))?;
    let parent = match from_task {
        Some(id) => task_of(gated, &given(id)?)?,
        None => delegating_task(gated, by, book)?,
    };
    let view = TaskReads(gated)
        .task_view(&parent)?
        .ok_or_else(|| Granting::NoTask(parent.as_str().to_owned()))?;
    let from = check_delegate(&view, by, role, book)?;
    Ok(Delegation { by, parent, from })
}

/// The one task `agent` holds a role on that grants anything, which a delegation that names no
/// task is part of.
fn delegating_task(
    gated: &Gated<'_>,
    agent: &AgentId,
    book: &RoleBook,
) -> Result<TaskId, Granting> {
    let mut held: Vec<TaskId> = Vec::new();
    for assignment in TaskReads(gated).active_assignments_of(agent)? {
        if !book.rules(&assignment.role).grants.is_empty() && !held.contains(&assignment.task_id) {
            held.push(assignment.task_id);
        }
    }
    let which = match held.as_slice() {
        [only] => return Ok(only.clone()),
        [] => "it leads no task".to_owned(),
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
