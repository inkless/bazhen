//! `work.task`, as the socket and `GET /v1/views/work.task` serve it to the human.

use bazhen_daemon::layer::VIEW_BUDGET_BYTES;

use super::super::link::link_as;
use super::super::routes::{router, send};
use super::super::set::set_as;
use super::super::*;
use super::longest_short_ids;
use super::tasks::{put_off, waiting};
use crate::views::{
    BRIEF_MAX_BYTES, FINISH_NOTE_MAX_BYTES, NOTE_MAX_BYTES, SUBTASKS_SHOWN, TASK_ROWS_SHOWN,
    TASK_TITLE_MAX_BYTES, TITLE_MAX_BYTES, WAITS_SHOWN,
};
use crate::{LINK_ADDRESS_MAX_CHARS, LINK_LABELS_MAX, LINK_WORDS_MAX_CHARS, LINKS_MAX};

const LISTS: [&str; 4] = ["holders", "past", "openBelow", "notes"];

fn asked(f: &Fixture, id: &str) -> (u16, Value) {
    let path = format!("/v1/views/work.task?id={id}");
    send(f, &router(f, true), "GET", &path, None)
}

fn page(f: &Fixture, id: &str) -> Value {
    let (status, view) = asked(f, id);
    assert_eq!(status, 200, "{view}");
    view["body"].clone()
}

/// What each of a list's rows has as `key`, in order.
fn each(body: &Value, list: &str, key: &str) -> Vec<Value> {
    let rows = body["lists"][list].as_array().unwrap();
    rows.iter().map(|row| row[key].clone()).collect()
}

/// An id's body, of the one length every body has, unique to `n`.
fn body(n: usize) -> String {
    format!("{n:012x}7000a{n:015x}")
}

fn given(f: &Fixture, task: &str, key: &str, agent: &AgentId, preset: &str) -> String {
    let answer = assign_as(f, None, task, key, agent.as_str(), preset);
    assert_eq!(answer.0, 200, "{}", answer.1);
    answer.1["assignmentId"].as_str().unwrap().to_owned()
}

/// A task the human made under `parent`.
fn under(f: &Fixture, key: &str, title: &str, parent: &str) -> String {
    let asked = json!({
        "idempotencyKey": key, "title": title, "brief": "b", "parentTaskId": parent,
    });
    let answer = create_as(f, None, &asked);
    assert_eq!(answer.0, 200, "{}", answer.1);
    answer.1["taskId"].as_str().unwrap().to_owned()
}

fn finished(f: &Fixture, task: &str, key: &str, outcome: &str, note: Option<&str>) {
    let answer = finish_as(f, None, task, &finishing(key, outcome, note, false));
    assert_eq!(answer.0, 200, "{}", answer.1);
}

fn noted(f: &Fixture, task: &str, key: &str, text: &str) {
    let path = format!("/v1/tasks/{task}/notes");
    let said = json!({ "idempotencyKey": key, "text": text });
    let answer = send(f, &router(f, true), "POST", &path, Some(&said));
    assert_eq!(answer.0, 200, "{}", answer.1);
}

#[test]
fn shows_an_open_task_with_its_brief_as_written() {
    let f = fixture();
    let task = made_titled(&f, "a", "Ship the release", "Ship it.\n\n\tThen say so.");
    let view = page(&f, &task);
    assert_eq!(
        view,
        json!({
            "fields": {
                "holderCount": 0, "pastCount": 0, "subtaskCount": 0, "subtaskDoneCount": 0, "openBelowCount": 0,
                "noteCount": 0, "waitsOnCount": 0, "linkCount": 0,
            },
            "lists": {
                "task": [{
                    "id": task,
                    "shortId": "T-1",
                    "title": "Ship the release",
                    "state": "open",
                    "stands": "available",
                    "brief": "Ship it.\n\n\tThen say so.",
                    "briefCut": false,
                    "note": null,
                    "noteCut": false,
                    "createdBy": null,
                    "parentTaskId": null,
                    "parentShortId": null,
                    "parentTitle": null,
                    "project": null,
                    "lastAgentId": null,
                    "createdAt": view["lists"]["task"][0]["createdAt"],
                    "finishedAt": null,
                    "finishedBy": null,
                }],
                "links": [], "holders": [], "past": [], "subtasks": [], "openBelow": [],
                "notes": [], "waitsOn": [],
            },
        })
    );
}

