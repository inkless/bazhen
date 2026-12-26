//! `work.projects`: the projects the human made, whether or not they have agents, and No project
//! among them, at its place.

use bazhen_daemon::layer::{
    JsonObject, LayerView, VIEW_BUDGET_BYTES, ViewError, ViewReads, view_args,
};
use serde::{Deserialize, Serialize};

use super::{fitting, id_at};
use crate::projects::ProjectId;

/// The view of the human's projects.
pub const PROJECTS: &str = "work.projects";

/// The most projects the view shows; its count has them all. Each row is whole, so fewer show
/// where their folders are so long that the view would pass what one may hold.
pub const PROJECTS_SHOWN: usize = 500;

/// What the rows may take, as JSON writes them: what a view may hold, less what is around them.
const ROWS_MAX_BYTES: usize = VIEW_BUDGET_BYTES - 256;

pub(super) const VIEW: LayerView = LayerView {
    name: PROJECTS,
    args: view_args::<ProjectsArgs>,
    build: projects,
};

/// The `work.projects` view's args: it takes none.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct ProjectsArgs {}

/// The `work.projects` view.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct ProjectsView {
    pub fields: ProjectsFields,
    pub lists: ProjectsLists,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct ProjectsFields {
    /// How many projects there are, No project not counted, of which `projects` shows the first, as many as
    /// [`PROJECTS_SHOWN`] says.
    pub project_count: u64,
    /// The human's home folder, which `~` stands for at the start of a folder; left out where the
    /// daemon knows of none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub home: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct ProjectsLists {
    /// The projects and No project, in the order the human keeps them in.
    #[cfg_attr(feature = "schema", schemars(length(max = PROJECTS_SHOWN)))]
    pub projects: Vec<ProjectRow>,
}

/// A project the human made, which a launch names by `name`, or No project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct ProjectRow {
    #[cfg_attr(
        feature = "schema",
        schemars(schema_with = "super::id_schema::<crate::projects::Project>")
    )]
    pub id: ProjectId,
    /// Its name, whole; empty for No project, which has no folder either.
    pub name: String,
    /// The folder its agents start in, whole. It may have gone since it was given.
    pub folder: String,
    /// The letters its new tasks' short ids start with, as LK in LK-214; left out before it has any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub prefix: Option<String>,
    /// Whether an agent started on a task in it gets a git worktree.
    #[serde(default = "crate::projects::worktrees_on")]
    pub worktrees: bool,
    /// When it was made.
    #[cfg_attr(
        feature = "schema",
        schemars(schema_with = "super::tasks::timestamp_schema")
    )]
    pub created_at: String,
}

fn projects(
    gated: ViewReads<'_, '_>,
    _: &JsonObject,
) -> Result<Option<serde_json::Value>, ViewError> {
    let count: i64 = gated.query_row(
        "SELECT count(*) FROM projects WHERE name_key <> ''",
        (),
        |row| row.get(0),
    )?;
    let shown = i64::try_from(PROJECTS_SHOWN).unwrap_or(i64::MAX);
    let projects = gated.query_map(
        "SELECT id, name, folder, created_at,
           (SELECT prefix FROM task_prefixes WHERE project_key = name_key AND current = 1),
           worktrees
         FROM projects ORDER BY place, name_key LIMIT ?",
        [shown],
        |row| {
            Ok(ProjectRow {
                id: id_at(row, 0)?,
                name: row.get(1)?,
                folder: row.get(2)?,
                created_at: row.get(3)?,
                prefix: row.get(4)?,
                worktrees: row.get(5)?,
            })
        },
    )?;
    let home = std::env::home_dir()
        .filter(|home| home.is_absolute())
        .and_then(|home| home.into_os_string().into_string().ok());
    let around = serde_json::to_string(&home)?.len();
    let projects = fitting(projects, ROWS_MAX_BYTES.saturating_sub(around))?;
    let view = ProjectsView {
        fields: ProjectsFields {
            project_count: u64::try_from(count).unwrap_or(0),
            home,
        },
        lists: ProjectsLists { projects },
    };
    Ok(Some(serde_json::to_value(view)?))
}
