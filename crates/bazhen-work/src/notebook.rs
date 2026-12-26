//! Where in the notebook an agent writes.

use std::path::{Path, PathBuf};

use bazhen_client::sha256;
use bazhen_daemon::layer::{Keep, When};
use bazhen_protocol::names::in_name_characters;

/// The files whose old versions are kept: where a piece of work stands, and what was decided.
pub(crate) const KEEP: [Keep; 2] = [
    Keep {
        files: "**/handoff.md",
        to: "handoffs/{date}.md",
        when: When::Changed,
    },
    Keep {
        files: "**/standing-decisions.md",
        to: "old-decisions/{date}.md",
        when: When::Changed,
    },
];

/// The folder of `notebook` that the agents of `project` write in, one of its `projects`, or the one
/// of the tasks in no project where it is empty. An agent gets its project's folder and not one
/// task's: it may read the plans of tasks made after it started, and a harness takes its folders only
/// as it starts.
///
/// A project whose name can't be a folder's as it is has the start of its name's digest added, so no
/// two projects write over each other's files.
pub(crate) fn folder(notebook: &Path, project: &str) -> PathBuf {
    if project.is_empty() {
        return notebook.join("tasks");
    }
    let projects = notebook.join("projects");
    let base = in_name_characters(project);
    if base == project {
        return projects.join(base);
    }
    let digest = sha256::hex(&sha256::sha256(project.as_bytes()));
    projects.join(format!("{base}-{}", digest.get(..8).unwrap_or(&digest)))
}

/// The files of a task's folder, or an agent's own, that agents are told of, which a list of it
/// starts with.
pub(crate) const TOLD: [&str; 3] = ["plan.md", "notes.md", "handoff.md"];

/// The folder of the task called `task` below that of its project's agents, or below the one of the
/// tasks in no project, which holds besides them only the folders presets name.
pub(crate) fn of_task(project: &str, task: &str) -> PathBuf {
    let tasks = if project.is_empty() { "" } else { "tasks" };
    Path::new(tasks).join(task)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_project_s_folder_is_its_name_and_a_digest_where_that_can_t_be_a_folder_s() {
        let folders = [
            "larkspur",
            "ux",
            "Ann's blog",
            "../../etc",
            "..",
            "tasks",
            "",
        ]
        .map(|project| folder(Path::new("/n"), project));
        assert_eq!(
            folders,
            [
                "/n/projects/larkspur",
                "/n/projects/ux",
                "/n/projects/Ann-s-blog-20a2e3ab",
                "/n/projects/etc-74ccf3c5",
                "/n/projects/agent-5ec1f7e7",
                "/n/projects/tasks",
                "/n/tasks"
            ]
            .map(PathBuf::from)
        );
    }

    #[test]
    fn projects_whose_names_come_out_alike_get_folders_of_their_own() {
        let long = "a".repeat(32);
        let projects = [
            "a b",
            "a-b",
            "a.b",
            "八阵",
            "图",
            &long,
            &format!("{long}b"),
        ];
        let folders = projects.map(|project| folder(Path::new("/n"), project));
        let apart: std::collections::BTreeSet<_> = folders.iter().collect();
        assert_eq!(apart.len(), projects.len(), "{folders:?}");
    }
}
