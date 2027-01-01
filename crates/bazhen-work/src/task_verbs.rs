//! The task verbs' routes: each body held to the protocol at the edge, then the verb run once per
//! key in one of the layer's writes. The human and any live agent may use each of them.

use std::path::PathBuf;
use std::sync::Arc;

use axum::Extension;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use bazhen_core::presets::PresetBook;
use bazhen_core::task::{Refusal, TaskRefused, TaskView, check_finish, check_grant};
use bazhen_daemon::layer::{
    AppendError, Caller, Folders, LabelError, LayerTx, OnceError, PathId, Refused, RouteCore,
    Routes, Unavailable, Undelivered, fail, internal,
};
use bazhen_protocol::daemon::ErrorCode;
use bazhen_protocol::edge::edge;
use bazhen_protocol::ids::{AgentId, AssignmentId, TaskId, kind};
use bazhen_protocol::names::Preset;
use bazhen_protocol::short_ids::{Named, called};
use bazhen_protocol::tasks::{
    AddTaskNoteRequest, CreateTaskResponse, FinishTaskRequest, Launch, Task, TaskCommandResponse,
    TaskDetail, TaskOutcome,
};
use bazhen_store::Gated;
use bazhen_work_config::Snapshot;
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::agent_end::EndError;
use crate::notebook::{TOLD, of_task};
use crate::page_decisions::Asking;
use crate::presets::undefined;
use crate::starts_in::holding;
use crate::store::projects::all;
use crate::store::short_ids::task_named;
use crate::store::task_events::project_given;
use crate::store::task_reads::{TaskReadError, TaskReads};
use crate::store::task_verbs::{NewGrant, NewNote, TaskVerbError, finish_task, grant, note_task};
use crate::store::tasks::{CreateTaskError, NewTask, agent_project, create_task, open};
use crate::task_mail::{
    Agent, CANCELLED_WITH_PARENT, Opened, Who, assigned_mail, cancelled_mail, finished_mail,
    hearer_told, opened_mail, start_command,
};
use crate::telling::{Tell, tell};

/// The layer's routes, each open to agents as well as the human where [`AGENT_OPEN`] lists it.
pub(crate) fn routes(core: RouteCore) -> Routes {
    let asking = Asking {
        core: core.clone(),
        pages: Arc::default(),
    };
    notebook_routes(&core, asking.clone())
        .both(
            "/tasks",
            post(crate::tasks::create_task)
                .get(crate::views::list)
                .with_state(core.clone()),
        )
        .both("/tasks/{id}", get(show).with_state(core.clone()))
        .both("/tasks/{id}/files", get(files).with_state(core.clone()))
        .both("/tasks/{id}/notes", post(note).with_state(core.clone()))
        .both("/tasks/{id}/start", post(start).with_state(core.clone()))
        .both("/tasks/{id}/finish", post(finish).with_state(core.clone()))
        .both("/tasks/{id}/reopen", post(reopen).with_state(core.clone()))
        .both("/tasks/{id}/set", post(set).with_state(core.clone()))
        .both("/tasks/{id}/link", post(link).with_state(core.clone()))
        .both(
            "/agents/{id}/files",
            get(crate::agent_files::files).with_state(core.clone()),
        )
        .both(
            "/agents/{id}/notes-folder",
            get(crate::notes_folder::show)
                .post(crate::notes_folder::set)
                .with_state(core.clone()),
        )
        .both(
            "/search",
            get(crate::search::search).with_state(core.clone()),
        )
        .both(
            "/spending",
            get(crate::spending::spending).with_state(core.clone()),
        )
        .both("/escalations", post(escalate).with_state(asking))
        .both(
            "/escalations/{id}/withdraw",
            post(withdraw).with_state(core.clone()),
        )
        .both(
            "/presets",
            get(crate::presets::presets).with_state(core.clone()),
        )
        .both(
            "/presets/texts",
            get(crate::presets::texts).with_state(core.clone()),
        )
        .both(
            "/presets/{id}/agents",
            post(crate::presets::launch).with_state(core.clone()),
        )
        .both("/skills", get(crate::skills::list).with_state(core.clone()))
        .both(
            "/skills/{name}",
            get(crate::skills::show).with_state(core.clone()),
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
            "/projects/{id}/worktrees",
            post(crate::projects::set_worktrees).with_state(core.clone()),
        )
        .both(
            "/projects/{id}/set",
            post(crate::projects::set).with_state(core.clone()),
        )
        .both(
            "/projects/{id}/move",
            post(crate::projects::move_before).with_state(core.clone()),
        )
        .both(
            "/projects/{id}/forget",
            post(crate::projects::forget).with_state(core),
        )
}

