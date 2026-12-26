//! A project's folder, letters and worktrees changed in one request: all of what it asks, or none.

use super::*;

/// Asks `project` for `changes`, a JSON object, under `key`.
fn set(f: &Fixture, key: &str, project: &str, mut changes: Value) -> (u16, Value) {
    changes["idempotencyKey"] = json!(key);
    post(f, &format!("/v1/projects/{project}/set"), &changes)
}

/// Each project shown, less when it was made, and how many events there are.
fn kept(f: &Fixture) -> (Vec<Value>, i64) {
    let mut rows = shown(f);
    for row in &mut rows {
        row.as_object_mut().unwrap().remove("createdAt");
    }
    let count = "SELECT count(*) FROM events";
    (rows, sql(f, |db| db.query_row(count, (), |row| row.get(0))))
}

#[test]
fn changes_all_that_is_asked_and_leaves_the_rest_with_an_event_for_each_change() {
    let f = with_no_project();
    let (one, two) = (folder(&f, "one"), folder(&f, "two"));
    make(&f, "a", "lark", &one);
    let all = json!({ "folder": two, "prefix": "lk", "worktrees": false });
    let changed = |answer: (u16, Value)| {
        let of = |field: &str| answer.1[field].clone();
        let events = of("eventIds").as_array().map(Vec::len);
        (
            answer.0,
            of("folder"),
            of("prefix"),
            of("worktrees"),
            events,
        )
    };
    let first = changed(set(&f, "b", "LARK", all.clone()));
    let same = changed(set(&f, "c", "lark", all));
    let only_one = changed(set(
        &f,
        "d",
        &id_of(&f, "lark"),
        json!({ "worktrees": true }),
    ));
    let (folder, prefix) = (json!(two), json!("LK"));
    assert_eq!(
        [first, same, only_one],
        [
            (200, folder.clone(), prefix.clone(), json!(false), Some(3)),
            (200, folder.clone(), prefix.clone(), json!(false), Some(0)),
            (200, folder, prefix, json!(true), Some(1)),
        ]
    );
}

#[test]
fn changes_nothing_where_any_of_it_is_refused_and_says_what_is_wrong_with_each() {
    let f = with_no_project();
    let (one, two) = (folder(&f, "one"), folder(&f, "two"));
    make(&f, "a", "lark", &one);
    make(&f, "b", "wren", &one);
    set(&f, "c", "wren", json!({ "prefix": "WR" }));
    let before = kept(&f);
    let refused = |key: &str, folder: &str, prefix: &str| {
        let asked = json!({ "folder": folder, "prefix": prefix, "worktrees": false });
        set(&f, key, "lark", asked)
    };
    let gone = json!({ "field": "folder", "message": "~/gone does not exist" });
    let used = json!({ "field": "prefix", "message": "WR is already used by wren" });
    let form = json!({ "field": "prefix", "message": "use 2 to 4 of the letters A to Z" });
    assert_eq!(
        [
            refused("d", "~/gone", "LK"),
            refused("e", &two, "WR"),
            refused("f", &two, "L"),
            refused("g", "~/gone", "wr"),
        ],
        [
            (
                400,
                json!({
                    "error": "invalid_request",
                    "message": "folder: ~/gone does not exist",
                    "fields": [gone],
                })
            ),
            (
                409,
                json!({
                    "error": "conflict",
                    "message": "prefix: WR is already used by wren",
                    "fields": [used],
                })
            ),
            (
                400,
                json!({
                    "error": "invalid_request",
                    "message": "prefix: use 2 to 4 of the letters A to Z",
                    "fields": [form],
                })
            ),
            (
                400,
                json!({
                    "error": "invalid_request",
                    "message": "folder: ~/gone does not exist; prefix: WR is already used by wren",
                    "fields": [gone, used],
                })
            ),
        ]
    );
    assert_eq!(kept(&f), before);
}

#[test]
fn answers_a_repeat_as_the_first_and_refuses_its_key_for_another() {
    let f = with_no_project();
    let (one, two) = (folder(&f, "one"), folder(&f, "two"));
    make(&f, "a", "lark", &one);
    let first = set(&f, "b", "lark", json!({ "folder": two, "prefix": "LK" }));
    std::fs::remove_dir(&two).unwrap();
    let again = set(&f, "b", "lark", json!({ "folder": two, "prefix": "LK" }));
    let other = set(&f, "b", "lark", json!({ "folder": two }));
    assert_eq!((first.0, other.0), (200, 409), "{} {}", first.1, other.1);
    assert_eq!(again, first);
}

#[test]
fn says_a_key_refused_once_may_be_asked_with_again() {
    let f = with_no_project();
    let one = folder(&f, "one");
    make(&f, "a", "lark", &one);
    let late = format!("{one}/late");
    let refused = set(&f, "b", "lark", json!({ "folder": late }));
    std::fs::create_dir(&late).unwrap();
    let then = set(&f, "b", "lark", json!({ "folder": late }));
    assert_eq!((refused.0, then.0), (400, 200), "{} {}", refused.1, then.1);
}

#[test]
fn refuses_a_request_for_nothing_and_says_there_is_no_such_project_before_what_else_is_wrong() {
    let f = with_no_project();
    f.started();
    let nothing = set(&f, "a", "lark", json!({}));
    let wrong = json!({ "folder": "~/gone", "prefix": "L" });
    let none = id_of(&f, "");
    let answers = ["lark", &none].map(|project| set(&f, "b", project, wrong.clone()));
    assert_eq!(
        (nothing.0, &nothing.1["message"]),
        (
            400,
            &json!("say its folder, its letters or whether it has worktrees, or more than one")
        )
    );
    assert_eq!(
        answers,
        ["lark", &none].map(|project| {
            let message = format!("no project {project}");
            (404, json!({ "error": "not_found", "message": message }))
        })
    );
}

#[test]
fn says_the_daemon_runs_no_terminals_where_it_cant_look_for_the_folder() {
    let f = with_no_project();
    let one = folder(&f, "one");
    make(&f, "a", "lark", &one);
    let body = json!({ "idempotencyKey": "b", "folder": one });
    let (status, answer) = send(
        &f,
        &router(&f, false),
        "POST",
        "/v1/projects/lark/set",
        Some(&body),
    );
    assert_eq!((status, &answer["error"]), (503, &json!("unavailable")));
}
