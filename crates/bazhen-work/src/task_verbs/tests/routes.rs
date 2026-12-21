//! The layer's routes as the socket serves them to the human, beside the core's: what each makes
//! of a request it can't read, and what each refuses on a daemon that runs no terminals. Ported
//! from the core's route tests, from when the core served them.

use axum::Router;
use axum::body::Body;
use axum::http::Request;
use tower::ServiceExt as _;

use super::*;

/// The socket's router over `f`'s daemon, the work layer's routes served through its agents, or
/// through none, as a daemon that runs no terminals serves them.
fn router(f: &Fixture, served: bool) -> Router {
    f.try_socket_router(&[crate::layer()], served).unwrap()
}

/// What `router` answers the human's `method` on `path`, with `body` as JSON when there is one:
/// its status, and its JSON, or its text as a string where it isn't JSON.
fn send(
    f: &Fixture,
    router: &Router,
    method: &str,
    path: &str,
    body: Option<&Value>,
) -> (u16, Value) {
    let request = Request::builder()
        .method(method)
        .uri(path)
        .header("content-type", "application/json")
        .body(body.map_or_else(Body::empty, |body| Body::from(body.to_string())))
        .unwrap();
    let response = f.runtime.block_on(router.clone().oneshot(request)).unwrap();
    let status = response.status().as_u16();
    let bytes = f
        .runtime
        .block_on(axum::body::to_bytes(response.into_body(), 1 << 20))
        .unwrap();
    let answer = serde_json::from_slice(&bytes)
        .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into_owned()));
    (status, answer)
}

/// A refusal as the routes answer one.
fn refusal(error: &str, message: &str) -> Value {
    json!({ "error": error, "message": message })
}

#[test]
fn makes_a_task_for_the_human_once_per_key_and_refuses_the_key_for_another() {
    let f = fixture();
    let socket = router(&f, true);
    let ask = json!({ "idempotencyKey": "a", "title": " Ship ", "brief": "b" });
    let (status, made) = send(&f, &socket, "POST", "/v1/tasks", Some(&ask));
    assert_eq!(status, 200, "{made}");
    let task = made["taskId"].as_str().unwrap().to_owned();
    let child = json!({ "idempotencyKey": "b", "title": "C", "brief": "b", "parentTaskId": task });
    let other = json!({ "idempotencyKey": "a", "title": "Ship", "brief": "else" });
    let under = send(&f, &socket, "POST", "/v1/tasks", Some(&child));
    assert_eq!(
        (
            TaskId::parse(&task).is_some(),
            made["assignmentId"].clone(),
            made["eventIds"].as_array().map(Vec::len),
            send(&f, &socket, "POST", "/v1/tasks", Some(&ask)),
            under.0,
            send(&f, &socket, "POST", "/v1/tasks", Some(&other)),
        ),
        (
            true,
            Value::Null,
            Some(1),
            (200, made.clone()),
            200,
            (
                409,
                refusal(
                    "conflict",
                    "idempotency key a was first used for a different request"
                )
            ),
        )
    );
}

#[test]
fn makes_a_task_whose_title_and_brief_are_astral_text_at_their_bounds() {
    let f = fixture();
    let socket = router(&f, true);
    let emoji = |n: usize| "\u{1f600}".repeat(n);
    let ask = |key: &str, title: String, brief: String| {
        let body = json!({ "idempotencyKey": key, "title": title, "brief": brief });
        let (status, answer) = send(&f, &socket, "POST", "/v1/tasks", Some(&body));
        (status, answer["error"].clone())
    };
    assert_eq!(
        [
            ask("t", emoji(200), "b".to_owned()),
            ask("b", "T".to_owned(), emoji(20_000)),
            ask("t2", emoji(201), "b".to_owned()),
            ask("b2", "T".to_owned(), emoji(20_001)),
        ],
        [
            (200, Value::Null),
            (200, Value::Null),
            (400, json!("invalid_request")),
            (400, json!("invalid_request")),
        ]
    );
}

