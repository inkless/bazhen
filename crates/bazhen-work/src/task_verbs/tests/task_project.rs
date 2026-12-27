//! Which project a new task is in, by what its request names, who makes it, what it is part of and
//! where a person makes it.

use super::start::{agents, assignee, project_and_name, put_in};
use super::starts_in::{forget, home};
use super::*;

/// What a task made under `key` by `by` is answered, with what `more` adds to the request.
fn asks(f: &Fixture, by: Option<&AgentId>, key: &str, more: &Value) -> (u16, Value) {
    let mut body = json!({ "idempotencyKey": key, "title": "T", "brief": "b" });
    body.as_object_mut()
        .unwrap()
        .extend(more.as_object().unwrap().clone());
    create_as(f, by, &body)
}

/// The project an answer says its task is in, held to the one the task's row keeps, and the task's
/// short id.
fn placed(f: &Fixture, answer: &(u16, Value)) -> (String, String) {
    assert_eq!(answer.0, 200, "{}", answer.1);
    let text = |field: &str| answer.1[field].as_str().unwrap_or("absent").to_owned();
    let task = text("taskId");
    let kept: Option<String> = sql(f, move |db| {
        db.query_row("SELECT project FROM tasks WHERE id = ?", [task], |row| {
            row.get(0)
        })
    });
    assert_eq!(text("project"), kept.unwrap_or_default());
    (text("project"), text("shortId"))
}

fn pair(project: &str, short_id: &str) -> (String, String) {
    (project.to_owned(), short_id.to_owned())
}

/// How many tasks there are.
fn tasks(f: &Fixture) -> i64 {
    sql(f, |db| {
        db.query_row("SELECT count(*) FROM tasks", (), |row| row.get(0))
    })
}

#[test]
fn a_persons_task_is_in_the_project_they_name_in_any_case_with_its_next_number() {
    let f = fixture();
    with_project(&f, "Lark", "/nowhere");
    let named =
        ["Lark", "lARK"].map(|name| placed(&f, &asks(&f, None, name, &json!({ "project": name }))));
    let nowhere = placed(&f, &asks(&f, None, "none", &json!({})));
    assert_eq!(
        (named, nowhere),
        (
            [pair("Lark", "LR-1"), pair("Lark", "LR-2")],
            pair("", "T-1")
        )
    );
}

#[test]
fn a_persons_task_on_a_new_agent_is_in_the_project_they_name_with_that_agent_wherever_it_starts() {
    let f = fixture();
    with_project(&f, "lark", "/nowhere");
    let made = asks(
        &f,
        None,
        "a",
        &json!({ "project": "lark", "launch": { "harness": "claude-code", "cwd": "~/repo" } }),
    );
    assert_eq!(
        (
            placed(&f, &made),
            project_and_name(&f, &assignee(&f, &made))
        ),
        (pair("lark", "LR-1"), pair("lark", "LR-1"))
    );
}

#[test]
fn a_persons_task_is_in_the_project_whose_folder_holds_where_they_make_it() {
    let f = fixture();
    let home = home(&f, &["repo/deep/er", "repository"]);
    let path = |below: &str| home.join(below).display().to_string();
    with_project(&f, "deep", &path("repo/deep"));
    let made = ["repo", "repo/deep/er", "repository", "gone"]
        .map(|below| placed(&f, &asks(&f, None, below, &json!({ "cwd": path(below) }))).0);
    assert_eq!(made, ["repo", "deep", "", ""]);
}

#[test]
fn where_a_person_makes_a_task_counts_for_none_that_names_a_project_or_a_parent() {
    let f = fixture();
    let repo = home(&f, &[]).join("repo").display().to_string();
    with_project(&f, "lark", "/nowhere");
    let parent = made(&f, "parent", "b");
    let made = [
        json!({ "project": "lark" }),
        json!({ "parentTaskId": parent }),
    ]
    .map(|mut more| {
        more["cwd"] = json!(repo);
        placed(&f, &asks(&f, None, &more.to_string(), &more)).0
    });
    assert_eq!(made, ["lark", ""]);
}

#[test]
fn where_an_agent_makes_a_task_never_says_its_project() {
    let f = fixture();
    let repo = home(&f, &[]).join("repo").display().to_string();
    put_in(&f, &f.to, "");
    let made = asks(&f, Some(&f.to), "a", &json!({ "cwd": repo }));
    assert_eq!(placed(&f, &made), pair("", "T-1"));
}

