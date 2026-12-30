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

/// The paths `GET /v1/tasks/:id/files` lists to the human for `task`.
fn files_of(f: &Fixture, task: &str) -> Vec<String> {
    let path = format!("/v1/tasks/{task}/files");
    let (status, listed) = send(f, &router(f, true), "GET", &path, None);
    assert_eq!(status, 200, "{listed}");
    let files = listed["files"].as_array().unwrap();
    let path = |file: &Value| file["path"].as_str().unwrap().to_owned();
    files.iter().map(path).collect()
}

/// Gives `task` to `agent` as a worker, and answers the folder the agent is told.
fn give(f: &Fixture, task: &str, agent: &AgentId) -> PathBuf {
    let key = format!("{task}-{agent}");
    let given = assign_as(f, None, task, &key, agent.as_str(), "worker");
    assert_eq!(given.0, 200, "{}", given.1);
    PathBuf::from(named_last(f).unwrap().rsplit(": ").next().unwrap())
}

/// A task in no project, T-1, and its subtask, T-2, each with a `plan.md` that names it, and the agent
/// in no project that wrote both and is still on them.
fn written_in_no_project(f: &Fixture) -> ([String; 2], AgentId) {
    let alone = f.launched_alone("alone");
    let task = made(f, "c1", "b");
    let sub = create_as(f, None, &under("c2", &task)).1["taskId"].take();
    let tasks = [task, sub.as_str().unwrap().to_owned()];
    for (task, name) in tasks.iter().zip(["T-1", "T-2"]) {
        std::fs::write(give(f, task, &alone).join("plan.md"), name).unwrap();
    }
    (tasks, alone)
}

/// What the `plan.md` at each of `below` in the notebook says, empty where none is there.
fn plans<const N: usize>(f: &Fixture, below: [&str; N]) -> [String; N] {
    below.map(|below| {
        let plan = notebook(f).join(below).join("plan.md");
        std::fs::read_to_string(plan).unwrap_or_default()
    })
}

#[test]
fn keeps_what_was_written_for_a_task_in_no_project_once_an_agent_of_one_takes_it() {
    let f = fixture();
    let ([task, sub], alone) = written_in_no_project(&f);
    let before = [&task, &sub].map(|task| files_of(&f, task));
    close(&f, &alone);
    let told = give(&f, &task, &f.to);
    assert_eq!(f.detail(&sub).project.as_deref(), Some("repo"));
    assert_eq!(
        (
            before,
            [&task, &sub].map(|task| files_of(&f, task)),
            std::fs::read_to_string(told.join("plan.md")).ok(),
        ),
        (
            [["plan.md"]; 2].map(|files| files.map(str::to_owned).to_vec()),
            [["plan.md"]; 2].map(|files| files.map(str::to_owned).to_vec()),
            Some("T-1".to_owned()),
        )
    );
}

#[test]
fn moves_a_task_s_folder_to_its_project_s_as_an_agent_of_it_takes_the_task_each_subtask_s_later() {
    let f = fixture();
    let ([task, sub], alone) = written_in_no_project(&f);
    close(&f, &alone);
    let folders = ["tasks/T-1", "projects/repo/tasks/T-1", "tasks/T-2"];
    let moved = "projects/repo/tasks/T-2";
    let shown = |task: &str| f.detail(task).folder.map(PathBuf::from);
    assert_eq!(give(&f, &task, &f.to), notebook(&f).join(folders[1]));
    assert_eq!(plans(&f, folders), ["", "T-1", "T-2"]);
    assert_eq!(
        [shown(&task), shown(&sub)],
        [folders[1], folders[2]].map(|below| Some(notebook(&f).join(below)))
    );
    assert_eq!(give(&f, &sub, &f.peer), notebook(&f).join(moved));
    assert_eq!(plans(&f, [folders[2], moved]), ["", "T-2"]);
    assert_eq!(shown(&sub), Some(notebook(&f).join(moved)));
}

#[test]
fn leaves_a_task_s_folder_where_it_is_and_tells_that_one_while_another_agent_is_on_the_task() {
    let f = fixture();
    let ([task, _], _) = written_in_no_project(&f);
    let folders = ["tasks/T-1", "projects/repo/tasks/T-1"];
    assert_eq!(give(&f, &task, &f.to), notebook(&f).join(folders[0]));
    assert_eq!(f.detail(&task).project.as_deref(), Some("repo"));
    assert_eq!(plans(&f, folders), ["T-1", ""]);
}

#[test]
fn leaves_a_task_s_folder_where_it_is_when_the_agent_given_it_is_outside_its_project() {
    let f = fixture();
    let ([task, sub], alone) = written_in_no_project(&f);
    close(&f, &alone);
    give(&f, &task, &f.to);
    let folders = ["tasks/T-2", "projects/repo/tasks/T-2"];
    let other = f.launched_alone("other");
    assert_eq!(give(&f, &sub, &other), notebook(&f).join(folders[0]));
    assert_eq!(f.detail(&sub).project.as_deref(), Some("repo"));
    assert_eq!(plans(&f, folders), ["T-2", ""]);
}

