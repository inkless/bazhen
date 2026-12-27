//! The task and assignment events of packages/protocol/fixtures/agents/events.json, frozen when the
//! Rust daemon took over from TypeScript, replayed through the work layer. Each is taken or refused
//! as TypeScript took or refused it, and appended as the same event. Together they leave the same
//! rows in `tasks`, `task_notes` and `assignments`. The store's own replay of the fixture tests the
//! core's events and tables, and holds the work layer's events by id only, so between them every
//! table the fixture keeps is compared.
//!
//! The core's events are laid down as the fixture's rows, so each task event keeps the place it
//! had among them. The daemon's own start takes the first ids, so every id of the fixture lands
//! `base` later, and the comparison takes `base` back off. An agent's close ends its assignments
//! as the TypeScript store's projection of `agent.closed` did, through the layer's close hook's
//! ending of them. That hook's mail came after the fixture, and their tests are the
//! layer's own.

use bazhen_daemon::layer::LayerEvent;
use bazhen_daemon::testing::Daemon;
use bazhen_protocol::ids::{AgentId, TaskId};
use bazhen_store::AppendError;
use rusqlite::types::ValueRef;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

use super::task_events::{TaskChange, change_task, grant_assignment};
use super::tasks::{agent_project, record_created};
use crate::testing::end_assignment;
use crate::testing::{acting, daemon, latest_event, on_store, system};

/// The layer's tables, each with the columns it keeps since the fixture was frozen and the
/// columns that name an event.
const TABLES: &[(&str, &[&str], &[&str])] = &[
    (
        "tasks",
        &[
            "created_by",
            "finished_at",
            "finished_by",
            "project",
            "put_off",
            "short_number",
            "short_prefix",
        ],
        &["created_event_id", "updated_event_id"],
    ),
    ("task_notes", &["at"], &["event_id"]),
    (
        "assignments",
        &[],
        &["created_event_id", "updated_event_id"],
    ),
];

/// What the layer no longer keeps, by the table whose rows, or the event whose payload, had it. The
/// fixture has each, so its test sets it aside there, once it has seen it.
const DROPPED: &[(&str, &[&str])] = &[
    ("tasks", &["owner_agent_id", "delegated_from"]),
    ("task_notes", &["handoff"]),
    ("assignments", &["parent_assignment_id"]),
    ("task.created", &["ownerAgentId", "delegatedFrom"]),
    ("task.noted", &["handoff"]),
    ("assignment.granted", &["parentAssignmentId"]),
];

/// Takes what the layer no longer keeps from `had`, a row of the table `of` or a payload of the
/// event `of`, both the fixture's.
fn drop_from(of: &str, had: &mut Map<String, Value>) {
    let dropped = DROPPED.iter().find(|(kept, _)| *kept == of);
    for name in dropped.map_or(&[][..], |(_, names)| names) {
        assert!(had.remove(*name).is_some(), "{of}'s {name}");
    }
}

fn fixture() -> Value {
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../packages/protocol/fixtures/agents/events.json");
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn decode<T: DeserializeOwned>(payload: &Value) -> T {
    serde_json::from_value(payload.clone()).unwrap_or_else(|e| panic!("{payload}: {e}"))
}

fn is_layers(kind: &str) -> bool {
    crate::events::EVENTS.iter().any(|k| k.name == kind)
}

/// Appends a step of the layer's as the actor that took it, and projects it.
fn take(daemon: &Daemon, step: &Value) -> Result<u64, AppendError> {
    let kind = step["type"].as_str().unwrap().to_owned();
    let entity = step["entityId"].as_str().unwrap().to_owned();
    let actor = step["actor"].as_str().unwrap().to_owned();
    let payload = step["payload"].clone();
    let author: Option<AgentId> =
        (actor != "user" && actor != "system").then(|| decode(&Value::String(actor.clone())));
    let job = move |tx: &bazhen_daemon::layer::LayerTx<'_>| match kind.as_str() {
        "task.created" => {
            let id: TaskId = decode(&Value::String(entity));
            // The human made it, as the core names the human in a task; TypeScript named the
            // human `user`.
            let maker = if actor == "user" { "human" } else { &actor };
            let project = agent_project(tx, maker)?;
            record_created(tx, &id, &decode(&payload), maker, project.as_deref())
                .map(|(event, _)| event)
        }
        "task.finished" => change_task(
            tx,
            &entity,
            author.as_ref(),
            &TaskChange::Finished(decode(&payload)),
        ),
        // Only a daemon before this one moved a task to another owner.
        "task.owner_changed" => {
            let event = tx
                .append(&LayerEvent {
                    kind: "task.owner_changed",
                    entity_id: entity.clone(),
                    payload: payload.as_object().unwrap().clone(),
                })?
                .id;
            tx.execute(
                "UPDATE tasks SET updated_event_id = ? WHERE id = ?",
                (i64::try_from(event).unwrap(), &entity),
            )?;
            Ok(event)
        }
        "task.noted" => change_task(
            tx,
            &entity,
            author.as_ref(),
            &TaskChange::Noted(decode(&payload)),
        ),
        "assignment.granted" => grant_assignment(tx, &entity, &decode(&payload)),
        "assignment.ended" => end_assignment(tx, &entity, payload["reason"].as_str().unwrap()),
        other => panic!("no event {other} of the layer's"),
    };
    let written = match step["actor"].as_str().unwrap() {
        "system" => daemon.runtime.block_on(system(daemon).write(job)),
        "user" => daemon.runtime.block_on(acting(daemon, None).write(job)),
        agent => {
            let agent: AgentId = decode(&Value::String(agent.to_owned()));
            daemon
                .runtime
                .block_on(acting(daemon, Some(&agent)).write(job))
        }
    };
    written.unwrap()
}

