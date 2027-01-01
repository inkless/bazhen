//! The layer's routes as the socket serves them to the human, beside the core's: what each makes
//! of a request it can't read, and what each refuses on a daemon that runs no terminals. Ported
//! from the core's route tests, from when the core served them.

use axum::Router;
use axum::body::Body;
use axum::http::Request;
use tower::ServiceExt as _;

use super::folders::notebook;
use super::*;

/// The socket's router over `f`'s daemon, the work layer's routes served through its agents, or
/// through none, as a daemon that runs no terminals serves them.
pub(super) fn router(f: &Fixture, served: bool) -> Router {
    f.try_socket_router(&[crate::layer()], served).unwrap()
}

/// What `router` answers the human's `method` on `path`, with `body` as JSON when there is one:
/// its status, and its JSON, or its text as a string where it isn't JSON.
pub(super) fn send(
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

/// What a preset nothing defines is refused with.
const NO_AUDITOR: &str = "no preset is defined as auditor: bazhen presets lists them";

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
    // The preset is read before the terminals are: one nothing defines is refused as none.
    let unknown = json!({ "launch": { "harness": "codex", "preset": "auditor", "cwd": "/" } });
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
            send(&f, &unserved, "POST", "/v1/tasks", Some(&ask("d", unknown))),
            (invalid.0, invalid.1["error"].clone()),
        ),
        (
            (404, refusal("not_found", &format!("no task {missing}"))),
            (409, refusal("conflict", "the parent task is cancelled")),
            (400, refusal("invalid_request", NO_AUDITOR)),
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
    let open = made(&f, "o", "b");
    granted_id(&assign_as(&f, None, &task, "a", f.to.as_str(), "worker"));
    let missing = "task_01900000000070008000000000000009";
    let asked = |router: &Router, path: &str, body: Value| {
        let (status, answer) = send(&f, router, "POST", path, Some(&body));
        (status, answer["error"].clone(), answer["message"].clone())
    };
    let start = |task: &str| format!("/v1/tasks/{task}/start");
    let finish = |task: &str| format!("/v1/tasks/{task}/finish");
    let starting =
        |key: &str| json!({ "idempotencyKey": key, "harness": "claude-code", "cwd": "~/repo" });
    let unread = asked(
        &unserved,
        &start(missing),
        json!({ "idempotencyKey": "s0" }),
    );
    let unread_finish = asked(
        &unserved,
        &finish(missing),
        json!({ "idempotencyKey": "f0", "outcome": "finished" }),
    );
    assert_eq!(
        [unread.0, unread_finish.0],
        [400, 400],
        "{unread:?} {unread_finish:?}"
    );
    let answers = [
        asked(&unserved, &start(missing), starting("s1")),
        asked(
            &unserved,
            &finish(missing),
            json!({ "idempotencyKey": "f1", "outcome": "done" }),
        ),
        asked(
            &unserved,
            "/v1/tasks",
            json!({ "idempotencyKey": "t1", "title": "T", "brief": "b",
                    "launch": { "harness": "claude-code", "cwd": "~/repo" } }),
        ),
        asked(&unserved, &start(&open), starting("s2")),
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
            no_terminals.clone(),
            no_terminals.clone(),
            no_terminals,
            (200, Value::Null, Value::Null),
        ]
    );
}

