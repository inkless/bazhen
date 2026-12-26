//! The projects the human makes: a name to launch agents under and the folder they start in. An
//! agent keeps its project's name as the label it was launched with, so nothing here changes one.

use axum::Extension;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use bazhen_daemon::layer::{Caller, LaunchError, PathId, RouteCore, fail, fail_fields, internal};
use bazhen_protocol::daemon::{ErrorCode, FieldRefused};
use bazhen_protocol::edge::{EdgeCheck, KEY_RULE, Refused, edge, is_key, task_title};
use bazhen_protocol::ids::{Id, Kind};
use bazhen_protocol::short_ids::is_chosen_prefix;
use bazhen_store::OnceError;
use serde::{Deserialize, Serialize};

use crate::store::projects::{ProjectChange, ProjectError, WrongField, answered, change};

/// The kind of a project's id.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Project;

impl Kind for Project {
    const PREFIX: &'static str = "proj";
}

pub type ProjectId = Id<Project>;

/// The most characters a project's name has once trimmed.
pub const PROJECT_NAME_MAX_CHARS: usize = 60;

/// The most bytes a project's folder has: a row gives it whole, as one to open, since cut it
/// would name another.
pub const PROJECT_FOLDER_MAX_BYTES: usize = 1000;

const NAME_RULE: &str = "name is 1 to 60 characters once trimmed, with no control characters, \
     bidirectional overrides or invisible ones, and isn't a project's id in any case";

const PREFIX_RULE: &str = "prefix is 2 to 4 of the letters A to Z";

/// `POST /v1/projects`: a project named `name`, in any case the only one, whose agents start in
/// `folder`, a full path or one under `~/`, and the letters its tasks' short ids start with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct CreateProjectRequest {
    #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 200)))]
    pub idempotency_key: String,
    pub name: String,
    pub folder: String,
    /// Without it, the project's first task is given letters from its name.
    #[serde(
        default,
        deserialize_with = "bazhen_protocol::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(schema_with = "chosen_prefix_schema"))]
    pub prefix: Option<String>,
    /// Whether each agent started on a task in it gets a git worktree; without it, it does.
    #[serde(
        default,
        deserialize_with = "bazhen_protocol::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "bool"))]
    pub worktrees: Option<bool>,
}

/// The letters a request may choose, in either case.
#[cfg(feature = "schema")]
fn chosen_prefix_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({ "type": "string", "pattern": "^[A-Za-z]{2,4}$" })
}

/// `POST /v1/projects/{id}/folder`, of the project with that id or name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct ChangeProjectFolderRequest {
    #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 200)))]
    pub idempotency_key: String,
    pub folder: String,
}

/// `POST /v1/projects/{id}/move`, of the project with that id or name: to right before `before` in
/// the order the human keeps their projects in, or to its end without one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct MoveProjectRequest {
    #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 200)))]
    pub idempotency_key: String,
    #[serde(
        default,
        deserialize_with = "bazhen_protocol::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(
        feature = "schema",
        schemars(schema_with = "crate::views::id_schema::<Project>")
    )]
    pub before: Option<ProjectId>,
}

/// `POST /v1/projects/{id}/forget`, of the project with that id or name. Its agents, its folder
/// and what is in it stay as they are.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct ForgetProjectRequest {
    #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 200)))]
    pub idempotency_key: String,
}

/// `POST /v1/projects/{id}/prefix`, of the project with that id or name: the letters the short ids
/// of the tasks made in it from now on start with. A task there is keeps its own.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct ChooseProjectPrefixRequest {
    #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 200)))]
    pub idempotency_key: String,
    #[cfg_attr(feature = "schema", schemars(regex(pattern = "^[A-Za-z]{2,4}$")))]
    pub prefix: String,
}

/// `POST /v1/projects/{id}/worktrees`, of the project with that id or name: whether an agent
/// started from now on on a task in it gets a git worktree. The worktrees there are stay.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct SetProjectWorktreesRequest {
    #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 200)))]
    pub idempotency_key: String,
    pub worktrees: bool,
}

/// `POST /v1/projects/{id}/set`, of the project with that id or name: its folder, its letters and
/// whether it has worktrees, in one request, each as its own route takes it. One left out stays.
/// Where any is refused none is changed, and the answer's `fields` say what is wrong with each.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct SetProjectRequest {
    #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 200)))]
    pub idempotency_key: String,
    #[serde(
        default,
        deserialize_with = "bazhen_protocol::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub folder: Option<String>,
    /// Letters that aren't 2 to 4 of A to Z are refused with the rest, by `fields`.
    #[serde(
        default,
        deserialize_with = "bazhen_protocol::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub prefix: Option<String>,
    #[serde(
        default,
        deserialize_with = "bazhen_protocol::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "bool"))]
    pub worktrees: Option<bool>,
}