/// The routes of the notebook's files, and of what its pages ask.
fn notebook_routes(core: &RouteCore, asking: Asking) -> Routes {
    Routes::default()
        .both(
            "/notebook",
            get(crate::whole_notebook::all).with_state(core.clone()),
        )
        .both(
            "/notebook/{*path}",
            get(crate::notebook_file::file).with_state(core.clone()),
        )
        .both(
            "/notebook-made/{*path}",
            get(crate::made_page::show)
                .post(crate::made_page::ask)
                .with_state(core.clone()),
        )
        .both(
            "/notebook-level",
            get(crate::notebook_level::level).with_state(core.clone()),
        )
        .both(
            "/notebook-opened",
            get(crate::notebook_opened::last)
                .post(crate::notebook_opened::open)
                .with_state(core.clone()),
        )
        .both(
            "/notebook-opened/clear",
            post(crate::notebook_opened::clear).with_state(core.clone()),
        )
        .both(
            "/notebook-pins",
            post(crate::notebook_pins::pin).with_state(core.clone()),
        )
        .both(
            "/notebook-decisions/{*path}",
            get(crate::page_decisions::show).with_state(asking.clone()),
        )
        .both(
            "/notebook-answers",
            post(crate::page_answers::send).with_state(asking),
        )
}

/// What of [`routes`] an agent may call: all of it but a launch from a preset, which is the human's,
/// as the core's launch is, what agents spend, and what the notebook holds, which an agent reads on
/// the disk.
pub(crate) const AGENT_OPEN: &[(&str, &str)] = &[
    ("GET", "/tasks"),
    ("POST", "/tasks"),
    ("GET", "/tasks/{id}"),
    ("POST", "/tasks/{id}/notes"),
    ("POST", "/tasks/{id}/start"),
    ("POST", "/tasks/{id}/finish"),
    ("POST", "/tasks/{id}/reopen"),
    ("POST", "/tasks/{id}/set"),
    ("POST", "/tasks/{id}/link"),
    ("GET", "/agents/{id}/notes-folder"),
    ("POST", "/agents/{id}/notes-folder"),
    ("POST", "/escalations"),
    ("POST", "/escalations/{id}/withdraw"),
    ("GET", "/presets"),
    ("POST", "/presets/{id}/agents"),
    ("GET", "/skills"),
    ("GET", "/skills/{name}"),
    ("POST", "/projects"),
    ("POST", "/projects/{id}/folder"),
    ("POST", "/projects/{id}/prefix"),
    ("POST", "/projects/{id}/worktrees"),
    ("POST", "/projects/{id}/set"),
    ("POST", "/projects/{id}/move"),
    ("POST", "/projects/{id}/forget"),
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

/// The project `task` is in, empty for none, and where its folder belongs below that of its agents.
/// [`place_now`] says where it is.
fn place_of(task: &TaskDetail) -> (&str, PathBuf) {
    let project = task.project.as_deref().unwrap_or_default();
    let below = of_task(project, &called(task.short_id.as_ref(), &task.id));
    (project, below)
}

/// Where `task`'s folder is, as [`place_of`] says where it belongs. A task given its project after it
/// had a folder has it where the tasks in no project have theirs, until an agent of the project takes
/// it. It reads the disk, so never call it on the async threads.
pub(crate) fn place_now<'t>(folders: &Folders, task: &'t TaskDetail) -> (&'t str, PathBuf) {
    let (project, below) = place_of(task);
    let before = of_task("", &called(task.short_id.as_ref(), &task.id));
    if folders.there(project, &below).is_none() && folders.there("", &before).is_some() {
        return ("", before);
    }
    (project, below)
}

