//! The folder each task has in the notebook, made as an agent is given the task.

use std::os::unix::fs::symlink;
use std::path::PathBuf;

use super::routes::{router, send, started};
use super::start::start_as;
use super::*;

/// The test daemon's notebook, by its real path.
pub(super) fn notebook(f: &Fixture) -> PathBuf {
    let home = f.config().parent().unwrap().canonicalize().unwrap();
    home.join("notebook")
}

/// The line of the newest mail that names the task's folder.
fn named_last(f: &Fixture) -> Option<String> {
    let bodies = bodies(f);
    let line = |line: &&str| line.starts_with("The task's folder");
    bodies.last()?.lines().find(line).map(str::to_owned)
}

#[test]
fn makes_the_task_s_folder_in_its_project_s_and_names_it_in_the_brief_and_the_task() {
    let f = fixture();
    let before = made(&f, "c1", "b");
    assert_eq!(f.detail(&before).folder, None);
    let mut given = Vec::new();
    for agent in [f.to.clone(), f.launched_alone("alone")] {
        let task = made(&f, agent.as_str(), "b");
        assert_eq!(
            assign_as(&f, None, &task, agent.as_str(), agent.as_str(), "worker").0,
            200
        );
        given.push((f.detail(&task).folder.unwrap(), named_last(&f)));
    }
    let folders = ["projects/repo/tasks/T-2", "tasks/T-3"].map(|below| notebook(&f).join(below));
    assert!(folders.iter().all(|folder| folder.is_dir()));
    assert_eq!(
        given,
        folders.map(|folder| {
            let folder = folder.display().to_string();
            let line = format!("The task's folder, for its plan, notes and handoff.md: {folder}");
            (folder, Some(line))
        })
    );
}

#[test]
fn gives_the_next_agent_on_a_task_the_folder_with_what_the_last_one_left_there() {
    let f = fixture();
    let task = made(&f, "c1", "b");
    assert_eq!(
        assign_as(&f, None, &task, "a1", f.to.as_str(), "worker").0,
        200
    );
    let first = named_last(&f).unwrap();
    let folder = first.rsplit(": ").next().unwrap().to_owned();
    let plan = PathBuf::from(&folder).join("plan.md");
    std::fs::write(&plan, "The plan").unwrap();
    f.try_close(&f.to).unwrap();
    assert_eq!(
        assign_as(&f, None, &task, "a2", f.peer.as_str(), "worker").0,
        200
    );
    assert_eq!(
        (named_last(&f), f.detail(&task).folder),
        (Some(first), Some(folder))
    );
    assert_eq!(std::fs::read_to_string(plan).unwrap(), "The plan");
}

#[test]
fn shows_a_task_no_folder_once_a_link_is_in_its_place() {
    let f = fixture();
    let task = made(&f, "c1", "b");
    assert_eq!(
        assign_as(&f, None, &task, "a1", f.to.as_str(), "worker").0,
        200
    );
    let folder = PathBuf::from(f.detail(&task).folder.unwrap());
    let beyond = notebook(&f).join("beyond");
    std::fs::rename(&folder, &beyond).unwrap();
    symlink(&beyond, &folder).unwrap();
    assert!(folder.is_dir());
    assert_eq!(f.detail(&task).folder, None);
}

#[test]
fn gives_no_task_whose_folder_can_t_be_made_and_makes_none_where_a_link_leads() {
    let f = fixture();
    let beyond = f.config().parent().unwrap().join("beyond");
    std::fs::create_dir_all(&beyond).unwrap();
    let project = notebook(&f).join("projects/repo");
    std::fs::create_dir_all(&project).unwrap();
    symlink(&beyond, project.join("tasks")).unwrap();
    let task = made(&f, "c1", "b");
    let before = (started(&f), bodies(&f).len());
    let answer = start_as(
        &f,
        None,
        &task,
        "s",
        &json!({ "cwd": "~/repo", "preset": "worker" }),
    );
    assert_eq!(
        refused(&answer),
        (
            409,
            format!(
                "task T-1's folder can't be made: a part of {} is a link or a file",
                project.join("tasks/T-1").display()
            )
        )
    );
    assert_eq!((started(&f), bodies(&f).len()), before);
    assert_eq!(f.detail(&task).folder, None);
    assert_eq!(std::fs::read_dir(&beyond).unwrap().count(), 0);
}

#[test]
fn lists_a_task_s_files_to_the_human_alone_the_plan_first_and_none_before_it_has_a_folder() {
    let f = fixture();
    let task = made(&f, "c1", "b");
    let http = router(&f, true);
    let list = |id: &str| send(&f, &http, "GET", &format!("/v1/tasks/{id}/files"), None);
    assert_eq!(list(&task), (200, json!({ "files": [], "more": false })));
    assert_eq!(
        assign_as(&f, None, &task, "a1", f.to.as_str(), "worker").0,
        200
    );
    let folder = PathBuf::from(f.detail(&task).folder.unwrap());
    for name in ["a b.md", "handoff.md", "notes.md", "plan.md"] {
        std::fs::write(folder.join(name), "x").unwrap();
    }
    let (status, listed) = list("t-1");
    let files = listed["files"].as_array().unwrap();
    let column = |key: &str| -> Vec<&str> {
        files
            .iter()
            .map(|file| file[key].as_str().unwrap())
            .collect()
    };
    assert_eq!(
        (status, column("path"), column("address")[3]),
        (
            200,
            vec!["plan.md", "notes.md", "handoff.md", "a b.md"],
            "projects/repo/tasks/T-1/a%20b.md"
        )
    );
    assert_eq!(list("T-9").0, 404);
    assert!(!AGENT_OPEN.iter().any(|(_, path)| path.ends_with("/files")));
}
