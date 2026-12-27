//! `GET /v1/tasks`: every task, a page at a time, and those some words find.

use std::fmt::Write as _;

use super::reopen::reopen_as;
use super::routes::{router, send};
use super::set::set_as;
use super::*;
use crate::views::{FIND_MAX_CHARS, TASKS_PAGE};

fn encoded(text: &str) -> String {
    text.bytes().fold(String::new(), |mut all, byte| {
        write!(all, "%{byte:02X}").unwrap();
        all
    })
}

/// What `GET /v1/tasks` answers the human asking with `query`.
fn asked(f: &Fixture, query: &[(&str, &str)]) -> (u16, Value) {
    let query: Vec<String> = query
        .iter()
        .map(|(name, value)| format!("{name}={}", encoded(value)))
        .collect();
    let path = format!("/v1/tasks?{}", query.join("&"));
    send(f, &router(f, true), "GET", &path, None)
}

fn page(f: &Fixture, query: &[(&str, &str)]) -> Value {
    let (status, page) = asked(f, query);
    assert_eq!(status, 200, "{page}");
    page
}

/// The short ids of a page's rows, in order.
fn listed(page: &Value) -> Vec<String> {
    let tasks = page["tasks"].as_array().unwrap();
    let ids = tasks
        .iter()
        .map(|row| row["task"]["shortId"].as_str().unwrap());
    ids.map(str::to_owned).collect()
}

fn found(f: &Fixture, words: &str) -> Vec<String> {
    listed(&page(f, &[("find", words)]))
}

fn finished_as(f: &Fixture, task: &str, key: &str, outcome: &str) {
    let answer = finish_as(f, None, task, &finishing(key, outcome, None, false));
    assert_eq!(answer.0, 200, "{}", answer.1);
}

/// `count` tasks finished, `T-1001` the last, two at a time in the same second.
fn many_finished(f: &Fixture, count: usize) {
    sql(f, move |db| {
        for n in 1..=count {
            db.execute(
                "INSERT INTO tasks (id, title, brief, state, created_by, created_event_id,
                   updated_event_id, finished_at, short_prefix, short_number)
                 VALUES (?1, 'Sort the list', '', 'done', 'human', 1, ?2,
                   strftime('%Y-%m-%dT%H:%M:%S.000Z', 1760000000 - ?2 / 2, 'unixepoch'), 'T', 1000 + ?2)",
                (format!("task_019b45d24da87000a{n:015x}"), i64::try_from(n).unwrap()),
            )?;
        }
        Ok(())
    });
}

/// Every page there is of what `query` asks for, `between` run after the first.
fn paged(f: &Fixture, query: &[(&str, &str)], between: impl FnOnce()) -> Vec<Vec<String>> {
    let mut between = Some(between);
    let mut at = page(f, query);
    let mut pages = vec![listed(&at)];
    while let Some(next) = at["next"].as_str().map(str::to_owned) {
        if let Some(between) = between.take() {
            between();
        }
        at = page(f, &[query, &[("after", &next)]].concat());
        pages.push(listed(&at));
        assert!(pages.len() < 10, "the pages never end");
    }
    pages
}

