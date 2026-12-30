//! The pages of the notebook the human opened last, on whatever device: said by the page that shows
//! them, once each is drawn. What an agent reads is none of them.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use axum::Extension;
use axum::body::Bytes;
use axum::extract::rejection::QueryRejection;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse as _, Response};
use bazhen_daemon::files::below;
use bazhen_daemon::layer::{Caller, Folders, RouteCore, fail, internal};
use bazhen_protocol::daemon::ErrorCode;
use bazhen_protocol::edge::{EdgeCheck, KEY_RULE, Refused, edge, is_key};
use bazhen_store::Gated;
use serde::{Deserialize, Serialize};

use crate::notebook::{below_project, in_task, is_filled_in};
use crate::notebook_file::{FolderTask, Projects, here, missing, projects};
use crate::search::{Around, FILE_MAX_BYTES, says};
use crate::store::opened;
use crate::store::projects::name_key;
use crate::store::short_ids::task_named;
use crate::store::task_reads::{TaskReadError, TaskReads};

/// How many pages are shown.
const SHOWN: usize = 5;

/// The most characters a page's address may have: as many as the longest path, each of them escaped.
pub const NOTEBOOK_ADDRESS_MAX_CHARS: usize = 3 * 4096;

/// `GET /v1/notebook-opened?project=<name>`: the pages opened last, those of one project where it is
/// named, or of none where its name is empty.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct NotebookOpened {
    /// At most five, the one opened last first. One that isn't there any more is left out.
    pub files: Vec<OpenedFile>,
}

/// A page that was opened.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct OpenedFile {
    /// Its [`bazhen_protocol::folders::FolderFile::address`] now.
    pub address: String,
    /// Its path in its task's folder, or else in its project's.
    pub path: String,
    /// What the page calls itself, where that says more than its name and its task's or project's do.
    #[cfg_attr(feature = "schema", schemars(schema_with = "text_schema"))]
    pub says: Option<String>,
    /// The project it is in, by its name, or by its folder's where the project was forgotten; null for
    /// none.
    #[cfg_attr(feature = "schema", schemars(schema_with = "text_schema"))]
    pub project: Option<String>,
    /// The task whose folder it is in.
    #[cfg_attr(
        feature = "schema",
        schemars(schema_with = "crate::notebook_file::task_schema")
    )]
    pub task: Option<FolderTask>,
    #[cfg_attr(feature = "schema", schemars(regex(pattern = bazhen_protocol::time::TIMESTAMP_PATTERN)))]
    pub opened_at: String,
}

/// `POST /v1/notebook-opened`: the human opened a page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct OpenNotebookRequest {
    #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 200)))]
    pub idempotency_key: String,
    /// Its [`bazhen_protocol::folders::FolderFile::address`].
    #[cfg_attr(
        feature = "schema",
        schemars(length(min = 1, max = NOTEBOOK_ADDRESS_MAX_CHARS))
    )]
    pub address: String,
}

/// What `POST /v1/notebook-opened` answers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct OpenNotebookResponse {
    /// Whether it is among the pages opened: one in a folder that tools fill isn't.
    pub kept: bool,
}

#[cfg(feature = "schema")]
fn text_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({ "type": ["string", "null"] })
}

impl EdgeCheck for OpenNotebookRequest {
    fn checked(self) -> Result<Self, Refused> {
        names_a_page(&self.idempotency_key, &self.address)?;
        Ok(self)
    }
}

/// Refuses a request about one page of the notebook by its `key` or by the page's `address`.
pub(crate) fn names_a_page(key: &str, address: &str) -> Result<(), Refused> {
    if !is_key(key) {
        return Err(Refused(KEY_RULE.to_owned()));
    }
    if !(1..=NOTEBOOK_ADDRESS_MAX_CHARS).contains(&address.chars().count()) {
        return Err(Refused(ADDRESS_RULE.to_owned()));
    }
    Ok(())
}

const ADDRESS_RULE: &str = "address must be a file's in the notebook, of up to 12288 characters";

/// Why a query is refused.
const REFUSED: &str = "the pages opened last are asked for by ?project=<name>, or with nothing";

/// What the query asks for.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Asked {
    /// A project's name, empty for what is in none; left out for all.
    project: Option<String>,
}

/// The page at `path`, below the notebook, but for what it calls itself.
fn page(
    gated: &Gated<'_>,
    projects: &Projects,
    path: &Path,
    address: String,
    opened_at: String,
) -> Result<OpenedFile, TaskReadError> {
    let (folder, mut within) = below_project(path);
    let mut project = folder.map(|folder| projects.get(&folder).cloned().unwrap_or(folder));
    let mut of = None;
    if let Some((named, in_there)) = in_task(path)
        && let Some(id) = task_named(gated, &named)?
        && let Some(task) = TaskReads(gated).task(&id)?
    {
        // Its folder may still be where it was before it was given its project.
        let label = TaskReads(gated).project(&id)?.map(|label| name_key(&label));
        let is_its = |name: &&String| Some(name_key(name)) == label;
        project = projects.values().find(is_its).cloned().or(project);
        within = in_there;
        of = Some(FolderTask {
            id,
            short_id: task.short_id,
            title: task.title,
        });
    }
    Ok(OpenedFile {
        address,
        path: within.to_string_lossy().into_owned(),
        says: None,
        project,
        task: of,
        opened_at,
    })
}

