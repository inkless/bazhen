//! The events of agents, their mail and their items for the human, against what the TypeScript
//! store did, frozen in packages/protocol/fixtures/agents/events.json when the Rust daemon took
//! over: the same run of events appended, each taken or refused as it was there, leaving the same
//! rows in every core table they write; and the `/v1/state` snapshot of what they left
//! (snapshot.json), under the same answers to what the snapshot asks of a daemon. The fixtures are
//! never edited: test a change of behaviour in Rust.
//!
//! The fixture's task and assignment events are the work layer's now. Here they are appended as
//! the events of a stand-in for it, [`FIXTURE_TASKS`], which projects nothing, so every event keeps
//! the id it had; a step TypeScript refused appends nothing. Their tables (`tasks`, `task_notes`
//! and `assignments`) and those refusals are tested in the work crate, which replays the whole
//! fixture through the work layer. A layer stores its payload as an object, keys in order of name,
//! where TypeScript kept its own order, so the events table compares a layer's payload by value and
//! the core's as text.

use std::path::PathBuf;

use rusqlite::Connection;
use rusqlite::types::ValueRef;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::value::RawValue;
use serde_json::{Map, Value};

use bazhen_core::server::ServerId;
use bazhen_protocol::agents::{ActivityValue, Background, HarnessId, StartDetail};
use bazhen_protocol::ids::AgentId;
use bazhen_protocol::mail::{AttentionAction, AttentionKind};
use bazhen_protocol::shells::TuiTheme;

use crate::testing::{FIXTURE_TASKS, TempDir};
use crate::{
    Actor, AgentChange, AgentView, AppendError, AttentionChange, AttentionView, Evidence,
    LayerActor, LayerEvent, Listener, MailChange, NewEvent, OpenAttention, SnapshotView, Store,
    TerminalChange,
};

/// The work layer's tables, which its own replay of the fixture compares.
const LAYER_TABLES: &[&str] = &["tasks", "task_notes", "assignments"];

