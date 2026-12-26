//! A task started on a new agent, launched for it: `POST /v1/tasks/:id/start`, and a create that
//! asks for a launch. Nothing else puts an agent on a task that never had it, so an agent works on
//! the one task it was launched for.

use std::collections::BTreeMap;
use std::sync::Arc;

use axum::Extension;
use axum::body::Bytes;
use axum::extract::State;
use axum::response::Response;
use bazhen_core::roles::RoleBook;
use bazhen_core::task::{Refusal, TaskRefused};
use bazhen_daemon::layer::{
    Caller, Folders, LabelWord, Launch, LaunchError, LaunchedNamed, LayerTx, Naming, PathId,
    RouteCore, Undelivered, Worktree,
};
use bazhen_protocol::agents::{AgentState, HarnessId};
use bazhen_protocol::edge::{EdgeCheck, KEY_RULE, Refused, edge, is_key, task_launch};
use bazhen_protocol::ids::{AgentId, TaskId, kind};
use bazhen_protocol::names::{AgentName, LauncherName, NameOrNone, Role};
use bazhen_protocol::short_ids::{Named, ShortId};
use bazhen_protocol::tasks::{CreateTaskResponse, Launch as Launching, TaskState};
use bazhen_store::Gated;
use bazhen_work_config::Snapshot;
use serde::{Deserialize, Serialize};

use super::reopen::goes_back;
use super::{
    Grant, Granting, answer, check_caller, check_role, given, name_of, no_such, once_named, roles,
    task_of,
};
use crate::roles::role_labels;
use crate::store::projects::{gives_worktrees, labelled};
use crate::store::task_reads::TaskReads;
use crate::store::tasks::{NewTask, create_task};
use crate::task_mail::named;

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

/// What a task's id or short id matches, whole, as [`Named`] reads it.
#[cfg(feature = "schema")]
const NAMED_TASK: &str =
    "^(?:task_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}|[A-Za-z]{1,4}-[1-9][0-9]{0,8})$";

/// `POST /v1/tasks/{id}/start`: a new agent launched for an open task nobody holds, as a create's
/// `launch` asks for one. It answers what that create does.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct StartTaskRequest {
    #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 200)))]
    pub idempotency_key: String,
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub harness: HarnessId,
    /// Its role on the task, and the one it is launched in.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub role: Role,
    #[serde(
        default,
        deserialize_with = "bazhen_protocol::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "String", length(min = 1)))]
    pub cwd: Option<String>,
    #[serde(
        default,
        deserialize_with = "bazhen_protocol::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub launcher: Option<LauncherName>,
    #[serde(
        default,
        deserialize_with = "bazhen_protocol::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(
        feature = "schema",
        schemars(with = "String", regex(pattern = "^[0-9a-f]{64}$"))
    )]
    pub launcher_digest: Option<String>,
    /// Whether it starts in a git worktree of its task's own, made for it where there is none yet.
    /// Without this, as the task's project says.
    #[serde(
        default,
        deserialize_with = "bazhen_protocol::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "bool"))]
    pub worktree: Option<bool>,
    /// The task whose worktree it starts in, in place of its own task's. For the human and that
    /// task's owner.
    #[serde(
        default,
        deserialize_with = "bazhen_protocol::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "String", regex(pattern = NAMED_TASK)))]
    pub worktree_of: Option<Named<kind::Task>>,
    /// The task whose worktree has the commit its new worktree starts from, in place of the
    /// repository's main branch.
    #[serde(
        default,
        deserialize_with = "bazhen_protocol::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "String", regex(pattern = NAMED_TASK)))]
    pub worktree_from: Option<Named<kind::Task>>,
}

impl StartTaskRequest {
    /// The launch it asks for, as a create's `launch` does.
    fn launch(&self) -> Launching {
        Launching {
            harness: self.harness,
            role: self.role.clone(),
            cwd: self.cwd.clone(),
            launcher: self.launcher.clone(),
            launcher_digest: self.launcher_digest.clone(),
            worktree: self.worktree,
            worktree_of: self.worktree_of.clone(),
            worktree_from: self.worktree_from.clone(),
        }
    }
}

impl EdgeCheck for StartTaskRequest {
    fn checked(self) -> Result<Self, Refused> {
        if !is_key(&self.idempotency_key) {
            return Err(Refused(KEY_RULE.to_owned()));
        }
        task_launch(&self.launch())?;
        Ok(self)
    }
}

