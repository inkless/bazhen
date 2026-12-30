//! `work.tasks`, as the socket and `GET /v1/views/work.tasks` serve it to the human.

use bazhen_daemon::layer::VIEW_BUDGET_BYTES;

use super::super::link::link_as;
use super::super::routes::{router, send};
use super::super::set::set_as;
use super::super::subtasks::{led, part_given, subtask};
use super::super::*;
use super::longest_short_ids;
use crate::LINK_WORDS_MAX_CHARS;
use crate::views::{
    AVAILABLE_SHOWN, FINISHED_SHOWN, HELD_SHOWN, HOLDERS_SHOWN, LINKS_SHOWN, PUT_OFF_SHOWN,
    TITLE_MAX_BYTES, WAITS_SHOWN,
};

fn tasks(f: &Fixture) -> (u16, Value) {
    let (status, view) = send(f, &router(f, true), "GET", "/v1/views/work.tasks", None);
    (status, view["body"].clone())
}

/// The ids of a list's rows, in order.
fn ids(body: &Value, list: &str) -> Vec<String> {
    body["lists"][list]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["id"].as_str().unwrap().to_owned())
        .collect()
}

/// An id's body, of the one length every body has, unique to `n`, minted at the epoch's `n`th
/// millisecond.
fn body(n: usize) -> String {
    format!("{n:012x}7000a{n:015x}")
}

fn given(f: &Fixture, task: &str, key: &str, agent: &AgentId, preset: &str) {
    let answer = assign_as(f, None, task, key, agent.as_str(), preset);
    assert_eq!(answer.0, 200, "{}", answer.1);
}

fn finished_as(f: &Fixture, task: &str, key: &str, outcome: &str) {
    let answer = finish_as(f, None, task, &finishing(key, outcome, None, false));
    assert_eq!(answer.0, 200, "{}", answer.1);
}

#[test]
fn lists_a_task_as_held_while_an_assignment_is_in_force_and_as_available_with_none() {
    let f = fixture();
    let free = made_titled(&f, "a", "Fix the build", "b");
    let once = made_titled(&f, "b", "Test the build", "b");
    let held = made_titled(&f, "c", "Ship the release", "b");
    let ended = assign_as(&f, None, &once, "d", f.to.as_str(), "worker").1["assignmentId"]
        .as_str()
        .unwrap()
        .to_owned();
    taken_off(&f, &ended);
    given(&f, &held, "f", &f.to, "lead");
    given(&f, &held, "g", &f.peer, "worker");
    let (owned, by) = (once.clone(), f.peer.clone());
    sql(&f, move |db| {
        db.execute(
            "UPDATE tasks SET created_by = ? WHERE id = ?",
            [by.as_str(), &owned],
        )
    });
    let (status, view) = tasks(&f);
    let made_at = |n: usize| view["lists"]["available"][n]["createdAt"].clone();
    assert_eq!(
        (status, &view),
        (
            200,
            &json!({
                "fields": {
                    "heldCount": 1,
                    "availableCount": 2,
                    "putOffCount": 0,
                    "finishedCount": 0,
                },
                "lists": {
                    "held": [{
                        "id": held,
                        "shortId": "T-3",
                        "title": "Ship the release",
                        "holders": [
                            { "agentId": f.to.as_str(), "preset": "lead" },
                            { "agentId": f.peer.as_str(), "preset": "worker" },
                        ],
                        "holderCount": 2,
                        "heldSince": view["lists"]["held"][0]["heldSince"],
                        "parentShortId": null,
                        "project": "repo",
                        "links": [],
                        "linkCount": 0,
                    }],
                    "available": [
                        {
                            "id": free,
                            "shortId": "T-1",
                            "title": "Fix the build",
                            "createdBy": null,
                            "createdAt": made_at(0),
                            "project": null,
                            "waitsOn": [],
                            "waitsOnCount": 0,
                            "links": [],
                            "linkCount": 0,
                        },
                        {
                            "id": once,
                            "shortId": "T-2",
                            "title": "Test the build",
                            "createdBy": f.peer.as_str(),
                            "createdAt": made_at(1),
                            "project": "repo",
                            "waitsOn": [],
                            "waitsOnCount": 0,
                            "links": [],
                            "linkCount": 0,
                        },
                    ],
                    "putOff": [],
                    "finished": [],
                },
            })
        )
    );
}

