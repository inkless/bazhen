//! `/v1/agents/:id/notes-folder`: the folder an agent keeps notes of its own in, which its preset
//! names, or which was set on it in place of that one. Setting it moves no file and makes no folder.

use std::path::{Path, PathBuf};

use axum::Extension;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse as _, Response};
use bazhen_daemon::layer::{
    Caller, Folders, LayerTx, PathId, RouteCore, Undelivered, called_filled, fail, internal,
};
use bazhen_protocol::daemon::ErrorCode;
use bazhen_protocol::edge::{EdgeCheck, KEY_RULE, Refused, edge, is_key, task_title};
use bazhen_protocol::ids::AgentId;
use bazhen_protocol::names::AgentName;
use bazhen_protocol::text::literal;
use bazhen_store::{Gated, LaunchedWith};
use bazhen_work_config::Snapshot;
use serde::{Deserialize, Serialize};

use crate::notebook::{below_project, folder, folder_name};
use crate::notebook_file::projects;
use crate::presets::preset_of;
use crate::store::notes_folders;
use crate::store::projects::{Named, all, name_key};
use crate::task_mail::{Agent, Who, by};
use crate::task_verbs::{Granting, check_caller, granting, name_of, once_in};

const FOLDER_RULE: &str = "folder is null, or a project and a folder in it, as notes/printer-setup, of \
     up to 200 characters, with no control characters, bidirectional overrides or invisible ones";

/// `GET /v1/agents/:id/notes-folder`, and what setting it answers.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct AgentNotesFolder {
    /// The folder it has: its project, then its path there; or its path in the notebook where it is
    /// in no project. Null where it has none.
    #[cfg_attr(feature = "schema", schemars(schema_with = "text_schema"))]
    pub folder: Option<String>,
    /// That folder's full path, which nothing may be at yet; null too where a part of it is a link or
    /// a file.
    #[cfg_attr(feature = "schema", schemars(schema_with = "text_schema"))]
    pub path: Option<String>,
    /// Whether it was set on the agent, and isn't the one its preset names.
    pub set: bool,
    /// The one its preset names, as `folder` says it, which it has while none is set; null where that
    /// names none.
    #[cfg_attr(feature = "schema", schemars(schema_with = "text_schema"))]
    pub preset_folder: Option<String>,
}

/// `POST /v1/agents/:id/notes-folder`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct SetAgentNotesFolderRequest {
    #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 200)))]
    pub idempotency_key: String,
    /// A project, by its name in any case, then a folder in it, as `notes/printer-setup`; null to have
    /// the one its preset names again, or none.
    #[serde(deserialize_with = "Option::deserialize")]
    #[cfg_attr(feature = "schema", schemars(schema_with = "folder_schema"))]
    pub folder: Option<String>,
}

#[cfg(feature = "schema")]
fn text_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({ "type": ["string", "null"] })
}

#[cfg(feature = "schema")]
fn folder_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({
        "type": ["string", "null"], "minLength": 1, "maxLength": crate::NOTES_FOLDER_MAX_CHARS,
    })
}

impl EdgeCheck for SetAgentNotesFolderRequest {
    fn checked(self) -> Result<Self, Refused> {
        if !is_key(&self.idempotency_key) {
            return Err(Refused(KEY_RULE.to_owned()));
        }
        let safe = |folder: &String| task_title(folder) == Some(folder);
        if !self.folder.as_ref().is_none_or(safe) {
            return Err(Refused(FOLDER_RULE.to_owned()));
        }
        Ok(self)
    }
}

/// What is known of an agent before the disk is looked at.
struct Asked {
    id: AgentId,
    /// The name it was launched with: what its preset names keeps it when the agent is renamed.
    name: Option<AgentName>,
    launch: LaunchedWith,
    /// Whether it works on another computer, where nothing of this notebook is.
    is_elsewhere: bool,
}

fn asked(gated: &Gated<'_>, agent: &str) -> rusqlite::Result<Option<Asked>> {
    let reads = gated.reads();
    let Some(id) = reads.resolve_agent(agent)? else {
        return Ok(None);
    };
    let (name, is_elsewhere) = (reads.launched_name(&id)?, reads.works_elsewhere(&id)?);
    let (Some(launch), Some(id)) = (reads.launched_with(&id)?, AgentId::parse(&id)) else {
        return Ok(None);
    };
    Ok(Some(Asked {
        id,
        name: name.and_then(|name| AgentName::parse(&name).ok()),
        launch,
        is_elsewhere,
    }))
}