/// Lays down the fixture's row of a core event at its id `base` later, under the daemon's host,
/// and the row of the agent an `agent.launched` launched.
fn lay_down(daemon: &Daemon, row: &Value, base: u64) {
    let row = row.clone();
    let base = i64::try_from(base).unwrap();
    on_store(daemon, move |store| {
        store
            .write(|w| {
                w.connection().execute(
                    "INSERT INTO events (id, host_id, ts, type, entity_type, entity_id, actor,
                       causation_id, correlation_id, payload)
                     SELECT ?, id, '2026-01-01T00:00:00.000Z', ?, ?, ?, ?, ?, ?, ? FROM host",
                    (
                        row["id"].as_i64().unwrap() + base,
                        row["type"].as_str(),
                        row["entity_type"].as_str(),
                        row["entity_id"].as_str(),
                        row["actor"].as_str(),
                        row["causation_id"].as_i64().map(|c| c + base),
                        row["correlation_id"].as_str(),
                        row["payload"].as_str(),
                    ),
                )?;
                // An agent's launch makes its row, as the core's projection does, so what the
                // layer files of an agent is of one the store has, in a project it has.
                if row["type"] == "agent.launched" {
                    let id = row["id"].as_i64().unwrap() + base;
                    w.connection().execute(
                        "INSERT OR IGNORE INTO environments (id, kind, created_event_id)
                         VALUES ('env_0190000000007000800000000000000f', 'local', ?1)",
                        [id],
                    )?;
                    w.connection().execute(
                        "INSERT INTO agent_sessions (id, environment_id, harness, project, cwd,
                           state, created_event_id, updated_event_id)
                         VALUES (?1, 'env_0190000000007000800000000000000f', 'codex', 'p', '/',
                           'running', ?2, ?2)",
                        (row["entity_id"].as_str(), id),
                    )?;
                    w.connection().execute(
                        "INSERT OR IGNORE INTO projects (id, name, name_key, folder, created_at)
                         VALUES ('proj_0190000000007000800000000000000f', 'p', 'p', '/', '')",
                        (),
                    )?;
                }
                Ok::<_, rusqlite::Error>(())
            })
            .unwrap();
    });
}

/// Runs the layer's close hook on the agent `agent` closed at event `closed`, as the core runs it
/// in the write that records the close.
fn close(daemon: &Daemon, agent: &str, closed: u64) {
    let agent = AgentId::parse(agent).unwrap();
    daemon
        .runtime
        .block_on(system(daemon).write(move |tx| crate::agent_end::on_close(tx, &agent, closed)))
        .unwrap()
        .unwrap();
}

/// Each assignment of the fixture's that was granted under another, and that other, as JSON.
fn granted_under(fixture: &Value) -> String {
    let steps = fixture["steps"].as_array().unwrap().iter();
    let pairs: Vec<Value> = steps
        .filter(|step| step["type"] == "assignment.granted")
        .map(|step| {
            [&step["entityId"], &step["payload"]["parentAssignmentId"]]
                .into_iter()
                .cloned()
                .collect()
        })
        .collect();
    Value::from(pairs).to_string()
}