#[test]
fn routes_none_of_the_paths_that_put_an_agent_there_was_on_a_task() {
    let f = fixture();
    let socket = router(&f, true);
    let task = made(&f, "c", "b");
    let paths = ["assign", "unassign", "messages"].map(|verb| format!("/v1/tasks/{task}/{verb}"));
    let answers = paths
        .iter()
        .map(String::as_str)
        .chain(["/v1/tasks/delegate"])
        .map(|path| send(&f, &socket, "POST", path, Some(&json!({}))).0)
        .collect::<Vec<_>>();
    assert!(
        answers.iter().all(|status| [404, 405].contains(status)),
        "{answers:?}"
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

#[test]
fn answers_the_roles_in_force_with_a_role_the_config_folder_adds() {
    let f = fixture();
    f.preset_file(
        "tester",
        "---\ntitle: Tester\npriority: -2\nicon: bug\ncolor: red\n---\nTest it.\n",
    );
    let (status, body) = send(&f, &router(&f, true), "GET", "/v1/presets", None);
    let presets: Vec<Value> = body["presets"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|preset| {
            json!([
                preset["key"],
                preset["priority"],
                preset["icon"],
                preset["color"]
            ])
        })
        .collect();
    assert_eq!(
        (
            status,
            serde_json::from_value::<bazhen_protocol::presets::PresetsResponse>(body.clone())
                .is_ok(),
            presets,
            body["problems"].clone(),
            body["notices"].clone()
        ),
        (
            200,
            true,
            vec![
                json!(["lead", 100, "flag", "purple"]),
                json!(["worker", 0, null, null]),
                json!(["reviewer", 0, null, null]),
                json!(["tester", -2, "bug", null])
            ],
            json!([]),
            json!([{
                "file": "presets/tester.md",
                "problem": "line 5: color must be one of purple, pink, cyan; the preset is used without it"
            }])
        )
    );
}

#[test]
fn lists_the_persons_skills_and_shows_one_whole_to_an_agent_too() {
    let f = fixture();
    let folder = f.config().join("skills");
    let none = send(&f, &router(&f, true), "GET", "/v1/skills", None);
    let empty = json!({
        "skills": [],
        "problems": [],
        "refused": [],
        "folder": folder.display().to_string(),
    });
    assert_eq!(none, (200, empty));
    let text = "---\nname: release-note\ndescription: Writes one.\n---\nAsk what changed.\n";
    super::texts::write(&folder.join("release-note/SKILL.md"), text);
    super::texts::write(&folder.join("ask/SKILL.md"), "Ask.");
    let mut skill = json!({
        "name": "release-note",
        "description": "Writes one.",
        "folder": folder.join("release-note").display().to_string(),
    });
    let wrong = "it must start with front matter between --- lines, with its name and description";
    for human in [true, false] {
        let get = |path: &str| send(&f, &router(&f, human), "GET", path, None);
        let (status, body) = get("/v1/skills");
        assert_eq!((status, &body["skills"]), (200, &json!([skill])));
        let problem = json!([{ "file": "skills/ask/SKILL.md", "problem": wrong }]);
        assert_eq!(body["problems"], problem);
        skill["text"] = json!(text);
        assert_eq!(get("/v1/skills/release-note"), (200, skill.clone()));
        skill.as_object_mut().unwrap().remove("text");
        let refused = |name: &str| {
            let (status, body) = get(&format!("/v1/skills/{name}"));
            (status, body["message"].clone())
        };
        let broken = format!("skills/ask/SKILL.md is no skill: {wrong}");
        assert_eq!(refused("ask"), (404, json!(broken)));
        let nowhere = "there is no skill of that name: bazhen skills lists them";
        assert_eq!(refused("plan"), (404, json!(nowhere)));
    }
}

#[test]
fn names_the_config_folder_and_the_user_s_files_in_it_that_change_what_agents_are_told() {
    let f = fixture();
    let answered = || {
        let (status, body) = send(&f, &router(&f, true), "GET", "/v1/presets", None);
        assert_eq!(status, 200, "{body}");
        assert_eq!(body["folder"], f.config().display().to_string());
        body["files"].clone()
    };
    let before = answered();
    for file in [
        "reminders/shortened.md",
        "prompts/preset.md",
        "prompts/minimal.md",
        "AGENTS.md",
    ] {
        super::texts::write(&f.config().join(file), "{{");
    }
    assert_eq!(
        [before, answered()],
        [
            json!([]),
            json!(["AGENTS.md", "prompts/minimal.md", "reminders/shortened.md"])
        ]
    );
}

#[test]
fn refuses_a_launch_key_saved_with_the_old_preset_label_without_starting_another_agent() {
    let f = fixture();
    let socket = router(&f, true);
    let ask = json!({ "idempotencyKey": "l", "harness": "claude-code", "cwd": "~/repo" });
    let launch = || send(&f, &socket, "POST", "/v1/presets/worker/agents", Some(&ask));
    let (status, launched) = launch();
    assert_eq!(status, 200, "{launched}");
    let changed = sql(&f, |db| {
        db.execute(
            "UPDATE idempotency_keys
             SET response = json_set(response, '$.request.labels', json_object('role', 'worker'))
             WHERE key = 'layer:work:l'",
            (),
        )
    });
    assert_eq!(changed, 1);
    let agents = || {
        sql(&f, |db| {
            db.query_row("SELECT count(*) FROM agent_sessions", (), |row| {
                row.get::<_, i64>(0)
            })
        })
    };
    let before = agents();
    let retry = launch();
    assert_eq!((retry.0, agents()), (409, before), "{retry:?}");
}

#[test]
fn launches_an_agent_told_the_fleet_then_the_preset_and_labelled_with_it() {
    let f = fixture();
    f.preset_file("tester", "---\ntitle: Tester\n---\nTest it.\n");
    let ask = json!({ "idempotencyKey": "l", "harness": "claude-code", "cwd": "~/repo" });
    let (status, launched) = send(
        &f,
        &router(&f, true),
        "POST",
        "/v1/presets/tester/agents",
        Some(&ask),
    );
    assert_eq!(status, 200, "{launched}");
    let agent = launched["agentId"].as_str().unwrap().to_owned();
    let (prompt, label) = sql(&f, move |db| {
        db.query_row(
            "SELECT p.text, l.key || '=' || l.value FROM agent_sessions a
             JOIN agent_prompts p ON p.agent_id = a.id JOIN agent_labels l ON l.agent_id = a.id
             WHERE a.id = ?",
            [agent],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
        )
    });
    let fleet = crate::config::at(&f.config()).current().launch_prompt(None);
    let folder = notebook(&f).join("projects/repo").display().to_string();
    let fleet = fleet.replace(bazhen_daemon::layer::FOLDER, &folder);
    assert_eq!(
        (prompt.strip_prefix(&fleet).map(str::trim), label),
        (
            Some("## You were started as: Tester\n\nTest it."),
            "preset=tester".to_owned()
        )
    );
    assert!(!prompt.contains("{{"), "{prompt}");
}

#[test]
fn launches_an_agent_in_a_role_at_the_size_its_body_gives() {
    let f = fixture();
    let ask = json!({
        "idempotencyKey": "l",
        "harness": "claude-code",
        "cwd": "~/repo",
        "cols": 132,
        "rows": 43,
    });
    let (status, launched) = send(
        &f,
        &router(&f, true),
        "POST",
        "/v1/presets/worker/agents",
        Some(&ask),
    );
    assert_eq!(status, 200, "{launched}");
    let terminal = launched["terminalId"].as_str().unwrap();
    assert_eq!(f.created_at(terminal), Some((Some(132), Some(43))));
}

/// A launch from a preset on a past session starts on that session: the harness here lists none, so
/// the session asked is refused, where a launch that forgot it would start a fresh one.
#[test]
fn launches_an_agent_in_a_role_on_the_past_session_its_body_names() {
    let f = fixture();
    let ask = json!({
        "idempotencyKey": "l",
        "harness": "claude-code",
        "cwd": "~/repo",
        "session": "0b8f8a52-58a3-4c49-9e2f-5d0f8c1c2a10",
    });
    let (status, refused) = send(
        &f,
        &router(&f, true),
        "POST",
        "/v1/presets/worker/agents",
        Some(&ask),
    );
    let said = refused["message"].as_str().unwrap_or_default();
    assert_eq!(
        (status, &refused["error"], said.split(" in ").next()),
        (
            404,
            &json!("not_found"),
            Some("claude-code lists no session 0b8f8a52-58a3-4c49-9e2f-5d0f8c1c2a10")
        ),
        "{refused}"
    );
}

#[test]
fn refuses_a_launch_in_a_role_none_defines_or_one_its_body_names_launching_nothing() {
    let f = fixture();
    let socket = router(&f, true);
    let ask = json!({ "idempotencyKey": "l", "harness": "claude-code", "cwd": "~/repo" });
    let mut named = ask.clone();
    named["preset"] = json!("worker");
    let mut unnamed = ask.clone();
    unnamed["preset"] = json!(null);
    let agents = || {
        sql(&f, |db| {
            db.query_row("SELECT count(*) FROM agent_sessions", (), |row| {
                row.get::<_, i64>(0)
            })
        })
    };
    let before = agents();
    assert_eq!(
        [
            send(
                &f,
                &socket,
                "POST",
                "/v1/presets/juggler/agents",
                Some(&ask)
            ),
            send(
                &f,
                &socket,
                "POST",
                "/v1/presets/coordinator/agents",
                Some(&ask)
            ),
            send(
                &f,
                &socket,
                "POST",
                "/v1/presets/worker/agents",
                Some(&named)
            ),
            send(
                &f,
                &socket,
                "POST",
                "/v1/presets/worker/agents",
                Some(&unnamed)
            ),
        ],
        [
            (
                400,
                refusal(
                    "invalid_request",
                    "no preset is defined as juggler: bazhen presets lists them"
                )
            ),
            (
                400,
                refusal(
                    "invalid_request",
                    "no preset is defined as coordinator: bazhen presets lists them"
                )
            ),
            (
                400,
                refusal(
                    "invalid_request",
                    "the preset is the path's: the body names none"
                )
            ),
            (
                400,
                refusal(
                    "invalid_request",
                    "the preset is the path's: the body names none"
                )
            ),
        ]
    );
    assert_eq!(agents(), before);
}

#[test]
fn refuses_a_launch_in_a_role_with_no_instructions_launching_nothing() {
    let f = fixture();
    let socket = router(&f, true);
    let ask = json!({
        "idempotencyKey": "l",
        "harness": "claude-code",
        "cwd": "~/repo",
        "instructions": "none",
    });
    let agents = || {
        sql(&f, |db| {
            db.query_row("SELECT count(*) FROM agent_sessions", (), |row| {
                row.get::<_, i64>(0)
            })
        })
    };
    let before = agents();
    assert_eq!(
        send(&f, &socket, "POST", "/v1/presets/worker/agents", Some(&ask)),
        (
            400,
            refusal(
                "invalid_request",
                "a preset is its instructions: a launch in one can't go without them"
            )
        )
    );
    assert_eq!(agents(), before);
}

/// How many agents, terminals and events are recorded, and terminals the runtime was asked for.
pub(super) fn started(f: &Fixture) -> (i64, i64, i64, usize) {
    let (agents, terminals) = sql(f, |db| {
        db.query_row(
            "SELECT (SELECT count(*) FROM agent_sessions), (SELECT count(*) FROM terminals)",
            (),
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
    });
    (agents, terminals, events(f), f.creates_asked())
}

#[test]
fn starts_an_agent_with_any_role_in_a_project_or_in_none() {
    let f = fixture();
    let socket = router(&f, true);
    let launch = |preset: &str, key: &str, project: Value| {
        let ask = json!({
            "idempotencyKey": key,
            "harness": "claude-code",
            "cwd": "~/repo",
            "project": project,
        });
        let path = format!("/v1/presets/{preset}/agents");
        send(&f, &socket, "POST", &path, Some(&ask)).0
    };
    let none = json!({ "none": true });
    assert_eq!(
        [
            launch("lead", "l1", none.clone()),
            launch("lead", "l2", json!("repo")),
            launch("worker", "w", none),
        ],
        [200, 200, 200]
    );
}

#[test]
fn refuses_a_launch_naming_no_project_there_is_and_leaves_its_key_unused() {
    let f = fixture();
    let socket = router(&f, true);
    let launch = |project: &str| {
        let ask = json!({
            "idempotencyKey": "k", "harness": "claude-code", "cwd": "~/repo", "project": project,
        });
        send(&f, &socket, "POST", "/v1/presets/worker/agents", Some(&ask))
    };
    let before = started(&f);
    let answer = launch("wren");
    f.settle();
    let said = "no project is named \"wren\"; the projects are repo";
    assert_eq!(answer, (400, refusal("invalid_request", said)));
    assert_eq!(started(&f), before);
    assert_eq!(launch("repo").0, 200);
}