/// The pages opened last that are still there, of the project `wanted`, each with its path below the
/// notebook. It looks no further than it has enough of them.
fn pages(
    gated: &Gated<'_>,
    folders: &Folders,
    wanted: Option<&str>,
) -> Result<Vec<(PathBuf, OpenedFile)>, TaskReadError> {
    let (projects, wanted) = (projects(gated)?, wanted.map(name_key));
    let (mut pages, mut seen) = (Vec::new(), HashSet::new());
    for opened in opened::all(gated)? {
        let Some((path, address)) = here(gated, folders, Path::new(&opened.path))? else {
            continue;
        };
        // One may be kept by the path it had before its task's folder moved, and by its own.
        if !seen.insert(address.clone()) {
            continue;
        }
        let page = page(gated, &projects, &path, address, opened.at)?;
        let own = || name_key(page.project.as_deref().unwrap_or_default());
        if wanted.as_ref().is_none_or(|wanted| own() == *wanted) {
            pages.push((path, page));
        }
        if pages.len() == SHOWN {
            break;
        }
    }
    Ok(pages)
}

/// `pages`, each with what it calls itself.
fn named(folders: &Folders, pages: Vec<(PathBuf, OpenedFile)>) -> std::io::Result<NotebookOpened> {
    let reader = folders.reader()?;
    let name = |(path, mut page): (PathBuf, OpenedFile)| {
        let project = page.project.as_deref();
        let around = page.task.as_ref().map_or_else(
            || Around::project(project),
            |task| Around::task(task.short_id.as_ref(), &task.title, project),
        );
        let title = (reader.as_ref()).and_then(|it| says(it, &path, FILE_MAX_BYTES, &around));
        page.says = title;
        page
    };
    Ok(NotebookOpened {
        files: pages.into_iter().map(name).collect(),
    })
}

/// `GET /v1/notebook-opened`: the pages opened last, to the human.
pub(crate) async fn last(
    State(core): State<RouteCore>,
    query: Result<Query<Asked>, QueryRejection>,
) -> Response {
    let Ok(Query(Asked { project })) = query else {
        return fail(StatusCode::BAD_REQUEST, ErrorCode::InvalidRequest, REFUSED);
    };
    let (folders, on) = (core.folders(), core.folders());
    let read = core.read(move |gated| Ok(pages(gated, &on, project.as_deref())));
    let pages = match read.await {
        Ok(Ok(Ok(pages))) => pages,
        Ok(Ok(Err(err))) => return internal(&err),
        Ok(Err(err)) => return internal(&err),
        Err(err) => return internal(&err),
    };
    match core.blocking(move || named(&folders, pages)).await {
        Ok(Ok(opened)) => axum::Json(opened).into_response(),
        Ok(Err(err)) => internal(&err),
        Err(err) => internal(&err),
    }
}

/// `POST /v1/notebook-opened`: a page the human opened, by their word.
pub(crate) async fn open(
    State(core): State<RouteCore>,
    Extension(caller): Extension<Caller>,
    body: Bytes,
) -> Response {
    let asked = match edge::<OpenNotebookRequest>(&body) {
        Ok(asked) => asked,
        Err(refused) => {
            return fail(
                StatusCode::BAD_REQUEST,
                ErrorCode::InvalidRequest,
                &refused.0,
            );
        }
    };
    let Some(path) = below(&asked.address) else {
        return missing();
    };
    let (config, folders) = (crate::config::at(core.config()), core.folders());
    let read = core.read(move |gated| {
        let found = here(gated, &folders, &path);
        Ok(found.map(|found| {
            let (path, _) = found?;
            let kept = !is_filled_in(&config.current(), &path);
            Some((path, kept))
        }))
    });
    let (path, kept) = match read.await {
        Ok(Ok(Ok(Some(found)))) => found,
        Ok(Ok(Ok(None))) => return missing(),
        Ok(Ok(Err(err))) => return internal(&err),
        Ok(Err(err)) => return internal(&err),
        Err(err) => return internal(&err),
    };
    if kept {
        let path = path.to_string_lossy().into_owned();
        let wrote = core
            .acting_for(&caller)
            .write(move |tx| opened::open(tx, &path, jiff::Timestamp::now()))
            .await;
        match wrote {
            Ok(Ok(())) => {}
            Ok(Err(err)) => return internal(&err),
            Err(err) => return internal(&err),
        }
    }
    axum::Json(OpenNotebookResponse { kept }).into_response()
}

/// `POST /v1/notebook-opened/clear`: none was opened, in any project.
pub(crate) async fn clear(
    State(core): State<RouteCore>,
    Extension(caller): Extension<Caller>,
) -> Response {
    match core.acting_for(&caller).write(opened::clear).await {
        Ok(Ok(())) => axum::Json(NotebookOpened::default()).into_response(),
        Ok(Err(err)) => internal(&err),
        Err(err) => internal(&err),
    }
}