/// The fixture, each step's payload kept as its text: decoded through a `Value`, whose map sorts
/// its keys, a locator would lose the order the TypeScript daemon wrote it in.
#[derive(Deserialize)]
struct Fixture {
    host: String,
    steps: Vec<Step>,
    tables: Map<String, Value>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Step {
    #[serde(rename = "type")]
    kind: String,
    entity_id: String,
    actor: String,
    payload: Box<RawValue>,
    refused: Option<String>,
}

fn read<T: DeserializeOwned>(name: &str) -> T {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../packages/protocol/fixtures/agents")
        .join(name);
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// What the store keeps since the fixture was frozen: a table's column, or an agent's field in the
/// snapshot, each tested in Rust. The fixture can't know them, so its tests set each aside, once
/// they have seen it there.
const COLUMNS_SINCE: &[(&str, &str)] = &[
    ("agent_sessions", "last_started_event_id"),
    ("attention_items", "detail"),
    ("mailbox", "words"),
    ("mailbox", "composed"),
    ("mailbox", "answers"),
    ("mailbox", "away_computer"),
    ("mailbox", "away_on"),
    ("mailbox", "away_agent"),
    ("mailbox", "away_name"),
    ("agent_sessions", "model"),
    ("agent_sessions", "effort"),
    ("agent_sessions", "permission_mode"),
    ("agent_sessions", "state_changed_event_id"),
    ("terminals", "cols"),
    ("terminals", "rows"),
    ("agent_sessions", "launcher"),
    ("agent_sessions", "launcher_digest"),
    ("agent_sessions", "remote"),
];
const AGENT_FIELDS_SINCE: &[&str] = &[
    "background",
    "labels",
    "lastStartedAt",
    "launcher",
    "model",
    "effort",
    "compactWindowTokens",
    "permissionMode",
    "remote",
    "starting",
];
const ATTENTION_FIELDS_SINCE: &[&str] = &["detail"];
/// What the store no longer keeps of an agent, by its one name as a column of `agent_sessions`, a
/// key of `agent.launched` and a field of the snapshot. The fixture has it, so its tests set it
/// aside there, once they have seen it.
const AGENT_DROPPED: &str = "role";
/// The agents' fields that mean otherwise since the TypeScript store answered, each with what every
/// agent has now: a restart files again the prompt the agent was launched with, so none differs.
const AGENT_FIELDS_NOW: &[(&str, bool)] = &[("promptChanged", false)];

fn fixture() -> Fixture {
    read("events.json")
}

/// The snapshot the TypeScript store answered once the fixture's events were appended, every
/// event's time set to `ts` and the store's epoch written as `epoch`.
#[derive(Deserialize)]
struct Snapshotted {
    ts: String,
    epoch: String,
    snapshot: Value,
}

/// The answers the fixture's generator gave the TypeScript store's snapshot.
struct FixtureView;

impl AgentView for FixtureView {
    fn resumes(&self, evidence: &Evidence<'_>) -> bool {
        evidence.transcript.is_some()
    }

    fn themes(&self, harness: HarnessId) -> Vec<TuiTheme> {
        match harness {
            HarnessId::ClaudeCode => vec![TuiTheme::Dark, TuiTheme::Light],
            HarnessId::Codex | HarnessId::Opencode => vec![TuiTheme::Dark],
        }
    }

    fn listening(&self, agent: &Listener<'_>) -> bool {
        agent.activity == Some(ActivityValue::Idle)
    }

    fn background(&self, _: &AgentId) -> Option<Background> {
        None
    }

    fn starting(&self, _: &ServerId) -> Option<StartDetail> {
        None
    }
}

impl AttentionView for FixtureView {
    fn attention_actions(&self, item: &OpenAttention<'_>) -> Vec<AttentionAction> {
        use AttentionAction::{Allow, Deny, Dismiss, Reply, Resend};
        match (item.kind, item.main_agent, item.message_id) {
            (AttentionKind::Approval, true, _) => vec![Allow, Deny, Reply],
            (AttentionKind::Approval, false, _) => vec![Allow, Deny],
            (_, _, None) => vec![Dismiss],
            (_, _, Some(_)) => vec![Resend, Dismiss],
        }
    }
}

fn decode<T: DeserializeOwned>(text: &str) -> T {
    serde_json::from_str(text).unwrap_or_else(|e| panic!("{text}: {e}"))
}

/// The change an `agent.*` event of `kind` makes, from the payload the TypeScript store took.
fn change(kind: &str, payload: &str) -> AgentChange {
    match kind {
        "agent.launched" => AgentChange::Launched(decode(payload)),
        "agent.renamed" => AgentChange::Renamed(decode(payload)),
        "agent.running" => AgentChange::Running(decode(payload)),
        "agent.ready" => AgentChange::Ready(decode(payload)),
        "agent.failed" => AgentChange::Failed(decode(payload)),
        "agent.lost" => AgentChange::Lost,
        "agent.process_adopted" => AgentChange::ProcessAdopted(decode(payload)),
        "agent.respawn_requested" => AgentChange::RespawnRequested,
        "agent.respawned" => AgentChange::Respawned(decode(payload)),
        "agent.respawn_rejected" => AgentChange::RespawnRejected(decode(payload)),
        "agent.relaunch_requested" => AgentChange::RelaunchRequested(decode(payload)),
        "agent.relaunched" => AgentChange::Relaunched(decode(payload)),
        "agent.relaunch_rejected" => AgentChange::RelaunchRejected(decode(payload)),
        "agent.external_ref_updated" => AgentChange::ExternalRefUpdated(decode(payload)),
        "agent.transcript_recorded" => AgentChange::TranscriptRecorded(decode(payload)),
        "agent.signalled" => AgentChange::Signalled(decode(payload)),
        "agent.activity" => AgentChange::Activity(decode(payload)),
        "agent.usage" => AgentChange::Usage(decode(payload)),
        "agent.compacted" => AgentChange::Compacted(decode(payload)),
        "agent.exited" => AgentChange::Exited(decode(payload)),
        "agent.closing" => AgentChange::Closing,
        "agent.closed" => AgentChange::Closed,
        other => panic!("no agent event {other}"),
    }
}

/// The change a `mailbox.*` event of `kind` makes.
fn mail_change(kind: &str, payload: &str) -> MailChange {
    match kind {
        "mailbox.queued" => MailChange::Queued(decode(payload)),
        "mailbox.offered" => MailChange::Offered(decode(payload)),
        "mailbox.emitted" => MailChange::Emitted,
        "mailbox.seen" => MailChange::Seen(decode(payload)),
        "mailbox.delivered" => MailChange::Delivered,
        "mailbox.accepted" => MailChange::Accepted(decode(payload)),
        "mailbox.undeliverable" => MailChange::Undeliverable(decode(payload)),
        "mailbox.requeued" => MailChange::Requeued(decode(payload)),
        other => panic!("no mailbox event {other}"),
    }
}

/// What a recorded step appends: a core event, or one of the stand-in layer's.
enum Appended {
    Core(Box<NewEvent>),
    Layer(LayerActor, LayerEvent),
}

/// The stand-in layer's type named `kind`, if it is one.
fn layer_kind(kind: &str) -> Option<&'static str> {
    FIXTURE_TASKS
        .events
        .iter()
        .find(|k| k.name == kind)
        .map(|k| k.name)
}

/// The event a recorded step appends.
fn event(step: &Step) -> Appended {
    let Some(kind) = layer_kind(&step.kind) else {
        return Appended::Core(Box::new(core_event(step)));
    };
    let actor = match step.actor.as_str() {
        "user" => LayerActor::User,
        "system" => LayerActor::System,
        agent => LayerActor::Agent(decode(&format!("{agent:?}"))),
    };
    let payload: Map<String, Value> = decode(step.payload.get());
    Appended::Layer(
        actor,
        LayerEvent {
            kind,
            entity_id: step.entity_id.clone(),
            payload,
        },
    )
}

/// The core event a recorded step appends.
fn core_event(step: &Step) -> NewEvent {
    let entity = format!("{:?}", step.entity_id);
    let payload = step.payload.get();
    let actor = step.actor.clone();
    match step.kind.split_once('.').map_or("", |(family, _)| family) {
        "environment" if step.kind == "environment.registered" => NewEvent::EnvironmentRegistered {
            environment: decode(&entity),
            payload: decode(payload),
        },
        "agent" => NewEvent::Agent {
            agent: decode(&entity),
            actor,
            change: change(&step.kind, payload),
        },
        "mailbox" => NewEvent::Mail {
            message: decode(&entity),
            actor,
            change: mail_change(&step.kind, payload),
        },
        "message" => NewEvent::MessageObserved {
            observed: decode(&entity),
            actor,
            payload: decode(payload),
        },
        "attention" => NewEvent::Attention {
            attention: decode(&entity),
            actor,
            change: match step.kind.as_str() {
                "attention.opened" => AttentionChange::Opened(Box::new(decode(payload))),
                "attention.answered" => AttentionChange::Answered(decode(payload)),
                _ => AttentionChange::Closed(decode(payload)),
            },
        },
        "terminal" => NewEvent::Terminal {
            terminal: decode(&entity),
            actor: match actor.as_str() {
                "user" => Actor::User,
                "system" => Actor::System,
                other => panic!("no terminal actor {other}"),
            },
            change: match step.kind.as_str() {
                "terminal.needs_restart" => TerminalChange::NeedsRestart(decode(payload)),
                _ => panic!("no event {}", step.kind),
            },
        },
        _ => panic!("no event {}", step.kind),
    }
}

/// A store whose host is the fixture's, so the rows it writes name the same one.
fn store_of_host(dir: &TempDir, host: &str) -> Store {
    let path = dir.db("bazhen.db");
    drop(Store::open_layered(&path, &[FIXTURE_TASKS]).unwrap());
    let db = Connection::open(&path).unwrap();
    db.execute("UPDATE host SET id = ?", [host]).unwrap();
    drop(db);
    Store::open_layered(&path, &[FIXTURE_TASKS]).unwrap()
}

/// A table's rows in the order they were inserted, each column by name, an event's `ts` left out
/// as the fixture leaves it out.
fn rows(store: &Store, table: &str) -> Vec<Value> {
    let mut statement = store
        .db
        .prepare(&format!("SELECT * FROM {table} ORDER BY rowid"))
        .unwrap();
    let names: Vec<String> = statement.column_names().map(str::to_owned).collect();
    statement
        .query_map((), |row| {
            let mut columns = Map::new();
            for (i, name) in names.iter().enumerate() {
                if name == "ts" {
                    continue;
                }
                let value = match row.get_ref(i)? {
                    ValueRef::Null => Value::Null,
                    ValueRef::Integer(n) => n.into(),
                    ValueRef::Real(x) => x.into(),
                    ValueRef::Text(t) => String::from_utf8_lossy(t).into_owned().into(),
                    ValueRef::Blob(_) => panic!("{table}.{name} is a blob"),
                };
                columns.insert(name.clone(), value);
            }
            for (_, column) in COLUMNS_SINCE.iter().filter(|(t, _)| *t == table) {
                assert!(columns.remove(*column).is_some(), "{table}.{column}");
            }
            Ok(Value::Object(columns))
        })
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap()
}

/// `row` with its payload read as JSON where it is an event of the stand-in layer's, whose payload
/// is kept in order of key, not as TypeScript wrote it, and the human named `human` as the core
/// named the human in a task's events, where TypeScript named the human `user`.
fn by_value(mut row: Value) -> Value {
    let layer = row["type"].as_str().and_then(layer_kind).is_some();
    if let (true, Some(text)) = (layer, row["payload"].as_str()) {
        row["payload"] = decode(text);
    }
    if layer && row["actor"] == "user" {
        row["actor"] = "human".into();
    }
    row
}

/// `want`, a row the TypeScript store left in `table`, without what the store no longer keeps, and
/// with what it keeps since: that no agent is pinned.
fn as_kept_now(table: &str, mut want: Value) -> Value {
    let row = want.as_object_mut().unwrap();
    if table == "agent_sessions" {
        assert!(
            row.remove(AGENT_DROPPED).is_some(),
            "{table}.{AGENT_DROPPED}"
        );
        assert_eq!(row.insert("pinned".to_owned(), 0.into()), None);
    }
    if row.get("type").is_some_and(|kind| kind == "agent.launched") {
        let text = row["payload"].as_str().unwrap();
        if let Some(had) = decode::<Value>(text).get(AGENT_DROPPED) {
            let written = format!(r#","{AGENT_DROPPED}":{had}"#);
            assert_eq!(text.matches(&written).count(), 1, "{text}");
            row["payload"] = text.replace(&written, "").into();
        }
    }
    want
}

/// The fixture's rows of the work layer's tables, written as they are, so a snapshot reads them
/// as the core does until the work layer serves them.
fn seed_layer_tables(fixture: &Fixture, store: &Store) {
    for table in LAYER_TABLES {
        for row in fixture.tables[*table].as_array().unwrap() {
            let row = row.as_object().unwrap();
            let names: Vec<&str> = row.keys().map(String::as_str).collect();
            let sql = format!(
                "INSERT INTO {table} ({}) VALUES ({})",
                names.join(", "),
                vec!["?"; names.len()].join(", ")
            );
            let values: Vec<rusqlite::types::Value> = row
                .values()
                .map(|value| match value {
                    Value::Null => rusqlite::types::Value::Null,
                    Value::Number(n) => rusqlite::types::Value::Integer(n.as_i64().unwrap()),
                    Value::String(text) => rusqlite::types::Value::Text(text.clone()),
                    other => panic!("{table}: {other}"),
                })
                .collect();
            store
                .db
                .execute(&sql, rusqlite::params_from_iter(values))
                .unwrap();
        }
    }
}

/// Files each note an agent wrote on a task in the fixture as that agent's note, as the work layer
/// files one beside each, with the event the note was written with.
fn note_agents(fixture: &Fixture, store: &mut Store) {
    let owner = store.owner(FIXTURE_TASKS.name).unwrap();
    for row in fixture.tables["task_notes"].as_array().unwrap() {
        let Some(agent) = row["agent_session_id"].as_str() else {
            continue;
        };
        let id = row["event_id"].as_u64().unwrap();
        let agent = bazhen_protocol::ids::AgentId::parse(agent).unwrap();
        store
            .write(|w| {
                w.note_agent(
                    owner,
                    id,
                    &agent,
                    row["task_id"].as_str().unwrap(),
                    row["text"].as_str().unwrap(),
                )
            })
            .unwrap();
    }
}

/// Appends each of the fixture's steps, and says of each how it went otherwise than in TypeScript.
fn replay(fixture: &Fixture, store: &mut Store) -> Vec<String> {
    let mut wrong = Vec::new();
    let owner = store.owner(FIXTURE_TASKS.name).unwrap();
    for (i, step) in fixture.steps.iter().enumerate() {
        // The items the event causes were TypeScript's inbox's, which the fixture's store didn't run.
        let got = match event(step) {
            Appended::Core(event) => store.write(|w| w.record(&event)),
            // The work layer judges its own events; its replay tests what TypeScript refused.
            Appended::Layer(..) if step.refused.is_some() => continue,
            Appended::Layer(actor, event) => {
                store.write(|w| w.append_layer(owner, &actor, &event).map(|r| r.id))
            }
        };
        // TypeScript records a refusal as its Error's text.
        let refused = step
            .refused
            .as_deref()
            .map(|r| r.strip_prefix("Error: ").unwrap_or(r));
        match (&got, refused) {
            (Ok(_), None) => {}
            (Err(AppendError::Refused { reason, .. }), Some(want)) if reason == want => {}
            // A constraint of the schema both stores share refuses it in each, with SQLite's text.
            (Err(AppendError::Sqlite(err)), Some(want)) if err.to_string() == want => {}
            (Ok(_), Some(want)) => wrong.push(format!(
                "step {i} {}: taken, where TypeScript refused it: {want}",
                step.kind
            )),
            (Err(err), want) => wrong.push(format!(
                "step {i} {}: {err:?}, where TypeScript {}",
                step.kind,
                want.map_or_else(|| "took it".to_owned(), |w| format!("refused it: {w}"))
            )),
        }
    }
    wrong
}

#[test]
fn appends_and_refuses_each_event_as_the_typescript_store_did_and_leaves_its_rows() {
    let fixture = fixture();
    let dir = TempDir::new("agent-events");
    let mut store = store_of_host(&dir, &fixture.host);
    let wrong = replay(&fixture, &mut store);
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    for (table, want) in &fixture.tables {
        if LAYER_TABLES.contains(&table.as_str()) {
            continue;
        }
        let got: Vec<Value> = rows(&store, table).into_iter().map(by_value).collect();
        let want: Vec<Value> = want
            .as_array()
            .unwrap()
            .iter()
            .cloned()
            .map(|row| by_value(as_kept_now(table, row)))
            .collect();
        assert_eq!(got.len(), want.len(), "the rows of {table}");
        for (i, (got, want)) in got.iter().zip(want).enumerate() {
            assert_eq!(got, &want, "{table} row {i}");
        }
    }
}

#[test]
fn snapshots_agents_and_their_items_as_the_typescript_store_did_under_the_same_view() {
    let fixture = fixture();
    let mut want: Snapshotted = read("snapshot.json");
    let dir = TempDir::new("agent-snapshot");
    let mut store = store_of_host(&dir, &fixture.host);
    assert_eq!(replay(&fixture, &mut store), Vec::<String>::new());
    seed_layer_tables(&fixture, &store);
    store
        .db
        .execute("UPDATE events SET ts = ?", [&want.ts])
        .unwrap();
    note_agents(&fixture, &mut store);
    let view = SnapshotView {
        host: "fixture-host".to_owned(),
        restart_holders: std::collections::HashMap::new(),
        shells_report: true,
        opening_give_up: None,
    };
    let mut got = store
        .reads()
        .snapshot_with_agents(&view, &FixtureView, Some(&FixtureView))
        .unwrap();
    got.epoch = want.epoch;
    let mut got = serde_json::to_value(got).unwrap();
    for (section, since) in [
        ("agents", AGENT_FIELDS_SINCE),
        ("attention", ATTENTION_FIELDS_SINCE),
    ] {
        for row in got[section].as_array_mut().unwrap() {
            for field in since {
                let row = row.as_object_mut().unwrap();
                assert!(row.remove(*field).is_some(), "{section}' {field}");
            }
        }
    }
    for (field, now) in AGENT_FIELDS_NOW {
        for row in got["agents"].as_array_mut().unwrap() {
            let had = row.as_object_mut().unwrap().remove(*field);
            assert_eq!(had, Some(Value::Bool(*now)), "agents' {field}");
        }
        for row in want.snapshot["agents"].as_array_mut().unwrap() {
            let had = row.as_object_mut().unwrap().remove(*field);
            assert!(had.is_some(), "agents' {field}");
        }
    }
    for row in want.snapshot["agents"].as_array_mut().unwrap() {
        let had = row.as_object_mut().unwrap().remove(AGENT_DROPPED);
        assert!(had.is_some(), "agents' {AGENT_DROPPED}");
    }
    // Since then a running agent whose session resumes is offered a restart too.
    for row in got["agents"].as_array_mut().unwrap() {
        let restarts = row["state"] == "running" && row["resumable"] == true;
        let commands = row["commands"].as_array_mut().unwrap();
        let offered = commands.len();
        commands.retain(|command| command != "restart");
        assert_eq!(
            commands.len() < offered,
            restarts,
            "a restart of {}",
            row["id"]
        );
    }
    // The tasks and the assignments are the work layer's, which it adds through the daemon: the
    // store's own snapshot reads none of its tables.
    for section in ["tasks", "assignments"] {
        assert_eq!(got[section], Value::Array(Vec::new()), "the {section}");
        assert_ne!(
            want.snapshot[section],
            Value::Array(Vec::new()),
            "the fixture's {section}"
        );
        want.snapshot[section] = Value::Array(Vec::new());
    }
    for section in ["agents", "attention"] {
        let (got, want) = (&got[section], &want.snapshot[section]);
        let rows = want.as_array().unwrap();
        assert_eq!(got.as_array().unwrap().len(), rows.len(), "the {section}");
        for (i, (got, want)) in got.as_array().unwrap().iter().zip(rows).enumerate() {
            assert_eq!(got, want, "{section} {i}");
        }
    }
    assert_eq!(got, want.snapshot);
}

/// The fixture's answers, saying what it was asked of whether each agent listens.
#[derive(Default)]
struct Asked(std::sync::Mutex<Vec<(String, bool)>>);

impl AgentView for Asked {
    fn resumes(&self, evidence: &Evidence<'_>) -> bool {
        FixtureView.resumes(evidence)
    }

    fn themes(&self, harness: HarnessId) -> Vec<TuiTheme> {
        FixtureView.themes(harness)
    }

    fn listening(&self, agent: &Listener<'_>) -> bool {
        let asked = (agent.id.as_str().to_owned(), agent.bound);
        self.0.lock().unwrap().push(asked);
        FixtureView.listening(agent)
    }

    fn background(&self, _: &AgentId) -> Option<Background> {
        None
    }

    fn starting(&self, server: &ServerId) -> Option<StartDetail> {
        FixtureView.starting(server)
    }
}

#[test]
fn says_a_running_agent_is_bound_exactly_when_its_harness_named_a_session_for_it() {
    let fixture = fixture();
    let dir = TempDir::new("agent-snapshot-bound");
    let mut store = store_of_host(&dir, &fixture.host);
    replay(&fixture, &mut store);
    // Beside the fixture's agent on a Codex thread, one on a Claude Code session and one on none.
    store
        .db
        .execute_batch(
            "INSERT INTO agent_sessions (id, environment_id, harness, project, cwd, state,
               external_ref, created_event_id, updated_event_id)
             SELECT 'agent_019000000000700080000000000000a1', id, 'claude-code', 'p', '/',
               'running', json_object('environmentId', id, 'kind', 'claude-session', 'id', 's-1'),
               1, 1
             FROM environments LIMIT 1;
             INSERT INTO agent_sessions (id, environment_id, harness, project, cwd, state,
               created_event_id, updated_event_id)
             SELECT 'agent_019000000000700080000000000000a2', id, 'codex', 'p', '/', 'running',
               1, 1
             FROM environments LIMIT 1;",
        )
        .unwrap();
    let asked = Asked::default();
    let got = store
        .reads()
        .snapshot_with_agents(&crate::testing::view(), &asked, Some(&FixtureView))
        .unwrap();
    let named: Vec<(String, bool)> = got
        .agents
        .iter()
        .filter(|agent| agent.state == bazhen_protocol::agents::AgentState::Running)
        .map(|agent| (agent.id.as_str().to_owned(), agent.external_ref.is_some()))
        .collect();
    let asked = asked.0.into_inner().unwrap();
    assert_eq!(asked, named);
    assert_eq!(
        asked.iter().filter(|(_, bound)| *bound).count(),
        2,
        "{asked:?}"
    );
}

#[test]
fn still_refuses_a_snapshot_of_agents_to_a_daemon_that_can_t_describe_them() {
    let fixture = fixture();
    let dir = TempDir::new("agent-snapshot-needs-view");
    let mut store = store_of_host(&dir, &fixture.host);
    replay(&fixture, &mut store);
    let refused = store.reads().snapshot(&crate::testing::view());
    assert!(
        matches!(&refused, Err(crate::SnapshotError::NeedsView(s)) if s == &["agents", "attention"]),
        "{refused:?}"
    );
}

#[test]
fn describes_the_agents_but_still_refuses_their_items_to_a_daemon_that_can_t_describe_those() {
    let fixture = fixture();
    let dir = TempDir::new("agent-snapshot-needs-attention");
    let mut store = store_of_host(&dir, &fixture.host);
    replay(&fixture, &mut store);
    let refused = store
        .reads()
        .snapshot_with_agents(&crate::testing::view(), &FixtureView, None);
    assert!(
        matches!(&refused, Err(crate::SnapshotError::NeedsView(s)) if s == &["attention"]),
        "{refused:?}"
    );
}