/// What each of these answers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct ProjectCommandResponse {
    pub project_id: String,
    /// Its name and folder as they are now kept, or were when it was forgotten.
    pub name: String,
    pub folder: String,
    /// The letters its new tasks' short ids start with; left out before it has any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub prefix: Option<String>,
    /// Whether an agent started on a task in it gets a git worktree.
    #[serde(default = "worktrees_on")]
    pub worktrees: bool,
    /// The events it recorded: none for what was so already.
    pub event_ids: Vec<u64>,
}

/// What a project says of worktrees where an answer kept from before they were says nothing.
pub(crate) const fn worktrees_on() -> bool {
    true
}

fn keyed(key: &str) -> Result<(), Refused> {
    is_key(key)
        .then_some(())
        .ok_or_else(|| Refused(KEY_RULE.to_owned()))
}

fn project_name(text: &str) -> Option<&str> {
    task_title(text).filter(|name| {
        name.chars().count() <= PROJECT_NAME_MAX_CHARS
            && ProjectId::parse(&name.to_lowercase()).is_none()
    })
}

/// Whether `name` is one a project can have, as it stands.
pub(crate) fn is_project_name(name: &str) -> bool {
    project_name(name) == Some(name)
}

fn chosen_prefix(typed: &str) -> Result<String, Refused> {
    is_chosen_prefix(typed)
        .then(|| typed.to_ascii_uppercase())
        .ok_or_else(|| Refused(PREFIX_RULE.to_owned()))
}

impl EdgeCheck for CreateProjectRequest {
    fn checked(mut self) -> Result<Self, Refused> {
        keyed(&self.idempotency_key)?;
        self.name = project_name(&self.name)
            .ok_or_else(|| Refused(NAME_RULE.to_owned()))?
            .to_owned();
        self.prefix = self.prefix.as_deref().map(chosen_prefix).transpose()?;
        Ok(self)
    }
}

impl EdgeCheck for ChangeProjectFolderRequest {
    fn checked(self) -> Result<Self, Refused> {
        keyed(&self.idempotency_key)?;
        Ok(self)
    }
}

impl EdgeCheck for ChooseProjectPrefixRequest {
    fn checked(mut self) -> Result<Self, Refused> {
        keyed(&self.idempotency_key)?;
        self.prefix = chosen_prefix(&self.prefix)?;
        Ok(self)
    }
}

impl EdgeCheck for SetProjectWorktreesRequest {
    fn checked(self) -> Result<Self, Refused> {
        keyed(&self.idempotency_key)?;
        Ok(self)
    }
}

impl EdgeCheck for SetProjectRequest {
    fn checked(self) -> Result<Self, Refused> {
        keyed(&self.idempotency_key)?;
        if self.folder.is_none() && self.prefix.is_none() && self.worktrees.is_none() {
            return Err(Refused(
                "say its folder, its letters or whether it has worktrees, or more than one"
                    .to_owned(),
            ));
        }
        Ok(self)
    }
}

impl EdgeCheck for MoveProjectRequest {
    fn checked(self) -> Result<Self, Refused> {
        keyed(&self.idempotency_key)?;
        Ok(self)
    }
}

impl EdgeCheck for ForgetProjectRequest {
    fn checked(self) -> Result<Self, Refused> {
        keyed(&self.idempotency_key)?;
        Ok(self)
    }
}

fn invalid(why: &str) -> Response {
    fail(StatusCode::BAD_REQUEST, ErrorCode::InvalidRequest, why)
}

fn refused(err: &ProjectError) -> Response {
    let (status, code) = match err {
        ProjectError::Taken(_) | ProjectError::PrefixTaken(..) => {
            (StatusCode::CONFLICT, ErrorCode::Conflict)
        }
        ProjectError::NoProject(_) => (StatusCode::NOT_FOUND, ErrorCode::NotFound),
        ProjectError::Wrong(wrong) => return refused_fields(wrong),
        ProjectError::Once(OnceError::Conflict(key)) => {
            return fail(
                StatusCode::CONFLICT,
                ErrorCode::Conflict,
                &crate::task_verbs::conflict(key),
            );
        }
        ProjectError::Once(_)
        | ProjectError::Append(_)
        | ProjectError::Unavailable(_)
        | ProjectError::Sqlite(_) => return internal(err),
    };
    fail(status, code, &err.to_string())
}