#[test]
fn lists_each_task_as_the_board_has_it_the_open_ones_first_then_the_newest_finished() {
    let f = fixture();
    let made = ["done", "held", "free", "later", "dropped"].map(|key| made(&f, key, "b"));
    let [done, held, _, later, dropped] = &made;
    assert_eq!(assign_as(&f, None, held, "g", f.to.as_str(), "lead").0, 200);
    assert_eq!(
        set_as(&f, None, later, "s", json!({ "putOff": true })).0,
        200
    );
    finished_as(&f, done, "f1", "done");
    finished_as(&f, dropped, "f2", "cancelled");
    let finished = [
        (done, "2026-12-26T10:00:00.000Z"),
        (dropped, "2026-12-26T11:00:00.000Z"),
    ];
    for (task, at) in finished.map(|(task, at)| (task.clone(), at)) {
        sql(&f, move |db| {
            db.execute("UPDATE tasks SET finished_at = ? WHERE id = ?", [at, &task])
        });
    }
    let (_, board) = send(&f, &router(&f, true), "GET", "/v1/views/work.tasks", None);
    let lists = &board["body"]["lists"];
    let as_board = |list: &str, stands: &str| json!({ "stands": stands, "task": lists[list][0] });
    let answer = page(&f, &[]);
    assert_eq!(
        answer["tasks"].as_array().unwrap()[..3],
        [
            as_board("held", "held"),
            as_board("available", "available"),
            as_board("putOff", "put_off"),
        ]
    );
    let ended: Vec<Value> = answer["tasks"].as_array().unwrap()[3..]
        .iter()
        .map(|row| (&row["stands"], &row["task"]))
        .map(|(stands, task)| json!([stands, task["id"], task["outcome"], task["finishedAt"]]))
        .collect();
    assert_eq!(
        json!([ended, answer["count"], answer["next"]]),
        json!([
            [
                ["finished", dropped, "cancelled", "2026-12-26T11:00:00.000Z"],
                ["finished", done, "done", "2026-12-26T10:00:00.000Z"],
            ],
            5,
            null
        ])
    );
}

#[test]
fn finds_the_tasks_that_have_every_word_in_their_title_or_short_id_in_any_order_and_case() {
    let f = fixture();
    made_titled(&f, "a", "Sort the List by age", "b");
    made_titled(&f, "b", "Sort the menu", "b");
    made_titled(&f, "c", "A list of 100% _real_ things", "sort");
    assert_eq!(found(&f, "LIST  sort"), ["T-1"]);
    assert_eq!(found(&f, "sort"), ["T-1", "T-2"]);
    assert_eq!(found(&f, "t-3 list"), ["T-3"]);
    assert_eq!(found(&f, "0% _r"), ["T-3"]);
    assert_eq!(found(&f, "%"), ["T-3"]);
    assert_eq!(found(&f, "  "), ["T-1", "T-2", "T-3"]);
    let none = page(&f, &[("find", "nowhere")]);
    assert_eq!(none, json!({ "tasks": [], "count": 0, "next": null }));
}

#[test]
fn puts_the_task_whose_number_or_short_id_was_typed_first_finished_or_not() {
    let f = fixture();
    made_titled(&f, "a", "Fix t-2 and t-3", "b");
    let second = made_titled(&f, "b", "Sort the list", "b");
    made_titled(&f, "c", "Drop 2 menus", "b");
    finished_as(&f, &second, "f", "done");
    assert_eq!(found(&f, "2"), ["T-2", "T-1", "T-3"]);
    assert_eq!(found(&f, "t-2"), ["T-2", "T-1"]);
}

#[test]
fn gives_every_task_once_over_its_pages_though_others_finish_or_open_again_meanwhile() {
    let f = fixture();
    let open = made(&f, "open", "b");
    let count = 2 * TASKS_PAGE + 50;
    many_finished(&f, count);
    let all: Vec<String> = paged(&f, &[("list", "finished")], || ()).concat();
    let mut once = all.clone();
    once.sort();
    once.dedup();
    assert_eq!((all.len(), once.len()), (count, count));
    let first = page(&f, &[("list", "finished")]);
    assert_eq!(
        (listed(&first).len(), &first["count"]),
        (TASKS_PAGE, &json!(count))
    );
    let pages = paged(&f, &[("list", "finished")], || {
        finished_as(&f, &open, "f", "done");
        let (_, shown) = send(
            &f,
            &router(&f, true),
            "GET",
            &format!("/v1/tasks/{}", all[4]),
            None,
        );
        let again = reopen_as(&f, None, shown["id"].as_str().unwrap(), "r", json!({}));
        assert_eq!(again.0, 200, "{}", again.1);
    });
    assert_eq!(pages.concat(), all);
}

#[test]
fn ends_with_no_next_page_where_the_last_is_full() {
    let f = fixture();
    many_finished(&f, TASKS_PAGE);
    let sizes = paged(&f, &[], || ())
        .iter()
        .map(Vec::len)
        .collect::<Vec<_>>();
    assert_eq!(sizes, [TASKS_PAGE]);
}