#[test]
fn replaces_nothing_in_the_way_of_a_task_s_folder_and_tells_the_agent_the_one_it_has() {
    for link in [false, true] {
        let f = fixture();
        let ([task, _], alone) = written_in_no_project(&f);
        close(&f, &alone);
        let beyond = f.config().parent().unwrap().join("beyond");
        std::fs::create_dir_all(&beyond).unwrap();
        let place = notebook(&f).join("projects/repo/tasks/T-1");
        std::fs::create_dir_all(place.parent().unwrap()).unwrap();
        if link {
            symlink(&beyond, &place).unwrap();
        } else {
            std::fs::write(&place, "theirs").unwrap();
        }
        assert_eq!(give(&f, &task, &f.to), notebook(&f).join("tasks/T-1"));
        assert_eq!(plans(&f, ["tasks/T-1"]), ["T-1"]);
        assert_eq!(files_of(&f, &task), ["plan.md"]);
        assert_eq!(
            (
                std::fs::read_link(&place).ok(),
                std::fs::read_to_string(&place).ok(),
                std::fs::read_dir(&beyond).unwrap().count(),
            ),
            if link {
                (Some(beyond), None, 0)
            } else {
                (None, Some("theirs".to_owned()), 0)
            }
        );
    }
}

#[test]
fn moves_no_link_left_in_the_place_of_a_task_s_folder_and_makes_the_project_s_own() {
    let f = fixture();
    let ([task, _], alone) = written_in_no_project(&f);
    close(&f, &alone);
    let (folder, beyond) = (notebook(&f).join("tasks/T-1"), notebook(&f).join("beyond"));
    std::fs::rename(&folder, &beyond).unwrap();
    symlink(&beyond, &folder).unwrap();
    let told = give(&f, &task, &f.to);
    assert_eq!(told, notebook(&f).join("projects/repo/tasks/T-1"));
    assert_eq!(std::fs::read_link(&folder).ok(), Some(beyond));
    assert_eq!(std::fs::read_dir(&told).unwrap().count(), 0);
    assert_eq!(plans(&f, ["beyond"]), ["T-1"]);
}

#[test]
fn moves_a_task_s_folder_back_when_the_agent_can_t_be_given_the_task() {
    let f = fixture();
    let ([task, _], alone) = written_in_no_project(&f);
    close(&f, &alone);
    close(&f, &f.peer);
    let before = granted(&f);
    let answer = assign_as(&f, None, &task, "a", f.peer.as_str(), "worker");
    assert_ne!(answer.0, 200, "{}", answer.1);
    assert_eq!((granted(&f), f.detail(&task).project), (before, None));
    let folders = ["tasks/T-1", "projects/repo/tasks/T-1"];
    assert_eq!(plans(&f, folders), ["T-1", ""]);
    assert_eq!(files_of(&f, &task), ["plan.md"]);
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

/// A preset whose agents each keep notes in a folder of their own.
pub(super) const SCRIBE: &str = "---\ntitle: Scribe\nnotesFolder: notes/{{name}}\n---\nWrite it.\n";

/// Names `agent` `name`, as the human renames one.
fn rename(f: &Fixture, agent: &str, name: &str) {
    let body = json!({ "idempotencyKey": format!("n-{name}"), "name": name });
    let path = format!("/v1/agents/{agent}/rename");
    let answer = send(f, &router(f, true), "POST", &path, Some(&body));
    assert_eq!(answer.0, 200, "{}", answer.1);
}

/// An agent the human launched as `name` from `preset`, in `project` or in none.
pub(super) fn launched_as(f: &Fixture, name: &str, preset: &str, project: Option<&str>) -> String {
    let body = json!({
        "idempotencyKey": format!("l-{name}"), "harness": "claude-code", "cwd": "~/repo",
        "name": name, "project": project.map_or(json!({ "none": true }), |name| json!(name)),
    });
    let path = format!("/v1/presets/{preset}/agents");
    let (status, launched) = send(f, &router(f, true), "POST", &path, Some(&body));
    assert_eq!(status, 200, "{launched}");
    launched["agentId"].as_str().unwrap().to_owned()
}

/// What `agent` was told at its launch, as it is kept.
fn told(f: &Fixture, agent: &str) -> String {
    let agent = agent.to_owned();
    sql(f, move |db| {
        let kept = "SELECT text FROM agent_prompts WHERE agent_id = ?";
        db.query_row(kept, [agent], |row| row.get(0))
    })
}

/// The paths and addresses `GET /v1/agents/:id/files` lists to the human for `agent`.
fn own(f: &Fixture, agent: &str) -> Vec<(String, String)> {
    let path = format!("/v1/agents/{agent}/files");
    let (status, listed) = send(f, &router(f, true), "GET", &path, None);
    assert_eq!((status, &listed["more"]), (200, &json!(false)), "{listed}");
    let files = listed["files"].as_array().unwrap();
    let text = |value: &Value| value.as_str().unwrap().to_owned();
    let row = |file: &Value| (text(&file["path"]), text(&file["address"]));
    files.iter().map(row).collect()
}

/// Writes `file` in the folder at `below` in the notebook, making that.
pub(super) fn write(f: &Fixture, below: &str, file: &str) {
    let folder = notebook(f).join(below);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join(file), "x").unwrap();
}