/// The task in full, with its folder where that is there.
fn task_shown(
    gated: &Gated<'_>,
    task: &TaskId,
    folders: &Folders,
) -> Result<Option<TaskDetail>, TaskReadError> {
    let mut detail = TaskReads(gated).task_detail(task)?;
    if let Some(task) = &mut detail {
        let (project, below) = place_now(folders, task);
        task.folder = folders.there(project, &below);
    }
    Ok(detail)
}

/// `GET /v1/tasks/:id`: the task in full, to any caller: its brief and note, every assignment it
/// has had, its subtasks and its notes.
pub(crate) async fn show(State(core): State<RouteCore>, PathId(id): PathId) -> Response {
    let Some(named) = Named::parse(&id) else {
        return no_task(&id);
    };
    let folders = core.folders();
    let read = core
        .read(move |gated| {
            let Some(task) = task_named(gated, &named)? else {
                return Ok(Ok(None));
            };
            Ok(task_shown(gated, &task, &folders))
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

/// `GET /v1/tasks/:id/files`: what the task's folder holds, to the human.
pub(crate) async fn files(State(core): State<RouteCore>, PathId(id): PathId) -> Response {
    let Some(named) = Named::parse(&id) else {
        return no_task(&id);
    };
    let read = core
        .read(move |gated| {
            let Some(task) = task_named(gated, &named)? else {
                return Ok(Ok(None));
            };
            Ok(TaskReads(gated).task_detail(&task))
        })
        .await;
    let task = match read {
        Ok(Ok(Ok(Some(task)))) => task,
        Ok(Ok(Ok(None))) => return no_task(&id),
        Ok(Ok(Err(err))) => return internal(&err),
        Ok(Err(err)) => return internal(&err),
        Err(err) => return internal(&err),
    };
    let folders = core.folders();
    let listed = core
        .blocking(move || {
            let (project, below) = place_now(&folders, &task);
            folders.files(project, &below, &TOLD)
        })
        .await;
    match listed {
        Ok(Ok(files)) => crate::notebook_pins::listed(&core, files).await,
        Ok(Err(err)) => internal(&err),
        Err(err) => internal(&err),
    }
}

/// `POST /v1/tasks/:id/notes`: a note on the task, from the human or any agent.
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
    /// The calling agent is gone, or was never there.
    NoCaller(AgentId),
    /// Nothing defines the preset; the one that took its place, if it was renamed.
    NoPreset(Preset, Option<Preset>),
    Refused(TaskRefused),
    /// The task wasn't made.
    Create(CreateTaskError),
    /// Its mail wasn't sent, nor anything else recorded, as a send's refusal says.
    Send(Undelivered),
    /// The agent it would go to wasn't launched, as a launch's refusal says.
    Launch(Refused),
    /// The agent launched for it failed to start, which left the task, as it is called, open with
    /// nobody on it.
    Unstarted(Refused, Option<String>),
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
            Self::NoCaller(agent) => format!("no agent {agent} that is open"),
            Self::NoPreset(preset, now) => undefined(preset.as_str(), now.as_ref()),
            Self::Refused(refused) => refused.to_string(),
            Self::Create(err) => err.to_string(),
            Self::Send(err) => err.to_string(),
            Self::Launch(err) | Self::Unstarted(err, None) => err.to_string(),
            Self::Unstarted(err, Some(task)) => format!(
                "{err}. Task {task} is open with nobody on it: start another agent on it with {}",
                start_command(task)
            ),
            Self::Conflict(key) => conflict(key),
            Self::NoTerminals => "this daemon runs no terminals".to_owned(),
            Self::Internal(err) => err.clone(),
        }
    }
}