#[test]
fn names_the_parent_of_a_held_subtask_and_none_for_a_task_that_is_no_subtask() {
    let f = fixture();
    let (parent, _) = led(&f, "p", &f.to);
    let sub = subtask(&part_given(&f, &f.to, "d", f.peer.as_str(), "worker", None));
    let held = &tasks(&f).1["lists"]["held"];
    assert_eq!(
        [&held[0], &held[1]].map(|row| (&row["id"], row.get("parentTaskId"))),
        [(&json!(parent), None), (&json!(sub), Some(&json!(parent)))]
    );
}

#[test]
fn names_the_parent_of_a_subtask_nobody_holds_put_off_or_not_and_of_a_finished_one() {
    let f = fixture();
    let parent = made_titled(&f, "p", "Fix the build", "b");
    let [free, later, done] = ["a", "b", "c"].map(|key| {
        subtask(&create_as(
            &f,
            None,
            &json!({ "idempotencyKey": key, "title": "T", "brief": "b", "parentTaskId": parent }),
        ))
    });
    let put_off = set_as(&f, None, &later, "d", json!({ "putOff": true }));
    assert_eq!(put_off.0, 200, "{}", put_off.1);
    finished_as(&f, &done, "e", "done");
    finished_as(
        &f,
        &made_titled(&f, "g", "Bump the version", "b"),
        "h",
        "done",
    );
    let view = tasks(&f).1;
    let under = |list: &str| -> Vec<(Value, Value)> {
        let rows = view["lists"][list].as_array().unwrap();
        rows.iter()
            .map(|row| (row["parentTaskId"].clone(), row["parentShortId"].clone()))
            .collect()
    };
    let (part, none) = ((json!(parent), json!("T-1")), (Value::Null, Value::Null));
    assert_eq!(
        (
            ids(&view, "available"),
            ["available", "putOff", "finished"].map(under)
        ),
        (
            vec![parent.clone(), free],
            [
                vec![none.clone(), part.clone()],
                vec![part.clone()],
                vec![none, part]
            ]
        )
    );
}

#[test]
fn says_an_available_task_was_made_when_its_id_was_minted() {
    let f = fixture();
    sql(&f, |db| {
        db.execute(
            "INSERT INTO tasks (id, title, brief, state, created_event_id, updated_event_id,
               created_by)
             VALUES ('task_019b45d24da87000a000000000000001', 'T', '', 'open', 1, 1, 'human')",
            (),
        )
    });
    // 0x019b45d24da8 milliseconds.
    assert_eq!(
        tasks(&f).1["lists"]["available"][0]["createdAt"],
        "2025-12-22T11:29:29.000Z"
    );
}

#[test]
fn says_a_task_is_held_since_the_first_of_its_assignments_in_force_was_given() {
    let f = fixture();
    let task = made(&f, "a", "b");
    let held = task.clone();
    sql(&f, move |db| {
        // 0x019b45d24da8 milliseconds, less one for the ended and with one more for the last.
        for (nth, at, state) in [
            (1, "019b45d24da7", "ended"),
            (2, "019b45d24da8", "active"),
            (3, "019b45d24da9", "active"),
        ] {
            db.execute(
                "INSERT INTO assignments (id, task_id, agent_session_id, role, state,
                   created_event_id, updated_event_id) VALUES (?, ?, ?, 'worker', ?, ?, 1)",
                (
                    format!("asgn_{at}7000a000000000000001"),
                    &held,
                    format!("agent_{at}7000a000000000000001"),
                    state,
                    nth,
                ),
            )?;
        }
        Ok(())
    });
    assert_eq!(
        tasks(&f).1["lists"]["held"][0]["heldSince"],
        "2025-12-22T11:29:29.000Z"
    );
}

#[test]
fn lists_a_finished_task_by_its_outcome_the_newest_first_for_a_day_after_its_finish() {
    let f = fixture();
    let [done, dropped, older, early, open] = ["a", "b", "c", "d", "e"].map(|k| made(&f, k, "b"));
    finished_as(&f, &done, "f", "done");
    finished_as(&f, &dropped, "g", "cancelled");
    finished_as(&f, &older, "h", "done");
    finished_as(&f, &early, "i", "done");
    let set = |id: &str, at: &'static str| {
        let id = id.to_owned();
        sql(&f, move |db| {
            db.execute(
                &format!(
                    "UPDATE tasks SET finished_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now', {at})
                      WHERE id = ?"
                ),
                [id],
            )
        });
    };
    set(&done, "'-1 hour'");
    set(&dropped, "'-23 hours'");
    set(&older, "'-25 hours'");
    // Finished before the layer kept when.
    let before = early.clone();
    sql(&f, move |db| {
        db.execute("UPDATE tasks SET finished_at = NULL WHERE id = ?", [before])
    });
    let (_, view) = tasks(&f);
    let outcomes: Vec<&Value> = view["lists"]["finished"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| &row["outcome"])
        .collect();
    assert_eq!(
        (
            ids(&view, "finished"),
            outcomes,
            &view["fields"]["finishedCount"],
            ids(&view, "available")
        ),
        (
            vec![done, dropped],
            vec![&json!("done"), &json!("cancelled")],
            &json!(2),
            vec![open]
        )
    );
}

