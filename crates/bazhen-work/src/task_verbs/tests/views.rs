//! The layer's views as the socket serves them to the human, beside the core's.

use bazhen_daemon::layer::VIEW_BUDGET_BYTES;

use super::routes::{router, send};
use super::*;
use crate::views::{ASSIGNMENTS_SHOWN, TITLE_MAX_BYTES};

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
    let ship = made(&f, "b", "Ship it.");
    let given = |task: &str, key: &str, agent: &AgentId, role: &str| {
        let answer = assign_as(&f, None, task, key, agent.as_str(), role);
        assert_eq!(answer.0, 200, "{}", answer.1);
        answer.1["assignmentId"].as_str().unwrap().to_owned()
    };
    let shipping = given(&ship, "c", &f.peer, "worker");
    let fixing = given(&fix, "d", &f.to, "worker");
    let leading = given(&ship, "e", &f.to, "lead");
    let ended = given(&fix, "f", &f.peer, "lead");
    let tabbed = fix.clone();
    sql(&f, move |db| {
        db.execute(
            "UPDATE assignments SET state = 'ended' WHERE id = ?",
            [ended],
        )?;
        db.execute(
            "UPDATE tasks SET title = 'Fix\tthe build' WHERE id = ?",
            [tabbed],
        )
    });
    let row = |id: &str, agent: &AgentId, task: &str, title: &str, role: &str| json!({ "id": id, "agentId": agent.as_str(), "taskId": task, "title": title, "role": role });
    let to = [
        row(&fixing, &f.to, &fix, "Fix the build", "worker"),
        row(&leading, &f.to, &ship, "Fix the build", "lead"),
    ];
    let peer = [row(&shipping, &f.peer, &ship, "Fix the build", "worker")];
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
            let task = format!("task_{n:032x}");
            db.execute(
                "INSERT INTO tasks (id, title, brief, state, created_event_id, updated_event_id,
                   created_by) VALUES (?, ?, '', 'open', 1, 1, 'human')",
                (&task, "\"".repeat(TITLE_MAX_BYTES)),
            )?;
            db.execute(
                "INSERT INTO assignments (id, task_id, agent_session_id, role, state,
                   created_event_id, updated_event_id) VALUES (?, ?, ?, ?, 'active', 1, 1)",
                (
                    format!("asgn_{n:032x}"),
                    &task,
                    format!("agent_{n:032x}"),
                    "r".repeat(32),
                ),
            )?;
        }
        Ok(())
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
