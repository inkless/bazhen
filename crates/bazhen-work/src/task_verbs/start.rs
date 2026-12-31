//! A task started on a new agent, launched for it: `POST /v1/tasks/:id/start`, and a create that
//! asks for a launch. Nothing else puts an agent on a task that never had it, so an agent works on
//! the one task it was launched for.

use std::collections::BTreeMap;
use std::sync::Arc;

use axum::Extension;
use axum::body::Bytes;
use axum::extract::State;
use axum::response::Response;
use bazhen_core::presets::PresetBook;
use bazhen_core::task::{Refusal, TaskRefused};
use bazhen_daemon::layer::{
    Caller, Folders, LabelWord, Launch, LaunchError, LaunchedNamed, LayerTx, Naming, PathId,
    RouteCore, Undelivered, Worktree,
};
use bazhen_protocol::agents::{AgentState, EFFORT_UNCHECKED, HarnessId};
use bazhen_protocol::edge::{EdgeCheck, KEY_RULE, Refused, edge, is_key, task_launch};
use bazhen_protocol::ids::{AgentId, TaskId, kind};
use bazhen_protocol::names::{AgentName, Effort, LauncherName, ModelName, NameOrNone, Preset};
use bazhen_protocol::short_ids::{Named, ShortId};
use bazhen_protocol::tasks::{CreateTaskResponse, Launch as Launching, TaskState};
use bazhen_store::Gated;
use bazhen_work_config::Snapshot;
use serde::{Deserialize, Serialize};

use super::reopen::goes_back;
use super::{
    Grant, Granting, answer, check_caller, check_preset, given, name_of, no_such, once_named,
    presets, task_of,
};
use crate::presets::preset_labels;
use crate::store::projects::{folder_of, gives_worktrees, labelled};
use crate::store::task_reads::TaskReads;
use crate::store::tasks::{NewTask, create_task, project_of};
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
    /// Its preset on the task, and the one it is launched from; without it, it has none.
    #[serde(
        default,
        deserialize_with = "bazhen_protocol::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub preset: Option<Preset>,
    #[serde(
        default,
        deserialize_with = "bazhen_protocol::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "String", length(min = 1)))]
    pub cwd: Option<String>,
    /// Where whoever starts it is, in place of `cwd`, as a create's `launch.startedFrom`.
    #[serde(
        default,
        deserialize_with = "bazhen_protocol::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "String", length(min = 1)))]
    pub started_from: Option<String>,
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
    /// The model every start of the agent is given.
    #[serde(
        default,
        deserialize_with = "bazhen_protocol::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub model: Option<ModelName>,
    /// The effort every start of the agent is given.
    #[serde(
        default,
        deserialize_with = "bazhen_protocol::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub effort: Option<Effort>,
    /// Whether it starts in a git worktree of its task's own, made for it where there is none yet.
    /// Without this, as the task's project says.
    #[serde(
        default,
        deserialize_with = "bazhen_protocol::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "bool"))]
    pub worktree: Option<bool>,
    /// The task whose worktree it starts in, in place of its own task's.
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
            preset: self.preset.clone(),
            cwd: self.cwd.clone(),
            started_from: self.started_from.clone(),
            launcher: self.launcher.clone(),
            launcher_digest: self.launcher_digest.clone(),
            model: self.model.clone(),
            effort: self.effort.clone(),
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
/// it the task.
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
    /// The project it was made in, empty for none, if the start made it.
    project: Option<String>,
    /// The event that made it, if the start did.
    made: Option<u64>,
}

/// Where the agent is launched. The core holds an agent's start to a permission mode no looser than
/// that agent's.
struct Place {
    cwd: String,
    /// The task's project, where nothing asked for `cwd` itself: the agent starts in its folder
    /// unless `cwd` belongs to it.
    home: Option<Home>,
    /// None for the launch's own, found by where it starts.
    project: Option<NameOrNone>,
    worktree: Worktree,
}

/// A project's name and folder.
struct Home {
    project: String,
    folder: String,
}

