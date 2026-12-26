//! What the layer adds to `/v1/state`: its tasks and its assignments.

use super::routes::{router, send};
use super::*;

#[test]
fn adds_its_tasks_and_assignments_to_v1_state_each_in_the_order_it_was_made() {
    let f = fixture();
    let ship = made_titled(&f, "a", "Ship the release", "Ship it.");
    let fix = made(&f, "b", "It fails.");
    let given = |task: &str, key: &str, agent: &AgentId, preset: &str| {
        let answer = assign_as(&f, None, task, key, agent.as_str(), preset);
        assert_eq!(answer.0, 200, "{}", answer.1);
        answer.1["assignmentId"].as_str().unwrap().to_owned()
    };
    let shipping = given(&ship, "c", &f.peer, "worker");
    let leading = given(&fix, "d", &f.to, "lead");
    // The task and the assignment with the lesser id are each recorded as made last, so the
    // order they were made in is never the order of their ids, which two made in the same
    // millisecond take at random.
    let mut tasks_made = [
        json!([ship, "Ship the release", "open"]),
        json!([fix, "Fix the build", "open"]),
    ];
    let mut assignments_made = [
        json!([shipping, ship, f.peer.as_str(), "worker", "active"]),
        json!([leading, fix, f.to.as_str(), "lead", "active"]),
    ];
    let by_id_last_first = |a: &Value, b: &Value| b[0].as_str().cmp(&a[0].as_str());
    tasks_made.sort_by(by_id_last_first);
    assignments_made.sort_by(by_id_last_first);
    let late_task = tasks_made[1][0].as_str().unwrap().to_owned();
    let late_assignment = assignments_made[1][0].as_str().unwrap().to_owned();
    sql(&f, move |db| {
        db.execute(
            "UPDATE tasks SET created_event_id = 1000000 WHERE id = ?",
            [late_task],
        )?;
        db.execute(
            "UPDATE assignments SET created_event_id = 1000000 WHERE id = ?",
            [late_assignment],
        )
    });
    let (status, state) = send(&f, &router(&f, true), "GET", "/v1/state", None);
    let tasks: Vec<Value> = state["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|task| json!([task["id"], task["title"], task["state"]]))
        .collect();
    let assignments: Vec<Value> = state["assignments"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| json!([a["id"], a["taskId"], a["agentId"], a["preset"], a["state"]]))
        .collect();
    assert_eq!(
        (status, tasks, assignments),
        (200, tasks_made.to_vec(), assignments_made.to_vec()),
        "{state}"
    );
}
