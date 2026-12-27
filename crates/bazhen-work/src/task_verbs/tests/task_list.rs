//! `GET /v1/tasks`: every task, a page at a time, and those some words find.

use std::fmt::Write as _;

use super::reopen::reopen_as;
use super::routes::{router, send};
use super::set::set_as;
use super::*;
use crate::views::{FIND_MAX_CHARS, TASKS_PAGE};

pub(super) fn encoded(text: &str) -> String {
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

/// `task` made at `ms`, or with an assignment, that made then: its id says so.
fn dated(f: &Fixture, table: &'static str, kind: &str, was: &str, ms: i64) -> String {
    let id = format!("{kind}_{ms:012x}7000a000000000000001");
    let (now, was) = (id.clone(), was.to_owned());
    sql(f, move |db| {
        db.execute_batch("PRAGMA defer_foreign_keys = ON")?;
        db.execute(
            &format!("UPDATE {table} SET id = ? WHERE id = ?"),
            [now, was],
        )
    });
    id
}

fn given(f: &Fixture, task: &str, key: &str, ms: i64) {
    assert_eq!(assign_as(f, None, task, key, f.to.as_str(), "lead").0, 200);
    let of = task.to_owned();
    let assignment: String = sql(f, move |db| {
        db.query_row(
            "SELECT id FROM assignments WHERE task_id = ?",
            [of],
            |row| row.get(0),
        )
    });
    dated(f, "assignments", "asgn", &assignment, ms);
}

const DAY_MS: i64 = 86_400_000;
/// 2026-10-01T00:00:00Z.
const DAY_0: i64 = 1_790_812_800_000;

#[test]
fn lists_the_tasks_in_progress_the_last_taken_first() {
    let f = fixture();
    let tasks: Vec<String> = (0..3).map(|n| made(&f, &format!("t{n}"), "b")).collect();
    for (n, days) in [(0, 2), (1, 3), (2, 1)] {
        given(&f, &tasks[n], &format!("g{n}"), DAY_0 + days * DAY_MS);
    }
    made(&f, "free", "b");
    assert_eq!(
        listed(&page(&f, &[("list", "held")])),
        ["T-2", "T-1", "T-3"]
    );
}

#[test]
fn lists_the_available_tasks_those_that_wait_for_none_first() {
    let f = fixture();
    let [waiting, ready, later] = ["a", "b", "c"].map(|key| made(&f, key, "b"));
    let set = |task: &str, key: &str, what: Value| {
        assert_eq!(set_as(&f, None, task, key, what).0, 200);
    };
    set(&waiting, "s1", json!({ "waitsOn": [ready] }));
    set(&later, "s2", json!({ "putOff": true }));
    let page = page(&f, &[("list", "available")]);
    assert_eq!(
        (listed(&page), &page["count"]),
        (vec!["T-2".to_owned(), "T-1".to_owned()], &json!(2))
    );
}

#[test]
fn lists_the_tasks_done_apart_from_those_cancelled() {
    let f = fixture();
    let [done, dropped] = ["a", "b"].map(|key| made(&f, key, "b"));
    finished_as(&f, &done, "f1", "done");
    finished_as(&f, &dropped, "f2", "cancelled");
    let of = |list: &str| listed(&page(&f, &[("list", list)]));
    assert_eq!(
        (of("done"), of("cancelled")),
        (vec!["T-1".to_owned()], vec!["T-2".to_owned()])
    );
}

#[test]
fn lists_the_tasks_finished_taken_or_made_from_a_time_on_and_before_another() {
    let f = fixture();
    let [done, held, free] = ["a", "b", "c"].map(|key| made(&f, key, "b"));
    finished_as(&f, &done, "f", "done");
    sql(&f, move |db| {
        db.execute(
            "UPDATE tasks SET finished_at = '2026-10-02T00:00:00.000Z' WHERE id = ?",
            [done],
        )
    });
    dated(&f, "tasks", "task", &free, DAY_0 + 2 * DAY_MS);
    given(&f, &held, "g", DAY_0 + 3 * DAY_MS);
    let between = |since: &str, before: &str| {
        let query = [("since", since), ("before", before)];
        let asked: Vec<(&str, &str)> = query.into_iter().filter(|(_, at)| !at.is_empty()).collect();
        listed(&page(&f, &asked))
    };
    assert_eq!(
        between("2026-10-02T00:00:00Z", "2026-10-02T00:00:00.001Z"),
        ["T-1"]
    );
    assert_eq!(
        between("2026-10-03T02:00:00+02:00", "2026-10-04T00:00:00Z"),
        ["T-3"]
    );
    assert_eq!(between("2026-10-04T00:00:00Z", ""), ["T-2"]);
    assert_eq!(between("", "2026-10-03T00:00:00Z"), ["T-1"]);
}

#[test]
fn gives_as_few_tasks_as_asked_and_goes_on_from_there() {
    let f = fixture();
    for key in ["a", "b", "c"] {
        made(&f, key, "b");
    }
    let first = page(&f, &[("limit", "2")]);
    assert_eq!(
        (listed(&first), &first["count"]),
        (vec!["T-1".to_owned(), "T-2".to_owned()], &json!(3))
    );
    let after = first["next"].as_str().unwrap();
    let rest = page(&f, &[("limit", "1"), ("after", after)]);
    assert_eq!(
        (listed(&rest), &rest["next"]),
        (vec!["T-3".to_owned()], &Value::Null)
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
        &[("list", "open")],
        &[("since", "yesterday")],
        &[("limit", "0")],
        &[("limit", "101")],
        &[("before", "")],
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