/// The refusal of each field that is wrong, its status the first one's.
fn refused_fields(wrong: &[WrongField]) -> Response {
    let (status, code) = match wrong.first() {
        Some(WrongField::PrefixTaken { .. }) => (StatusCode::CONFLICT, ErrorCode::Conflict),
        _ => (StatusCode::BAD_REQUEST, ErrorCode::InvalidRequest),
    };
    let fields = wrong.iter().map(|wrong| FieldRefused {
        field: wrong.field().to_owned(),
        message: wrong.to_string(),
    });
    fail_fields(status, code, fields.collect())
}

/// Why no folder was found.
enum NoFolder {
    Refused(String),
    Unavailable,
}

impl IntoResponse for NoFolder {
    fn into_response(self) -> Response {
        match self {
            Self::Refused(why) => invalid(&format!("folder: {why}")),
            Self::Unavailable => fail(
                StatusCode::SERVICE_UNAVAILABLE,
                ErrorCode::Unavailable,
                "this daemon runs no terminals",
            ),
        }
    }
}

/// The folder `asked` names, as a launch takes it, with no slash at its end, so one folder is
/// written one way.
async fn folder(core: &RouteCore, asked: String) -> Result<String, NoFolder> {
    let found = core.folder(asked).await.map_err(|err| match err {
        LaunchError::Refused(refused) => NoFolder::Refused(refused.to_string()),
        LaunchError::Unavailable => NoFolder::Unavailable,
        LaunchError::Also(never) => match never {},
    })?;
    let folder = match found.trim_end_matches('/') {
        "" => "/",
        folder => folder,
    };
    if folder.len() > PROJECT_FOLDER_MAX_BYTES {
        return Err(NoFolder::Refused(format!(
            "a project's is at most {PROJECT_FOLDER_MAX_BYTES} bytes; this one is {}",
            folder.len()
        )));
    }
    Ok(folder.to_owned())
}

/// A request as its key keeps it, for a repeat to match: what was asked, before its folder was
/// looked for, so a repeat is answered as the first was though the folder has gone since.
#[derive(Serialize)]
#[serde(tag = "verb", rename_all = "camelCase")]
enum Asked {
    Create {
        name: String,
        folder: String,
        /// Left out where none is asked for, as every create kept before could ask for none.
        #[serde(skip_serializing_if = "Option::is_none")]
        prefix: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        worktrees: Option<bool>,
    },
    SetFolder {
        project: String,
        folder: String,
    },
    ChoosePrefix {
        project: String,
        prefix: String,
    },
    SetWorktrees {
        project: String,
        worktrees: bool,
    },
    Set {
        project: String,
        folder: Option<String>,
        prefix: Option<String>,
        worktrees: Option<bool>,
    },
    Move {
        project: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        before: Option<String>,
    },
    Forget {
        project: String,
    },
}

/// `asked` as the store takes it, its folder found.
async fn wanted(core: &RouteCore, asked: Asked) -> Result<ProjectChange, NoFolder> {
    Ok(match asked {
        Asked::Create {
            name,
            folder: at,
            prefix,
            worktrees,
        } => ProjectChange::Create {
            name,
            folder: folder(core, at).await?,
            prefix,
            worktrees: worktrees.unwrap_or_else(worktrees_on),
        },
        Asked::SetFolder {
            project,
            folder: at,
        } => ProjectChange::SetFolder {
            project,
            folder: folder(core, at).await?,
        },
        Asked::ChoosePrefix { project, prefix } => ProjectChange::ChoosePrefix { project, prefix },
        Asked::SetWorktrees { project, worktrees } => {
            ProjectChange::SetWorktrees { project, worktrees }
        }
        Asked::Set {
            project,
            folder: at,
            prefix,
            worktrees,
        } => {
            let folder = match at {
                None => None,
                Some(at) => Some(match folder(core, at).await {
                    Ok(folder) => Ok(folder),
                    Err(NoFolder::Refused(why)) => Err(why),
                    Err(unavailable) => return Err(unavailable),
                }),
            };
            ProjectChange::Set {
                project,
                folder,
                prefix,
                worktrees,
            }
        }
        Asked::Move { project, before } => ProjectChange::Move { project, before },
        Asked::Forget { project } => ProjectChange::Forget { project },
    })
}

