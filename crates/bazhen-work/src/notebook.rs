//! Where in the notebook an agent writes.

use std::collections::BTreeSet;
use std::ops::Bound;
use std::path::{Path, PathBuf};

use bazhen_client::sha256;
use bazhen_daemon::layer::Skips;
use bazhen_protocol::ids::kind;
use bazhen_protocol::names::in_name_characters;
use bazhen_protocol::short_ids::Named;
use bazhen_work_config::Snapshot;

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

/// What the folder of `project` is called, below the one of all projects.
pub(crate) fn folder_name(project: &str) -> Option<String> {
    let folder = folder(Path::new(""), project);
    folder
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
}

/// The folders set on agents for their own notes, each by its path below the notebook.
#[derive(Debug, Default)]
pub(crate) struct SetFolders(BTreeSet<PathBuf>);

impl FromIterator<PathBuf> for SetFolders {
    fn from_iter<I: IntoIterator<Item = PathBuf>>(paths: I) -> Self {
        Self(paths.into_iter().collect())
    }
}

impl SetFolders {
    /// Whether one of them is within `dir`, and not that folder itself.
    fn are_in(&self, dir: &Path) -> bool {
        // Paths are in order part by part, so those within a folder come right after it.
        let after = (Bound::Excluded(dir), Bound::Unbounded);
        let next = self.0.range::<Path, _>(after).next();
        next.is_some_and(|next| next.starts_with(dir))
    }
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

/// The names in `path`, unless one isn't text.
fn parts(path: &Path) -> Option<Vec<&str>> {
    path.iter().map(|part| part.to_str()).collect()
}

/// The task whose folder would be called `name`, if a task's can be.
fn task_of(name: &str) -> Option<Named<kind::Task>> {
    Named::parse(name).filter(|task| task.to_string() == name)
}

/// The task in whose folder `path` lies, a path below the notebook, and its path in there: empty for
/// that folder itself.
pub(crate) fn in_task(path: &Path) -> Option<(Named<kind::Task>, PathBuf)> {
    match parts(path)?.as_slice() {
        ["projects", _, "tasks", task, rest @ ..] | ["tasks", task, rest @ ..] => {
            Some((task_of(task)?, rest.iter().collect()))
        }
        _ => None,
    }
}

/// The name of the project's folder that `dir`, a path below the notebook, is in or is, if it is one's,
/// and its path from there, or from the folder of the tasks in no project.
pub(crate) fn below_project(dir: &Path) -> (Option<String>, PathBuf) {
    let parts: Vec<_> = dir.iter().map(|part| part.to_string_lossy()).collect();
    let names: Vec<&str> = parts.iter().map(AsRef::as_ref).collect();
    match names.as_slice() {
        ["projects", project, below @ ..] => (Some((*project).to_owned()), below.iter().collect()),
        ["tasks", below @ ..] | below => (None, below.iter().collect()),
    }
}

/// Whether everything in `dir`, a path below the notebook, belongs together, as a task's files do or
/// an agent's own, which its preset names or is in `set`. A folder that holds such folders isn't one,
/// nor is a project's.
pub(crate) fn whole(now: &Snapshot, set: &SetFolders, dir: &Path) -> bool {
    let Some(parts) = parts(dir) else {
        return true;
    };
    match parts.as_slice() {
        [] | ["projects" | "tasks"] | ["projects", _] | ["projects", _, "tasks"] => false,
        ["projects", _, "tasks", task, ..] | ["tasks", task, ..] if task_of(task).is_some() => true,
        ["projects", _, below @ ..] | ["tasks", below @ ..] => {
            !now.leads_to_notes(below) && !set.are_in(dir)
        }
        _ => true,
    }
}

/// The folders that tools fill with files nobody wrote, by their names. Those that start with a dot,
/// as `.venv`, are hidden already. One that holds what was built, as `dist`, isn't one: a page made
/// for the human may be in it.
const FILLED: [&str; 4] = ["__pycache__", "node_modules", "target", "venv"];

/// Whether `dir`, a path below the notebook, is called as a folder that a tool fills.
pub(crate) fn called_filled(dir: &Path) -> bool {
    let name = dir.file_name().and_then(|name| name.to_str());
    name.is_some_and(|name| FILLED.contains(&name))
}

/// Whether `dir`, a path below the notebook, is a folder that a tool fills. A project's or a task's
/// never is, whatever it is called, nor an agent's own beside those of others.
fn filled(now: &Snapshot, dir: &Path) -> bool {
    if !called_filled(dir) {
        return false;
    }
    let above = dir.parent().unwrap_or(dir);
    // The folders in any other are called after what they are of. None that is set on an agent is
    // called so.
    whole(now, &SetFolders::default(), above)
        || matches!(parts(above).as_deref(), Some([] | ["projects", _]))
}

/// Whether the file at `file`, a path below the notebook, is one a tool put there.
pub(crate) fn is_filled_in(now: &Snapshot, file: &Path) -> bool {
    file.ancestors().skip(1).any(|dir| filled(now, dir))
}

/// Which folders are left out of the notebook, by the presets in the folder `config`.
pub(crate) fn skips(config: &Path) -> Skips {
    let config = crate::config::at(config);
    // Asked of every folder there is, and the presets are read from the disk: by its name first.
    Skips::new(move |dir| called_filled(dir) && filled(&config.current(), dir))
}

/// The folder whose files `file`, a path below the notebook, is shown among: the highest it lies in
/// that is [`whole`], or else the one it lies directly in.
pub(crate) fn folder_of<'a>(now: &Snapshot, set: &SetFolders, file: &'a Path) -> &'a Path {
    let above = || file.ancestors().skip(1);
    above()
        .filter(|dir| whole(now, set, dir))
        .last()
        .or_else(|| above().next())
        .unwrap_or(file)
}

