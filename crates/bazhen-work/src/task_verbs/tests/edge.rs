//! The layer's routes against the edge: each planted case of a request they serve, sent to its
//! route, is refused as invalid exactly where `EdgeCheck` refuses it, as the core's routes are.

use super::*;

const TASK_PATH: &str = "/v1/tasks/task_0190c3b2a1d47a3b8c1d2e3f4a5b6c7d";

/// Each message the layer's routes read, and the path it is posted to.
/// `POST /v1/roles/{role}/agents` is left out: every case of a launch the edge takes either
/// names a role, which that route refuses as the path's, or starts a launch, which refuses a
/// folder that doesn't exist. Its own refusals are in `routes.rs`.
fn routes() -> Vec<(&'static str, String)> {
    vec![
        ("CreateTaskRequest", "/v1/tasks".to_owned()),
        ("AddTaskNoteRequest", format!("{TASK_PATH}/notes")),
        ("AssignTaskRequest", format!("{TASK_PATH}/assign")),
        ("BroadcastMessageRequest", format!("{TASK_PATH}/messages")),
        ("UnassignTaskRequest", format!("{TASK_PATH}/unassign")),
        ("FinishTaskRequest", format!("{TASK_PATH}/finish")),
        ("ReopenTaskRequest", format!("{TASK_PATH}/reopen")),
        ("DelegateTaskRequest", "/v1/tasks/delegate".to_owned()),
        ("EscalateRequest", "/v1/escalations".to_owned()),
        ("WaitRequest", "/v1/waits".to_owned()),
    ]
}

/// Whether the layer judges `case`: any of its routes' messages, and of the waits, one on a task.
fn the_layer_s(case: &Value) -> bool {
    let body: Value =
        serde_json::from_str(case["body"].as_str().unwrap_or_default()).unwrap_or(Value::Null);
    case["schema"] != "WaitRequest" || body["condition"]["on"] == "task"
}

#[test]
fn each_route_refuses_as_invalid_what_the_edge_refuses_and_nothing_it_takes() {
    let f = fixture();
    let routes = routes();
    let routes: Vec<(&str, &str)> = routes.iter().map(|(m, p)| (*m, p.as_str())).collect();
    let found = f
        .try_edge_disagreements(&[crate::layer()], &routes, the_layer_s)
        .unwrap();
    assert!(found.is_empty(), "{}", found.join("\n"));
}