impl Asked {
    /// The path in the notebook of the folder its preset names now, if that names one.
    fn by_preset(&self, now: &Snapshot) -> Option<PathBuf> {
        let below = now.notes_folder(&preset_of(&self.launch.labels)?, self.name.as_ref()?)?;
        Some(folder(Path::new(""), &self.launch.project).join(below))
    }
}

/// The path in the notebook of the folder `agent` has, by what it was set to or else its preset;
/// none where it has none. The outer none is for no such agent.
pub(crate) async fn at(
    core: &RouteCore,
    agent: String,
) -> Result<Option<Option<PathBuf>>, Granting> {
    let read = core.read(move |gated| {
        let Some(agent) = asked(gated, &agent)? else {
            return Ok(None);
        };
        let set = notes_folders::of(gated, agent.id.as_str())?;
        Ok::<_, rusqlite::Error>(Some((agent, set)))
    });
    let Some((agent, set)) = read.await?? else {
        return Ok(None);
    };
    if let Some(set) = set {
        return Ok(Some(Some(set.into())));
    }
    let config = crate::config::at(core.config());
    let of = core.blocking(move || agent.by_preset(&config.current()));
    Ok(Some(of.await?))
}

/// A folder of the notebook, looked for on the disk.
struct Place {
    /// Its path in the notebook.
    at: PathBuf,
    /// Its full path; none where a part of it is a link or a file, or can't be read.
    path: Option<String>,
}

impl Place {
    /// It reads the disk, so never call it on the async threads or in a write.
    fn of(folders: &Folders, at: PathBuf) -> Self {
        let path = folders.way_to(&at).ok().flatten();
        Self { at, path }
    }
}

/// What the agent has with `set` on it, or by its preset, `by_preset`.
fn shown(
    gated: &Gated<'_>,
    set: Option<&Place>,
    by_preset: Option<&Place>,
) -> rusqlite::Result<AgentNotesFolder> {
    let projects = projects(gated)?;
    let said = |place: &Place| match below_project(&place.at) {
        (Some(project), below) => {
            let name = projects.get(&project).unwrap_or(&project);
            format!("{name}/{}", below.display())
        }
        (None, _) => place.at.display().to_string(),
    };
    let has = set.or(by_preset);
    Ok(AgentNotesFolder {
        folder: has.map(said),
        path: has.and_then(|place| place.path.clone()),
        set: set.is_some(),
        preset_folder: by_preset.map(said),
    })
}

fn no_agent(id: &str) -> Response {
    fail(
        StatusCode::NOT_FOUND,
        ErrorCode::NotFound,
        &format!("no agent {id}"),
    )
}

/// `GET /v1/agents/:id/notes-folder`, to any caller.
pub(crate) async fn show(State(core): State<RouteCore>, PathId(id): PathId) -> Response {
    let (reading, config, folders) = (id.clone(), crate::config::at(core.config()), core.folders());
    let read = core.read(move |gated| {
        let Some(agent) = asked(gated, &reading)? else {
            return Ok(None);
        };
        let set = notes_folders::of(gated, agent.id.as_str())?;
        let set = set.map(|at| Place::of(&folders, at.into()));
        let by_preset = agent.by_preset(&config.current());
        let by_preset = by_preset.map(|at| Place::of(&folders, at));
        shown(gated, set.as_ref(), by_preset.as_ref()).map(Some)
    });
    match read.await {
        Ok(Ok(Some(folder))) => axum::Json(folder).into_response(),
        Ok(Ok(None)) => no_agent(&id),
        Ok(Err(err)) => internal(&err),
        Err(err) => internal(&err),
    }
}

/// The one of `projects` that `asked`, a project and a path in it, begins with, by its name in any case
/// or as its folder is called, and that path.
///
/// # Errors
///
/// The first name in `asked`, where no project is called so.
pub(crate) fn in_project<'a>(
    projects: &'a [Named],
    asked: &'a str,
) -> Result<(&'a Named, &'a str), &'a str> {
    // A project's name may hold a slash: the longest that fits is the one meant.
    let cuts = asked.match_indices('/').map(|(at, _)| at);
    let ends = cuts.chain([asked.len()]).collect::<Vec<_>>();
    let of = ends.into_iter().rev().find_map(|end| {
        let (head, below) = asked.split_at_checked(end)?;
        let named = |project: &&Named| {
            name_key(&project.name) == name_key(head)
                || folder_name(&project.name).as_deref() == Some(head)
        };
        Some((projects.iter().find(named)?, below.trim_start_matches('/')))
    });
    of.ok_or_else(|| asked.split('/').next().unwrap_or_default())
}