/// What the start's key is kept for.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct KeptStart<'a> {
    caller: Option<&'a str>,
    task_id: &'a str,
    launch: &'a Launching,
}

/// `POST /v1/tasks/:id/start`: launches a new agent for an open task that nobody holds, and gives
/// it the task, for the human or the agent that owns it.
pub(crate) async fn start(
    State(core): State<RouteCore>,
    Extension(caller): Extension<Caller>,
    PathId(id): PathId,
    body: Bytes,
) -> Response {
    answer(started(&core, &caller, &id, &body).await)
}

async fn started(
    core: &RouteCore,
    caller: &Caller,
    id: &str,
    body: &[u8],
) -> Result<CreateTaskResponse, Granting> {
    let req = edge::<StartTaskRequest>(body).map_err(|refused| Undelivered::invalid(refused.0))?;
    let given = given(id)?;
    let asked = req.launch();
    let (task, launch) = core
        .read(move |gated| {
            Ok(task_of(gated, &given).and_then(|task| Ok((task, by_long_ids(gated, asked)?))))
        })
        .await???;
    let kept = serde_json::to_string(&KeptStart {
        caller: caller.agent().map(AgentId::as_str),
        task_id: task.as_str(),
        launch: &launch,
    })?;
    let starting = Starting {
        caller: caller.agent().cloned(),
        key: req.idempotency_key,
        kept,
        what: What::Open(task),
        launch,
    };
    starting.run(core, caller).await
}

/// `launch`, the tasks it names by their long ids, so that a repeat by the other ones is the same
/// request.
///
/// # Errors
///
/// [`Granting::NoTask`] for a short id no task has.
pub(crate) fn by_long_ids(gated: &Gated<'_>, launch: Launching) -> Result<Launching, Granting> {
    let long = |named: Option<Named<kind::Task>>| {
        let task = named.map(|named| task_of(gated, &named)).transpose()?;
        Ok::<_, Granting>(task.map(Named::Long))
    };
    Ok(Launching {
        worktree_of: long(launch.worktree_of)?,
        worktree_from: long(launch.worktree_from)?,
        ..launch
    })
}

/// What a start gives its agent.
pub(crate) enum What {
    /// A task it makes, in the same write.
    New(NewTask),
    /// One there is.
    Open(TaskId),
}

/// A start, as its caller asks for it.
pub(crate) struct Starting {
    pub(crate) caller: Option<AgentId>,
    pub(crate) key: String,
    /// The request, as its key keeps it.
    pub(crate) kept: String,
    pub(crate) what: What,
    pub(crate) launch: Launching,
}

/// The task a start gives its agent.
struct Given {
    task: TaskId,
    /// None for a task from before tasks had one.
    short_id: Option<ShortId>,
    /// The event that made it, if the start did.
    made: Option<u64>,
}

/// Where the agent is launched. The core holds an agent's start to that agent's own permission mode
/// and directory.
struct Place {
    cwd: String,
    /// None for the launch's own, found by where it starts.
    project: Option<NameOrNone>,
    worktree: Worktree,
}