#[cfg(test)]
mod tests {
    use bazhen_daemon::testing::TempDir;
    use bazhen_work_config::Config;

    use super::*;

    fn with_preset(dir: &TempDir, notes: &str) -> std::sync::Arc<Snapshot> {
        let presets = dir.path().join("presets");
        std::fs::create_dir_all(&presets).unwrap();
        let text = format!("---\ntitle: Tester\nnotesFolder: \"{notes}\"\n---\nGo.\n");
        std::fs::write(presets.join("tester.md"), text).unwrap();
        Config::new(Some(dir.path().to_owned())).current()
    }

    #[test]
    fn a_file_is_shown_with_its_task_s_or_its_agent_s_or_else_its_first_folder_s() {
        let dir = TempDir::try_new("folder-of").unwrap();
        let now = with_preset(&dir, "tests/by-{{name}}");
        let long = "projects/p/tasks/task_01900000000070008000000000000000";
        for (file, folder) in [
            ("projects/p/tasks/LK-214/plan.md", "projects/p/tasks/LK-214"),
            (
                "projects/p/tasks/LK-214/a/b/c.md",
                "projects/p/tasks/LK-214",
            ),
            (&format!("{long}/a/b.md"), long),
            ("projects/p/tasks/draft/a/b.md", "projects/p/tasks/draft"),
            ("projects/p/tasks/loose.md", "projects/p/tasks"),
            ("tasks/T-3/a/b.md", "tasks/T-3"),
            ("tasks/loose.md", "tasks"),
            ("projects/p/leads/ada/a/b.md", "projects/p/leads/ada"),
            ("projects/p/leads/loose.md", "projects/p/leads"),
            ("tasks/leads/ada/a/b.md", "tasks/leads/ada"),
            ("projects/p/tests/by-ada/a/b.md", "projects/p/tests/by-ada"),
            ("projects/p/research/a/b.md", "projects/p/research"),
            ("projects/p/playbook.md", "projects/p"),
            ("projects/loose.md", "projects"),
            ("mine/a/b.md", "mine"),
            ("loose.md", ""),
        ] {
            assert_eq!(
                folder_of(&now, &SetFolders::default(), Path::new(file)),
                Path::new(folder),
                "{file}"
            );
        }
    }

    #[test]
    fn a_folder_a_tool_fills_is_told_by_its_name_but_a_project_s_a_task_s_or_an_agent_s_never() {
        let dir = TempDir::try_new("folder-filled").unwrap();
        let now = with_preset(&dir, "leads/{{name}}");
        for (dir, is_filled) in [
            ("projects/p/tasks/LK-214/node_modules", true),
            ("projects/p/tasks/LK-214/app/target", true),
            ("projects/p/tasks/LK-214/make/__pycache__", true),
            ("projects/p/node_modules", true),
            ("projects/p/research/venv", true),
            ("projects/p/leads/target/target", true),
            ("tasks/T-3/venv", true),
            ("node_modules", true),
            ("mine/target", true),
            ("projects/target", false),
            ("projects/p/tasks/target", false),
            ("tasks/target", false),
            ("projects/p/leads/target", false),
            ("tasks/leads/venv", false),
            ("projects/p/tasks/LK-214/dist", false),
            ("projects/p/tasks/LK-214/Target", false),
            ("projects/p/tasks/LK-214/targets", false),
            ("projects/p/tasks/LK-214/node_modules/react", false),
            ("", false),
        ] {
            assert_eq!(filled(&now, Path::new(dir)), is_filled, "{dir}");
        }
    }

    #[test]
    fn a_folder_no_preset_names_any_more_is_shown_with_the_rest_of_the_one_above_it() {
        let dir = TempDir::try_new("folder-gone").unwrap();
        let file = Path::new("projects/p/tests/ada/plan.md");
        let folders = ["tests/{{name}}", "checks/{{name}}"]
            .map(|notes| folder_of(&with_preset(&dir, notes), &SetFolders::default(), file));
        assert_eq!(
            folders,
            ["projects/p/tests/ada", "projects/p/tests"].map(Path::new)
        );
    }

    #[test]
    fn a_task_s_folder_is_whole_even_where_a_preset_names_folders_as_any_task_s_could_be() {
        let dir = TempDir::try_new("folder-named").unwrap();
        let now = with_preset(&dir, "{{name}}/notes");
        let whole = [
            "tasks/T-3",
            "projects/p/tasks/T-3",
            "tasks/ada",
            "projects/p/ada",
        ]
        .map(|dir| whole(&now, &SetFolders::default(), Path::new(dir)));
        assert_eq!(whole, [true, true, false, false]);
    }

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