impl From<CreateTaskError> for Granting {
    fn from(err: CreateTaskError) -> Self {
        match err {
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

impl From<EndError> for Granting {
    fn from(err: EndError) -> Self {
        match err {
            EndError::Undelivered(err) => Self::Send(err),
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
        | Granting::NoCaller(_)
        | Granting::Create(CreateTaskError::NoParent(_) | CreateTaskError::NoCaller(_)) => {
            fail(StatusCode::NOT_FOUND, ErrorCode::NotFound, &message)
        }
        Granting::NoPreset(..) | Granting::Create(CreateTaskError::NoProject(_)) => {
            fail(StatusCode::BAD_REQUEST, ErrorCode::InvalidRequest, &message)
        }
        Granting::Refused(refused) => {
            let (status, code) = match refused.refusal {
                Refusal::Forbidden => (StatusCode::FORBIDDEN, ErrorCode::Forbidden),
                Refusal::Conflict => (StatusCode::CONFLICT, ErrorCode::Conflict),
            };
            fail(status, code, &message)
        }
        Granting::Create(CreateTaskError::NotTheAgents { .. }) => {
            fail(StatusCode::FORBIDDEN, ErrorCode::Forbidden, &message)
        }
        Granting::Conflict(_)
        | Granting::Create(
            CreateTaskError::ParentClosed(_) | CreateTaskError::NotTheParents { .. },
        ) => fail(StatusCode::CONFLICT, ErrorCode::Conflict, &message),
        Granting::NoTerminals => fail(
            StatusCode::SERVICE_UNAVAILABLE,
            ErrorCode::Unavailable,
            &message,
        ),
        Granting::Create(err) => internal(&err),
        Granting::Internal(err) => internal(&err),
        Granting::Send(err) => err.response(),
        Granting::Unstarted(_, Some(_)) => {
            fail(StatusCode::BAD_GATEWAY, ErrorCode::LaunchFailed, &message)
        }
        Granting::Launch(err) | Granting::Unstarted(err, None) => err.response(),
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
    let prior = tx.replay(key, request);
    if let Some(prior) = prior.map_err(|err| once_named(key, err))? {
        return Ok(prior);
    }
    let response = job()?;
    tx.answered(key, request, &response)
        .map_err(|err| once_named(key, err))?;
    Ok(response)
}

/// `err`, naming a key first used for another request as its caller gave it.
fn once_named(key: &str, err: OnceError) -> Granting {
    match err {
        OnceError::Conflict(_) => Granting::Conflict(key.to_owned()),
        err => err.into(),
    }
}

/// The presets in force, as the config folder defines them now.
async fn presets(core: &RouteCore) -> Result<std::sync::Arc<Snapshot>, Unavailable> {
    let config = crate::config::at(core.config());
    core.blocking(move || config.current()).await
}

/// Makes a task for its caller, started on a new agent when `launch` asks for one, in one write.
pub(crate) async fn create(
    core: &RouteCore,
    caller: &Caller,
    task: NewTask,
    launch: Option<Launch>,
) -> Response {
    answer(created(core, caller, task, launch).await)
}

async fn created(
    core: &RouteCore,
    caller: &Caller,
    task: NewTask,
    launch: Option<Launch>,
) -> Result<CreateTaskResponse, Granting> {
    // Its key keeps its parent by the long id, so a repeat by the other one is the same request.
    let (task, launch, there) = core
        .read(move |gated| {
            let there = match task.folder().filter(|_| launch.is_none()) {
                Some(folder) => Some((PathBuf::from(folder), all(gated)?)),
                None => None,
            };
            let parent = task.parent_in(gated).map_err(Granting::from);
            Ok(parent.and_then(|parent| {
                let launch = launch.map(|launch| start::by_long_ids(gated, launch));
                let task = NewTask {
                    parent: parent.map(Named::Long),
                    ..task
                };
                Ok((task, launch.transpose()?, there))
            }))
        })
        .await???;
    let kept = task.request_text(launch.as_ref())?;
    if let Some(launch) = launch {
        let starting = Starting {
            caller: task.caller.clone(),
            key: task.key.clone(),
            kept,
            what: What::New(task),
            launch,
        };
        return starting.run(core, caller).await;
    }
    let project = match there {
        Some((folder, projects)) => core.blocking(move || holding(projects, &folder)).await?,
        None => None,
    };
    let task = NewTask { project, ..task };
    core.acting_for(caller)
        .write(move |tx| {
            once_in(tx, &task.key, &kept, || {
                let made = create_task(tx, &task)?;
                Ok(CreateTaskResponse {
                    task_id: made.task_id,
                    short_id: Some(made.short_id),
                    project: Some(made.project.unwrap_or_default()),
                    assignment_id: None,
                    agent_id: None,
                    event_ids: vec![made.event],
                    notice: None,
                    model: None,
                    effort: None,
                })
            })
        })
        .await?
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

/// `POST /v1/tasks/:id/finish`: ends the task, and with it every assignment on it. Whoever hears
/// of it and who was still on it are told; with `cascade`, its open subtasks are cancelled with it.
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
                    cascade,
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
    /// Whether its open subtasks, however deep, are cancelled with it. They stay open otherwise.
    cascade: bool,
}

impl Finishing<'_> {
    /// Finishes the task and tells who hears of it, all in one write: a step that fails undoes the
    /// finish, which its caller can try again, so no one goes untold of a finish that was recorded
    /// (`finish`).
    fn record(&self, tx: &LayerTx<'_>) -> Result<TaskCommandResponse, Granting> {
        check_caller(tx, self.caller)?;
        let reads = TaskReads(tx);
        let view = reads
            .task_view(self.task)?
            .ok_or_else(|| no_such(self.task))?;
        check_finish(&view)?;
        let task = reads.task(self.task)?.ok_or_else(|| no_such(self.task))?;
        let caller_name = name_of(tx, self.caller)?;
        let from = self.caller.map(|id| Agent {
            id,
            name: &caller_name,
        });
        Undelivered::within_limit(&finished_mail(&task, self.outcome, from, self.note))?;
        let event_ids = self.end_with_subtasks(tx, from)?;
        let open_below = reads.open_subtasks_under(self.task)?.len();
        Ok(TaskCommandResponse {
            event_ids,
            open_below_count: (open_below > 0).then_some(open_below as u64),
        })
    }

    /// The task finished, its open subtasks cancelled first when the caller asked, deepest
    /// first, so each finishes before its parent.
    fn end_with_subtasks(&self, tx: &LayerTx<'_>, from: Who<'_>) -> Result<Vec<u64>, Granting> {
        let reads = TaskReads(tx);
        let subtasks = if self.cascade {
            reads.open_subtasks_under(self.task)?
        } else {
            Vec::new()
        };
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

    /// One task finished, and whoever hears of it and the agents on it told (`end`): who is on it is
    /// read before the finish ends their assignments.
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
        let hearers = hearers(reads, &task)?;
        let workers: Vec<AgentId> = view
            .active
            .iter()
            .map(|a| a.agent_id.clone())
            .filter(|agent| !hearers.contains(agent))
            .collect();
        let finished = finish_task(tx, ended.task, self.caller, ended.outcome, ended.note)?;
        let told = hearer_told(&task, ended.outcome, from, ended.note);
        let stop = match ended.outcome {
            TaskOutcome::Cancelled => cancelled_mail(&task, from),
            TaskOutcome::Done => finished_mail(&task, ended.outcome, from, ended.note),
        };
        let mut to: Vec<Tell> = hearers
            .into_iter()
            .map(|agent| Tell {
                body: told.clone(),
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

/// Who hears how `task` goes: the agents on the task it is part of, or, where no one is on one, the
/// agent that made it.
pub(crate) fn hearers(
    reads: TaskReads<'_, '_>,
    task: &Task,
) -> Result<Vec<AgentId>, TaskReadError> {
    let above = match &task.parent_task_id {
        Some(parent) => reads.task_view(parent)?.map(|view| view.active),
        None => None,
    };
    match above {
        Some(on) if !on.is_empty() => Ok(on.into_iter().map(|a| a.agent_id).collect()),
        _ => Ok(task.created_by.iter().cloned().collect()),
    }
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

/// A preset on a task for an agent, as a verb asks for it, its preset defined.
pub(crate) struct Grant<'a> {
    pub(crate) caller: Option<&'a AgentId>,
    pub(crate) task: &'a TaskId,
    pub(crate) agent: &'a AgentId,
    pub(crate) preset: Option<&'a Preset>,
    /// The verb's key, which the mail's keys are derived from.
    pub(crate) key: &'a str,
    /// Set when the task is given back.
    pub(crate) reopening: Option<Reopening<'a>>,
    /// Where the task's own folder is made.
    pub(crate) folders: &'a Folders,
}

/// What an agent given its task back is told of it, besides who gave it back.
#[derive(Clone, Copy)]
pub(crate) struct Reopening<'a> {
    /// Whether the task was finished, and not only left with nobody on it.
    pub(crate) finished: bool,
    /// What to change, if the one who opened it said.
    pub(crate) note: Option<&'a str>,
    /// The note it was finished with, which opening it clears.
    pub(crate) said: Option<&'a str>,
}

/// Refuses a preset nothing defines.
fn check_preset(book: &PresetBook, preset: &Preset) -> Result<(), Granting> {
    if book.get(preset).is_some() {
        return Ok(());
    }
    let now = book.renamed(preset).map(|r| r.key.clone());
    Err(Granting::NoPreset(preset.clone(), now))
}

/// Refuses `body` when it holds `key`, which named the agent a task went to: a client of an older
/// build would take its answer to mean that agent has it.
fn names_no_agent(body: &[u8], key: &str) -> Result<(), Undelivered> {
    match bazhen_json::from_slice(body) {
        Ok(serde_json::Value::Object(body)) if body.contains_key(key) => {
            Err(Undelivered::invalid(named_agent_rule(key)))
        }
        _ => Ok(()),
    }
}

/// Why a request that names an agent for a task is refused.
pub(crate) fn named_agent_rule(key: &str) -> String {
    format!(
        "{key} names an agent, and a task is only started on a new one: make or open the task \
         without it, then run bazhen tasks start <task> --launch <harness or launcher>"
    )
}

impl Grant<'_> {
    /// Makes the task's folder, or moves the one it had before it got its project, and grants the
    /// preset, then mails the brief, last, so a refused send leaves nothing recorded and the folder
    /// where it was. The brief is written before the grant, so it says whether another agent was on the
    /// task before.
    pub(crate) fn record(&self, tx: &LayerTx<'_>) -> Result<Granted, Granting> {
        let agent = self.agent;
        let reads = TaskReads(tx);
        let no_task = || Granting::NoTask(self.task.as_str().to_owned());
        let view = reads.task_view(self.task)?.ok_or_else(no_task)?;
        let mut detail = reads.task_detail(self.task)?.ok_or_else(no_task)?;
        let author = reads.brief_author(self.task)?;
        let by = (self.caller, author.as_ref());
        check_grant(&view, agent)?;
        detail.project = project_given(tx, self.task, agent)?;
        let moved = self.settle_folder(tx, &view, &mut detail)?;
        let granted = self.give(tx, &detail, by);
        if let (Err(_), Some(from)) = (&granted, moved) {
            let (project, below) = place_of(&detail);
            if let Err(err) = self.folders.rename((project, &below), ("", &from)) {
                tracing::warn!(
                    "bazhen: the folder of {} wasn't moved back to that of the tasks in no \
                     project: {err}",
                    self.task
                );
            }
        }
        granted
    }

    /// Makes `detail`'s folder where it isn't there and sets its path. One it had in no project is first
    /// moved to its project's, unless another agent is on the task, who was told where it is, or this
    /// one is outside the project, and may not write there; then the path it had below the folder of
    /// the tasks in no project is answered.
    fn settle_folder(
        &self,
        tx: &LayerTx<'_>,
        view: &TaskView,
        detail: &mut TaskDetail,
    ) -> Result<Option<PathBuf>, Granting> {
        let to = place_of(detail);
        let (project, below) = place_now(self.folders, detail);
        let moves = (project, &below) != (to.0, &to.1)
            && view.active.is_empty()
            && agent_project(tx, self.agent.as_str())? == detail.project;
        if moves {
            match self.folders.rename((project, &below), (to.0, &to.1)) {
                Ok(folder) => {
                    detail.folder = folder;
                    return Ok(Some(below));
                }
                Err(err) => tracing::warn!(
                    "bazhen: the folder of {} stays in that of the tasks in no project: {err}",
                    self.task
                ),
            }
        }
        detail.folder = self.folders.make(project, &below).map_err(|err| {
            let called = called(detail.short_id.as_ref(), &detail.id);
            Granting::Refused(TaskRefused {
                refusal: Refusal::Conflict,
                message: format!("task {called}'s folder can't be made: {err}"),
            })
        })?;
        Ok(None)
    }

    /// Grants the preset and mails `detail`, its folder set, as the brief, `by` its caller and its
    /// brief's author.
    fn give(
        &self,
        tx: &LayerTx<'_>,
        detail: &TaskDetail,
        by: (Option<&AgentId>, Option<&AgentId>),
    ) -> Result<Granted, Granting> {
        let agent = self.agent;
        let body = brief_of(tx, detail, self.preset, by, self.reopening)?;
        let (assignment_id, granted) = grant(
            tx,
            &NewGrant {
                task: self.task,
                agent,
                preset: self.preset,
            },
        )?;
        let mut event_ids = vec![granted];
        let key = format!("{}:assigned", self.key);
        event_ids.extend(tx.deliver(agent, &key, &body)?.event_ids);
        Ok(Granted {
            assignment_id,
            event_ids,
        })
    }
}

/// A preset granted: the assignment, and the events of it and its mail.
pub(crate) struct Granted {
    pub(crate) assignment_id: AssignmentId,
    pub(crate) event_ids: Vec<u64>,
}

/// The mail that gives `detail` to an agent from the preset, from `caller`, its brief written by
/// `author` (`TaskReads::brief_author`), with what `reopening` says of a finished task given
/// back; refused past the limit, so nothing is granted that couldn't be told.
fn brief_of(
    gated: &Gated<'_>,
    detail: &TaskDetail,
    preset: Option<&Preset>,
    (caller, author): (Option<&AgentId>, Option<&AgentId>),
    reopening: Option<Reopening<'_>>,
) -> Result<String, Granting> {
    let caller_name = name_of(gated, caller)?;
    let from = caller.map(|id| Agent {
        id,
        name: &caller_name,
    });
    let author_name = name_of(gated, author)?;
    let brief_by = author.map(|id| Agent {
        id,
        name: &author_name,
    });
    let body = match reopening {
        Some(Reopening {
            finished,
            note,
            said,
        }) => {
            let opened = Opened {
                finished,
                by: from,
                note,
                said,
            };
            opened_mail(detail, preset, brief_by, opened)
        }
        None => assigned_mail(detail, preset, from, brief_by),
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

pub(crate) mod escalate;
pub(crate) mod link;
pub(crate) mod reopen;
pub(crate) mod set;
pub(crate) mod start;

use escalate::{escalate, withdraw};
use link::link;
use reopen::reopen;
use set::set;
use start::{Starting, What, start};

#[cfg(test)]
mod tests;