/// What is wrong with a path in a project.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Unfit {
    /// A name in it is empty or starts with a dot.
    Unnamed,
    /// It is in a folder that tools fill.
    Filled,
}

/// What is wrong with `below`, a path in a project, where nothing of a person's or an agent's would be
/// found.
pub(crate) fn unfit(below: &str) -> Option<Unfit> {
    let parts = || below.split('/');
    if parts().any(|part| part.is_empty() || part.starts_with('.')) {
        return Some(Unfit::Unnamed);
    }
    let filled = parts().any(|part| called_filled(Path::new(part)));
    filled.then_some(Unfit::Filled)
}

/// The path in the notebook that `asked` names: one of `projects`, then a folder in it.
pub(crate) fn found(projects: &[Named], asked: &str) -> Result<PathBuf, String> {
    let asked = asked.trim_end_matches('/');
    let (project, below) = in_project(projects, asked).map_err(|named| {
        format!(
            "no project is called {}: name one that bazhen projects lists, then a folder in it, as \
             notes/printer-setup",
            literal(named)
        )
    })?;
    let name = &project.name;
    if below.is_empty() {
        return Err(format!(
            "name a folder in {name}, as {name}/notes: its own folder is every agent's of it"
        ));
    }
    match unfit(below) {
        Some(Unfit::Unnamed) => {
            return Err(format!(
                "{} can't be a folder of notes: no name in it may be empty or start with a dot",
                literal(asked)
            ));
        }
        Some(Unfit::Filled) => {
            return Err(format!(
                "{} is in a folder that tools fill, which no list shows: name another",
                literal(asked)
            ));
        }
        None => {}
    }
    // A disk may take capitals and small letters for the same.
    if below
        .split('/')
        .next()
        .is_some_and(|first| first.eq_ignore_ascii_case("tasks"))
    {
        return Err(format!(
            "{name}/tasks holds the tasks' own folders: name another"
        ));
    }
    Ok(folder(Path::new(""), name).join(below))
}

/// The folder at `at`, refused where nothing could be written: a part of its way is a link or a file.
fn reachable(folders: &Folders, at: PathBuf) -> Result<Place, String> {
    match folders.way_to(&at) {
        Ok(path) => Ok(Place { at, path }),
        Err(err) if err.kind() == std::io::ErrorKind::NotADirectory => {
            Err("a part of that folder's path is a link or a file: name another".to_owned())
        }
        Err(err) => Err(format!("that folder can't be looked at: {err}")),
    }
}

/// Why no folder is set on an agent on another computer.
const ELSEWHERE: &str = "this agent works on another computer, where nothing of this notebook is: a \
     folder can be set only on an agent of this computer";

/// What an agent is told with its own folder, so it keeps that apart from its task's. It is the same
/// for one on no task, so that what an agent is told at a start doesn't change with its tasks.
const APART: &str = "If you are on a task, what belongs to it, plan.md and handoff.md among it, stays \
     in the task's folder; this one is for notes of your own.";

/// Why a folder has no full path.
const UNUSABLE: &str =
    "can't be used now: a part of its path is a link or a file, or can't be read";

/// What an agent is told as its folder changes: `now` is what it has, set by `who`.
fn changed_mail(now: &AgentNotesFolder, who: Who<'_>) -> String {
    let who = by(who);
    let Some(folder) = &now.folder else {
        return format!(
            "You have no folder of your own for notes any more, as {who} set it. No file was moved."
        );
    };
    let named = literal(now.path.as_ref().unwrap_or(folder));
    let is = if now.set {
        format!("now {named}, as {who} set it")
    } else {
        format!("{named} again, the one your preset names, as {who} set it")
    };
    let then = match (&now.path, now.set) {
        (Some(_), true) => {
            format!("No file was moved, and the folder may have to be made.\n\n{APART}")
        }
        (Some(_), false) => format!("No file was moved.\n\n{APART}"),
        (None, _) => format!("No file was moved. That folder {UNUSABLE}."),
    };
    format!("Your own folder, where you keep your own notes, is {is}. {then}")
}

/// What the setting's key is kept for.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct KeptSetting<'a> {
    verb: &'static str,
    caller: Option<&'a str>,
    agent_id: &'a str,
    folder: Option<&'a str>,
}

/// A folder to set on an agent, or none.
struct Setting {
    caller: Option<AgentId>,
    agent: AgentId,
    key: String,
    /// What was asked for, looked for, or why it can't be the agent's.
    asked: Option<Result<Place, String>>,
    by_preset: Option<Place>,
}