#[test]
fn keeps_when_a_task_finished_as_its_event_has_it() {
    let f = fixture();
    let task = made(&f, "a", "b");
    finished_as(&f, &task, "b", "done");
    let ts: String = sql(&f, |db| {
        db.query_row(
            "SELECT ts FROM events WHERE type = 'task.finished'",
            (),
            |row| row.get(0),
        )
    });
    assert_eq!(tasks(&f).1["lists"]["finished"][0]["finishedAt"], ts);
}

/// Makes as many tasks as each list shows and one more, `long` ones with every field at its
/// longest: the held, the available, the put off and the finished, in that order.
fn fills_each_list(f: &Fixture, long: bool) -> [usize; 4] {
    let made = [HELD_SHOWN, AVAILABLE_SHOWN, PUT_OFF_SHOWN, FINISHED_SHOWN].map(|n| n + 1);
    sql(f, move |db| {
        let lists = (0_i64..)
            .zip(made)
            .flat_map(|(list, n)| std::iter::repeat_n(list, n));
        for (n, list) in lists.enumerate() {
            let task = format!("task_{}", body(n));
            let title = "\"".repeat(if long { 200 } else { 20 });
            db.execute(
                "INSERT INTO tasks (id, title, brief, state, created_by, parent_task_id,
                   created_event_id, updated_event_id, finished_at, put_off, project)
                 VALUES (?1, ?2, '', iif(?3 = 3, 'cancelled', 'open'), ?4, ?1, 1, 1,
                   iif(?3 = 3, strftime('%Y-%m-%dT%H:%M:%fZ', 'now'), NULL), ?3 = 2, ?5)",
                (
                    &task,
                    title,
                    list,
                    format!("agent_{}", body(n)),
                    long.then(|| "p".repeat(64)),
                ),
            )?;
            let holders = if long { HOLDERS_SHOWN + 1 } else { 1 };
            for holder in 0..if list == 0 { holders } else { 0 } {
                let id = body(n * 10 + holder);
                db.execute(
                    "INSERT INTO assignments (id, task_id, agent_session_id, role, state,
                       created_event_id, updated_event_id) VALUES (?, ?, ?, ?, 'active', 1, 1)",
                    (
                        format!("asgn_{id}"),
                        &task,
                        format!("agent_{id}"),
                        "r".repeat(if long { 32 } else { 6 }),
                    ),
                )?;
            }
            let words = "\u{1f600}".repeat(LINK_WORDS_MAX_CHARS);
            for link in 0..if long { LINKS_SHOWN + 1 } else { 0 } {
                db.execute(
                    "INSERT INTO task_links (id, task_id, address, name, labels,
                       created_event_id, updated_event_id)
                     VALUES (?, ?, ?, ?, ?, 1, 1)",
                    (
                        format!("link_{}", body(n * 10 + link)),
                        &task,
                        format!("https://code.example/{link}"),
                        &words,
                        json!(vec![json!({ "text": words, "tone": "attention" }); 4]).to_string(),
                    ),
                )?;
            }
            for place in 0..if long && n > WAITS_SHOWN {
                WAITS_SHOWN + 1
            } else {
                0
            } {
                db.execute(
                    "INSERT INTO task_waits (task_id, place, waits_on) VALUES (?, ?, ?)",
                    (
                        &task,
                        i64::try_from(place).unwrap(),
                        format!("task_{}", body(place)),
                    ),
                )?;
            }
        }
        longest_short_ids(db)
    });
    made
}

/// What the view's fields say when each list is of so many.
fn counted([held, available, put_off, finished]: [usize; 4]) -> Value {
    json!({
        "heldCount": held,
        "availableCount": available,
        "putOffCount": put_off,
        "finishedCount": finished,
    })
}

