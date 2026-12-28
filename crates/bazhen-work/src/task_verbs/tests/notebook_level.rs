//! `GET /v1/notebook-level`: what is directly in one folder of the notebook.

use super::folders::{notebook, write};
use super::routes::{router, send};
use super::*;

fn read(f: &Fixture, query: &str) -> (u16, Value) {
    let path = format!("/v1/notebook-level?{query}");
    send(f, &router(f, true), "GET", &path, None)
}

/// The level at `query`, each row as its name, its kind, and its project's name or its task's title.
fn level(f: &Fixture, query: &str) -> Value {
    let (status, level) = read(f, query);
    assert_eq!(status, 200, "{query}: {level}");
    let rows = level["rows"].as_array().unwrap().iter();
    let rows = rows.map(|row| {
        let of = [&row["project"], &row["task"]["title"]];
        json!([row["name"], row["kind"], of.iter().find(|of| !of.is_null())])
    });
    rows.collect()
}

#[test]
fn goes_through_the_notebook_a_folder_at_a_time_with_the_names_of_projects_and_titles_of_tasks() {
    let f = fixture();
    with_project(&f, "Ann's blog", "/nowhere");
    made(&f, "c1", "b");
    for (folder, file) in [
        ("projects/Ann-s-blog-20a2e3ab", "playbook.md"),
        ("projects/repo/tasks/T-1", "plan.md"),
        ("projects/repo/tasks/T-12", "plan.md"),
        ("projects/repo/tasks/T-1/node_modules/a", "readme.md"),
        ("projects/repo/tasks/T-1/pages/T-1", "a.html"),
        ("", "stray.md"),
    ] {
        write(&f, folder, file);
    }
    assert_eq!(
        level(&f, "at="),
        json!([
            ["projects", "folder", null],
            ["tasks", "folder", null],
            ["stray.md", "file", null]
        ])
    );
    assert_eq!(
        level(&f, "at=projects"),
        json!([
            ["Ann-s-blog-20a2e3ab", "folder", "Ann's blog"],
            ["repo", "folder", "repo"]
        ])
    );
    assert_eq!(
        level(&f, "at=projects/repo/tasks"),
        json!([["T-12", "folder", null], ["T-1", "folder", "Fix the build"]])
    );
    assert_eq!(
        level(&f, "at=projects/repo/tasks/T-1"),
        json!([
            ["node_modules", "leftOut", null],
            ["pages", "folder", null],
            ["plan.md", "file", null]
        ])
    );
    assert_eq!(
        level(&f, "at=projects/repo/tasks/T-1/pages"),
        json!([["T-1", "folder", null]])
    );
}

#[test]
fn says_whose_folder_it_is_where_that_is_a_project_s_or_a_task_s_own() {
    let f = fixture();
    with_project(&f, "Ann's blog", "/nowhere");
    made(&f, "c1", "b");
    write(&f, "projects/Ann-s-blog-20a2e3ab", "playbook.md");
    write(&f, "projects/repo/tasks/T-1/pages", "a.html");
    let of = |at: &str| {
        let (status, level) = read(&f, &format!("at={at}"));
        assert_eq!(status, 200, "{at}: {level}");
        json!([level["project"], level["task"]["title"]])
    };
    assert_eq!(
        [
            "projects/Ann-s-blog-20a2e3ab",
            "projects/repo/tasks/T-1",
            "projects/repo/tasks/T-1/pages",
            "projects/repo/tasks",
            "projects",
            "",
        ]
        .map(of),
        [
            json!(["Ann's blog", null]),
            json!([null, "Fix the build"]),
            json!([null, null]),
            json!([null, null]),
            json!([null, null]),
            json!([null, null]),
        ]
    );
}

#[test]
fn says_how_many_rows_are_left_and_what_asks_for_them_until_none_are() {
    let f = fixture();
    let root = notebook(&f);
    write(&f, "notes/deep", "a.md");
    for i in 1..=201 {
        std::fs::write(root.join(format!("notes/{i} a&b.md")), "abc").unwrap();
    }
    let (_, first) = read(&f, "at=notes");
    let rows = first["rows"].as_array().unwrap();
    let last = json!({
        "name": "199 a&b.md",
        "address": "notes/199%20a%26b.md",
        "kind": "file",
        "file": { "bytes": 3, "modifiedAt": rows[199]["file"]["modifiedAt"] },
        "project": null,
        "task": null,
    });
    assert_eq!(
        (rows.len(), &rows[199], &first["rest"], &first["next"]),
        (200, &last, &json!(2), &json!("199 a&b.md"))
    );
    assert!(rows[199]["file"]["modifiedAt"].is_string());
    let (_, rest) = read(&f, "at=notes&after=199%20a%26b.md");
    let names: Vec<_> = (rest["rows"].as_array().unwrap().iter())
        .map(|row| &row["name"])
        .collect();
    assert_eq!(names, ["200 a&b.md", "201 a&b.md"]);
    assert_eq!(
        (&rest["rest"], &rest["next"], &rest["cut"], &rest["hidden"]),
        (&json!(0), &json!(null), &json!(false), &json!(false))
    );
}

#[test]
fn says_no_such_folder_alike_of_one_missing_one_outside_one_left_out_and_a_file() {
    let f = fixture();
    write(&f, "notes/venv/lib", "a.md");
    write(&f, "notes/.git", "config");
    write(&f, "notes", "plan.md");
    let outside = notebook(&f).parent().unwrap().to_owned();
    std::os::unix::fs::symlink(&outside, notebook(&f).join("notes/up")).unwrap();
    let missing = read(&f, "at=notes/gone");
    assert_eq!(refused(&missing), (404, "no such folder".to_owned()));
    let absolute = format!("at={}", outside.display());
    for query in [
        "at=notes/venv",
        "at=notes/venv/lib",
        "at=notes/.git",
        "at=notes/plan.md",
        "at=notes/up",
        "at=notes/..",
        "at=..",
        "at=%2e%2e",
        "at=%ff",
        "at=/",
        absolute.as_str(),
    ] {
        assert_eq!(read(&f, query), missing, "{query}");
    }
    for query in ["", "at=notes&near=a"] {
        assert_eq!(read(&f, query).0, 400, "{query}");
    }
    assert_eq!(read(&f, "at=notes").1["hidden"], json!(true));
}

#[test]
fn goes_through_the_notebook_for_the_human_alone() {
    assert!(
        !AGENT_OPEN
            .iter()
            .any(|(_, path)| *path == "/notebook-level")
    );
}