async fn run(core: &RouteCore, caller: &Caller, key: &str, asked: Asked) -> Response {
    let request = match serde_json::to_string(&asked) {
        Ok(request) => request,
        Err(err) => return internal(&err),
    };
    let acting = core.acting_for(caller);
    match answered(&acting, key, &request).await {
        Ok(Some(before)) => return axum::Json(before).into_response(),
        Ok(None) => {}
        Err(err) => return refused(&err),
    }
    let wanted = match wanted(core, asked).await {
        Ok(wanted) => wanted,
        Err(none) => return none.into_response(),
    };
    match change(&acting, key, &request, wanted).await {
        Ok(done) => axum::Json(done).into_response(),
        Err(err) => refused(&err),
    }
}

/// `POST /v1/projects`.
pub(crate) async fn create(
    State(core): State<RouteCore>,
    Extension(caller): Extension<Caller>,
    body: Bytes,
) -> Response {
    let req = match edge::<CreateProjectRequest>(&body) {
        Ok(req) => req,
        Err(refused) => return invalid(&refused.0),
    };
    let asked = Asked::Create {
        name: req.name,
        folder: req.folder,
        prefix: req.prefix,
        worktrees: req.worktrees,
    };
    run(&core, &caller, &req.idempotency_key, asked).await
}

/// `POST /v1/projects/:id/folder`.
pub(crate) async fn change_folder(
    State(core): State<RouteCore>,
    Extension(caller): Extension<Caller>,
    PathId(project): PathId,
    body: Bytes,
) -> Response {
    let req = match edge::<ChangeProjectFolderRequest>(&body) {
        Ok(req) => req,
        Err(refused) => return invalid(&refused.0),
    };
    let asked = Asked::SetFolder {
        project,
        folder: req.folder,
    };
    run(&core, &caller, &req.idempotency_key, asked).await
}

/// `POST /v1/projects/:id/prefix`.
pub(crate) async fn choose_prefix(
    State(core): State<RouteCore>,
    Extension(caller): Extension<Caller>,
    PathId(project): PathId,
    body: Bytes,
) -> Response {
    let req = match edge::<ChooseProjectPrefixRequest>(&body) {
        Ok(req) => req,
        Err(refused) => return invalid(&refused.0),
    };
    let asked = Asked::ChoosePrefix {
        project,
        prefix: req.prefix,
    };
    run(&core, &caller, &req.idempotency_key, asked).await
}

/// `POST /v1/projects/:id/worktrees`.
pub(crate) async fn set_worktrees(
    State(core): State<RouteCore>,
    Extension(caller): Extension<Caller>,
    PathId(project): PathId,
    body: Bytes,
) -> Response {
    let req = match edge::<SetProjectWorktreesRequest>(&body) {
        Ok(req) => req,
        Err(refused) => return invalid(&refused.0),
    };
    let asked = Asked::SetWorktrees {
        project,
        worktrees: req.worktrees,
    };
    run(&core, &caller, &req.idempotency_key, asked).await
}

/// `POST /v1/projects/:id/set`.
pub(crate) async fn set(
    State(core): State<RouteCore>,
    Extension(caller): Extension<Caller>,
    PathId(project): PathId,
    body: Bytes,
) -> Response {
    let req = match edge::<SetProjectRequest>(&body) {
        Ok(req) => req,
        Err(refused) => return invalid(&refused.0),
    };
    let asked = Asked::Set {
        project,
        folder: req.folder,
        prefix: req.prefix.map(|typed| typed.to_ascii_uppercase()),
        worktrees: req.worktrees,
    };
    run(&core, &caller, &req.idempotency_key, asked).await
}

/// `POST /projects/{id}/move`.
pub(crate) async fn move_before(
    State(core): State<RouteCore>,
    Extension(caller): Extension<Caller>,
    PathId(project): PathId,
    body: Bytes,
) -> Response {
    let req = match edge::<MoveProjectRequest>(&body) {
        Ok(req) => req,
        Err(refused) => return invalid(&refused.0),
    };
    let asked = Asked::Move {
        project,
        before: req.before.map(|id| id.as_str().to_owned()),
    };
    run(&core, &caller, &req.idempotency_key, asked).await
}

/// `POST /v1/projects/:id/forget`.
pub(crate) async fn forget(
    State(core): State<RouteCore>,
    Extension(caller): Extension<Caller>,
    PathId(project): PathId,
    body: Bytes,
) -> Response {
    let req = match edge::<ForgetProjectRequest>(&body) {
        Ok(req) => req,
        Err(refused) => return invalid(&refused.0),
    };
    run(
        &core,
        &caller,
        &req.idempotency_key,
        Asked::Forget { project },
    )
    .await
}
