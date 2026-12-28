//! What is directly in one folder of the notebook, a part at a time: the human goes through it folder
//! by folder, so none is read before it is opened.

use std::cmp::Reverse;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use axum::extract::rejection::QueryRejection;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse as _, Response};
use bazhen_daemon::layer::{Level, LevelKind, LevelRow, RouteCore, fail, internal};
use bazhen_protocol::daemon::ErrorCode;
use bazhen_protocol::short_ids::{Named, called};
use bazhen_store::Gated;
use serde::{Deserialize, Serialize};

use crate::notebook::in_task;
use crate::notebook_file::{FolderTask, Projects, projects, task_at};
use crate::store::short_ids::titled;
use crate::store::task_reads::TaskReadError;

/// `GET /v1/notebook-level?at=<path>&after=<next>`: what is directly in the folder at `at`, a path
/// below the notebook, empty for the notebook itself, which is never gone into deeper.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct NotebookLevel {
    /// The project it is the folder of, as [`NotebookRow::project`]; null for any other.
    #[cfg_attr(feature = "schema", schemars(schema_with = "next_schema"))]
    pub project: Option<String>,
    /// The task it is the folder of, as [`NotebookRow::task`]; null for any other.
    #[cfg_attr(feature = "schema", schemars(schema_with = "task_schema"))]
    pub task: Option<FolderTask>,
    /// At most 200, folders first. Names stand as a person counts, `2` before `10`, but the folders of
    /// tasks by their numbers, the newest first.
    pub rows: Vec<NotebookRow>,
    /// How many rows are after these.
    pub rest: u32,
    /// `after` for the rows after these; null where there are none.
    #[cfg_attr(feature = "schema", schemars(schema_with = "next_schema"))]
    pub next: Option<String>,
    /// Whether the folder holds so many names that some are in no part of it.
    pub cut: bool,
    /// Whether it holds a name that isn't shown, as one that starts with a dot.
    pub hidden: bool,
}

/// A folder or a file directly in a folder of the notebook.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct NotebookRow {
    pub name: String,
    /// Its path in the notebook, each byte escaped but those that mean nothing in an address.
    pub address: String,
    pub kind: NotebookRowKind,
    /// A file's size and time; null for a folder.
    #[cfg_attr(feature = "schema", schemars(schema_with = "file_schema"))]
    pub file: Option<NotebookRowFile>,
    /// The project it is the folder of, by its name; null for any other row, or a project that was
    /// forgotten.
    #[cfg_attr(feature = "schema", schemars(schema_with = "next_schema"))]
    pub project: Option<String>,
    /// The task it is the folder of; null for any other row, or a task that isn't there.
    #[cfg_attr(feature = "schema", schemars(schema_with = "task_schema"))]
    pub task: Option<FolderTask>,
}

/// A file's size and time, as [`bazhen_protocol::folders::FolderFile`] has them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct NotebookRowFile {
    #[cfg_attr(feature = "schema", schemars(range(min = 0)))]
    pub bytes: u64,
    #[cfg_attr(feature = "schema", schemars(regex(pattern = bazhen_protocol::time::TIMESTAMP_PATTERN)))]
    pub modified_at: String,
}

/// What a [`NotebookRow`] is: `leftOut` for a folder that tools fill, which isn't shown and has no
/// level.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub enum NotebookRowKind {
    Folder,
    LeftOut,
    File,
}

#[cfg(feature = "schema")]
fn next_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({ "type": ["string", "null"] })
}

#[cfg(feature = "schema")]
fn file_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({
        "anyOf": [generator.subschema_for::<NotebookRowFile>(), { "type": "null" }],
    })
}

#[cfg(feature = "schema")]
fn task_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
    crate::notebook_file::task_schema(generator)
}

/// Why a query is refused.
const REFUSED: &str =
    "a folder is asked for as ?at=<path>, and what follows a part of it with &after=<next>";

/// What the query asks for.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Asked {
    at: String,
    after: Option<String>,
}

/// Where a row stands among those of its kind: a task's folder before any other, the newest first, and
/// the rest as a person counts them.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Stands {
    Task(Reverse<u32>),
    Named(Vec<Part>),
}

/// A run of digits by the number it is, however many zeros are before it, or what is between two, in
/// no case.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Part {
    /// How many digits, and which.
    Number(usize, String),
    Letters(String),
}

/// Where `name` stands in the folder at `dir`, a path below the notebook.
fn stands(dir: &Path, name: &str) -> Stands {
    if let Some((Named::Short(task), within)) = in_task(&dir.join(name))
        && within.as_os_str().is_empty()
    {
        return Stands::Task(Reverse(task.number()));
    }
    let name = name.to_lowercase();
    let runs = name
        .as_bytes()
        .chunk_by(|a, b| a.is_ascii_digit() == b.is_ascii_digit());
    let part = |run: &[u8]| {
        let text = String::from_utf8_lossy(run);
        if !run.first().is_some_and(u8::is_ascii_digit) {
            return Part::Letters(text.into_owned());
        }
        let number = text.trim_start_matches('0');
        Part::Number(number.len(), number.to_owned())
    };
    Stands::Named(runs.map(part).collect())
}