/// Ends the assignments granted, however deep, under one that event `event` ended, by `under`
/// ([`granted_under`]), as the daemon the fixture was frozen from did. This one leaves them.
fn end_under(daemon: &Daemon, event: u64, under: &str) {
    let event = i64::try_from(event).unwrap();
    let under = under.to_owned();
    on_store(daemon, move |store| {
        store.write(|w| {
            w.connection().execute(
                "WITH RECURSIVE granted (id, parent) AS (
                   SELECT value ->> 0, value ->> 1 FROM json_each(?2)
                 ),
                 work_under (id) AS (
                   SELECT g.id FROM granted g JOIN assignments p ON g.parent = p.id
                     WHERE p.updated_event_id = ?1 AND p.state = 'ended'
                   UNION
                   SELECT g.id FROM granted g JOIN work_under ON g.parent = work_under.id
                 )
                 UPDATE assignments SET state = 'ended', end_reason = 'parent_ended',
                   updated_event_id = ?1
                 WHERE state = 'active' AND id IN (SELECT id FROM work_under)",
                (event, &under),
            )
        })
    })
    .unwrap();
}

/// Replays the fixture's steps, the events' rows of the fixture walked beside them, and says of
/// each step of the layer's how it went otherwise than in TypeScript.
fn replay(daemon: &Daemon, fixture: &Value, base: u64) -> Vec<String> {
    let mut rows = fixture["tables"]["events"].as_array().unwrap().iter();
    let under = granted_under(fixture);
    let mut wrong = Vec::new();
    for (i, step) in fixture["steps"].as_array().unwrap().iter().enumerate() {
        let kind = step["type"].as_str().unwrap();
        // TypeScript records a refusal as its Error's text.
        let refused = step["refused"]
            .as_str()
            .map(|r| r.strip_prefix("Error: ").unwrap_or(r));
        if !is_layers(kind) {
            if refused.is_none() {
                let row = rows.next().unwrap();
                lay_down(daemon, row, base);
                if kind == "agent.closed" {
                    let id = row["id"].as_u64().unwrap() + base;
                    close(daemon, step["entityId"].as_str().unwrap(), id);
                    end_under(daemon, id, &under);
                }
            }
            continue;
        }
        let got = take(daemon, step);
        match (&got, refused) {
            (Ok(event), None) => {
                rows.next().unwrap();
                end_under(daemon, *event, &under);
            }
            (Err(AppendError::Refused { reason, .. }), Some(want)) if reason == want => {}
            (Ok(_), Some(want)) => wrong.push(format!(
                "step {i} {kind}: taken, where TypeScript refused it: {want}"
            )),
            (Err(err), want) => wrong.push(format!(
                "step {i} {kind}: {err:?}, where TypeScript {}",
                want.map_or_else(|| "took it".to_owned(), |w| format!("refused it: {w}"))
            )),
        }
    }
    wrong
}

/// `sql`'s rows, each column by name.
fn rows(daemon: &Daemon, sql: String) -> Vec<Map<String, Value>> {
    on_store(daemon, move |store| {
        store
            .write(|w| {
                let mut statement = w.connection().prepare(&sql)?;
                let names: Vec<String> = statement.column_names().map(str::to_owned).collect();
                statement
                    .query_map((), |row| {
                        let mut columns = Map::new();
                        for (i, name) in names.iter().enumerate() {
                            let value = match row.get_ref(i)? {
                                ValueRef::Null => Value::Null,
                                ValueRef::Integer(n) => n.into(),
                                ValueRef::Real(x) => x.into(),
                                ValueRef::Text(t) => String::from_utf8_lossy(t).into_owned().into(),
                                ValueRef::Blob(_) => Value::String(format!("{name} is a blob")),
                            };
                            columns.insert(name.clone(), value);
                        }
                        Ok(columns)
                    })?
                    .collect::<rusqlite::Result<Vec<_>>>()
            })
            .unwrap()
    })
}

/// A table's rows in the order they were inserted, the columns kept since the fixture set aside
/// once seen, and each event an id `base` earlier.
fn table(daemon: &Daemon, name: &str, base: u64) -> Vec<Map<String, Value>> {
    let (_, since, events) = TABLES.iter().find(|(t, ..)| *t == name).unwrap();
    rows(daemon, format!("SELECT * FROM {name} ORDER BY rowid"))
        .into_iter()
        .map(|mut row| {
            for column in *since {
                assert!(row.remove(*column).is_some(), "{name}.{column}");
            }
            let unused = DROPPED.iter().find(|(kept, _)| *kept == name);
            for column in unused.map_or(&[][..], |(_, names)| names) {
                let left = row.remove(*column).unwrap_or_default();
                assert!(left.is_null(), "{name}.{column} is written");
            }
            for column in *events {
                let id = row[*column].as_u64().unwrap();
                row[*column] = (id - base).into();
            }
            row
        })
        .collect()
}