#[test]
fn goes_on_from_the_task_typed_to_those_that_only_name_it() {
    let f = fixture();
    many_finished(&f, 2 * TASKS_PAGE);
    let named = made_titled(&f, "a", "Follow t-1150", "b");
    let pages = paged(&f, &[("find", "t-1150")], || ());
    assert_eq!(pages.concat(), ["T-1150".to_owned(), f.called(&named)]);
    let pages = paged(&f, &[("find", "1")], || ());
    assert_eq!(pages.concat().len(), 2 * TASKS_PAGE + 1);
}

#[test]
fn lists_only_the_tasks_put_off_or_only_those_finished_where_asked() {
    let f = fixture();
    let [_, later, held, done] = ["free", "later", "held", "done"].map(|key| made(&f, key, "b"));
    for (task, key) in [(&later, "s1"), (&held, "s2")] {
        assert_eq!(
            set_as(&f, None, task, key, json!({ "putOff": true })).0,
            200
        );
    }
    assert_eq!(
        assign_as(&f, None, &held, "g", f.to.as_str(), "lead").0,
        200
    );
    finished_as(&f, &done, "f", "done");
    let [put_off, finished] = ["putOff", "finished"].map(|list| page(&f, &[("list", list)]));
    assert_eq!(
        (listed(&put_off), &put_off["count"]),
        (vec![f.called(&later)], &json!(1))
    );
    assert_eq!(
        (listed(&finished), &finished["count"]),
        (vec![f.called(&done)], &json!(1))
    );
}

#[test]
fn lists_a_projects_tasks_whatever_its_names_case_and_those_of_a_project_gone_as_in_none() {
    let f = fixture();
    with_project(&f, "Écluse", "/nowhere/ecluse");
    for (key, project) in [
        ("a", Some("repo")),
        ("b", Some("REPO")),
        ("c", Some("gone")),
        ("d", None),
        ("e", Some("écluse")),
    ] {
        let task = made(&f, key, "b");
        sql(&f, move |db| {
            db.execute("UPDATE tasks SET project = ? WHERE id = ?", (project, task))
        });
    }
    sql(&f, |db| {
        db.execute(
            "UPDATE projects SET name_key = 'écluse' WHERE name = 'Écluse'",
            (),
        )
    });
    let of = |project: &str| listed(&page(&f, &[("project", project)]));
    assert_eq!(of("Repo"), ["T-1", "T-2"]);
    assert_eq!(of(""), ["T-3", "T-4"]);
    assert_eq!(of("ÉCLUSE"), ["T-5"]);
    assert_eq!(page(&f, &[("project", "")])["count"], 2);
}

#[test]
fn lists_a_task_finished_before_the_daemon_kept_when_last() {
    let f = fixture();
    let [old, new, open] = ["a", "b", "c"].map(|key| made(&f, key, "b"));
    finished_as(&f, &new, "f1", "done");
    finished_as(&f, &old, "f2", "done");
    sql(&f, move |db| {
        db.execute("UPDATE tasks SET finished_at = NULL WHERE id = ?", [old])
    });
    let page = page(&f, &[]);
    assert_eq!(
        listed(&page),
        [f.called(&open), f.called(&new), "T-1".to_owned()]
    );
    assert_eq!(page["tasks"][2]["task"]["finishedAt"], Value::Null);
}

#[test]
fn refuses_what_it_isnt_asked_by() {
    let f = fixture();
    made_titled(&f, "a", &"é".repeat(100), "b");
    let long = "é".repeat(FIND_MAX_CHARS + 1);
    for query in [
        &[("find", long.as_str())][..],
        &[("find", "a"), ("find", "b")],
        &[("list", "held")],
        &[("after", "3")],
        &[("after", "")],
        &[("sort", "age")],
    ] {
        let (status, said) = asked(&f, query);
        assert_eq!(
            (status, &said["error"]),
            (400, &json!("invalid_request")),
            "{query:?}"
        );
    }
    assert_eq!(asked(&f, &[("find", &"é".repeat(FIND_MAX_CHARS))]).0, 200);
}

#[test]
fn is_open_to_agents() {
    assert!(AGENT_OPEN.contains(&("GET", "/tasks")));
}
