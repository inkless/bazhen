//! Every folder of the notebook, in one list.

use super::folders::{notebook, write};
use super::routes::{router, send};
use super::*;

/// What `GET /v1/notebook` answers the human.
fn all(f: &Fixture) -> Value {
    let (status, listed) = send(f, &router(f, true), "GET", "/v1/notebook", None);
    assert_eq!(status, 200, "{listed}");
    listed
}

/// Each folder's path, project, path below that, task's title and files' paths, by its path.
fn rows(listed: &Value) -> Vec<Value> {
    let folders = listed["folders"].as_array().unwrap();
    let mut rows: Vec<Value> = folders
        .iter()
        .map(|folder| {
            let files = folder["files"].as_array().unwrap();
            let files: Vec<&Value> = files.iter().map(|file| &file["path"]).collect();
            json!([
                folder["path"],
                folder["project"],
                folder["below"],
                folder["task"]["title"],
                files
            ])
        })
        .collect();
    rows.sort_by_key(ToString::to_string);
    rows
}

#[test]
fn lists_every_folder_of_the_notebook_with_the_task_or_project_it_is_of() {
    let f = fixture();
    assert_eq!(all(&f), json!({ "folders": [], "more": false }));
    let task = made(&f, "c1", "b");
    let title = f.detail(&task).title.clone();
    f.preset_file(
        "scribe",
        "---\ntitle: Scribe\nnotesFolder: notes/{{name}}\n---\nWrite it.\n",
    );
    for (folder, file) in [
        ("projects/repo/tasks/T-1", "a.png"),
        ("projects/repo/tasks/T-1", "plan.md"),
        ("projects/repo/tasks/T-99", "plan.md"),
        ("projects/repo/notes/ada", "about.html"),
        ("projects/repo", "playbook.md"),
        ("projects/repo/research/deep", "b.html"),
        ("projects/gone/tasks/T-98", "plan.md"),
        ("tasks/notes/bob", "plan.md"),
        ("", "stray.md"),
    ] {
        write(&f, folder, file);
    }
    std::fs::create_dir_all(notebook(&f).join("projects/repo/tasks/T-3")).unwrap();
    let listed = all(&f);
    assert_eq!(
        rows(&listed),
        [
            json!(["", null, "", null, ["stray.md"]]),
            json!([
                "projects/gone/tasks/T-98",
                "gone",
                "tasks/T-98",
                null,
                ["plan.md"]
            ]),
            json!(["projects/repo", "repo", "", null, ["playbook.md"]]),
            json!([
                "projects/repo/notes/ada",
                "repo",
                "notes/ada",
                null,
                ["about.html"]
            ]),
            json!([
                "projects/repo/research",
                "repo",
                "research",
                null,
                ["deep/b.html"]
            ]),
            json!([
                "projects/repo/tasks/T-1",
                "repo",
                "tasks/T-1",
                title,
                ["plan.md", "a.png"]
            ]),
            json!([
                "projects/repo/tasks/T-99",
                "repo",
                "tasks/T-99",
                null,
                ["plan.md"]
            ]),
            json!(["tasks/notes/bob", null, "notes/bob", null, ["plan.md"]]),
        ]
    );
    assert_eq!(listed["more"], json!(false));
}

#[test]
fn lists_the_whole_notebook_to_the_human_alone() {
    assert!(!AGENT_OPEN.iter().any(|(_, path)| *path == "/notebook"));
}
