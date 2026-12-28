//! `GET /v1/notebook/<path>`: a file of the notebook, with the files shown beside it.

use std::os::unix::fs::symlink;

use super::folders::notebook;
use super::routes::{router, send};
use super::starts_in::forget;
use super::*;

fn write(f: &Fixture, path: &str) {
    let file = notebook(f).join(path);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, "x").unwrap();
}

fn read(f: &Fixture, path: &str) -> (u16, Value) {
    send(
        f,
        &router(f, true),
        "GET",
        &format!("/v1/notebook/{path}"),
        None,
    )
}

/// The folder `path` is answered with, its files by their paths alone.
fn folder(f: &Fixture, path: &str) -> Value {
    let (status, mut answer) = read(f, path);
    assert_eq!(status, 200, "{path}: {answer}");
    let files = answer["folder"]["files"].as_array().unwrap();
    let names: Vec<_> = files.iter().map(|file| file["path"].clone()).collect();
    answer["folder"]["files"] = json!(names);
    answer["folder"].take()
}

/// A task given to an agent in the project `repo`, and so in that project.
fn given(f: &Fixture) -> String {
    let task = made(f, "c1", "b");
    assert_eq!(
        assign_as(f, None, &task, "a1", f.to.as_str(), "worker").0,
        200
    );
    task
}

#[test]
fn answers_a_task_s_file_with_the_task_and_all_its_files_as_its_own_list_has_them() {
    let f = fixture();
    let task = given(&f);
    for name in ["a b.md", "sub/deep/c.md", "handoff.md", "plan.md"] {
        write(&f, &format!("projects/repo/tasks/T-1/{name}"));
    }
    let (status, answer) = read(&f, "projects/repo/tasks/T-1/a%20b.md");
    let own = send(&f, &router(&f, true), "GET", "/v1/tasks/T-1/files", None).1;
    assert_eq!(own["files"].as_array().unwrap().len(), 4);
    assert_eq!(
        (status, answer),
        (
            200,
            json!({
                "address": "projects/repo/tasks/T-1/a%20b.md",
                "folder": {
                    "path": "projects/repo/tasks/T-1",
                    "project": "repo",
                    "below": "tasks/T-1",
                    "task": { "id": task, "shortId": "T-1", "title": "Fix the build" },
                    "files": own["files"],
                    "more": false,
                },
            })
        )
    );
}

#[test]
fn names_a_folder_s_project_as_it_is_written_and_by_its_folder_once_it_is_forgotten() {
    let f = fixture();
    with_project(&f, "Ann's blog", "/nowhere");
    f.try_keep("**/standing-decisions.md", "old-decisions/{date}.md")
        .unwrap();
    let own = "projects/Ann-s-blog-20a2e3ab";
    for name in [
        "playbook.md",
        "old-decisions/2026-12-25.md",
        "research/a/b.md",
    ] {
        write(&f, &format!("{own}/{name}"));
    }
    let at = |below: &str, project: Value, files: Value| {
        let path = if below.is_empty() {
            own.to_owned()
        } else {
            format!("{own}/{below}")
        };
        json!({
            "path": path, "project": project, "below": below, "task": null, "files": files,
            "more": false,
        })
    };
    let kept = json!(["playbook.md", "old-decisions/2026-12-25.md"]);
    let named = [
        folder(&f, &format!("{own}/playbook.md")),
        folder(&f, &format!("{own}/old-decisions/2026-12-25.md")),
        folder(&f, &format!("{own}/research/a/b.md")),
    ];
    assert_eq!(
        named,
        [
            at("", json!("Ann's blog"), kept.clone()),
            at("", json!("Ann's blog"), kept.clone()),
            at("research", json!("Ann's blog"), json!(["a/b.md"])),
        ]
    );
    forget(&f, "Ann's blog");
    assert_eq!(
        folder(&f, &format!("{own}/playbook.md")),
        at("", json!("Ann-s-blog-20a2e3ab"), kept)
    );
}