const LISTS: [&str; 4] = ["held", "available", "putOff", "finished"];

#[test]
fn shows_the_first_of_each_list_as_many_as_it_may_and_counts_all() {
    let f = fixture();
    let made = fills_each_list(&f, false);
    let (status, view) = tasks(&f);
    let bytes = view.to_string().len();
    assert_eq!(
        (
            status,
            LISTS.map(|list| ids(&view, list).len()),
            &view["fields"],
            &ids(&view, "held")[0],
        ),
        (
            200,
            [HELD_SHOWN, AVAILABLE_SHOWN, PUT_OFF_SHOWN, FINISHED_SHOWN],
            &counted(made),
            &format!("task_{}", body(0)),
        )
    );
    assert!(bytes <= VIEW_BUDGET_BYTES, "{bytes} bytes");
}

#[test]
fn shows_fewer_tasks_when_their_rows_are_long_some_of_each_list_within_a_layer_views_budget() {
    let f = fixture();
    let made = fills_each_list(&f, true);
    let (status, view) = tasks(&f);
    let (held, waits) = (
        &view["lists"]["held"][0],
        &view["lists"]["available"][0]["waitsOn"],
    );
    let shown = LISTS.map(|list| ids(&view, list).len());
    let bytes = view.to_string().len();
    assert_eq!(
        (
            status,
            &view["fields"],
            held["holders"].as_array().unwrap().len(),
            &held["holderCount"],
            (
                (1..LINKS_SHOWN).contains(&held["links"].as_array().unwrap().len()),
                &held["linkCount"],
            ),
            waits.as_array().unwrap().len(),
            // As JSON writes it, less the quotes around it.
            [&held["title"], &waits[0]["title"]].map(|title| title.to_string().len() - 2),
        ),
        (
            200,
            &counted(made),
            HOLDERS_SHOWN,
            &json!(HOLDERS_SHOWN + 1),
            (true, &json!(LINKS_SHOWN + 1)),
            WAITS_SHOWN,
            [TITLE_MAX_BYTES; 2],
        )
    );
    assert!(shown.iter().all(|&n| n >= 15), "{shown:?}");
    assert!(bytes <= VIEW_BUDGET_BYTES, "{bytes} bytes");
}

#[test]
fn moves_a_task_between_the_lists_of_an_open_view_as_it_is_given_then_finished() {
    let f = fixture();
    let task = made(&f, "a", "b");
    let socket = f.try_views_socket(&[crate::layer()]).unwrap();
    f.say(
        &socket,
        &json!({ "type": "open", "sub": 1, "gen": 1, "view": "work.tasks" }),
    );
    // What each frame puts in a list and drops from one.
    let moves = || {
        let frame = f.heard(&socket).unwrap_or_default();
        let ops = frame["ops"].as_array().cloned().unwrap_or_default();
        let mut moved: Vec<String> = ops
            .iter()
            .filter(|op| op["op"] != "set")
            .map(|op| {
                let id = op.get("id").unwrap_or(&op["row"]["id"]);
                assert_eq!(id, &json!(task));
                format!("{} {}", op["op"], op["list"]).replace('"', "")
            })
            .collect();
        moved.sort();
        moved
    };
    let opened = f.heard(&socket).unwrap_or_default();
    given(&f, &task, "c", &f.to, "worker");
    let given = moves();
    finished_as(&f, &task, "d", "done");
    let finished = moves();
    assert_eq!(
        (ids(&opened["body"], "available"), given, finished),
        (
            vec![task.clone()],
            vec!["drop available".to_owned(), "put held".to_owned()],
            vec!["drop held".to_owned(), "put finished".to_owned()],
        )
    );
}

/// Sets `task` to wait for `on`, as the human.
pub(super) fn waiting(f: &Fixture, task: &str, on: &[&str]) {
    let answer = set_as(
        f,
        None,
        task,
        &format!("w-{task}"),
        json!({ "waitsOn": on }),
    );
    assert_eq!(answer.0, 200, "{}", answer.1);
}

pub(super) fn put_off(f: &Fixture, task: &str) {
    let answer = set_as(
        f,
        None,
        task,
        &format!("o-{task}"),
        json!({ "putOff": true }),
    );
    assert_eq!(answer.0, 200, "{}", answer.1);
}

