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

use super::task_events::{AssignmentChange, TaskChange, change_assignment, change_task};
use super::tasks::record_created;
use crate::testing::{acting, daemon, latest_event, on_store, system};

/// The layer's tables, each with the columns it keeps since the fixture was frozen and the
/// columns that name an event.
const TABLES: &[(&str, &[&str], &[&str])] = &[
    (
        "tasks",
        &[
            "created_by",
            "finished_at",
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

/// What the layer no longer keeps of a note, by its one name as a column of `task_notes` and a key
/// of `task.noted`. The fixture has it, so its test sets it aside there, once it has seen it.
const NOTE_DROPPED: &str = "handoff";

/// Takes what the layer no longer keeps from `note`, a row or a payload of the fixture's.
fn drop_from_note(note: &mut Map<String, Value>) {
    assert!(
        note.remove(NOTE_DROPPED).is_some(),
        "a note's {NOTE_DROPPED}"
    );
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
            record_created(tx, &id, &decode(&payload), maker, None).map(|(event, _)| event)
        }
        "task.finished" => change_task(tx, &entity, None, &TaskChange::Finished(decode(&payload))),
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
                "UPDATE tasks SET owner_agent_id = ?, delegated_from = ?, updated_event_id = ?
                 WHERE id = ?",
                (
                    payload["ownerAgentId"].as_str(),
                    payload["delegatedFrom"].as_str(),
                    i64::try_from(event).unwrap(),
                    &entity,
                ),
            )?;
            Ok(event)
        }
        "task.noted" => change_task(
            tx,
            &entity,
            author.as_ref(),
            &TaskChange::Noted(decode(&payload)),
        ),
        "assignment.granted" => {
            change_assignment(tx, &entity, &AssignmentChange::Granted(decode(&payload)))
        }
        "assignment.ended" => {
            change_assignment(tx, &entity, &AssignmentChange::Ended(decode(&payload)))
        }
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

/// Ends the assignments granted, however deep, under one that event `event` ended, as the daemon the
/// fixture was frozen from did. This one leaves them.
fn end_under(daemon: &Daemon, event: u64) {
    let event = i64::try_from(event).unwrap();
    on_store(daemon, move |store| {
        store.write(|w| {
            w.connection().execute(
                "WITH RECURSIVE work_under (id) AS (
                   SELECT a.id FROM assignments a JOIN assignments p ON a.parent_assignment_id = p.id
                     WHERE p.updated_event_id = ?1 AND p.state = 'ended'
                   UNION
                   SELECT a.id FROM assignments a
                     JOIN work_under ON a.parent_assignment_id = work_under.id
                 )
                 UPDATE assignments SET state = 'ended', end_reason = 'parent_ended',
                   updated_event_id = ?1
                 WHERE state = 'active' AND id IN (SELECT id FROM work_under)",
                [event],
            )
        })
    })
    .unwrap();
}

/// Replays the fixture's steps, the events' rows of the fixture walked beside them, and says of
/// each step of the layer's how it went otherwise than in TypeScript.
fn replay(daemon: &Daemon, fixture: &Value, base: u64) -> Vec<String> {
    let mut rows = fixture["tables"]["events"].as_array().unwrap().iter();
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
                    end_under(daemon, id);
                }
            }
            continue;
        }
        let got = take(daemon, step);
        match (&got, refused) {
            (Ok(event), None) => {
                rows.next().unwrap();
                end_under(daemon, *event);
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
        if *name == "task_notes" {
            want.iter_mut().for_each(drop_from_note);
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
            if row["type"] == "task.noted" {
                drop_from_note(row["payload"].as_object_mut().unwrap());
            }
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
    let want = &want["snapshot"];
    // The short id is the layer's own since the fixture was frozen.
    let short: Vec<Option<Value>> = state["tasks"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .map(|task| task.as_object_mut().unwrap().remove("shortId"))
        .collect();
    assert_eq!(
        (status, short, &state["tasks"], &state["assignments"]),
        (
            200,
            ["T-1", "PX-1", "T-2"].map(|id| Some(id.into())).to_vec(),
            &want["tasks"],
            &want["assignments"]
        )
    );
}