/// The layer's events, each an id `base` earlier and its payload read as JSON: the layer keeps a
/// payload's keys in order of name, where TypeScript kept its own order.
fn events(daemon: &Daemon, base: u64) -> Vec<Map<String, Value>> {
    let kinds: Vec<String> = crate::events::EVENTS
        .iter()
        .map(|k| format!("'{}'", k.name))
        .collect();
    rows(
        daemon,
        format!(
            "SELECT id, type, entity_type, entity_id, actor, causation_id, correlation_id,
               payload
             FROM events WHERE id > {base} AND type IN ({}) ORDER BY id",
            kinds.join(", ")
        ),
    )
    .into_iter()
    .map(|mut row| {
        row["id"] = (row["id"].as_u64().unwrap() - base).into();
        row["payload"] = serde_json::from_str(row["payload"].as_str().unwrap()).unwrap();
        row
    })
    .collect()
}

#[test]
fn takes_and_refuses_each_task_event_as_the_typescript_store_did_and_leaves_its_rows() {
    let fixture = fixture();
    let daemon = daemon();
    let base = latest_event(&daemon);
    let wrong = replay(&daemon, &fixture, base);
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    for (name, ..) in TABLES {
        let mut want: Vec<Map<String, Value>> = decode(&fixture["tables"][*name]);
        for row in &mut want {
            drop_from(name, row);
        }
        assert_eq!(table(&daemon, name, base), want, "the rows of {name}");
    }
    let want: Vec<Map<String, Value>> = fixture["tables"]["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| is_layers(row["type"].as_str().unwrap()))
        .map(|row| {
            let mut row: Map<String, Value> = decode(row);
            row.remove("host_id");
            // TypeScript named the human `user`; a task's events name the human `human`, as the
            // core's did.
            if row["actor"] == "user" {
                row["actor"] = "human".into();
            }
            row["payload"] = serde_json::from_str(row["payload"].as_str().unwrap()).unwrap();
            let kind = row["type"].as_str().unwrap().to_owned();
            drop_from(&kind, row["payload"].as_object_mut().unwrap());
            row
        })
        .collect();
    assert_eq!(events(&daemon, base), want, "the layer's events");
}

#[test]
fn adds_to_v1_state_the_tasks_and_assignments_the_typescript_store_snapshotted_of_the_same_events()
{
    let fixture = fixture();
    let daemon = daemon();
    let base = latest_event(&daemon);
    let wrong = replay(&daemon, &fixture, base);
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    let router = daemon.try_socket_router(&[crate::layer()], false).unwrap();
    let request = axum::http::Request::get("/v1/state")
        .body(axum::body::Body::empty())
        .unwrap();
    let (status, mut state) = daemon.runtime.block_on(async {
        let response = tower::ServiceExt::oneshot(router, request).await.unwrap();
        let status = response.status().as_u16();
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        (status, serde_json::from_slice::<Value>(&body).unwrap())
    });
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../packages/protocol/fixtures/agents/snapshot.json");
    let want: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let mut want = want["snapshot"].clone();
    for (section, dropped) in [
        ("tasks", "ownerAgentId"),
        ("assignments", "parentAssignmentId"),
    ] {
        for row in want[section].as_array_mut().unwrap() {
            let row = row.as_object_mut().unwrap();
            assert!(row.remove(dropped).is_some(), "{section}'s {dropped}");
        }
    }
    for row in want["assignments"].as_array_mut().unwrap() {
        let row = row.as_object_mut().unwrap();
        let preset = row.remove("role").expect("the key a preset had");
        row.insert("preset".to_owned(), preset);
    }
    // The short id and who made it are the layer's own since the fixture was frozen.
    let since: Vec<[Option<Value>; 2]> = state["tasks"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .map(|task| {
            let task = task.as_object_mut().unwrap();
            ["shortId", "createdBy"].map(|key| task.remove(key))
        })
        .collect();
    let lead = Value::from("agent_0190000000007000800000000000000b");
    let made = [("T-1", Value::Null), ("PX-1", lead), ("T-2", Value::Null)];
    assert_eq!(
        (status, since, &state["tasks"], &state["assignments"]),
        (
            200,
            made.map(|(id, by)| [Some(id.into()), Some(by)]).to_vec(),
            &want["tasks"],
            &want["assignments"]
        )
    );
}