/// A file of an agent's own as it is listed: its path, and its address below `folder`.
fn listed(folder: &str, file: &str) -> (String, String) {
    (file.to_owned(), format!("{folder}/{file}"))
}

#[test]
fn lists_the_very_folder_an_agent_was_told_is_its_own_the_plan_first() {
    let f = fixture();
    f.preset_file("scribe", SCRIBE);
    let agents = [("ada", Some("repo")), ("bob", None)]
        .map(|(name, project)| launched_as(&f, name, "scribe", project));
    let before = agents.each_ref().map(|agent| own(&f, agent));
    let folders = ["projects/repo/notes/ada", "tasks/notes/bob"];
    for (agent, folder) in agents.iter().zip(folders) {
        let line = format!("Your own folder: {}", notebook(&f).join(folder).display());
        assert_eq!(told(&f, agent).lines().last(), Some(line.as_str()));
        write(&f, folder, "about-me.html");
        write(&f, folder, "plan.md");
    }
    let files = |folder| ["plan.md", "about-me.html"].map(|file| listed(folder, file));
    assert_eq!(before, [Vec::new(), Vec::new()]);
    assert_eq!(
        agents.each_ref().map(|agent| own(&f, agent)),
        folders.map(|folder| files(folder).to_vec())
    );
}

#[test]
fn lists_the_folder_an_agent_was_told_once_it_is_renamed_and_its_project_forgotten() {
    let f = fixture();
    f.preset_file("scribe", SCRIBE);
    let agent = launched_as(&f, "ada", "scribe", Some("repo"));
    for name in ["ada", "eve"] {
        write(&f, &format!("projects/repo/notes/{name}"), name);
    }
    rename(&f, &agent, "eve");
    sql(&f, |db| db.execute("DELETE FROM projects", ()));
    assert_eq!(own(&f, &agent), [listed("projects/repo/notes/ada", "ada")]);
}

#[test]
fn lists_the_folder_of_a_lead_launched_before_its_preset_named_one() {
    let f = fixture();
    let agent = launched_as(&f, "ada", "lead", Some("repo"));
    let kept = agent.clone();
    let prose = "Your folder is then leads/<your name>/ in your project's folder: make it.";
    sql(&f, move |db| {
        let update = "UPDATE agent_prompts SET text = ?1 WHERE agent_id = ?2";
        db.execute(update, (prose, kept))
    });
    write(&f, "projects/repo/leads/ada", "about-me.html");
    assert_eq!(
        own(&f, &agent),
        [listed("projects/repo/leads/ada", "about-me.html")]
    );
}

#[test]
fn lists_the_folder_a_preset_names_now_and_nothing_where_it_names_none() {
    let f = fixture();
    f.preset_file("scribe", "---\ntitle: Scribe\n---\nWrite it.\n");
    let agent = launched_as(&f, "ada", "scribe", Some("repo"));
    write(&f, "projects/repo", "playbook.md");
    write(&f, "projects/repo/notes/ada", "plan.md");
    let without = own(&f, &agent);
    f.preset_file("scribe", SCRIBE);
    assert_eq!(
        (without, own(&f, &agent)),
        (
            Vec::new(),
            vec![listed("projects/repo/notes/ada", "plan.md")]
        )
    );
}

#[test]
fn lists_nothing_an_agent_s_own_folder_links_to_and_none_where_a_link_is_in_its_place() {
    let f = fixture();
    f.preset_file("scribe", SCRIBE);
    let beyond = f.config().parent().unwrap().join("beyond");
    std::fs::create_dir_all(&beyond).unwrap();
    std::fs::write(beyond.join("secret.txt"), "SECRET").unwrap();
    let [ada, eve] = ["ada", "eve"].map(|name| launched_as(&f, name, "scribe", Some("repo")));
    write(&f, "projects/repo/notes/ada", "plan.md");
    let notes = notebook(&f).join("projects/repo/notes");
    symlink(&beyond, notes.join("ada/out")).unwrap();
    symlink(beyond.join("secret.txt"), notes.join("ada/out.txt")).unwrap();
    symlink(&beyond, notes.join("eve")).unwrap();
    assert_eq!(
        [own(&f, &ada), own(&f, &eve)],
        [
            vec![listed("projects/repo/notes/ada", "plan.md")],
            Vec::new()
        ]
    );
}

#[test]
fn says_there_is_no_such_agent_where_its_own_files_are_asked_for() {
    let f = fixture();
    let path = "/v1/agents/agent_01900000000070008000000000000009/files";
    let answer = send(&f, &router(&f, true), "GET", path, None);
    assert_eq!(
        refused(&answer),
        (
            404,
            "no agent agent_01900000000070008000000000000009".to_owned()
        )
    );
}