#[test]
fn refuses_a_project_there_is_none_of_with_those_there_are_and_makes_nothing() {
    let f = fixture();
    let ask = |key: &str, more: &Value| {
        let mut more = more.clone();
        more["project"] = json!("wren");
        refused(&asks(&f, None, key, &more))
    };
    let launch = json!({ "launch": { "harness": "claude-code", "cwd": "~/repo" } });
    let before = (tasks(&f), agents(&f));
    let some = [ask("a", &json!({})), ask("b", &launch)];
    let after = (tasks(&f), agents(&f));
    let again = placed(&f, &asks(&f, None, "a", &json!({ "project": "repo" })));
    forget(&f, "repo");
    let none = ask("c", &json!({}));
    let said = |text: &str| (400, format!("no project is named \"wren\"{text}"));
    assert_eq!(
        (some, none, after, again.0),
        (
            [
                said("; the projects are repo"),
                said("; the projects are repo")
            ],
            said(", and there are none"),
            before,
            "repo".to_owned()
        )
    );
}

#[test]
fn refuses_a_project_other_than_the_parents_and_takes_the_parents_own_or_any_for_a_parent_in_none()
{
    let f = fixture();
    with_project(&f, "lark", "/nowhere");
    let parent = |key: &str, more: &Value| {
        let answer = asks(&f, None, key, more);
        answer.1["shortId"].as_str().unwrap().to_owned()
    };
    let (in_lark, in_none) = (
        parent("p", &json!({ "project": "lark" })),
        parent("q", &json!({})),
    );
    let under = |key: &str, parent: &str, project: &str, launch: bool| {
        let mut more = json!({ "parentTaskId": parent, "project": project });
        if launch {
            more["launch"] = json!({ "harness": "claude-code", "cwd": "~/repo" });
        }
        asks(&f, None, key, &more)
    };
    let before = (tasks(&f), agents(&f));
    let other = [false, true]
        .map(|launch| refused(&under(&format!("a{launch}"), &in_lark, "repo", launch)));
    let after = (tasks(&f), agents(&f));
    let taken = [
        placed(&f, &under("b", &in_lark, "Lark", false)).0,
        placed(&f, &under("c", &in_none, "lark", false)).0,
    ];
    let said = (
        409,
        "the parent task is in the project lark, so a part of it can't be made in repo".to_owned(),
    );
    assert_eq!(
        (other, after, taken),
        (
            [said.clone(), said],
            before,
            ["lark", "lark"].map(str::to_owned)
        )
    );
}

#[test]
fn an_agent_names_only_the_project_its_task_would_be_in() {
    let f = fixture();
    with_project(&f, "lark", "/nowhere");
    put_in(&f, &f.peer, "");
    let in_lark = asks(&f, None, "p", &json!({ "project": "lark" })).1["shortId"].clone();
    let before = tasks(&f);
    let others = [
        asks(&f, Some(&f.to), "a", &json!({ "project": "lark" })),
        asks(&f, Some(&f.peer), "b", &json!({ "project": "lark" })),
    ]
    .map(|answer| refused(&answer));
    let after = tasks(&f);
    let own = [
        asks(&f, Some(&f.to), "c", &json!({ "project": "Repo" })),
        asks(
            &f,
            Some(&f.peer),
            "d",
            &json!({ "project": "lark", "parentTaskId": in_lark }),
        ),
    ]
    .map(|answer| placed(&f, &answer).0);
    let said = |of: &str| {
        (
            403,
            format!(
                "an agent's task is in its own project, or else its parent task's: this one is in {of}, not lark"
            ),
        )
    };
    assert_eq!(
        (others, after, own),
        (
            [said("repo"), said("no project")],
            before,
            ["repo", "lark"].map(str::to_owned)
        )
    );
}

#[test]
fn a_repeat_is_answered_with_the_project_it_first_was_and_refused_for_another() {
    let f = fixture();
    with_project(&f, "lark", "/nowhere");
    let ask = |project: &str| asks(&f, None, "a", &json!({ "project": project }));
    let first = ask("lark");
    assert_eq!(
        (ask("lark"), ask("repo").0, first.1["project"].clone()),
        (first, 409, json!("lark"))
    );
}