#[test]
fn refuses_a_task_it_cant_make_as_the_typescript_daemon_does() {
    let f = fixture();
    let socket = router(&f, true);
    let unserved = router(&f, false);
    let missing = "task_01900000000070008000000000000009";
    let ask = |key: &str, more: Value| {
        let mut body = json!({ "idempotencyKey": key, "title": "T", "brief": "b" });
        body.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        body
    };
    let no_parent = send(
        &f,
        &socket,
        "POST",
        "/v1/tasks",
        Some(&ask("a", json!({ "parentTaskId": missing }))),
    );
    let (_, made) = send(&f, &socket, "POST", "/v1/tasks", Some(&ask("b", json!({}))));
    let parent = made["taskId"].as_str().unwrap().to_owned();
    sql(&f, move |db| {
        db.execute(
            "UPDATE tasks SET state = 'cancelled' WHERE id = ?",
            [&parent],
        )
    });
    let under = json!({ "parentTaskId": made["taskId"] });
    let grant = json!({ "assign": { "agentId": "reviewer-1", "role": "worker" } });
    // The agent is read before the terminals are: none of that name is refused as none.
    let invalid = send(
        &f,
        &socket,
        "POST",
        "/v1/tasks",
        Some(&ask("e", json!({ "brief": "" }))),
    );
    assert_eq!(
        (
            no_parent,
            send(&f, &socket, "POST", "/v1/tasks", Some(&ask("c", under))),
            send(&f, &unserved, "POST", "/v1/tasks", Some(&ask("d", grant))),
            (invalid.0, invalid.1["error"].clone()),
        ),
        (
            (404, refusal("not_found", &format!("no task {missing}"))),
            (409, refusal("conflict", "the parent task is cancelled")),
            (
                404,
                refusal("not_found", "no agent reviewer-1 by that name")
            ),
            (400, json!("invalid_request")),
        )
    );
}

#[test]
fn refuses_on_a_daemon_without_terminals_only_what_would_mail_once_it_has_read_what_is_named() {
    let f = fixture();
    let socket = router(&f, true);
    let unserved = router(&f, false);
    let task = made(&f, "c", "b");
    let granted = granted_id(&assign_as(&f, None, &task, "a", f.to.as_str(), "worker"));
    let missing = "task_01900000000070008000000000000009";
    let asked = |router: &Router, path: &str, body: Value| {
        let (status, answer) = send(&f, router, "POST", path, Some(&body));
        (status, answer["error"].clone(), answer["message"].clone())
    };
    let unassign = |task: &str| format!("/v1/tasks/{task}/unassign");
    let finish = |task: &str| format!("/v1/tasks/{task}/finish");
    let delegate = |key: &str, launch: bool| {
        let mut body = json!({ "idempotencyKey": key, "title": "Pin Node", "brief": "b" });
        if launch {
            body["launch"] = json!({ "harness": "claude-code" });
        } else {
            body["agentId"] = json!("peer");
        }
        body
    };
    let unread = asked(
        &unserved,
        &unassign(missing),
        json!({ "idempotencyKey": "u0" }),
    );
    let unread_finish = asked(
        &unserved,
        &finish(missing),
        json!({ "idempotencyKey": "f0", "outcome": "finished" }),
    );
    let unread_delegate = asked(
        &unserved,
        "/v1/tasks/delegate",
        json!({ "idempotencyKey": "d0" }),
    );
    assert_eq!(
        [unread.0, unread_finish.0, unread_delegate.0],
        [400, 400, 400],
        "{unread:?} {unread_finish:?} {unread_delegate:?}"
    );
    let answers = [
        asked(
            &unserved,
            &unassign(missing),
            json!({ "idempotencyKey": "u1", "assignmentId": granted }),
        ),
        asked(
            &unserved,
            &finish(missing),
            json!({ "idempotencyKey": "f1", "outcome": "done" }),
        ),
        asked(&unserved, "/v1/tasks/delegate", delegate("d1", true)),
        asked(&unserved, "/v1/tasks/delegate", delegate("d2", false)),
        asked(
            &unserved,
            "/v1/tasks",
            json!({ "idempotencyKey": "t1", "title": "T", "brief": "b",
                    "assign": { "agentId": f.peer.as_str(), "role": "worker" } }),
        ),
        asked(
            &unserved,
            &unassign(&task),
            json!({ "idempotencyKey": "u2", "assignmentId": granted }),
        ),
        asked(
            &unserved,
            &finish(&task),
            json!({ "idempotencyKey": "f2", "outcome": "done" }),
        ),
        asked(
            &socket,
            &finish(&task),
            json!({ "idempotencyKey": "f3", "outcome": "done" }),
        ),
    ];
    let no_task = |id: &str| (404, json!("not_found"), json!(format!("no task {id}")));
    let no_terminals = (
        503,
        json!("unavailable"),
        json!("this daemon runs no terminals"),
    );
    assert_eq!(
        answers.map(|(status, error, message)| (status, error, message)),
        [
            no_task(missing),
            no_task(missing),
            (403, json!("forbidden"), json!("only an agent delegates")),
            (404, json!("not_found"), json!("no agent peer by that name")),
            no_terminals.clone(),
            no_terminals.clone(),
            no_terminals,
            (200, Value::Null, Value::Null),
        ]
    );
}

