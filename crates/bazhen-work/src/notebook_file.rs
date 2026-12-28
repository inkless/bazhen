//! One file of the notebook, with the files shown beside it.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use axum::extract::State;
use axum::http::{StatusCode, Uri};
use axum::response::{IntoResponse as _, Response};
use bazhen_daemon::files::below;
use bazhen_daemon::layer::{Folders, Reach, RouteCore, fail, internal};
use bazhen_protocol::daemon::ErrorCode;
use bazhen_protocol::folders::{FolderFile, FolderFiles};
use bazhen_protocol::ids::TaskId;
use bazhen_protocol::short_ids::ShortId;
use bazhen_protocol::tasks::TaskDetail;
use bazhen_store::Gated;
use bazhen_work_config::Snapshot;
use serde::{Deserialize, Serialize};

use crate::notebook::{
    SetFolders, TOLD, below_project, folder, folder_name, folder_of, in_task, whole,
};
use crate::store::short_ids::task_named;
use crate::store::task_reads::{TaskReadError, TaskReads};
use crate::store::{notes_folders, projects};
use crate::task_verbs::place_now;

/// `GET /v1/notebook/<path>`: one file of the notebook, with the files shown beside it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct NotebookFile {
    /// Its [`FolderFile::address`] now, which isn't the path asked for where its task has been given a
    /// project since.
    pub address: String,
    pub folder: NotebookFolder,
}

/// A folder of the notebook whose files belong together: a task's, an agent's own, or any other as
/// far as it goes, or the files lying directly in one that holds such folders.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct NotebookFolder {
    /// Its path in the notebook, to show; empty for the notebook itself.
    pub path: String,
    /// The project it is in, by its name, or by its folder's where the project was forgotten; null for
    /// none.
    #[cfg_attr(feature = "schema", schemars(schema_with = "project_schema"))]
    pub project: Option<String>,
    /// Its path below its project's folder, or below the one of the tasks in no project; empty for
    /// that folder itself.
    pub below: String,
    /// The task it is the folder of; null for any other folder, or a task that isn't there.
    #[cfg_attr(feature = "schema", schemars(schema_with = "task_schema"))]
    pub task: Option<FolderTask>,
    /// As [`FolderFiles::files`], and the file asked for, where that list leaves it out.
    #[cfg_attr(feature = "schema", schemars(schema_with = "files_schema"))]
    pub files: Vec<FolderFile>,
    /// As [`FolderFiles::more`].
    pub more: bool,
}

/// The task a folder is of.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct FolderTask {
    #[cfg_attr(
        feature = "schema",
        schemars(schema_with = "crate::views::id_schema::<bazhen_protocol::ids::kind::Task>")
    )]
    pub id: TaskId,
    #[serde(
        default,
        deserialize_with = "bazhen_protocol::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(schema_with = "short_id_schema"))]
    pub short_id: Option<ShortId>,
    pub title: String,
}

#[cfg(feature = "schema")]
fn project_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({ "type": ["string", "null"] })
}

#[cfg(feature = "schema")]
pub(crate) fn task_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({
        "anyOf": [generator.subschema_for::<FolderTask>(), { "type": "null" }],
    })
}

/// A short id, as the protocol writes it.
#[cfg(feature = "schema")]
pub(crate) fn short_id_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({
        "type": "string",
        "pattern": bazhen_protocol::short_ids::SHORT_ID_PATTERN,
    })
}

/// [`FolderFile`]s, whose own schema is the protocol's to publish.
#[cfg(feature = "schema")]
fn files_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({
        "type": "array",
        "items": {
            "type": "object",
            "properties": {
                "path": { "type": "string" },
                "address": { "type": "string" },
                "bytes": { "type": "integer", "format": "uint64", "minimum": 0 },
                "modifiedAt": {
                    "type": "string",
                    "pattern": bazhen_protocol::time::TIMESTAMP_PATTERN,
                },
                "kept": { "type": "boolean" },
            },
            "required": ["path", "address", "bytes", "modifiedAt", "kept"],
        },
    })
}

/// The name of each project, by its folder's in the notebook.
pub(crate) type Projects = BTreeMap<String, String>;

pub(crate) fn projects(gated: &Gated<'_>) -> rusqlite::Result<Projects> {
    let all = projects::all(gated)?.into_iter();
    Ok(all
        .filter_map(|project| Some((folder_name(&project.name)?, project.name)))
        .collect())
}

/// The task that `dir`, a path below the notebook, is the folder of, if it is one's.
pub(crate) fn task_at(gated: &Gated<'_>, dir: &Path) -> Result<Option<FolderTask>, TaskReadError> {
    let named = match in_task(dir) {
        Some((task, within)) if within.as_os_str().is_empty() => task_named(gated, &task)?,
        _ => None,
    };
    let task = named.map(|task| TaskReads(gated).task(&task)).transpose()?;
    Ok(task.flatten().map(|task| FolderTask {
        id: task.id,
        short_id: task.short_id,
        title: task.title,
    }))
}

