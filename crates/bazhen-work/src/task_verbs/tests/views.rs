//! The layer's views as the socket serves them to the human, beside the core's.

use bazhen_daemon::layer::VIEW_BUDGET_BYTES;

use super::routes::{router, send};
use super::*;
use crate::views::{ASSIGNMENTS_SHOWN, TITLE_MAX_BYTES};

mod held;
mod task;
mod tasks;

/// Gives each task the longest short id one can have.
fn longest_short_ids(db: &rusqlite::Connection) -> rusqlite::Result<()> {
    db.execute(
        "UPDATE tasks SET short_prefix = 'WXYZ', short_number = 999000000 + rowid",
        (),
    )?;
    Ok(())
}

/// The `work.assignments` view as `GET /v1/views/work.assignments` answers it.
fn assignments(f: &Fixture) -> (u16, Value) {
    send(
        f,
        &router(f, true),
        "GET",
        "/v1/views/work.assignments",
        None,
    )
}

#[test]
fn shows_the_assignments_in_force_by_agent_then_as_given_with_the_tasks_open() {
    let f = fixture();
    let fix = made(&f, "a", "It fails.");
    let ship = made_titled(&f, "b", "Ship the release", "Ship it.");
    let given = |task: &str, key: &str, agent: &AgentId, preset: &str| {
        let answer = assign_as(&f, None, task, key, agent.as_str(), preset);
        assert_eq!(answer.0, 200, "{}", answer.1);
        answer.1["assignmentId"].as_str().unwrap().to_owned()
    };
    let shipping = given(&ship, "c", &f.peer, "worker");
    let fixing = given(&fix, "d", &f.to, "worker");
    let leading = given(&ship, "e", &f.to, "lead");
    let ended = given(&fix, "f", &f.peer, "lead");
    // The agent's assignment of the lower id given after its other, so its id's order isn't the
    // order they were given in.
    let lower = fixing.clone().min(leading.clone());
    let tabbed = fix.clone();
    sql(&f, move |db| {
        db.execute(
            "UPDATE assignments SET state = 'ended' WHERE id = ?",
            [ended],
        )?;
        db.execute(
            "UPDATE assignments SET created_event_id = 1000000 WHERE id = ?",
            [lower],
        )?;
        db.execute(
            "UPDATE tasks SET title = 'Fix\tthe build' WHERE id = ?",
            [tabbed],
        )
    });
    sql(&f, |db| {
        db.execute(
            "UPDATE tasks SET short_prefix = 'LK', short_number = 214 WHERE title = 'Ship the release'",
            (),
        )?;
        db.execute(
            "UPDATE tasks SET short_prefix = NULL, short_number = NULL WHERE title != 'Ship the release'",
            (),
        )
    });
    let row = |id: &str, agent: &AgentId, task: &str, title: &str, preset: &str| {
        let short_id = (task == ship).then_some("LK-214");
        json!({ "id": id, "agentId": agent.as_str(), "taskId": task, "shortId": short_id, "title": title, "preset": preset })
    };
    let fixing_row = row(&fixing, &f.to, &fix, "Fix the build", "worker");
    let leading_row = row(&leading, &f.to, &ship, "Ship the release", "lead");
    let to = if fixing < leading {
        [leading_row, fixing_row]
    } else {
        [fixing_row, leading_row]
    };
    let peer = [row(&shipping, &f.peer, &ship, "Ship the release", "worker")];
    let rows: Vec<Value> = if f.to.as_str() < f.peer.as_str() {
        to.into_iter().chain(peer).collect()
    } else {
        peer.into_iter().chain(to).collect()
    };
    let (status, view) = assignments(&f);
    assert_eq!(
        (status, &view["body"]),
        (
            200,
            &json!({
                "fields": { "openTasks": 2, "assignmentCount": 3 },
                "lists": { "assignments": rows },
            })
        ),
        "{view}"
    );
}

#[test]
fn keeps_its_largest_body_within_a_layer_views_budget_showing_the_first_and_counting_all() {
    let f = fixture();
    let past = ASSIGNMENTS_SHOWN + 1;
    sql(&f, move |db| {
        for n in 0..past {
            // An id's body, of the one length every body has, unique to `n`.
            let body = format!("{n:012x}7000a{n:015x}");
            let task = format!("task_{body}");
            db.execute(
                "INSERT INTO tasks (id, title, brief, state, created_event_id, updated_event_id,
                   created_by) VALUES (?, ?, '', 'open', 1, 1, 'human')",
                (&task, "\"".repeat(TITLE_MAX_BYTES)),
            )?;
            db.execute(
                "INSERT INTO assignments (id, task_id, agent_session_id, role, state,
                   created_event_id, updated_event_id) VALUES (?, ?, ?, ?, 'active', 1, 1)",
                (
                    format!("asgn_{body}"),
                    &task,
                    format!("agent_{body}"),
                    "r".repeat(32),
                ),
            )?;
        }
        longest_short_ids(db)
    });
    let (status, view) = assignments(&f);
    let rows = view["body"]["lists"]["assignments"].as_array().unwrap();
    // As JSON writes it, less the quotes around it.
    let title = rows[0]["title"].to_string().len() - 2;
    let bytes = view["body"].to_string().len();
    assert_eq!(
        (status, rows.len(), &view["body"]["fields"], title),
        (
            200,
            ASSIGNMENTS_SHOWN,
            &json!({ "openTasks": past, "assignmentCount": past }),
            TITLE_MAX_BYTES
        )
    );
    assert!(bytes <= VIEW_BUDGET_BYTES, "{bytes} bytes");
}

#[test]
fn sends_an_open_assignments_view_an_assignment_given_then_ended_as_each_commits() {
    let f = fixture();
    let task = made_titled(&f, "a", "Ship the release", "Ship it.");
    let socket = f.try_views_socket(&[crate::layer()]).unwrap();
    f.say(
        &socket,
        &json!({ "type": "open", "sub": 1, "gen": 1, "view": "work.assignments" }),
    );
    // Each frame as it is sent, less the event it is as of.
    let heard = || {
        let mut frame = f.heard(&socket).unwrap_or_default();
        if let Some(frame) = frame.as_object_mut() {
            frame.remove("at");
        }
        frame
    };
    let opened = heard();
    let given = assign_as(&f, None, &task, "b", f.to.as_str(), "worker");
    let put = heard();
    let assignment = given.1["assignmentId"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    taken_off(&f, &assignment);
    let dropped = heard();
    let changes = |ops: Value| json!({ "type": "changes", "sub": 1, "gen": 1, "ops": ops });
    assert_eq!(
        (given.0, opened, put, dropped),
        (
            200,
            json!({
                "type": "view", "sub": 1, "gen": 1,
                "body": {
                    "fields": { "openTasks": 1, "assignmentCount": 0 },
                    "lists": { "assignments": [] },
                },
            }),
            changes(json!([
                { "op": "set", "field": "assignmentCount", "value": 1 },
                {
                    "op": "put",
                    "list": "assignments",
                    "row": {
                        "id": assignment,
                        "agentId": f.to.as_str(),
                        "taskId": task,
                        "shortId": f.called(&task),
                        "title": "Ship the release",
                        "preset": "worker",
                    },
                },
            ])),
            changes(json!([
                { "op": "set", "field": "assignmentCount", "value": 0 },
                { "op": "drop", "list": "assignments", "id": assignment },
            ])),
        )
    );
}