#[test]
fn answers_a_read_of_the_delegation_path_with_the_bare_not_found_of_a_path_nothing_routes() {
    let f = fixture();
    let socket = router(&f, true);
    // No task is shown at the path: it answers the bare 404 of a path nothing routes, not a task
    // read's "no task delegate".
    assert_eq!(
        send(&f, &socket, "GET", "/v1/tasks/delegate", None),
        (404, json!("404 Not Found"))
    );
}

#[test]
fn refuses_an_escalation_it_cant_read_and_the_humans() {
    let f = fixture();
    let socket = router(&f, true);
    let path = "/v1/escalations";
    let invalid = send(
        &f,
        &socket,
        "POST",
        path,
        Some(&json!({ "idempotencyKey": "a", "summary": " " })),
    );
    let human = send(
        &f,
        &socket,
        "POST",
        path,
        Some(&json!({ "idempotencyKey": "b", "summary": "Pin 24 or 26?" })),
    );
    assert_eq!(
        [
            (invalid.0, invalid.1["error"].clone()),
            (human.0, human.1["message"].clone()),
        ],
        [
            (400, json!("invalid_request")),
            (403, json!("only an agent escalates")),
        ]
    );
}

#[test]
fn records_the_humans_task_events_naming_the_human_as_the_core_did_and_an_agents_by_its_id() {
    let f = fixture();
    let task = made(&f, "c", "b");
    let granted = granted_id(&assign_as(&f, None, &task, "a", f.to.as_str(), "worker"));
    let own = json!({ "idempotencyKey": "s", "title": "T", "brief": "b" });
    let (status, _) = create_as(&f, Some(&f.to), &own);
    assert_eq!(status, 200);
    let kinds: Vec<String> = crate::events::EVENTS
        .iter()
        .map(|k| format!("'{}'", k.name))
        .collect();
    let actors = sql(&f, move |db| {
        db.prepare(&format!(
            "SELECT type, actor FROM events WHERE type IN ({}) ORDER BY id",
            kinds.join(", ")
        ))?
        .query_map((), |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()
    });
    assert_eq!(
        (granted.is_empty(), actors),
        (
            false,
            vec![
                ("task.created".to_owned(), "human".to_owned()),
                ("assignment.granted".to_owned(), "human".to_owned()),
                ("task.created".to_owned(), f.to.as_str().to_owned()),
            ]
        )
    );
}