impl Starting {
    /// Launches the agent, and in the write that records the launch makes the task, if it is new,
    /// and gives it to the agent: a start refused anywhere launches nothing and makes nothing. A
    /// key already answered is answered so before any check.
    pub(crate) async fn run(
        self,
        core: &RouteCore,
        caller: &Caller,
    ) -> Result<CreateTaskResponse, Granting> {
        let roles = roles(core).await?;
        let acting = core.acting_for(caller);
        let this = Arc::new(self);
        let (start, words) = (Arc::clone(&this), Arc::clone(&roles));
        let placed = acting
            .write(move |tx| {
                if let Some(prior) = start.replayed(tx)?
                    && settled(tx, &prior)?
                {
                    return Ok::<_, Granting>(Err(prior));
                }
                check_role(words.book(), &start.launch.role)?;
                Ok(Ok(start.place(tx)?))
            })
            .await??;
        let place = match placed {
            Ok(place) => place,
            Err(prior) => return Ok(prior),
        };
        let agent = this.agent(place, &roles)?;
        let (start, folders) = (Arc::clone(&this), core.folders());
        let launched = acting
            .launch_named(agent, move |tx, project| {
                let given = start.task(tx, project)?;
                let name = agent_name(tx, start.caller.as_ref(), roles.book(), &given)?;
                let worktree = match start.launch.worktree {
                    Some(asked) => asked,
                    None => start.launch.worktree_from.is_some() || gives_worktrees(tx, project)?,
                };
                let also = move |tx: &LayerTx<'_>, agent: &AgentId| {
                    start.give(tx, &roles, given, agent, &folders)
                };
                Ok(Naming {
                    name,
                    worktree,
                    also,
                })
            })
            .await;
        match launched {
            Ok(LaunchedNamed {
                wrote: Some(response),
                folder,
                ..
            }) => Ok(CreateTaskResponse {
                notice: folder,
                ..response
            }),
            // A launch its key already made, by a request like this one that ran beside it: what
            // that request answered.
            Ok(LaunchedNamed { wrote: None, .. }) => acting
                .write(move |tx| this.replayed(tx))
                .await??
                .ok_or_else(|| Granting::Internal("a repeated launch started no task".to_owned())),
            // The agent it names was undone with its launch, and lacks only what its launch does.
            Err(LaunchError::Also(Granting::AgentNeeds(_, unmet))) => Err(match &this.caller {
                Some(by) => Granting::AgentNeeds(by.clone(), unmet),
                None => Granting::LaunchNeeds(unmet),
            }),
            Err(LaunchError::Also(err)) => Err(err),
            Err(LaunchError::Refused(err)) if err.failed_to_start() => {
                // Without the task's id the launch's own error is still the answer.
                let left = acting.write(move |tx| this.left_open(tx)).await;
                let left = left.ok().and_then(Result::ok).flatten();
                Err(Granting::Unstarted(err, left))
            }
            Err(LaunchError::Refused(err)) => Err(Granting::Launch(err)),
            Err(LaunchError::Unavailable) => Err(Granting::NoTerminals),
        }
    }

    /// What this start first answered, if its key has.
    fn replayed(&self, tx: &LayerTx<'_>) -> Result<Option<CreateTaskResponse>, Granting> {
        tx.replay(&self.key, &self.kept)
            .map_err(|err| once_named(&self.key, err))
    }

    /// What the task this start gave an agent that failed to start is called, while it is open with
    /// nobody on it.
    fn left_open(&self, tx: &LayerTx<'_>) -> Result<Option<String>, Granting> {
        let Some(prior) = self.replayed(tx)? else {
            return Ok(None);
        };
        let reads = TaskReads(tx);
        let view = reads.task_view(&prior.task_id)?;
        let left = view.is_some_and(|v| v.state == TaskState::Open && v.active.is_empty());
        Ok(left.then(|| reads.called(&prior.task_id)).transpose()?)
    }

    /// The agent is in the project its task is in: an open one's own, before that of the agent
    /// starting it; and for a new one, that of the agent making it, before its parent's. A label whose
    /// project was forgotten names none.
    fn place(&self, gated: &Gated<'_>) -> Result<Place, Granting> {
        let within = match &self.what {
            What::New(task) => task.parent_in(gated)?,
            What::Open(task) => Some(task.clone()),
        };
        let project = match &within {
            Some(task) => {
                let reads = TaskReads(gated);
                reads.task(task)?.ok_or_else(|| no_such(task))?;
                labelled(gated, reads.project(task)?)?
            }
            None => None,
        };
        let worktree = self.worktree(gated)?;
        let Some(by) = &self.caller else {
            let cwd = match &worktree {
                // The launch finds it from the worktree.
                Worktree::Of(_) => String::new(),
                _ => self.launch.cwd.clone().ok_or_else(|| {
                    Undelivered::invalid("say where the agent works, in launch.cwd".to_owned())
                })?,
            };
            // No project's folder holds a worktree, so the launch can't find it from there.
            let project = match (project, &self.launch.worktree_of) {
                (None, Some(named)) => {
                    let joined = task_of(gated, named)?;
                    labelled(gated, TaskReads(gated).project(&joined)?)?
                }
                (project, _) => project,
            };
            return Ok(Place {
                cwd,
                project: project.map(NameOrNone::Name),
                worktree,
            });
        };
        check_caller(gated, Some(by))?;
        let own = gated
            .reads()
            .launched_with(by.as_str())?
            .ok_or_else(|| Granting::NoCaller(by.clone()))?;
        let owns = labelled(gated, Some(own.project))?;
        let project = match &self.what {
            What::New(_) => owns.or(project),
            What::Open(_) => project.or(owns),
        };
        Ok(Place {
            cwd: self.launch.cwd.clone().unwrap_or(own.cwd),
            project: Some(project.map_or(NameOrNone::None, NameOrNone::Name)),
            worktree,
        })
    }

    /// The worktree the launch asks for, by the short ids worktrees are named for.
    fn worktree(&self, gated: &Gated<'_>) -> Result<Worktree, Granting> {
        let reads = TaskReads(gated);
        let short = |named: &Named<kind::Task>| {
            let task = task_of(gated, named)?;
            let short = reads
                .task(&task)?
                .ok_or_else(|| no_such(&task))?
                .short_id
                .ok_or_else(|| conflict(format!("task {task} has no short id, so no worktree")))?;
            Ok::<_, Granting>(short.to_string())
        };
        if let Some(named) = &self.launch.worktree_of {
            return Ok(Worktree::Of(short(named)?));
        }
        if self.launch.worktree == Some(false) {
            return Ok(Worktree::Folder);
        }
        let from = self.launch.worktree_from.as_ref().map(short).transpose()?;
        Ok(Worktree::Own { from })
    }

    fn agent(&self, place: Place, roles: &Snapshot) -> Result<Launch, Granting> {
        let role = &self.launch.role;
        Ok(Launch {
            idempotency_key: format!("start:{}", self.key),
            harness: self.launch.harness,
            cwd: place.cwd,
            project: place.project,
            name: None,
            theme: None,
            cols: None,
            rows: None,
            compact_window_tokens: None,
            model: None,
            permission_mode: None,
            session: None,
            launcher: self.launch.launcher.clone(),
            launcher_digest: self.launch.launcher_digest.clone(),
            prompt: roles.launch_prompt(Some(role)),
            labels: role_labels(role).map_err(|err| Granting::Internal(err.to_owned()))?,
            by: None,
            worktree: place.worktree,
        })
    }

    /// The task the agent in `project` is started on. One there is must be open, with nobody on it.
    fn task(&self, tx: &LayerTx<'_>, project: &str) -> Result<Given, Granting> {
        let task = match &self.what {
            What::New(new) => {
                let new = NewTask {
                    project: Some(project.to_owned()).filter(|project| !project.is_empty()),
                    ..new.clone()
                };
                let made = create_task(tx, &new)?;
                return Ok(Given {
                    task: made.task_id,
                    short_id: Some(made.short_id),
                    made: Some(made.event),
                });
            }
            What::Open(task) => task,
        };
        check_caller(tx, self.caller.as_ref())?;
        let reads = TaskReads(tx);
        let view = reads.task_view(task)?.ok_or_else(|| no_such(task))?;
        let called = reads.called(task)?;
        if view.state != TaskState::Open {
            return Err(conflict(format!(
                "task {called} is {}: open it again first, with bazhen tasks reopen {called}",
                view.state.as_str()
            )));
        }
        if let Some(on) = view.active.first() {
            let agent = named(on.agent_id.as_str(), &name_of(tx, Some(&on.agent_id))?);
            let agent_id = on.agent_id.as_str();
            let own = launched_by(tx, self.caller.as_ref(), agent_id)?;
            let way_on = stopped(tx, agent_id)?.map_or_else(String::new, |stopped| {
                let stopped = stopped.as_str();
                if own {
                    format!(
                        ", and is {stopped}: close it, with bazhen agents close {agent_id}, for a \
                         new one to be started. Only the human can start that agent again"
                    )
                } else {
                    format!(
                        ", and is {stopped}: only the human can start that agent again, with \
                         bazhen agents respawn {agent_id}, or close it, with bazhen agents close \
                         {agent_id}, for a new one to be started"
                    )
                }
            });
            return Err(conflict(format!(
                "{agent} is on task {called} already{way_on}"
            )));
        }
        Ok(Given {
            task: task.clone(),
            short_id: reads.task(task)?.and_then(|task| task.short_id),
            made: None,
        })
    }

    /// Gives the task to `agent`, just launched for it, and answers the start under its key.
    fn give(
        &self,
        tx: &LayerTx<'_>,
        roles: &Snapshot,
        given: Given,
        agent: &AgentId,
        folders: &Folders,
    ) -> Result<CreateTaskResponse, Granting> {
        let Given {
            task,
            short_id,
            made,
        } = given;
        let granted = Grant {
            caller: self.caller.as_ref(),
            task: &task,
            agent,
            role: &self.launch.role,
            roles,
            key: &self.key,
            giver: self.caller.as_ref(),
            reopening: None,
            folders,
        }
        .record(tx)?;
        tx.label_launched(&task_labels(&task)?)?;
        let mut event_ids: Vec<u64> = made.into_iter().collect();
        event_ids.extend(granted.event_ids);
        let response = CreateTaskResponse {
            task_id: task,
            short_id,
            assignment_id: Some(granted.assignment_id),
            agent_id: Some(agent.clone()),
            event_ids,
            notice: None,
        };
        tx.answered(&self.key, &self.kept, &response)
            .map_err(|err| once_named(&self.key, err))?;
        Ok(response)
    }
}