impl Place {
    /// This place, moved to the project's folder where its own doesn't belong to that project, and
    /// what there is to say of the move. A project's folder that is gone refuses the start, which
    /// would else work on that project's task in a folder of something else.
    async fn at_home(self, core: &RouteCore) -> Result<(Self, Option<String>), Granting> {
        let Some(home) = &self.home else {
            return Ok((self, None));
        };
        if core.belongs(&self.cwd, &home.folder).await? {
            return Ok((self, None));
        }
        let Home { project, folder } = home;
        let cwd = core.folder(folder.clone()).await.map_err(|err| match err {
            LaunchError::Refused(err) => Granting::Send(Undelivered::invalid(format!(
                "the folder of the project {project} can't be started in: {err}. Name another \
                     with --dir"
            ))),
            LaunchError::Unavailable => Granting::NoTerminals,
            LaunchError::Also(never) => match never {},
        })?;
        let said = format!(
            "Started from {cwd}, the folder of the project {project}, as {} isn't part of it: --dir \
             names another.",
            self.cwd
        );
        Ok((Self { cwd, ..self }, Some(said)))
    }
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
        let presets = presets(core).await?;
        let acting = core.acting_for(caller);
        let this = Arc::new(self);
        let (start, words) = (Arc::clone(&this), Arc::clone(&presets));
        let placed = acting
            .write(move |tx| {
                if let Some(prior) = start.replayed(tx)?
                    && settled(tx, &prior)?
                {
                    return Ok::<_, Granting>(Err(prior));
                }
                if let Some(preset) = &start.launch.preset {
                    check_preset(words.book(), preset)?;
                }
                Ok(Ok(start.place(tx)?))
            })
            .await??;
        let place = match placed {
            Ok(place) => place,
            Err(prior) => return Ok(prior),
        };
        let (place, moved) = place.at_home(core).await?;
        let agent = this.agent(place, &presets)?;
        let (start, folders) = (Arc::clone(&this), core.folders());
        let launched = acting
            .launch_named(agent, move |tx, project| {
                let given = start.task(tx, project)?;
                let name = agent_name(tx, presets.book(), &given)?;
                let worktree = match start.launch.worktree {
                    Some(asked) => asked,
                    None => start.launch.worktree_from.is_some() || gives_worktrees(tx, project)?,
                };
                let titled = TaskReads(tx).task(&given.task)?.map(|task| task.title);
                let worktree = titled.filter(|_| worktree);
                let also =
                    move |tx: &LayerTx<'_>, agent: &AgentId| start.give(tx, given, agent, &folders);
                Ok(Naming {
                    name,
                    worktree,
                    also,
                })
            })
            .await;
        match launched {
            Ok(LaunchedNamed {
                answer,
                wrote: Some(response),
                folder,
            }) => {
                let effort = answer.effort_unchecked.then(|| EFFORT_UNCHECKED.to_owned());
                let said: Vec<String> = moved.into_iter().chain(folder).chain(effort).collect();
                Ok(CreateTaskResponse {
                    notice: (!said.is_empty()).then(|| said.join("\n")),
                    model: answer.model,
                    effort: answer.effort,
                    ..response
                })
            }
            // A launch its key already made, by a request like this one that ran beside it: what
            // that request answered.
            Ok(LaunchedNamed { wrote: None, .. }) => acting
                .write(move |tx| this.replayed(tx))
                .await??
                .ok_or_else(|| Granting::Internal("a repeated launch started no task".to_owned())),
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
    /// starting it; and for a new one, as [`project_of`] says. A label whose project was forgotten
    /// names none.
    fn place(&self, gated: &Gated<'_>) -> Result<Place, Granting> {
        let reads = TaskReads(gated);
        let project = match &self.what {
            What::New(task) => {
                let parent = task.parent_in(gated)?;
                if let Some(parent) = &parent {
                    reads.task(parent)?.ok_or_else(|| no_such(parent))?;
                }
                project_of(gated, task, parent.as_ref())?
            }
            What::Open(task) => {
                reads.task(task)?.ok_or_else(|| no_such(task))?;
                labelled(gated, reads.project(task)?)?
            }
        };
        let worktree = self.worktree(gated)?;
        let asked = self.launch.cwd.is_some() || self.launch.worktree_of.is_some();
        let home = match &project {
            Some(project) if !asked => folder_of(gated, project)?.map(|folder| Home {
                project: project.clone(),
                folder,
            }),
            _ => None,
        };
        let from = self
            .launch
            .cwd
            .as_ref()
            .or(self.launch.started_from.as_ref());
        let Some(by) = &self.caller else {
            let cwd = match &worktree {
                // The launch finds it from the worktree.
                Worktree::Of(_) => String::new(),
                _ => from.cloned().ok_or_else(|| {
                    Undelivered::invalid(
                        "say where the agent works, in launch.cwd, or where you are, in \
                         launch.startedFrom"
                            .to_owned(),
                    )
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
                home,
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
            What::New(_) => project,
            What::Open(_) => project.or(owns),
        };
        Ok(Place {
            cwd: from.cloned().unwrap_or(own.cwd),
            home,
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

    fn agent(&self, place: Place, presets: &Snapshot) -> Result<Launch, Granting> {
        let preset = self.launch.preset.as_ref();
        Ok(Launch {
            idempotency_key: format!("start:{}", self.key),
            harness: self.launch.harness,
            cwd: place.cwd,
            project: place.project,
            name: None,
            cols: None,
            rows: None,
            compact_window_tokens: None,
            model: self.launch.model.clone(),
            effort: self.launch.effort.clone(),
            permission_mode: None,
            session: None,
            launcher: self.launch.launcher.clone(),
            launcher_digest: self.launch.launcher_digest.clone(),
            prompt: crate::presets::prompt_of(presets, preset),
            labels: preset
                .map(preset_labels)
                .transpose()
                .map_err(|err| Granting::Internal(err.to_owned()))?
                .unwrap_or_default(),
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
                    project: Some(made.project.unwrap_or_default()),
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
            let way_on = stopped(tx, agent_id)?.map_or_else(String::new, |stopped| {
                format!(
                    ", and is {}: start it again, with {}, or close it, with bazhen agents close \
                     {agent_id}, for a new one to be started",
                    stopped.as_str(),
                    again(stopped, agent_id)
                )
            });
            return Err(conflict(format!(
                "{agent} is on task {called} already{way_on}"
            )));
        }
        Ok(Given {
            task: task.clone(),
            short_id: reads.task(task)?.and_then(|task| task.short_id),
            project: None,
            made: None,
        })
    }

    /// Gives the task to `agent`, just launched for it, and answers the start under its key.
    fn give(
        &self,
        tx: &LayerTx<'_>,
        given: Given,
        agent: &AgentId,
        folders: &Folders,
    ) -> Result<CreateTaskResponse, Granting> {
        let Given {
            task,
            short_id,
            project,
            made,
        } = given;
        // Before the grant, which moves the task's folder: a refusal then moves nothing.
        tx.label_launched(&task_labels(&task)?)?;
        let granted = Grant {
            caller: self.caller.as_ref(),
            task: &task,
            agent,
            preset: self.launch.preset.as_ref(),
            key: &self.key,
            reopening: None,
            folders,
        }
        .record(tx)?;
        let mut event_ids: Vec<u64> = made.into_iter().collect();
        event_ids.extend(granted.event_ids);
        let response = CreateTaskResponse {
            task_id: task,
            short_id,
            project,
            assignment_id: Some(granted.assignment_id),
            agent_id: Some(agent.clone()),
            event_ids,
            notice: None,
            model: None,
            effort: None,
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

/// The command that starts `agent` again, which is `stopped`.
fn again(stopped: AgentState, agent: &str) -> String {
    let verb = if stopped == AgentState::Lost {
        "relaunch"
    } else {
        "respawn"
    };
    format!("bazhen agents {verb} {agent}")
}

/// The name of the agent started on a task: the task's short id alone. An agent that is open under
/// that name already, one that worked on the task before or one a person named so, refuses the
/// start, which can take no other name: the task goes on with that agent, or that one is closed.
fn agent_name(
    tx: &LayerTx<'_>,
    book: &PresetBook,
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
        let close =
            format!("close it, with bazhen agents close {holder}, for a new one to be started");
        let reopen = format!("bazhen tasks reopen {short} --note \"<what to change>\"");
        let way_on = match (goes_on, stopped) {
            (true, None) => format!("go on with that agent, with {reopen}, or {close}"),
            (true, Some(stopped)) => format!(
                "start it again, with {}, and then go on with it, with {reopen}, or {close}",
                again(stopped, &holder)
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
