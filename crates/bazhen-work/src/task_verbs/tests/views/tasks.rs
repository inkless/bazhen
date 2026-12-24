//! `work.tasks`, as the socket and `GET /v1/views/work.tasks` serve it to the human.

use bazhen_daemon::layer::VIEW_BUDGET_BYTES;

use super::super::delegate::{delegate_as, delegating, led, subtask};
use super::super::routes::{router, send};
use super::super::*;
use crate::views::{AVAILABLE_SHOWN, FINISHED_SHOWN, HELD_SHOWN, HOLDERS_SHOWN, TITLE_MAX_BYTES};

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

fn given(f: &Fixture, task: &str, key: &str, agent: &AgentId, role: &str) {
    let answer = assign_as(f, None, task, key, agent.as_str(), role);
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
    assert_eq!(unassign_as(&f, None, &once, "e", &ended).0, 200);
    given(&f, &held, "f", &f.to, "lead");
    given(&f, &held, "g", &f.peer, "worker");
    let (owned, by) = (once.clone(), f.peer.clone());
    sql(&f, move |db| {
        db.execute(
            "UPDATE tasks SET owner_agent_id = ? WHERE id = ?",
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
                "fields": { "heldCount": 1, "availableCount": 2, "finishedCount": 0 },
                "lists": {
                    "held": [{
                        "id": held,
                        "title": "Ship the release",
                        "holders": [
                            { "agentId": f.to.as_str(), "role": "lead" },
                            { "agentId": f.peer.as_str(), "role": "worker" },
                        ],
                        "holderCount": 2,
                    }],
                    "available": [
                        {
                            "id": free,
                            "title": "Fix the build",
                            "ownerAgentId": null,
                            "createdAt": made_at(0),
                        },
                        {
                            "id": once,
                            "title": "Test the build",
                            "ownerAgentId": f.peer.as_str(),
                            "createdAt": made_at(1),
                        },
                    ],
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
    let sub = subtask(&delegate_as(
        &f,
        Some(&f.to),
        &delegating("d", f.peer.as_str(), "worker", None),
    ));
    let held = &tasks(&f).1["lists"]["held"];
    assert_eq!(
        [&held[0], &held[1]].map(|row| (&row["id"], row.get("parentTaskId"))),
        [(&json!(parent), None), (&json!(sub), Some(&json!(parent)))]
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

#[test]
fn keeps_its_largest_body_within_a_layer_views_budget_showing_the_first_of_each_and_counting_all() {
    let f = fixture();
    let (held, free, over) = (HELD_SHOWN + 1, AVAILABLE_SHOWN + 1, FINISHED_SHOWN + 1);
    sql(&f, move |db| {
        for n in 0..held + free + over {
            let task = format!("task_{}", body(n));
            let finished = n >= held + free;
            db.execute(
                "INSERT INTO tasks (id, title, brief, state, owner_agent_id, parent_task_id,
                   created_event_id, updated_event_id, created_by, finished_at)
                 VALUES (?1, ?2, '', ?3, ?4, ?1, 1, 1, 'human',
                   iif(?5, strftime('%Y-%m-%dT%H:%M:%fZ', 'now'), NULL))",
                (
                    &task,
                    "\"".repeat(200),
                    if finished { "cancelled" } else { "open" },
                    format!("agent_{}", body(n)),
                    finished,
                ),
            )?;
            for holder in 0..if n < held { HOLDERS_SHOWN + 1 } else { 0 } {
                let id = body(n * 10 + holder);
                db.execute(
                    "INSERT INTO assignments (id, task_id, agent_session_id, role, state,
                       created_event_id, updated_event_id) VALUES (?, ?, ?, ?, 'active', 1, 1)",
                    (
                        format!("asgn_{id}"),
                        &task,
                        format!("agent_{id}"),
                        "r".repeat(32),
                    ),
                )?;
            }
        }
        Ok(())
    });
    let (status, view) = tasks(&f);
    let row = &view["lists"]["held"][0];
    let shown = ["held", "available", "finished"].map(|list| ids(&view, list).len());
    let bytes = view.to_string().len();
    assert_eq!(
        (
            status,
            shown,
            &view["fields"],
            row["holders"].as_array().unwrap().len(),
            &row["holderCount"],
            // As JSON writes it, less the quotes around it.
            row["title"].to_string().len() - 2,
            &ids(&view, "held")[0],
        ),
        (
            200,
            [HELD_SHOWN, AVAILABLE_SHOWN, FINISHED_SHOWN],
            &json!({ "heldCount": held, "availableCount": free, "finishedCount": over }),
            HOLDERS_SHOWN,
            &json!(HOLDERS_SHOWN + 1),
            TITLE_MAX_BYTES,
            &format!("task_{}", body(0)),
        )
    );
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