#[test]
fn names_the_project_a_task_is_in_and_the_parent_it_is_part_of() {
    let f = fixture();
    let parent = made_titled(&f, "a", "Ship the release", "Ship it.");
    let task = under(&f, "b", "Fix the build", &parent);
    let named = task.clone();
    sql(&f, move |db| {
        db.execute("UPDATE tasks SET project = 'lark' WHERE id = ?", [named])
    });
    let said = |id: &str| {
        let view = page(&f, id);
        let card = &view["lists"]["task"][0];
        ["project", "parentTaskId", "parentShortId", "parentTitle"].map(|key| card[key].clone())
    };
    assert_eq!(
        [said(&task), said(&parent)],
        [
            [
                json!("lark"),
                json!(parent),
                json!("T-1"),
                json!("Ship the release"),
            ],
            [json!(null), json!(null), json!(null), json!(null)],
        ]
    );
}

#[test]
fn names_the_first_three_open_tasks_it_waits_for_and_counts_them_all() {
    let f = fixture();
    let task = made(&f, "a", "b");
    let beside = made(&f, "b", "b");
    let [done, held, free, later, more] =
        ["Done", "Held", "Free", "Later", "More"].map(|title| made_titled(&f, title, title, "b"));
    given(&f, &held, "g", &f.to, "worker");
    put_off(&f, &later);
    waiting(&f, &beside, &[&more]);
    waiting(&f, &task, &[&done, &later, &held, &free, &more]);
    finished(&f, &done, "f", "cancelled", None);
    let view = page(&f, &task);
    assert_eq!(
        (&view["lists"]["waitsOn"], &view["fields"]["waitsOnCount"]),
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
fn lists_all_a_tasks_links_whole_the_newest_first() {
    let f = fixture();
    let [task, other] = ["a", "b"].map(|key| made(&f, key, "b"));
    let long = format!("https://code.example/lark/pull/431?{}", "q".repeat(60));
    for (n, (task, body)) in [
        (
            &task,
            json!({ "address": "https://code.example/lark/pull/430" }),
        ),
        (
            &task,
            json!({ "address": long, "labels": [{ "text": "merged", "tone": "positive" }] }),
        ),
        (
            &other,
            json!({ "address": "https://code.example/lark/pull/9" }),
        ),
        (
            &task,
            json!({ "address": "https://code.example/lark/pull/432", "name": "#432",
                "labels": [{ "text": "CI failing", "tone": "danger" }, { "text": "p1" }] }),
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let answer = link_as(&f, None, task, &format!("k{n}"), &body);
        assert_eq!(answer.0, 200, "{}", answer.1);
    }
    sql(&f, |db| {
        db.execute(
            "UPDATE task_links SET not_read_since = '2026-07-04T10:00:00.000Z'
              WHERE name = '#432'",
            (),
        )
    });
    let ids = f.detail(&task).links;
    assert_eq!(
        page(&f, &task)["lists"]["links"],
        json!([
            { "id": ids[0].id, "address": "https://code.example/lark/pull/432", "name": "#432",
                "labels": [{ "text": "CI failing", "tone": "danger" },
                    { "text": "p1", "tone": "neutral" }],
                "notReadSince": "2026-07-04T10:00:00.000Z" },
            { "id": ids[1].id, "address": long, "name": null,
                "labels": [{ "text": "merged", "tone": "positive" }], "notReadSince": null },
            { "id": ids[2].id, "address": "https://code.example/lark/pull/430", "name": null,
                "labels": [], "notReadSince": null },
        ])
    );
}

#[test]
fn shows_a_finished_subtask_with_its_parent_its_owner_and_the_note_it_finished_with() {
    let f = fixture();
    let parent = made(&f, "a", "b");
    let task = under(&f, "b", "Fix the build", &parent);
    let (owned, by) = (task.clone(), f.peer.clone());
    sql(&f, move |db| {
        db.execute(
            "UPDATE tasks SET created_by = ? WHERE id = ?",
            [by.as_str(), &owned],
        )
    });
    finished(&f, &task, "c", "cancelled", Some("No need.\nIt builds."));
    let at: String = sql(&f, |db| {
        db.query_row(
            "SELECT ts FROM events WHERE type = 'task.finished'",
            (),
            |row| row.get(0),
        )
    });
    let view = page(&f, &task);
    let card = &view["lists"]["task"][0];
    assert_eq!(
        [
            "state",
            "stands",
            "note",
            "createdBy",
            "parentTaskId",
            "finishedAt",
            "finishedBy"
        ]
        .map(|key| &card[key]),
        [
            &json!("cancelled"),
            &json!(null),
            &json!("No need.\nIt builds."),
            &json!(f.peer.as_str()),
            &json!(parent),
            &json!(at),
            &json!({ "agentId": null }),
        ]
    );
}

#[test]
fn lists_who_holds_a_task_as_given_and_who_did_the_latest_to_end_first() {
    let f = fixture();
    let task = made(&f, "a", "b");
    let other = made(&f, "b", "b");
    given(&f, &other, "c", &f.to, "lead");
    let first = given(&f, &task, "d", &f.to, "worker");
    let second = given(&f, &task, "e", &f.peer, "worker");
    // Ended in the other order from the one they were given in.
    taken_off(&f, &second);
    taken_off(&f, &first);
    let lead = given(&f, &task, "h", &f.peer, "lead");
    let worker = given(&f, &task, "i", &f.to, "worker");
    let view = page(&f, &task);
    let held = |id: &str, agent: &AgentId, preset: &str| json!({ "id": id, "agentId": agent.as_str(), "preset": preset });
    let ended = |id: &str, agent: &AgentId| json!({ "id": id, "agentId": agent.as_str(), "preset": "worker", "endReason": "unassigned" });
    assert_eq!(
        (
            &view["lists"]["holders"],
            &view["lists"]["past"],
            &view["fields"]["holderCount"],
            &view["fields"]["pastCount"],
        ),
        (
            &json!([held(&lead, &f.peer, "lead"), held(&worker, &f.to, "worker")]),
            &json!([ended(&first, &f.to), ended(&second, &f.peer)]),
            &json!(2),
            &json!(2),
        )
    );
}

#[test]
fn lists_a_tasks_own_subtasks_and_every_open_one_below_it_even_under_one_done() {
    let f = fixture();
    let task = made(&f, "a", "b");
    let beside = made(&f, "b", "b");
    under(&f, "c", "Not this one's", &beside);
    let build = under(&f, "d", "Fix the build", &task);
    let docs = under(&f, "e", "Write the docs", &task);
    let flake = under(&f, "f", "Find the flake", &build);
    let done = build.clone();
    // The daemon finishes no task over an open one, but the page still says what is open.
    sql(&f, move |db| {
        db.execute("UPDATE tasks SET state = 'done' WHERE id = ?", [done])
    });
    let view = page(&f, &task);
    assert_eq!(
        (
            &view["lists"]["subtasks"],
            &view["lists"]["openBelow"],
            &view["fields"]["subtaskCount"],
            &view["fields"]["openBelowCount"],
        ),
        (
            &json!([
                {
                    "id": docs, "shortId": "T-5", "title": "Write the docs", "state": "open",
                    "stands": "available",
                },
                {
                    "id": build, "shortId": "T-4", "title": "Fix the build", "state": "done",
                    "stands": null,
                },
            ]),
            &json!([
                { "id": docs, "shortId": "T-5", "title": "Write the docs" },
                { "id": flake, "shortId": "T-6", "title": "Find the flake" },
            ]),
            &json!(2),
            &json!(2),
        )
    );
}

#[test]
fn lists_more_subtasks_than_other_rows_the_open_ones_first_and_counts_those_done() {
    let f = fixture();
    let task = made(&f, "a", "b");
    let parent = task.clone();
    sql(&f, move |db| {
        for n in 1..=30_usize {
            let state = match n {
                1..=24 => "done",
                25 => "cancelled",
                _ => "open",
            };
            db.execute(
                "INSERT INTO tasks (id, title, brief, state, parent_task_id, created_event_id,
                   updated_event_id, created_by) VALUES (?, 't', '', ?, ?, ?, 1, 'human')",
                (
                    format!("task_{}", body(n)),
                    state,
                    &parent,
                    i64::try_from(n).unwrap(),
                ),
            )?;
        }
        Ok(())
    });
    let view = page(&f, &task);
    let listed: Vec<Value> = (26..=30)
        .chain(1..=25)
        .map(|n| json!(format!("task_{}", body(n))))
        .collect();
    assert_eq!(
        (
            each(&view, "subtasks", "id"),
            &view["fields"]["subtaskCount"],
            &view["fields"]["subtaskDoneCount"],
        ),
        (listed, &json!(30), &json!(24))
    );
}

#[test]
fn says_where_an_open_task_and_each_of_its_open_subtasks_stand() {
    let f = fixture();
    let task = made(&f, "a", "b");
    let [taken, later, free, both] =
        ["Taken", "Later", "Free", "Both"].map(|title| under(&f, title, title, &task));
    for id in [&later, &both] {
        let answer = set_as(&f, None, id, &format!("o-{id}"), json!({ "putOff": true }));
        assert_eq!(answer.0, 200, "{}", answer.1);
    }
    given(&f, &taken, "g", &f.to, "worker");
    given(&f, &both, "h", &f.peer, "worker");
    let stands = |id: &str| each(&page(&f, id), "task", "stands");
    assert_eq!(
        (
            each(&page(&f, &task), "subtasks", "stands"),
            [&taken, &later, &free].map(|id| stands(id)),
        ),
        (
            ["held", "put_off", "available", "held"]
                .map(Value::from)
                .to_vec(),
            ["held", "put_off", "available"].map(|stands| vec![json!(stands)]),
        )
    );
}

#[test]
fn lists_a_tasks_notes_the_newest_first_by_who_wrote_each() {
    let f = fixture();
    let task = made(&f, "a", "b");
    let other = made(&f, "b", "b");
    noted(&f, &other, "c", "Not this one's.");
    noted(&f, &task, "d", "Start with the build.");
    let (on, by) = (task.clone(), f.to.clone());
    sql(&f, move |db| {
        db.execute(
            "INSERT INTO task_notes (event_id, task_id, agent_session_id, author_role, text,
               at)
             VALUES (1000000, ?, ?, 'worker', 'Half done.' || char(10) || 'The docs are left.',
               '2026-12-22T11:40:00.000Z')",
            [&on, by.as_str()],
        )
    });
    let view = page(&f, &task);
    let humans = &view["lists"]["notes"][1];
    assert_eq!(
        (&view["lists"]["notes"], &view["fields"]["noteCount"]),
        (
            &json!([
                {
                    "id": "1000000",
                    "agentId": f.to.as_str(),
                    "preset": "worker",
                    "text": "Half done.\nThe docs are left.",
                    "textCut": false,
                    "at": "2026-12-22T11:40:00.000Z",
                },
                {
                    "id": humans["id"],
                    "agentId": null,
                    "preset": null,
                    "text": "Start with the build.",
                    "textCut": false,
                    "at": humans["at"],
                },
            ]),
            &json!(2)
        )
    );
}

#[test]
fn answers_an_id_no_task_has_as_not_found_and_one_that_is_no_tasks_as_refused() {
    let f = fixture();
    made(&f, "a", "b");
    let answers = [
        "task_019b45d24da87000a000000000000001",
        "nonsense",
        f.to.as_str(),
    ]
    .map(|id| {
        let (status, body) = asked(&f, id);
        (status, body["error"].clone())
    });
    assert_eq!(
        answers,
        [
            (404, json!("not_found")),
            (400, json!("invalid_request")),
            (400, json!("invalid_request")),
        ]
    );
}

/// Quotes, which JSON writes as two bytes each, at more than a text's cap of `max`.
fn quotes(max: usize) -> String {
    "\"".repeat(max)
}

/// Gives `task` as many links as one can have, and `rows` in each list of its page but the tasks it
/// waits for, which are one more than are shown, each as long as it can be.
fn fill(db: &rusqlite::Connection, task: &str, rows: usize) -> rusqlite::Result<()> {
    let words = "\u{1f600}".repeat(LINK_WORDS_MAX_CHARS);
    for n in 0..LINKS_MAX {
        db.execute(
            "INSERT INTO task_links (id, task_id, address, name, labels,
               created_event_id, updated_event_id, not_read_since)
             VALUES (?, ?, ?, ?, ?, 1, ?, '2026-07-04T10:00:00.000Z')",
            (
                format!("link_{}", body(n)),
                task,
                format!("{:a<LINK_ADDRESS_MAX_CHARS$}", format!("https://{n}")),
                &words,
                json!(vec![
                    json!({ "text": words, "tone": "attention" });
                    LINK_LABELS_MAX
                ])
                .to_string(),
                i64::try_from(n).unwrap(),
            ),
        )?;
    }
    for n in 1..=rows {
        db.execute(
            "INSERT INTO tasks (id, title, brief, state, parent_task_id, created_event_id,
               updated_event_id, created_by) VALUES (?, ?, '', 'open', ?, 1, 1, 'human')",
            (format!("task_{}", body(n)), quotes(TITLE_MAX_BYTES), task),
        )?;
        for (at, state, reason) in [(0, "active", None), (1, "ended", Some("task_finished"))] {
            let id = body(n * 2 + at);
            db.execute(
                "INSERT INTO assignments (id, task_id, agent_session_id, role, state,
                   end_reason, created_event_id, updated_event_id)
                 VALUES (?, ?, ?, ?, ?, ?, 1, 1)",
                (
                    format!("asgn_{id}"),
                    task,
                    format!("agent_{id}"),
                    "r".repeat(32),
                    state,
                    reason,
                ),
            )?;
        }
        db.execute(
            "INSERT INTO task_notes (event_id, task_id, agent_session_id, author_role, text,
               at) VALUES (?, ?, ?, ?, ?, '2026-12-22T11:40:00.000Z')",
            (
                i64::try_from(9_000_000_000_000_000 + n).unwrap(),
                task,
                format!("agent_{}", body(n)),
                "r".repeat(32),
                quotes(NOTE_MAX_BYTES),
            ),
        )?;
    }
    for n in 1..=WAITS_SHOWN + 1 {
        db.execute(
            "INSERT INTO task_waits (task_id, place, waits_on) VALUES (?, ?, ?)",
            (task, i64::try_from(n).unwrap(), format!("task_{}", body(n))),
        )?;
    }
    Ok(())
}