#[test]
fn names_the_first_three_open_tasks_one_waits_for_and_how_each_stands_and_counts_them_all() {
    let f = fixture();
    let task = made(&f, "a", "b");
    let done = made(&f, "b", "b");
    let [held, free, later, more] =
        ["Held", "Free", "Later", "More"].map(|title| made_titled(&f, title, title, "b"));
    given(&f, &held, "g", &f.to, "worker");
    put_off(&f, &later);
    waiting(&f, &task, &[&done, &later, &held, &free, &more]);
    finished_as(&f, &done, "f", "cancelled");
    let (_, view) = tasks(&f);
    let rows = view["lists"]["available"].as_array().unwrap();
    let row = rows.iter().find(|row| row["id"] == json!(task)).unwrap();
    assert_eq!(
        (&row["waitsOn"], &row["waitsOnCount"]),
        (
            &json!([
                { "id": later, "shortId": f.called(&later), "title": "Later", "stands": "put_off" },
                { "id": held, "shortId": f.called(&held), "title": "Held", "stands": "held" },
                { "id": free, "shortId": f.called(&free), "title": "Free", "stands": "available" },
            ]),
            &json!(4)
        )
    );
}

#[test]
fn shows_the_first_five_links_of_each_task_by_name_with_three_labels_and_counts_all_of_both() {
    let f = fixture();
    let [held, free, off, done] = ["a", "b", "c", "d"].map(|key| made(&f, key, "b"));
    given(&f, &held, "h", &f.to, "worker");
    let long = "https://code.example/lark/tree/main/a/long/way/down/431";
    for (n, (task, body)) in [
        (&held, json!({ "address": "https://code.example/0" })),
        (&held, json!({ "address": "https://code.example/1" })),
        (&held, json!({ "address": long })),
        (
            &held,
            json!({ "address": "https://code.example/2", "name": "#2",
                "labels": [{ "text": "CI failing", "tone": "danger" }, { "text": "p1" },
                    { "text": "p2" }, { "text": "p3" }, { "text": "p4" }] }),
        ),
        (
            &held,
            json!({ "address": "https://code.example/3", "labels": [{ "text": "draft" }] }),
        ),
        (
            &held,
            json!({ "address": "https://code.example/4", "name": "fourth" }),
        ),
        (&free, json!({ "address": "http://code.example/lark" })),
        (&off, json!({ "address": "https://code.example/5" })),
        (&done, json!({ "address": "https://code.example/6" })),
    ]
    .into_iter()
    .enumerate()
    {
        let answer = link_as(&f, None, task, &format!("l{n}"), &body);
        assert_eq!(answer.0, 200, "{}", answer.1);
    }
    put_off(&f, &off);
    finished_as(&f, &done, "f", "done");
    let view = tasks(&f).1;
    let row = |list: &str| {
        let row = &view["lists"][list][0];
        (row["links"].clone(), row["linkCount"].clone())
    };
    let bare = |name: &str| {
        let link = json!({ "name": name, "labels": [], "labelCount": 0 });
        (json!([link]), json!(1))
    };
    assert_eq!(
        LISTS.map(row),
        [
            (
                json!([
                    { "name": "fourth", "labels": [], "labelCount": 0 },
                    { "name": "code.example/3", "labelCount": 1,
                        "labels": [{ "text": "draft", "tone": "neutral" }] },
                    { "name": "#2", "labelCount": 5,
                        "labels": [{ "text": "CI failing", "tone": "danger" },
                            { "text": "p1", "tone": "neutral" },
                            { "text": "p2", "tone": "neutral" }] },
                    { "name": "code.example/lark/t…/a/long/way/down/431", "labels": [],
                        "labelCount": 0 },
                    { "name": "code.example/1", "labels": [], "labelCount": 0 },
                ]),
                json!(6)
            ),
            bare("code.example/lark"),
            bare("code.example/5"),
            bare("code.example/6"),
        ]
    );
}

#[test]
fn lists_a_task_put_off_apart_from_the_available_ones_until_it_is_taken_up_again() {
    let f = fixture();
    let [one, two, free] = ["a", "b", "c"].map(|key| made(&f, key, "b"));
    put_off(&f, &two);
    put_off(&f, &one);
    let lists = |view: &Value| {
        let fields = &view["fields"];
        (
            ids(view, "available"),
            fields["availableCount"].clone(),
            ids(view, "putOff"),
            fields["putOffCount"].clone(),
        )
    };
    let before = lists(&tasks(&f).1);
    let up = set_as(&f, None, &one, "u", json!({ "putOff": false }));
    assert_eq!(up.0, 200, "{}", up.1);
    given(&f, &two, "g", &f.to, "worker");
    let after = lists(&tasks(&f).1);
    assert_eq!(
        (before, after),
        (
            (
                vec![free.clone()],
                json!(1),
                vec![one.clone(), two],
                json!(2)
            ),
            (vec![one, free], json!(2), vec![], json!(0)),
        )
    );
}