#[test]
fn finds_a_file_in_its_task_s_folder_of_now_unless_one_is_still_at_its_path() {
    let f = fixture();
    given(&f);
    for name in ["tasks/T-1/stays.md", "projects/repo/tasks/T-1/stays.md"] {
        write(&f, name);
    }
    write(&f, "projects/repo/tasks/T-1/sub/a b.md");
    let address = |path: &str| read(&f, path).1["address"].take();
    assert_eq!(
        [
            "tasks/T-1/stays.md",
            "tasks/T-1/sub/a%20b.md",
            "projects/before/tasks/T-1/sub/a%20b.md",
        ]
        .map(address),
        [
            "tasks/T-1/stays.md",
            "projects/repo/tasks/T-1/sub/a%20b.md",
            "projects/repo/tasks/T-1/sub/a%20b.md",
        ]
    );
    assert_eq!(read(&f, "tasks/T-1/gone.md").0, 404);
}

#[test]
fn finds_a_file_whose_task_got_a_project_in_the_folder_it_had_before_until_that_is_moved() {
    let f = fixture();
    let task = given(&f);
    let folder = notebook(&f).join("projects/repo/tasks/T-1");
    std::fs::remove_dir(folder).unwrap();
    write(&f, "tasks/T-1/sub/plan.md");
    assert_eq!(f.detail(&task).project.as_deref(), Some("repo"));
    assert_eq!(
        [
            "projects/repo/tasks/T-1/sub/plan.md",
            "tasks/T-1/sub/plan.md"
        ]
        .map(|path| read(&f, path).1["address"].take()),
        ["tasks/T-1/sub/plan.md"; 2]
    );
}

#[test]
fn says_no_such_file_alike_of_one_missing_one_outside_a_link_and_a_folder() {
    let f = fixture();
    write(&f, "notes/plan.md");
    let root = notebook(&f);
    let outside = root.parent().unwrap().join("secret.md");
    std::fs::write(&outside, "SECRET").unwrap();
    symlink(&outside, root.join("notes/link.md")).unwrap();
    symlink(root.parent().unwrap(), root.join("notes/up")).unwrap();
    assert!(root.join("notes/up/secret.md").is_file());
    let missing = read(&f, "notes/gone.md");
    assert_eq!(refused(&missing), (404, "no such file".to_owned()));
    for path in [
        "../secret.md",
        "%2e%2e/secret.md",
        "notes/%2e%2e/%2e%2e/secret.md",
        "notes/..%2f..%2fsecret.md",
        "notes/up/secret.md",
        "notes/link.md",
        "notes",
        "notes/",
        "T-9/plan.md",
        "tasks/T-9/plan.md",
        "notes/%zz",
    ] {
        assert_eq!(read(&f, path), missing, "{path}");
    }
    assert_eq!(read(&f, "notes/plan.md").0, 200);
}

#[test]
fn opens_a_file_in_a_folder_a_tool_fills_and_says_there_is_more_in_there() {
    let f = fixture();
    given(&f);
    for name in ["plan.md", "app/node_modules/a/readme.md", "app/view.md"] {
        write(&f, &format!("projects/repo/tasks/T-1/{name}"));
    }
    let at = |name: &str| {
        let folder = folder(&f, &format!("projects/repo/tasks/T-1/{name}"));
        (folder["files"].clone(), folder["more"].clone())
    };
    assert_eq!(
        [at("plan.md"), at("app/node_modules/a/readme.md")],
        [
            (json!(["plan.md", "app/view.md"]), json!(false)),
            (
                json!(["plan.md", "app/view.md", "app/node_modules/a/readme.md"]),
                json!(true)
            ),
        ]
    );
}

#[test]
fn refuses_a_hidden_file_a_link_and_one_outside_in_a_folder_a_tool_fills_as_in_any() {
    let f = fixture();
    for path in ["a.md", ".env", ".bin/a.md"] {
        write(&f, &format!("notes/node_modules/{path}"));
    }
    let root = notebook(&f);
    let outside = root.parent().unwrap();
    std::fs::write(outside.join("secret.md"), "SECRET").unwrap();
    let within = root.join("notes/node_modules");
    symlink(outside.join("secret.md"), within.join("link.md")).unwrap();
    symlink(outside, within.join("up")).unwrap();
    for path in [
        ".env",
        ".bin/a.md",
        "link.md",
        "up/secret.md",
        "../../../secret.md",
        "%2e%2e/%2e%2e/%2e%2e/secret.md",
    ] {
        let answer = read(&f, &format!("notes/node_modules/{path}"));
        assert_eq!(refused(&answer), (404, "no such file".to_owned()), "{path}");
    }
    assert_eq!(read(&f, "notes/node_modules/a.md").0, 200);
}