#[test]
fn keeps_its_largest_body_within_a_layer_views_budget_saying_what_it_cut_and_counting_all() {
    let f = fixture();
    let past = SUBTASKS_SHOWN + 1;
    let id = format!("task_{}", body(0));
    let task = id.clone();
    sql(&f, move |db| {
        let parent = format!("task_{}", body(1_000));
        db.execute(
            "INSERT INTO tasks (id, title, brief, state, created_event_id, updated_event_id,
               created_by) VALUES (?, ?, '', 'open', 1, 1, 'human')",
            (&parent, quotes(TITLE_MAX_BYTES)),
        )?;
        db.execute(
            "INSERT INTO tasks (id, title, brief, note, state, created_by, parent_task_id,
               project, created_event_id, updated_event_id, finished_at, finished_by)
             VALUES (?1, ?2, ?3, ?4, 'cancelled', ?5, ?6, ?7, 1, 1,
               '2026-12-22T11:40:00.000Z', ?5)",
            (
                &task,
                quotes(TASK_TITLE_MAX_BYTES),
                quotes(BRIEF_MAX_BYTES),
                quotes(FINISH_NOTE_MAX_BYTES),
                format!("agent_{}", body(0)),
                parent,
                quotes(TITLE_MAX_BYTES),
            ),
        )?;
        fill(db, &task, past)?;
        longest_short_ids(db)
    });
    let view = page(&f, &id);
    let card = &view["lists"]["task"][0];
    // As JSON writes it, less the quotes around it.
    let written = |text: &Value| text.to_string().len() - 2;
    let bytes = view.to_string().len();
    assert_eq!(
        (
            LISTS.map(|list| each(&view, list, "id").len()),
            each(&view, "waitsOn", "id").len(),
            &view["fields"],
            [
                &card["title"],
                &card["brief"],
                &card["note"],
                &card["parentTitle"],
                &card["project"],
            ]
            .map(written),
            [&card["briefCut"], &card["noteCut"]],
            written(&view["lists"]["notes"][0]["text"]),
            &view["lists"]["notes"][0]["textCut"],
        ),
        (
            [TASK_ROWS_SHOWN; 4],
            WAITS_SHOWN,
            &json!({
                "holderCount": past, "pastCount": past, "subtaskCount": past,
                "subtaskDoneCount": 0,
                "openBelowCount": past, "noteCount": past,
                "waitsOnCount": WAITS_SHOWN + 1, "linkCount": LINKS_MAX,
            }),
            [
                TASK_TITLE_MAX_BYTES,
                BRIEF_MAX_BYTES,
                FINISH_NOTE_MAX_BYTES,
                TITLE_MAX_BYTES,
                TITLE_MAX_BYTES,
            ],
            [&json!(true), &json!(true)],
            NOTE_MAX_BYTES,
            &json!(true),
        )
    );
    // The newest of links that are each as long as it may be: about as many as before the rest.
    let links = each(&view, "links", "id");
    assert!((6..LINKS_MAX).contains(&links.len()), "{}", links.len());
    // As many subtasks as any other row, and more only of what the links left.
    let subtasks = each(&view, "subtasks", "id").len();
    assert!(
        (TASK_ROWS_SHOWN..SUBTASKS_SHOWN).contains(&subtasks),
        "{subtasks}"
    );
    assert_eq!(links[0], format!("link_{}", body(LINKS_MAX - 1)));
    assert!(bytes <= VIEW_BUDGET_BYTES, "{bytes} bytes");
}