#[test]
fn shows_a_task_ready_to_start_though_more_older_ones_wait_than_the_list_holds() {
    let f = fixture();
    let blocker = made(&f, "a", "b");
    given(&f, &blocker, "g", &f.to, "worker");
    let on = blocker.clone();
    sql(&f, move |db| {
        for n in 0..=AVAILABLE_SHOWN {
            let task = format!("task_{}", body(n));
            db.execute(
                "INSERT INTO tasks (id, title, brief, state, created_event_id, updated_event_id,
                   created_by) VALUES (?, 'T', '', 'open', 1, 1, 'human')",
                [&task],
            )?;
            db.execute(
                "INSERT INTO task_waits (task_id, place, waits_on) VALUES (?, 0, ?)",
                [&task, &on],
            )?;
        }
        Ok(())
    });
    let ready = made(&f, "b", "b");
    let shown = ids(&tasks(&f).1, "available");
    assert_eq!(
        (shown.len(), &shown[..2]),
        (AVAILABLE_SHOWN, &[ready, format!("task_{}", body(0))][..])
    );
    finished_as(&f, &blocker, "f", "done");
    assert_eq!(
        ids(&tasks(&f).1, "available")[0],
        format!("task_{}", body(0))
    );
}

#[test]
fn shows_tasks_that_wait_for_each_other_as_waiting_each() {
    let f = fixture();
    let [one, two, three] = ["a", "b", "c"].map(|key| made(&f, key, "b"));
    waiting(&f, &one, &[&two]);
    waiting(&f, &two, &[&three]);
    waiting(&f, &three, &[&one]);
    let (status, view) = tasks(&f);
    let on: Vec<(&Value, &Value)> = view["lists"]["available"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| (&row["id"], &row["waitsOn"][0]["id"]))
        .collect();
    assert_eq!(status, 200);
    assert_eq!(
        on,
        [
            (&json!(one), &json!(two)),
            (&json!(two), &json!(three)),
            (&json!(three), &json!(one)),
        ]
    );
}

#[test]
fn names_the_project_of_each_task_and_null_for_one_in_none() {
    let f = fixture();
    let [held, off, done] = ["a", "b", "c"].map(|key| {
        let project = Some(NameOrNone::Name("lark".to_owned()));
        let lark = f.launched(&format!("l{key}"), "worker", "~/repo", project);
        let task = made(&f, key, "b");
        let answer = assign_as(&f, None, &task, &format!("g{key}"), lark.as_str(), "worker");
        (task, granted_id(&answer))
    });
    taken_off(&f, &off.1);
    put_off(&f, &off.0);
    finished_as(&f, &done.0, "f", "done");
    let free = made(&f, "d", "b");
    let (_, view) = tasks(&f);
    let of = |list: &str| {
        let row = &view["lists"][list][0];
        (row["id"].clone(), row.get("project").cloned())
    };
    let lark = Some(json!("lark"));
    assert_eq!(
        ["held", "available", "putOff", "finished"].map(of),
        [
            (json!(held.0), lark.clone()),
            (json!(free), Some(Value::Null)),
            (json!(off.0), lark.clone()),
            (json!(done.0), lark),
        ]
    );
}

#[test]
fn cuts_a_projects_long_name_in_each_list_so_its_task_hides_no_other() {
    let f = fixture();
    let [held, free, off, done] = ["a", "b", "c", "d"].map(|key| made(&f, key, "b"));
    given(&f, &held, "g", &f.to, "worker");
    put_off(&f, &off);
    finished_as(&f, &done, "f", "done");
    sql(&f, |db| {
        db.execute("UPDATE tasks SET project = ?", ["p".repeat(50 * 1024)])
    });
    let (_, view) = tasks(&f);
    let row = |list: &str| {
        let row = &view["lists"][list][0];
        let name = row["project"].as_str().unwrap_or_default();
        (
            row["id"].clone(),
            name.starts_with("ppp"),
            name.len() <= 200,
        )
    };
    assert_eq!(
        ["held", "available", "putOff", "finished"].map(row),
        [held, free, off, done].map(|id| (json!(id), true, true))
    );
}