/// The folder at `dir`, a path below the notebook, holding `files`.
pub(crate) fn shown(
    gated: &Gated<'_>,
    projects: &Projects,
    dir: &Path,
    files: FolderFiles,
) -> Result<NotebookFolder, TaskReadError> {
    let (project, below) = below_project(dir);
    let task = task_at(gated, dir)?;
    Ok(NotebookFolder {
        path: dir.to_string_lossy().into_owned(),
        project: project.map(|folder| projects.get(&folder).cloned().unwrap_or(folder)),
        below: below.to_string_lossy().into_owned(),
        task,
        files: files.files,
        more: files.more,
    })
}

/// The task in whose folder `path` lies, and its path in there.
fn of_a_task(
    gated: &Gated<'_>,
    path: &Path,
) -> Result<Option<(TaskDetail, PathBuf)>, TaskReadError> {
    let Some((task, within)) = in_task(path) else {
        return Ok(None);
    };
    let Some(task) = task_named(gated, &task)? else {
        return Ok(None);
    };
    Ok(TaskReads(gated)
        .task_detail(&task)?
        .map(|task| (task, within)))
}

/// Where the file at `within` in `task`'s folder is in the one it has now: elsewhere than it was once
/// the folder moves to the project the task was given.
fn moved(folders: &Folders, (task, within): &(TaskDetail, PathBuf)) -> PathBuf {
    let (project, below) = place_now(folders, task);
    folder(Path::new(""), project).join(below).join(within)
}

/// Where the file asked for by `path`, a path below the notebook, is now, with its address: there, or
/// else in the folder its task has now. None where it is in neither. It reads the disk, so never call
/// it on the async threads.
pub(crate) fn here(
    gated: &Gated<'_>,
    folders: &Folders,
    path: &Path,
) -> Result<Option<(PathBuf, String)>, TaskReadError> {
    if let Some(address) = folders.address_of(path) {
        return Ok(Some((path.to_owned(), address)));
    }
    let Some(task) = of_a_task(gated, path)? else {
        return Ok(None);
    };
    let now = moved(folders, &task);
    Ok(folders.address_of(&now).map(|address| (now, address)))
}

/// The folder that the file at `path`, whose address is `address`, is shown in, and the files of it.
fn beside(
    folders: &Folders,
    (now, set): (&Snapshot, &SetFolders),
    path: &Path,
    address: &str,
) -> std::io::Result<(PathBuf, FolderFiles)> {
    let original = folders.copied_from(path);
    let original = original.as_deref().unwrap_or(path);
    let dir = folder_of(now, set, original).to_owned();
    let reach = if whole(now, set, &dir) {
        Reach::Whole
    } else {
        Reach::Own
    };
    let mut files = folders.files_at(&dir, reach, &TOLD)?;
    // One the list leaves out, or has no room for, is shown all the same: it was asked for.
    if !files.files.iter().any(|file| file.address == address) {
        files.files.extend(folders.file_at(&dir, path)?);
        files.more = true;
    }
    Ok((dir, files))
}

/// `GET /v1/notebook/<path>`: the file, to the human. The one at the path wins over one in the folder its
/// task has now.
pub(crate) async fn file(State(core): State<RouteCore>, uri: Uri) -> Response {
    let Some(asked) = uri.path().strip_prefix("/notebook/").and_then(below) else {
        return missing();
    };
    let (config, folders) = (crate::config::at(core.config()), core.folders());
    let on = folders.clone();
    let read = core.read(move |gated| {
        let found = here(gated, &on, &asked);
        Ok((found, notes_folders::all(gated)?))
    });
    let ((path, address), set) = match read.await {
        Ok(Ok((Ok(Some(found)), set))) => (found, set),
        Ok(Ok((Ok(None), _))) => return missing(),
        Ok(Ok((Err(err), _))) => return internal(&err),
        Ok(Err(err)) => return internal(&err),
        Err(err) => return internal(&err),
    };
    let read = core
        .blocking(move || {
            let (dir, files) = beside(&folders, (&config.current(), &set), &path, &address)?;
            Ok::<_, std::io::Error>((address, dir, files))
        })
        .await;
    let (address, dir, files) = match read {
        Ok(Ok(found)) => found,
        Ok(Err(err)) => return internal(&err),
        Err(err) => return internal(&err),
    };
    let read = core
        .read(move |gated| Ok(shown(gated, &projects(gated)?, &dir, files)))
        .await;
    match read {
        Ok(Ok(Ok(folder))) => axum::Json(NotebookFile { address, folder }).into_response(),
        Ok(Ok(Err(err))) => internal(&err),
        Ok(Err(err)) => internal(&err),
        Err(err) => internal(&err),
    }
}

pub(crate) fn missing() -> Response {
    fail(StatusCode::NOT_FOUND, ErrorCode::NotFound, "no such file")
}