#[test]
fn shows_every_link_of_a_task_with_as_many_labels_as_one_can_have_beside_an_ordinary_brief() {
    let f = fixture();
    let task = made_titled(&f, "a", "Ship the release", &"Ship it. ".repeat(1_000));
    let labels = vec![json!({ "text": "changes requested", "tone": "attention" }); LINK_LABELS_MAX];
    for n in 0..LINKS_MAX {
        let address = format!("https://code.example/a-longer-name/lark/pull/{n}");
        let link = json!({ "address": address, "name": format!("#{n}"), "labels": labels });
        assert_eq!(link_as(&f, None, &task, &format!("k{n}"), &link).0, 200);
    }
    let view = page(&f, &task);
    let names: Vec<_> = (0..LINKS_MAX)
        .rev()
        .map(|n| json!(format!("#{n}")))
        .collect();
    assert_eq!(
        (each(&view, "links", "name"), &view["fields"]["linkCount"]),
        (names, &json!(LINKS_MAX))
    );
}

#[test]
fn sends_an_open_tasks_page_each_change_to_it_as_it_commits() {
    let f = fixture();
    let task = made(&f, "a", "b");
    let socket = f.try_views_socket(&[crate::layer()]).unwrap();
    f.say(
        &socket,
        &json!({
            "type": "open", "sub": 1, "gen": 1, "view": "work.task", "args": { "id": task },
        }),
    );
    // Each list a frame puts a row in or drops one from.
    let moves = || {
        let frame = f.heard(&socket).unwrap_or_default();
        let ops = frame["ops"].as_array().cloned().unwrap_or_default();
        let mut moved: Vec<String> = ops
            .iter()
            .filter(|op| op["op"] != "set")
            .map(|op| format!("{} {}", op["op"], op["list"]).replace('"', ""))
            .collect();
        moved.sort();
        moved
    };
    let opened = f.heard(&socket).unwrap_or_default();
    noted(&f, &task, "b", "Start with the build.");
    let note = moves();
    let assignment = given(&f, &task, "c", &f.to, "worker");
    let held = moves();
    taken_off(&f, &assignment);
    let ended = moves();
    finished(&f, &task, "e", "done", None);
    let done = moves();
    assert_eq!(
        (each(&opened["body"], "task", "id"), note, held, ended, done),
        (
            vec![json!(task)],
            vec!["put notes".to_owned()],
            // The card says who was last on it, and where it stands.
            vec!["put holders".to_owned(), "put task".to_owned()],
            vec![
                "drop holders".to_owned(),
                "put past".to_owned(),
                "put task".to_owned(),
            ],
            vec!["put task".to_owned()],
        )
    );
}