/// The task that each of `rows` in the folder at `dir` is the folder of, by the row's name.
fn tasks_of(
    gated: &Gated<'_>,
    dir: &Path,
    rows: &[LevelRow],
) -> Result<HashMap<String, FolderTask>, TaskReadError> {
    let (mut named, mut tasks) = (Vec::new(), HashMap::new());
    for row in rows {
        match in_task(&dir.join(&row.name)) {
            Some((Named::Short(short), within)) if within.as_os_str().is_empty() => {
                named.push(short);
            }
            // Of a task from before there were short ids: hardly any.
            Some((Named::Long(_), within)) if within.as_os_str().is_empty() => {
                let task = task_at(gated, &dir.join(&row.name))?;
                tasks.extend(task.map(|task| (row.name.clone(), task)));
            }
            _ => {}
        }
    }
    for (short_id, id, title) in titled(gated, &named)? {
        let name = called(short_id.as_ref(), &id);
        tasks.insert(
            name,
            FolderTask {
                id,
                short_id,
                title,
            },
        );
    }
    Ok(tasks)
}

/// `level` of the folder at `dir`, with what is known of the projects and tasks in it.
fn told(gated: &Gated<'_>, dir: &Path, level: Level) -> Result<NotebookLevel, TaskReadError> {
    let last = level.rows.last().filter(|_| level.rest > 0);
    let next = last.map(|row| match row.kind {
        LevelKind::Folder { .. } => format!("{}/", row.name),
        LevelKind::File { .. } => row.name.clone(),
    });
    let all = Path::new("projects");
    let mut projects = if dir == all || dir.parent() == Some(all) {
        projects(gated)?
    } else {
        Projects::new()
    };
    let own = (dir.file_name().filter(|_| dir != all)).and_then(std::ffi::OsStr::to_str);
    let project = own.and_then(|name| projects.remove(name));
    let task = task_at(gated, dir)?;
    let mut tasks = tasks_of(gated, dir, &level.rows)?;
    let row = |row: LevelRow| {
        let (kind, file) = match row.kind {
            LevelKind::Folder { left_out: true } => (NotebookRowKind::LeftOut, None),
            LevelKind::Folder { left_out: false } => (NotebookRowKind::Folder, None),
            LevelKind::File { bytes, modified_at } => (
                NotebookRowKind::File,
                Some(NotebookRowFile { bytes, modified_at }),
            ),
        };
        NotebookRow {
            task: tasks
                .remove(&row.name)
                .filter(|_| kind == NotebookRowKind::Folder),
            project: projects
                .get(&row.name)
                .filter(|_| kind == NotebookRowKind::Folder)
                .cloned(),
            name: row.name,
            address: row.address,
            kind,
            file,
        }
    };
    Ok(NotebookLevel {
        project,
        task,
        rows: level.rows.into_iter().map(row).collect(),
        rest: u32::try_from(level.rest).unwrap_or(u32::MAX),
        next,
        cut: level.cut,
        hidden: level.hidden,
    })
}

/// `GET /v1/notebook-level`: a part of a folder, to the human.
pub(crate) async fn level(
    State(core): State<RouteCore>,
    query: Result<Query<Asked>, QueryRejection>,
) -> Response {
    let Ok(Query(Asked { at, after })) = query else {
        return fail(StatusCode::BAD_REQUEST, ErrorCode::InvalidRequest, REFUSED);
    };
    let (folders, at) = (core.folders(), PathBuf::from(at));
    let read = core
        .blocking(move || {
            let level = folders.level_at(&at, after.as_deref(), |name| stands(&at, name))?;
            Ok::<_, std::io::Error>(level.map(|level| (at, level)))
        })
        .await;
    let (at, level) = match read {
        Ok(Ok(Some(level))) => level,
        Ok(Ok(None)) => {
            return fail(StatusCode::NOT_FOUND, ErrorCode::NotFound, "no such folder");
        }
        Ok(Err(err)) => return internal(&err),
        Err(err) => return internal(&err),
    };
    match core.read(move |gated| Ok(told(gated, &at, level))).await {
        Ok(Ok(Ok(level))) => axum::Json(level).into_response(),
        Ok(Ok(Err(err))) => internal(&err),
        Ok(Err(err)) => internal(&err),
        Err(err) => internal(&err),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ordered(dir: &str, names: &[&str]) -> Vec<String> {
        let mut names: Vec<_> = names.iter().map(|&name| name.to_owned()).collect();
        names.sort_by_cached_key(|name| (stands(Path::new(dir), name), name.clone()));
        names
    }

    #[test]
    fn names_stand_as_a_person_counts_whatever_their_case_and_two_that_differ_in_it_side_by_side() {
        let stand = [
            "2.md",
            "010.md",
            "10.md",
            "100.md",
            "a",
            "B.md",
            "b.md",
            "frame-2-a",
            "frame-10",
            "frame-10-b",
            "frame-18446744073709551616",
            "Zoë",
            "é",
        ];
        let mut turned = stand;
        turned.reverse();
        assert_eq!(ordered("projects/p/research", &turned), stand);
    }

    #[test]
    fn tasks_stand_by_their_numbers_the_newest_first_before_what_isn_t_one_and_only_where_tasks_are()
     {
        let names = ["LK-9", "LK-10", "leads", "LK-100", "Notes"];
        let newest = ["LK-100", "LK-10", "LK-9", "leads", "Notes"];
        assert_eq!(ordered("projects/p/tasks", &names), newest);
        assert_eq!(ordered("tasks", &names), newest);
        assert_eq!(
            ordered("projects/p", &names),
            ["leads", "LK-9", "LK-10", "LK-100", "Notes"]
        );
    }
}