/// The state of an agent that no longer runs and isn't closed; none for any other.
fn stopped(tx: &LayerTx<'_>, agent: &str) -> Result<Option<AgentState>, Granting> {
    let state = tx.reads().agent_state(agent)?;
    Ok([AgentState::Exited, AgentState::Lost]
        .into_iter()
        .find(|stopped| state.as_deref() == Some(stopped.as_str())))
}

/// Whether `caller` is the agent that launched `agent`, which alone among agents may close it.
fn launched_by(tx: &LayerTx<'_>, caller: Option<&AgentId>, agent: &str) -> Result<bool, Granting> {
    let (Some(by), Some(agent)) = (caller, AgentId::parse(agent)) else {
        return Ok(false);
    };
    Ok(tx.reads().launched_by(&agent)?.as_ref() == Some(by))
}

/// The name of the agent started on a task: the task's short id alone. An agent that is open under
/// that name already, one that worked on the task before or one a person named so, refuses the
/// start, which can take no other name: the task goes on with that agent, or that one is closed.
fn agent_name(
    tx: &LayerTx<'_>,
    caller: Option<&AgentId>,
    book: &RoleBook,
    given: &Given,
) -> Result<Option<AgentName>, Granting> {
    let Some(short) = given.short_id.as_ref().map(ToString::to_string) else {
        return Ok(None);
    };
    if let Some(holder) = tx.reads().resolve_agent(&short)? {
        let stopped = stopped(tx, &holder)?;
        let state = stopped.map_or_else(String::new, |stopped| {
            format!(", and is {}", stopped.as_str())
        });
        let goes_on =
            goes_back(tx, book, &given.task)?.is_some_and(|(last, _)| last.as_str() == holder);
        let close = format!("with bazhen agents close {holder}, for a new one to be started");
        let close = if caller.is_none() || launched_by(tx, caller, &holder)? {
            format!("close it, {close}")
        } else {
            format!("have the human or the agent that launched it close it, {close}")
        };
        let reopen = format!("bazhen tasks reopen {short} --note \"<what to change>\"");
        let way_on = match (goes_on, stopped) {
            (true, None) => format!("go on with that agent, with {reopen}, or {close}"),
            (true, Some(_)) => format!(
                "have the human start it again, with bazhen agents respawn {holder}, and then go on \
                 with it, with {reopen}, or {close}"
            ),
            (false, _) => format!("{close}, or give it another name"),
        };
        return Err(conflict(format!(
            "agent {holder} has the name {short} already, which the new agent on that task is to \
             have{state}: {way_on}"
        )));
    }
    let name = AgentName::parse(&short)
        .map_err(|_| Granting::Internal(format!("{short} isn't an agent's name")))?;
    Ok(Some(name))
}

/// Whether the start `prior` answered stands as answered: its agent's launch isn't still on its
/// way, nor failed. One whose agent is, a repeat asks its launch again under the same key, which
/// the core answers once the start has settled, as it settled.
fn settled(tx: &LayerTx<'_>, prior: &CreateTaskResponse) -> Result<bool, Granting> {
    let Some(agent) = &prior.agent_id else {
        return Ok(true);
    };
    let state = tx.reads().agent_state(agent.as_str())?;
    let failed = state.as_deref() == Some(AgentState::Failed.as_str());
    Ok(!failed && !tx.reads().agent_launching(agent.as_str())?)
}

fn conflict(message: String) -> Granting {
    Granting::Refused(TaskRefused {
        refusal: Refusal::Conflict,
        message,
    })
}
