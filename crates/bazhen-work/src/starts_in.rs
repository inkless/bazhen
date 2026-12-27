//! The project a new agent is in: the one its start names, else its starter's, else for a person the
//! one whose folder holds where it starts.

use std::cmp::Reverse;
use std::path::{Path, PathBuf};

use bazhen_daemon::layer::{NameOrNone, PlaceAsked, PlaceReads};

use crate::store::projects::{Named, all, spelled};
use crate::store::tasks::agent_project;

/// The project of the agent `start` starts, empty for none, or why it is refused.
///
/// # Errors
///
/// `SQLite`'s.
pub(crate) fn project(
    reads: &PlaceReads<'_>,
    start: &PlaceAsked<'_>,
) -> rusqlite::Result<Result<String, String>> {
    match (start.asked, start.by) {
        (Some(NameOrNone::Name(name)), _) => {
            let (found, projects) =
                reads.reading(|gated| Ok((spelled(gated, name)?, all(gated)?)))?;
            Ok(found.ok_or_else(|| unknown(name, &projects)))
        }
        (Some(NameOrNone::None), _) => Ok(Ok(String::new())),
        (None, Some(by)) => reads.reading(|gated| {
            let own = agent_project(gated, by.as_str())?;
            Ok(Ok(own.unwrap_or_default()))
        }),
        (None, None) => {
            let projects = reads.reading(all)?;
            Ok(Ok(
                holding(projects, Path::new(start.cwd)).unwrap_or_default()
            ))
        }
    }
}

/// Why a request that names the project `name` is refused, where the projects are `projects`.
pub(crate) fn unknown(name: &str, projects: &[Named]) -> String {
    let names: Vec<&str> = projects.iter().map(|p| p.name.as_str()).collect();
    if names.is_empty() {
        format!("no project is named {name:?}, and there are none")
    } else {
        format!(
            "no project is named {name:?}; the projects are {}",
            names.join(", ")
        )
    }
}

/// The one of `projects`, in their order, whose folder holds `cwd`: the deepest, and the first of
/// those with one folder.
pub(crate) fn holding(projects: Vec<Named>, cwd: &Path) -> Option<String> {
    let cwd = resolved(cwd);
    projects
        .into_iter()
        .map(|project| (resolved(Path::new(&project.folder)), project.name))
        .filter(|(folder, _)| cwd.starts_with(folder))
        .min_by_key(|(folder, _)| Reverse(folder.components().count()))
        .map(|(_, name)| name)
}

/// `path` with its links followed, or as it is where it can't be read.
fn resolved(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_owned())
}