impl Setting {
    /// Sets it, and tells the agent where that changes the folder it has and another did it.
    fn record(self, tx: &LayerTx<'_>) -> Result<AgentNotesFolder, Granting> {
        check_caller(tx, self.caller.as_ref())?;
        let place = self.asked.transpose().map_err(Undelivered::invalid)?;
        let agent = self.agent.as_str();
        let before = notes_folders::of(tx, agent)?.map(PathBuf::from);
        let written = place.as_ref().map(|place| place.at.to_string_lossy());
        notes_folders::set(tx, agent, written.as_deref())?;
        let now = shown(tx, place.as_ref(), self.by_preset.as_ref())?;
        let by_preset = self.by_preset.map(|place| place.at);
        let after = place.map(|place| place.at);
        let is_same =
            before.as_ref().or(by_preset.as_ref()) == after.as_ref().or(by_preset.as_ref());
        if !is_same && self.caller.as_ref() != Some(&self.agent) {
            let name = name_of(tx, self.caller.as_ref())?;
            let who = self.caller.as_ref().map(|id| Agent { id, name: &name });
            let key = format!("notes-folder:{agent}:{}", self.key);
            let told = tx.deliver(&self.agent, &key, &changed_mail(&now, who));
            told.map(drop)
                .or_else(|err| if err.to_no_one() { Ok(()) } else { Err(err) })?;
        }
        Ok(now)
    }
}

/// `POST /v1/agents/:id/notes-folder`: sets the folder, by the word of the human or any agent.
pub(crate) async fn set(
    State(core): State<RouteCore>,
    Extension(caller): Extension<Caller>,
    PathId(id): PathId,
    body: Bytes,
) -> Response {
    let req = match edge::<SetAgentNotesFolderRequest>(&body) {
        Ok(req) => req,
        Err(refused) => {
            return fail(
                StatusCode::BAD_REQUEST,
                ErrorCode::InvalidRequest,
                &refused.0,
            );
        }
    };
    match was_set(&core, &caller, id.clone(), req).await {
        Ok(Some(now)) => axum::Json(now).into_response(),
        Ok(None) => no_agent(&id),
        Err(err) => granting(err),
    }
}

/// What the agent `id` has once `req` is done; none where there is no such agent.
async fn was_set(
    core: &RouteCore,
    caller: &Caller,
    id: String,
    req: SetAgentNotesFolderRequest,
) -> Result<Option<AgentNotesFolder>, Granting> {
    let read = core.read(move |gated| Ok::<_, rusqlite::Error>((asked(gated, &id)?, all(gated)?)));
    let (Some(agent), projects) = read.await?? else {
        return Ok(None);
    };
    let by = caller.agent().cloned();
    let kept = serde_json::to_string(&KeptSetting {
        verb: "notes-folder",
        caller: by.as_ref().map(AgentId::as_str),
        agent_id: agent.id.as_str(),
        folder: req.folder.as_deref(),
    })?;
    let (config, folders, key) = (
        crate::config::at(core.config()),
        core.folders(),
        req.idempotency_key,
    );
    let of = key.clone();
    let setting = core.blocking(move || Setting {
        caller: by,
        key: of,
        asked: req.folder.map(|asked| {
            if agent.is_elsewhere {
                return Err(ELSEWHERE.to_owned());
            }
            reachable(&folders, found(&projects, &asked)?)
        }),
        by_preset: agent
            .by_preset(&config.current())
            .map(|at| Place::of(&folders, at)),
        agent: agent.id,
    });
    let setting = setting.await?;
    core.acting_for(caller)
        .write(move |tx| once_in(tx, &key, &kept, || setting.record(tx)).map(Some))
        .await?
}

/// What an agent started again is told after what it was told at its launch: the folder set on it,
/// which that may name another in place of.
pub(crate) fn also_told(
    gated: &Gated<'_>,
    folders: &Folders,
    agent: &str,
) -> rusqlite::Result<Option<String>> {
    let Some(set) = notes_folders::of(gated, agent)? else {
        return Ok(None);
    };
    let now = shown(gated, Some(&Place::of(folders, set.into())), None)?;
    let start = "Your own folder, in place of any other named above";
    Ok(match (now.path, now.folder) {
        (Some(path), _) => Some(format!("{start}: {}\n\n{APART}", literal(&path))),
        (None, folder) => {
            folder.map(|folder| format!("{start}, {}, {UNUSABLE}.", literal(&folder)))
        }
    })
}
