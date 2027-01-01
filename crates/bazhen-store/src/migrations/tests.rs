use super::*;

#[test]
fn a_base_is_the_project_cleaned_trimmed_and_cut_to_32_or_agent() {
    let cases = [
        ("my project!", "my-project"),
        ("--__--", "agent"),
        ("", "agent"),
        ("ünïcödé", "n-c-d"),
        ("a\u{1f600}\u{1f600}b", "a-b"),
        ("_x_", "x"),
        (
            "abcdefghijklmnopqrstuvwxyz01234-_x",
            "abcdefghijklmnopqrstuvwxyz01234",
        ),
        (&"q".repeat(40), &"q".repeat(32)),
    ];
    for (project, base) in cases {
        assert_eq!(base_at_24(project), base, "{project:?}");
    }
}

#[test]
fn dates_each_agent_s_last_start_from_its_newest_launch_or_answered_respawn_or_relaunch() {
    crate::fixture::upgrades_through("2026-12-13-agent-last-start");
    let dir = crate::testing::TempDir::new("agent-last-start");
    let path = dir.db("bazhen.db");
    let before = MIGRATIONS
        .iter()
        .position(|m| m.name == "2026-12-13-agent-last-start")
        .unwrap();
    drop(crate::Store::open_with(&path, MIGRATIONS.get(..before).unwrap()).unwrap());
    let db = Connection::open(&path).unwrap();
    let events = [
        ("environment.registered", "environment", "env_1"),
        ("agent.launched", "agent", "agent_1"),
        ("agent.launched", "agent", "agent_2"),
        ("agent.respawned", "agent", "agent_1"),
        ("agent.renamed", "agent", "agent_1"),
        ("agent.relaunched", "agent", "agent_2"),
        ("agent.launched", "agent", "agent_3"),
        ("agent.respawn_requested", "agent", "agent_3"),
    ];
    for (id, (kind, entity, entity_id)) in (1_i64..).zip(events) {
        db.execute(
            "INSERT INTO events (id, host_id, ts, type, entity_type, entity_id, actor, payload)
             SELECT ?, id, '2026-11-01T00:00:00.000Z', ?, ?, ?, 'system', '{}' FROM host",
            (id, kind, entity, entity_id),
        )
        .unwrap();
    }
    db.execute_batch(
        "INSERT INTO environments (id, kind, created_event_id) VALUES ('env_1', 'local', 1);
         INSERT INTO agent_sessions
           (id, environment_id, harness, project, cwd, state, created_event_id, updated_event_id)
         VALUES ('agent_1', 'env_1', 'codex', 'p', '/', 'running', 2, 5),
           ('agent_2', 'env_1', 'codex', 'p', '/', 'starting', 3, 6),
           ('agent_3', 'env_1', 'codex', 'p', '/', 'running', 7, 7);",
    )
    .unwrap();
    drop(db);
    drop(crate::Store::open(&path).unwrap());
    let db = Connection::open(&path).unwrap();
    let started: Vec<(String, i64)> = db
        .prepare("SELECT id, last_started_event_id FROM agent_sessions ORDER BY id")
        .unwrap()
        .query_map((), |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(
        started,
        [
            ("agent_1".to_owned(), 4),
            ("agent_2".to_owned(), 6),
            ("agent_3".to_owned(), 7)
        ]
    );
}

#[test]
fn keeps_items_from_before_details_with_none_and_a_detail_after() {
    crate::fixture::upgrades_through("2026-12-13-attention-detail");
    let dir = crate::testing::TempDir::new("attention-detail");
    let path = dir.db("bazhen.db");
    let before = MIGRATIONS
        .iter()
        .position(|m| m.name == "2026-12-13-attention-detail")
        .unwrap();
    drop(crate::Store::open_with(&path, MIGRATIONS.get(..before).unwrap()).unwrap());
    let db = Connection::open(&path).unwrap();
    db.execute_batch(
        "INSERT INTO events (id, host_id, ts, type, entity_type, entity_id, actor, payload)
           SELECT 1, id, '2026-11-01T00:00:00.000Z', 'x', 'x', 'x', 'system', '{}' FROM host;
         INSERT INTO environments (id, kind, created_event_id) VALUES ('env_1', 'local', 1);
         INSERT INTO agent_sessions
           (id, environment_id, harness, project, cwd, state, created_event_id, updated_event_id)
         VALUES ('agent_1', 'env_1', 'codex', 'p', '/', 'running', 1, 1);
         INSERT INTO attention_items (id, agent_session_id, state, summary, main_agent, kind,
           created_event_id, updated_event_id)
         VALUES ('attn_1', 'agent_1', 'open', 'Bash: ls', 1, 'approval', 1, 1);",
    )
    .unwrap();
    drop(db);
    drop(crate::Store::open(&path).unwrap());
    let db = Connection::open(&path).unwrap();
    db.execute_batch(
        "INSERT INTO attention_items (id, agent_session_id, state, summary, main_agent, kind,
           created_event_id, updated_event_id, detail)
         VALUES ('attn_2', 'agent_1', 'open', 'Bash: ls', 1, 'approval', 1, 1, '{}');",
    )
    .unwrap();
    let details: Vec<(String, Option<String>)> = db
        .prepare("SELECT id, detail FROM attention_items ORDER BY id")
        .unwrap()
        .query_map((), |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(
        details,
        [
            ("attn_1".to_owned(), None),
            ("attn_2".to_owned(), Some("{}".to_owned()))
        ]
    );
}

#[test]
fn reads_mail_from_before_words_as_its_body_from_its_agent_or_a_sender_unknown() {
    use bazhen_protocol::ids::AgentId;
    use bazhen_protocol::mail::MessageSender;
    crate::fixture::upgrades_through("2026-12-13-mailbox-words");
    let dir = crate::testing::TempDir::new("mailbox-words");
    let path = dir.db("bazhen.db");
    let before = MIGRATIONS
        .iter()
        .position(|m| m.name == "2026-12-13-mailbox-words")
        .unwrap();
    drop(crate::Store::open_with(&path, MIGRATIONS.get(..before).unwrap()).unwrap());
    let db = Connection::open(&path).unwrap();
    db.execute_batch(
        "INSERT INTO events (id, host_id, ts, type, entity_type, entity_id, actor, payload)
           SELECT 1, id, '2026-11-01T00:00:00.000Z', 'x', 'x', 'x', 'system', '{}' FROM host;
         INSERT INTO environments (id, kind, created_event_id) VALUES ('env_1', 'local', 1);
         INSERT INTO agent_sessions
           (id, environment_id, harness, project, cwd, state, created_event_id, updated_event_id)
         VALUES ('agent_01900000000070008000000000000001', 'env_1', 'codex', 'p', '/', 'running',
                 1, 1),
                ('agent_01900000000070008000000000000002', 'env_1', 'codex', 'p', '/', 'running',
                 1, 1);
         INSERT INTO mailbox (id, agent_session_id, from_agent_id, body, state, created_event_id,
           updated_event_id)
         VALUES ('msg_01900000000070008000000000000001', 'agent_01900000000070008000000000000001',
                 NULL, 'the human or a task verb', 'queued', 1, 1),
                ('msg_01900000000070008000000000000002', 'agent_01900000000070008000000000000001',
                 'agent_01900000000070008000000000000002', 'From a peer: quoted', 'queued', 1, 1);",
    )
    .unwrap();
    drop(db);
    let store = crate::Store::open(&path).unwrap();
    let read: Vec<_> = store
        .reads()
        .agent_messages("agent_01900000000070008000000000000001", 10)
        .unwrap()
        .into_iter()
        .map(|m| (m.sender, m.text))
        .collect();
    assert_eq!(
        read,
        [
            (
                MessageSender::Unknown,
                "the human or a task verb".to_owned()
            ),
            (
                MessageSender::Agent {
                    agent_id: AgentId::parse("agent_01900000000070008000000000000002").unwrap()
                },
                "From a peer: quoted".to_owned()
            )
        ]
    );
}

#[test]
fn reads_agents_from_before_launch_options_as_launched_with_no_model_or_mode() {
    crate::fixture::upgrades_through("2026-12-13-agent-model-and-mode");
    let dir = crate::testing::TempDir::new("agent-model-and-mode");
    let path = dir.db("bazhen.db");
    let before = MIGRATIONS
        .iter()
        .position(|m| m.name == "2026-12-13-agent-model-and-mode")
        .unwrap();
    drop(crate::Store::open_with(&path, MIGRATIONS.get(..before).unwrap()).unwrap());
    let db = Connection::open(&path).unwrap();
    db.execute_batch(
        "INSERT INTO events (id, host_id, ts, type, entity_type, entity_id, actor, payload)
           SELECT 1, id, '2026-11-01T00:00:00.000Z', 'x', 'x', 'x', 'system', '{}' FROM host;
         INSERT INTO environments (id, kind, created_event_id) VALUES ('env_1', 'local', 1);
         INSERT INTO agent_sessions
           (id, environment_id, harness, project, cwd, state, created_event_id, updated_event_id)
         VALUES ('agent_1', 'env_1', 'codex', 'p', '/', 'running', 1, 1);",
    )
    .unwrap();
    drop(db);
    let store = crate::Store::open(&path).unwrap();
    let launch = store.reads().agent_launch("agent_1").unwrap().unwrap();
    assert_eq!((launch.model, launch.permission_mode), (None, None));
}

#[test]
fn keeps_a_given_prompt_until_its_agent_goes() {
    crate::fixture::upgrades_through("2026-12-14-agent-prompts");
    let dir = crate::testing::TempDir::new("agent-prompts");
    let path = dir.db("bazhen.db");
    let before = MIGRATIONS
        .iter()
        .position(|m| m.name == "2026-12-14-agent-prompts")
        .unwrap();
    drop(crate::Store::open_with(&path, MIGRATIONS.get(..before).unwrap()).unwrap());
    let db = Connection::open(&path).unwrap();
    db.execute_batch(
        "INSERT INTO events (id, host_id, ts, type, entity_type, entity_id, actor, payload)
           SELECT 1, id, '2026-11-01T00:00:00.000Z', 'x', 'x', 'x', 'system', '{}' FROM host;
         INSERT INTO environments (id, kind, created_event_id) VALUES ('env_1', 'local', 1);
         INSERT INTO agent_sessions
           (id, environment_id, harness, project, cwd, state, created_event_id, updated_event_id)
         VALUES ('agent_1', 'env_1', 'codex', 'p', '/', 'running', 1, 1),
                ('agent_2', 'env_1', 'codex', 'p', '/', 'running', 1, 1);",
    )
    .unwrap();
    drop(db);
    let mut store = crate::Store::open(&path).unwrap();
    store
        .write(|w| -> rusqlite::Result<()> {
            w.give_prompt("agent_1", "first")?;
            w.give_prompt("agent_2", "second")
        })
        .unwrap();
    let unrecorded = store.write(|w| w.give_prompt("agent_3", "none"));
    let db = Connection::open(&path).unwrap();
    db.execute_batch("PRAGMA foreign_keys = ON; DELETE FROM agent_sessions WHERE id = 'agent_1'")
        .unwrap();
    drop(db);
    let reads = store.reads();
    assert_eq!(
        (
            reads.given_prompt("agent_1").unwrap(),
            reads.given_prompt("agent_2").unwrap(),
            unrecorded.map_err(|e| e.sqlite_error_code()),
        ),
        (
            None,
            Some("second".to_owned()),
            Err(Some(rusqlite::ErrorCode::ConstraintViolation))
        )
    );
}

#[test]
fn keeps_an_agents_labels_until_it_goes() {
    crate::fixture::upgrades_through("2026-12-14-agent-labels");
    let dir = crate::testing::TempDir::new("agent-labels");
    let path = dir.db("bazhen.db");
    let before = MIGRATIONS
        .iter()
        .position(|m| m.name == "2026-12-14-agent-labels")
        .unwrap();
    drop(crate::Store::open_with(&path, MIGRATIONS.get(..before).unwrap()).unwrap());
    let db = Connection::open(&path).unwrap();
    db.execute_batch(
        "INSERT INTO events (id, host_id, ts, type, entity_type, entity_id, actor, payload)
           SELECT 1, id, '2026-11-01T00:00:00.000Z', 'x', 'x', 'x', 'system', '{}' FROM host;
         INSERT INTO environments (id, kind, created_event_id) VALUES ('env_1', 'local', 1);
         INSERT INTO agent_sessions
           (id, environment_id, harness, project, cwd, state, created_event_id, updated_event_id)
         VALUES ('agent_1', 'env_1', 'codex', 'p', '/', 'running', 1, 1),
                ('agent_2', 'env_1', 'codex', 'p', '/', 'running', 1, 1);",
    )
    .unwrap();
    drop(db);
    let word = |text: &str| bazhen_protocol::names::LabelWord::parse(text).unwrap();
    let labels = |pairs: &[(&str, &str)]| -> std::collections::BTreeMap<_, _> {
        pairs.iter().map(|(k, v)| (word(k), word(v))).collect()
    };
    let mut store = crate::Store::open(&path).unwrap();
    store
        .write(|w| -> rusqlite::Result<()> {
            w.label("agent_1", &labels(&[("task", "t-1")]))?;
            w.label("agent_2", &labels(&[("task", "t-2"), ("work.role", "dev")]))
        })
        .unwrap();
    let code = |r: rusqlite::Result<()>| r.map_err(|e| e.sqlite_error_code());
    let unrecorded = code(store.write(|w| w.label("agent_3", &labels(&[("task", "t")]))));
    let again = code(store.write(|w| w.label("agent_2", &labels(&[("task", "t-3")]))));
    let db = Connection::open(&path).unwrap();
    let long = "w".repeat(65);
    let bad: Vec<_> = [
        ("a b", "v"),
        ("", "v"),
        ("k", ""),
        ("k", long.as_str()),
        ("é", "v"),
        ("k", "a\nb"),
        ("k", "*"),
        ("a\u{0}b", "v"),
        ("k", "a\u{0}b"),
    ]
    .into_iter()
    .map(|(key, value)| {
        db.execute(
            "INSERT INTO agent_labels (agent_id, key, value) VALUES ('agent_2', ?1, ?2)",
            (key, value),
        )
        .map(|_| ())
        .map_err(|e| e.sqlite_error_code())
    })
    .collect();
    db.execute_batch("PRAGMA foreign_keys = ON; DELETE FROM agent_sessions WHERE id = 'agent_1'")
        .unwrap();
    let kept: Vec<(String, String, String)> = db
        .prepare("SELECT agent_id, key, value FROM agent_labels ORDER BY agent_id, key")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    let row = |a: &str, k: &str, v: &str| (a.to_owned(), k.to_owned(), v.to_owned());
    let refused = Err(Some(rusqlite::ErrorCode::ConstraintViolation));
    assert_eq!(
        (kept, unrecorded, again, bad),
        (
            vec![
                row("agent_2", "task", "t-2"),
                row("agent_2", "work.role", "dev")
            ],
            refused,
            refused,
            vec![refused; 9]
        )
    );
}

#[test]
fn finds_the_latest_closed_items_by_an_index_not_by_reading_every_item() {
    let upgraded = crate::fixture::upgrades_through("2026-12-14-attention-closed-order");
    // The query reads columns that later ones added.
    drop(crate::Store::open(&upgraded.path).unwrap());
    let db = Connection::open(&upgraded.path).unwrap();
    let plan: Vec<String> = db
        .prepare(&format!(
            "EXPLAIN QUERY PLAN {}",
            crate::views::needs_you::ITEM_NEEDS
        ))
        .unwrap()
        .query_map([20], |row| row.get(3))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    let reads_all: Vec<&String> = plan.iter().filter(|s| s.starts_with("SCAN")).collect();
    assert_eq!(reads_all, [] as [&String; 0], "{plan:?}");
}

#[test]
fn dates_each_agent_s_last_state_change_from_its_latest_lamp_event_or_its_creation() {
    crate::fixture::upgrades_through("2026-12-21-agent-state-changed");
    let dir = crate::testing::TempDir::new("agent-state-changed");
    let path = dir.db("bazhen.db");
    let before = MIGRATIONS
        .iter()
        .position(|m| m.name == "2026-12-21-agent-state-changed")
        .unwrap();
    drop(crate::Store::open_with(&path, MIGRATIONS.get(..before).unwrap()).unwrap());
    let db = Connection::open(&path).unwrap();
    let events = [
        ("environment.registered", "environment", "env_1"),
        ("agent.launched", "agent", "agent_1"),
        ("agent.running", "agent", "agent_1"),
        ("agent.activity", "agent", "agent_1"),
        ("agent.renamed", "agent", "agent_1"),
        ("agent.usage", "agent", "agent_1"),
        ("agent.launched", "agent", "agent_3"),
        ("agent.transcript_recorded", "agent", "agent_3"),
        ("agent.signalled", "agent", "agent_3"),
        ("agent.launched", "agent", "agent_4"),
        ("agent.respawn_rejected", "agent", "agent_4"),
    ];
    for (id, (kind, entity, entity_id)) in (1_i64..).zip(events) {
        db.execute(
            "INSERT INTO events (id, host_id, ts, type, entity_type, entity_id, actor, payload)
             SELECT ?, id, '2026-11-01T00:00:00.000Z', ?, ?, ?, 'system', '{}' FROM host",
            (id, kind, entity, entity_id),
        )
        .unwrap();
    }
    db.execute_batch(
        "INSERT INTO environments (id, kind, created_event_id) VALUES ('env_1', 'local', 1);
         INSERT INTO agent_sessions
           (id, environment_id, harness, project, cwd, state, created_event_id, updated_event_id)
         VALUES ('agent_1', 'env_1', 'codex', 'p', '/', 'running', 2, 6),
           ('agent_2', 'env_1', 'codex', 'p', '/', 'closed', 1, 1),
           ('agent_3', 'env_1', 'codex', 'p', '/', 'starting', 7, 9),
           ('agent_4', 'env_1', 'codex', 'p', '/', 'exited', 10, 11);",
    )
    .unwrap();
    drop(db);
    drop(crate::Store::open(&path).unwrap());
    let db = Connection::open(&path).unwrap();
    let changed: Vec<(String, i64)> = db
        .prepare("SELECT id, state_changed_event_id FROM agent_sessions ORDER BY id")
        .unwrap()
        .query_map((), |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(
        changed,
        [
            ("agent_1".to_owned(), 4),
            ("agent_2".to_owned(), 1),
            ("agent_3".to_owned(), 7),
            ("agent_4".to_owned(), 11),
        ]
    );
}

#[test]
fn finds_an_agents_newest_observed_messages_by_an_index_not_by_reading_every_message() {
    let upgraded = crate::fixture::upgrades_through("2026-12-21-observed-by-agent");
    let db = Connection::open(&upgraded.path).unwrap();
    let plan: Vec<(i64, i64, String)> = db
        .prepare(&format!(
            "EXPLAIN QUERY PLAN {}",
            crate::views::agent::OBSERVED
        ))
        .unwrap()
        .query_map(("agent_01900000000070008000000000000001", 40), |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(3)?))
        })
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    let mut ways: Vec<i64> = plan
        .iter()
        .filter(|(_, _, step)| step.starts_with("CO-ROUTINE (subquery-"))
        .map(|(id, _, _)| *id)
        .collect();
    let mut steps = Vec::new();
    for (id, parent, step) in &plan {
        if ways.contains(parent) {
            ways.push(*id);
            steps.push(step.as_str());
        }
    }
    assert_eq!(
        steps,
        [
            "SEARCH observed_messages USING INDEX observed_messages_from (from_agent_id=?)",
            "SEARCH observed_messages USING INDEX observed_messages_to (to_agent_id=?)",
        ],
        "{plan:?}"
    );
}

#[test]
fn keeps_an_agents_notes_until_it_goes() {
    crate::fixture::upgrades_through("2026-12-22-agent-notes");
    let dir = crate::testing::TempDir::new("agent-notes");
    let path = dir.db("bazhen.db");
    drop(crate::Store::open(&path).unwrap());
    let db = Connection::open(&path).unwrap();
    db.execute_batch(
        "PRAGMA foreign_keys = ON;
         INSERT INTO events (id, host_id, ts, type, entity_type, entity_id, actor, payload)
         SELECT 1, id, '2026-11-01T00:00:01.000Z', 'agent.launched', 'agent', 'agent_1',
           'system', '{}' FROM host;
         INSERT INTO environments (id, kind, created_event_id) VALUES ('env_1', 'local', 1);
         INSERT INTO agent_sessions
           (id, environment_id, harness, project, cwd, state, created_event_id, updated_event_id)
         VALUES ('agent_1', 'env_1', 'codex', 'p', '/', 'running', 1, 1),
           ('agent_2', 'env_1', 'codex', 'p', '/', 'running', 1, 1);
         INSERT INTO agent_notes (event_id, agent_session_id, about, text, at)
         VALUES (2, 'agent_1', 'task_1', 'first', 't'), (3, 'agent_2', 'task_1', 'other', 't');
         DELETE FROM agent_sessions WHERE id = 'agent_1';",
    )
    .unwrap();
    let kept: Vec<(i64, String)> = db
        .prepare("SELECT event_id, agent_session_id FROM agent_notes ORDER BY event_id")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(kept, [(3, "agent_2".to_owned())]);
}

#[test]
fn labels_each_agent_with_the_role_it_was_launched_in_unless_it_has_that_label() {
    crate::fixture::upgrades_through("2026-12-22-agent-role-labels");
    let dir = crate::testing::TempDir::new("agent-role-labels");
    let path = dir.db("bazhen.db");
    let before = MIGRATIONS
        .iter()
        .position(|m| m.name == "2026-12-22-agent-role-labels")
        .unwrap();
    drop(crate::Store::open_with(&path, MIGRATIONS.get(..before).unwrap()).unwrap());
    let db = Connection::open(&path).unwrap();
    db.execute_batch(
        "INSERT INTO events (id, host_id, ts, type, entity_type, entity_id, actor, payload)
           SELECT 1, id, '2026-11-01T00:00:00.000Z', 'x', 'x', 'x', 'system', '{}' FROM host;
         INSERT INTO environments (id, kind, created_event_id) VALUES ('env_1', 'local', 1);
         INSERT INTO agent_sessions
           (id, environment_id, harness, project, cwd, state, role, created_event_id,
            updated_event_id)
         VALUES ('agent_1', 'env_1', 'codex', 'p', '/', 'running', 'worker', 1, 1),
           ('agent_2', 'env_1', 'codex', 'p', '/', 'running', NULL, 1, 1),
           ('agent_3', 'env_1', 'codex', 'p', '/', 'closed', 'lead', 1, 1),
           ('agent_4', 'env_1', 'codex', 'p', '/', 'running', 'lead', 1, 1),
           ('agent_5', 'env_1', 'codex', 'p', '/', 'running', 'two words', 1, 1);
         INSERT INTO agent_labels (agent_id, key, value)
         VALUES ('agent_3', 'task', 't-1'), ('agent_4', 'role', 'reviewer');",
    )
    .unwrap();
    drop(db);
    drop(crate::Store::open_with(&path, MIGRATIONS.get(..=before).unwrap()).unwrap());
    let db = Connection::open(&path).unwrap();
    let labels: Vec<String> = db
        .prepare(
            "SELECT agent_id || ' ' || key || '=' || value FROM agent_labels
             ORDER BY agent_id, key",
        )
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(
        labels,
        [
            "agent_1 role=worker",
            "agent_3 role=lead",
            "agent_3 task=t-1",
            "agent_4 role=reviewer",
        ]
    );
}

#[test]
fn reads_a_terminal_from_before_sizes_as_of_a_size_unknown() {
    crate::fixture::upgrades_through("2026-12-22-terminal-size");
    let dir = crate::testing::TempDir::new("terminal-size");
    let path = dir.db("bazhen.db");
    let before = MIGRATIONS
        .iter()
        .position(|m| m.name == "2026-12-22-terminal-size")
        .unwrap();
    drop(crate::Store::open_with(&path, MIGRATIONS.get(..before).unwrap()).unwrap());
    let db = Connection::open(&path).unwrap();
    db.execute_batch(
        "INSERT INTO events (id, host_id, ts, type, entity_type, entity_id, actor, payload)
           SELECT 1, id, '2026-11-01T00:00:00.000Z', 'x', 'x', 'x', 'system', '{}' FROM host;
         INSERT INTO terminals
           (id, host_id, state, generation, kind, created_event_id, updated_event_id)
           SELECT 'term_1', id, 'lost', 0, 'shell', 1, 1 FROM host;",
    )
    .unwrap();
    drop(db);
    let store = crate::Store::open(&path).unwrap();
    assert_eq!(store.reads().terminal_size("term_1").unwrap(), (None, None));
}

#[test]
fn keeps_what_an_agent_spent_once_it_goes() {
    crate::fixture::upgrades_through("2026-12-23-agent-costs");
    let dir = crate::testing::TempDir::new("agent-costs");
    let path = dir.db("bazhen.db");
    drop(crate::Store::open(&path).unwrap());
    let db = Connection::open(&path).unwrap();
    db.execute_batch(
        "PRAGMA foreign_keys = ON;
         INSERT INTO events (id, host_id, ts, type, entity_type, entity_id, actor, payload)
         SELECT 1, id, '2026-11-01T00:00:01.000Z', 'agent.launched', 'agent', 'agent_1',
           'system', '{}' FROM host;
         INSERT INTO environments (id, kind, created_event_id) VALUES ('env_1', 'local', 1);
         INSERT INTO agent_sessions
           (id, environment_id, harness, project, cwd, state, created_event_id, updated_event_id)
         VALUES ('agent_1', 'env_1', 'codex', 'p', '/', 'running', 1, 1);
         INSERT INTO agent_costs (agent_id, agent_name, harness, day, model, output_tokens)
         VALUES ('agent_1', 'p-1', 'codex', '2026-12-23', '', 5);
         DELETE FROM agent_sessions WHERE id = 'agent_1';",
    )
    .unwrap();
    let kept: (String, i64) = db
        .query_row(
            "SELECT agent_name, output_tokens FROM agent_costs",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(kept, ("p-1".to_owned(), 5));
}

#[test]
fn keeps_each_agents_role_as_its_label_and_its_prompt_once_the_core_drops_its_own() {
    crate::fixture::upgrades_through("2026-12-23-agent-role-dropped");
    let dir = crate::testing::TempDir::new("agent-role-dropped");
    let path = dir.db("bazhen.db");
    let before = MIGRATIONS
        .iter()
        .position(|m| m.name == "2026-12-22-agent-role-labels")
        .unwrap();
    drop(crate::Store::open_with(&path, MIGRATIONS.get(..before).unwrap()).unwrap());
    let db = Connection::open(&path).unwrap();
    db.execute_batch(
        "INSERT INTO events (id, host_id, ts, type, entity_type, entity_id, actor, payload)
           SELECT 1, id, '2026-11-01T00:00:00.000Z', 'agent.launched', 'agent', 'agent_1', 'system',
             '{\"role\":\"worker\"}' FROM host;
         INSERT INTO environments (id, kind, created_event_id) VALUES ('env_1', 'local', 1);
         INSERT INTO agent_sessions
           (id, environment_id, harness, project, cwd, state, role, prompt_hash, created_event_id,
            updated_event_id)
         VALUES ('agent_1', 'env_1', 'codex', 'p', '/', 'running', 'worker', 'h1', 1, 1),
           ('agent_2', 'env_1', 'codex', 'p', '/', 'closed', NULL, NULL, 1, 1),
           ('agent_3', 'env_1', 'codex', 'p', '/', 'running', 'lead', 'h3', 1, 1);
         INSERT INTO agent_prompts (agent_id, text) VALUES ('agent_1', 'Build it.');",
    )
    .unwrap();
    drop(db);
    // agent_launch reads the later launcher, effort and remote columns too.
    let at = MIGRATIONS
        .iter()
        .position(|m| m.name == "2026-12-28-agent-remote")
        .unwrap();
    let store = crate::Store::open_with(&path, MIGRATIONS.get(..=at).unwrap()).unwrap();
    let reads = store.reads();
    let kept = ["agent_1", "agent_2", "agent_3"].map(|agent| {
        let launch = reads.agent_launch(agent).unwrap().unwrap();
        (
            serde_json::to_string(&launch.labels).unwrap(),
            launch.prompt_hash,
            reads.given_prompt(agent).unwrap(),
        )
    });
    let text = |text: &str| Some(text.to_owned());
    assert_eq!(
        kept,
        [
            (
                r#"{"role":"worker"}"#.to_owned(),
                text("h1"),
                text("Build it.")
            ),
            ("{}".to_owned(), None, None),
            (r#"{"role":"lead"}"#.to_owned(), text("h3"), None),
        ]
    );
}

#[test]
fn keeps_who_confirmed_a_program_as_the_device_was_named_then() {
    crate::fixture::upgrades_through("2026-12-24-program-confirmations");
    let dir = crate::testing::TempDir::new("program-confirmations");
    let path = dir.db("bazhen.db");
    let at = MIGRATIONS
        .iter()
        .position(|m| m.name == "2026-12-24-program-confirmations")
        .unwrap();
    drop(crate::Store::open_with(&path, MIGRATIONS.get(..=at).unwrap()).unwrap());
    let db = Connection::open(&path).unwrap();
    db.execute_batch(
        "INSERT INTO devices (id, name, token_hash, paired_at, last_seen_at, secure)
           VALUES ('dev_1', 'Phone', 'h', 't1', 't1', 1);
         INSERT INTO program_confirmations (name, file, time_limit_seconds, sha256, text, at,
           device_id, device_name, device_paired_at)
           VALUES ('notify', '/f', 10, 's', 'x', 't2', 'dev_1', 'Phone', 't1');
         UPDATE devices SET name = 'Renamed';",
    )
    .unwrap();
    let kept: (String, String) = db
        .query_row(
            "SELECT device_name, text FROM program_confirmations",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(kept, ("Phone".to_owned(), "x".to_owned()));
}

#[test]
fn reads_agents_from_before_launchers_as_launched_through_none() {
    crate::fixture::upgrades_through("2026-12-24-agent-launchers");
    let dir = crate::testing::TempDir::new("agent-launchers");
    let path = dir.db("bazhen.db");
    let before = MIGRATIONS
        .iter()
        .position(|m| m.name == "2026-12-24-agent-launchers")
        .unwrap();
    drop(crate::Store::open_with(&path, MIGRATIONS.get(..before).unwrap()).unwrap());
    let db = Connection::open(&path).unwrap();
    db.execute_batch(
        "INSERT INTO events (id, host_id, ts, type, entity_type, entity_id, actor, payload)
           SELECT 1, id, '2026-11-01T00:00:00.000Z', 'agent.launched', 'agent', 'agent_1',
             'system', '{}' FROM host;
         INSERT INTO environments (id, kind, created_event_id) VALUES ('env_1', 'local', 1);
         INSERT INTO agent_sessions
           (id, environment_id, harness, project, cwd, state, model, created_event_id,
            updated_event_id)
         VALUES ('agent_1', 'env_1', 'codex', 'p', '/', 'running', 'big', 1, 1);",
    )
    .unwrap();
    drop(db);
    let store = crate::Store::open(&path).unwrap();
    let launch = store.reads().agent_launch("agent_1").unwrap().unwrap();
    assert_eq!(launch.model.unwrap().as_str(), "big");
    assert_eq!(launch.launcher, None);
    assert!(!store.reads().person_started_launcher("d1").unwrap());
}

#[test]
fn has_the_approver_off_in_a_database_from_before_its_switch() {
    let store = crate::fixture::upgrades_through("2026-12-24-approver-switch").store;
    assert!(!store.reads().approver_on().unwrap());
}

#[test]
fn switches_off_an_approver_left_on_from_before_and_forgets_its_script() {
    crate::fixture::upgrades_through("2026-12-25-approver-of-bazhens-own");
    let before = MIGRATIONS
        .iter()
        .position(|m| m.name == "2026-12-25-approver-of-bazhens-own")
        .unwrap();
    let after = |switched: &str| {
        let dir = crate::testing::TempDir::new("approver-own");
        let path = dir.db("bazhen.db");
        drop(crate::Store::open_with(&path, MIGRATIONS.get(..before).unwrap()).unwrap());
        let db = Connection::open(&path).unwrap();
        db.execute_batch(switched).unwrap();
        db.execute_batch(
            "INSERT INTO devices (id, name, token_hash, paired_at, last_seen_at, secure)
               VALUES ('dev_1', 'Phone', 'h', 't1', 't1', 1);
             INSERT INTO program_confirmations (name, file, time_limit_seconds, sha256, text, at,
                 device_id, device_name, device_paired_at)
               VALUES ('approver', '/a', 10, 's', 'x', 't3', 'dev_1', 'Phone', 't1'),
                      ('notify', '/n', 10, 's', 'x', 't3', 'dev_1', 'Phone', 't1');",
        )
        .unwrap();
        drop(db);
        let store = crate::Store::open_with(&path, MIGRATIONS.get(..=before).unwrap()).unwrap();
        let rows = "SELECT count(*) FROM approver_switch";
        let rows: i64 = store.db.query_row(rows, (), |row| row.get(0)).unwrap();
        let confirmed = |name: &str| {
            let of = "SELECT EXISTS (SELECT 1 FROM program_confirmations WHERE name = ?)";
            let found = store.db.query_row(of, [name], |row| row.get::<_, bool>(0));
            found.unwrap()
        };
        assert_eq!((confirmed("approver"), confirmed("notify")), (false, true));
        (store.reads().approver().unwrap(), rows)
    };
    let on = "INSERT INTO approver_switch (is_on, at) VALUES (0, 't1'), (1, 't2');";
    let off = "INSERT INTO approver_switch (is_on, at) VALUES (1, 't1'), (0, 't2');";
    assert_eq!(["", on, off].map(after), [(None, 0), (None, 3), (None, 2)]);
}

#[test]
fn forgets_what_was_confirmed_of_answers_toml_and_no_program() {
    crate::fixture::upgrades_through("2026-12-25-answers-list-dropped");
    let before = MIGRATIONS
        .iter()
        .position(|m| m.name == "2026-12-25-answers-list-dropped")
        .unwrap();
    let dir = crate::testing::TempDir::new("answers-list");
    let path = dir.db("bazhen.db");
    drop(crate::Store::open_with(&path, MIGRATIONS.get(..before).unwrap()).unwrap());
    let db = Connection::open(&path).unwrap();
    db.execute_batch(
        "INSERT INTO devices (id, name, token_hash, paired_at, last_seen_at, secure)
           VALUES ('dev_1', 'Phone', 'h', 't1', 't1', 1);
         INSERT INTO program_confirmations (name, file, time_limit_seconds, sha256, text, at,
             device_id, device_name, device_paired_at)
           VALUES ('answers.toml', '/a', 0, 's', 'x', 't2', 'dev_1', 'Phone', 't1'),
                  ('notify', '/n', 10, 's', 'x', 't2', 'dev_1', 'Phone', 't1');",
    )
    .unwrap();
    drop(db);
    let store = crate::Store::open_with(&path, MIGRATIONS.get(..=before).unwrap()).unwrap();
    let names = "SELECT name FROM program_confirmations";
    assert_eq!(
        crate::fixture::rows(&store.db, names, ()),
        [serde_json::json!({ "name": "notify" })]
    );
}

#[test]
fn keeps_where_each_device_paired_from_and_no_notice_of_a_pairing() {
    crate::fixture::upgrades_through("2026-12-25-device-origin");
    let before = MIGRATIONS
        .iter()
        .position(|m| m.name == "2026-12-25-device-origin")
        .unwrap();
    let dir = crate::testing::TempDir::new("device-origin");
    let path = dir.db("bazhen.db");
    drop(crate::Store::open_with(&path, MIGRATIONS.get(..before).unwrap()).unwrap());
    let db = Connection::open(&path).unwrap();
    // One paired and not looked at, one dismissed, one revoked, one whose notice says nothing of
    // where it paired from, and one with no notice; and a notice of something else.
    db.execute_batch(
        "INSERT INTO events (host_id, ts, type, entity_type, entity_id, actor, payload)
           SELECT id, 't1', 'notice.opened', 'notice', 'ntc_1', 'system',
             '{\"kind\":\"device_paired\"}' FROM host;
         INSERT INTO devices (id, name, token_hash, paired_at, last_seen_at, revoked_at, secure)
           VALUES ('dev_1', 'New', 'h1', 't1', 't1', NULL, 1),
                  ('dev_2', 'Known', 'h2', 't2', 't2', NULL, 1),
                  ('dev_3', 'Lost', 'h3', 't3', 't3', 't9', 1),
                  ('dev_4', 'Unsaid', 'h4', 't4', 't4', NULL, 1),
                  ('dev_5', 'Untold', 'h5', 't5', 't5', NULL, 1);
         INSERT INTO notices (id, kind, state, close_reason, summary, device_id, device_name,
             device_origin, created_event_id, updated_event_id)
           VALUES ('ntc_1', 'device_paired', 'open', NULL, 's', 'dev_1', 'New', 'https://a', 1, 1),
                  ('ntc_2', 'device_paired', 'closed', 'dismissed', 's', 'dev_2', 'Known',
                    'https://b', 1, 1),
                  ('ntc_3', 'device_paired', 'closed', 'revoked', 's', 'dev_3', 'Lost',
                    'https://c', 1, 1),
                  ('ntc_4', 'device_paired', 'open', NULL, 's', 'dev_4', 'Unsaid', NULL, 1, 1),
                  ('ntc_5', 'program_failed', 'open', NULL, 's', NULL, NULL, NULL, 1, 1);",
    )
    .unwrap();
    let log = "SELECT id, type, entity_id, payload FROM events ORDER BY id";
    let logged = crate::fixture::rows(&db, log, ());
    drop(db);
    let store = crate::Store::open_with(&path, MIGRATIONS.get(..=before).unwrap()).unwrap();
    let of = |sql: &str| crate::fixture::rows(&store.db, sql, ());
    let origins = of("SELECT id, origin, revoked_at FROM devices ORDER BY id");
    assert_eq!(
        serde_json::Value::Array(origins),
        serde_json::json!([
            { "id": "dev_1", "origin": "https://a", "revoked_at": null },
            { "id": "dev_2", "origin": "https://b", "revoked_at": null },
            { "id": "dev_3", "origin": "https://c", "revoked_at": "t9" },
            { "id": "dev_4", "origin": null, "revoked_at": null },
            { "id": "dev_5", "origin": null, "revoked_at": null },
        ])
    );
    assert_eq!(
        of("SELECT id FROM notices"),
        [serde_json::json!({ "id": "ntc_5" })]
    );
    assert_eq!(of(log), logged);
}

#[test]
fn reads_agents_from_before_pins_as_not_pinned() {
    crate::fixture::upgrades_through("2026-12-26-agent-pins");
    let dir = crate::testing::TempDir::new("agent-pins");
    let path = dir.db("bazhen.db");
    let before = MIGRATIONS
        .iter()
        .position(|m| m.name == "2026-12-26-agent-pins")
        .unwrap();
    drop(crate::Store::open_with(&path, MIGRATIONS.get(..before).unwrap()).unwrap());
    let db = Connection::open(&path).unwrap();
    db.execute_batch(
        "INSERT INTO events (id, host_id, ts, type, entity_type, entity_id, actor, payload)
           SELECT 1, id, '2026-11-01T00:00:00.000Z', 'x', 'x', 'x', 'system', '{}' FROM host;
         INSERT INTO environments (id, kind, created_event_id)
           VALUES ('env_01900000000070008000000000000001', 'local', 1);
         INSERT INTO agent_sessions
           (id, environment_id, harness, project, cwd, state, created_event_id, updated_event_id)
         VALUES ('agent_01900000000070008000000000000001', 'env_01900000000070008000000000000001',
           'codex', 'p', '/', 'running', 1, 1);",
    )
    .unwrap();
    drop(db);
    let store = crate::Store::open(&path).unwrap();
    let args = bazhen_protocol::views::AgentListArgs::default();
    let view = store.reads().agent_list(args, None).unwrap();
    let pinned: Vec<bool> = view.lists.agents.iter().map(|agent| agent.pinned).collect();
    assert_eq!(pinned, [false]);
}

#[test]
fn takes_an_agent_whose_kept_prompt_is_empty_as_told_nothing() {
    let upgrade = "2026-12-26-agent-prompts-told";
    crate::fixture::upgrades_through("2026-12-26-agent-prompts-told");
    let dir = crate::testing::TempDir::new("agent-prompts-told");
    let path = dir.db("bazhen.db");
    let before = MIGRATIONS.iter().position(|m| m.name == upgrade).unwrap();
    drop(crate::Store::open_with(&path, MIGRATIONS.get(..before).unwrap()).unwrap());
    let db = Connection::open(&path).unwrap();
    db.execute_batch(
        "INSERT INTO events (id, host_id, ts, type, entity_type, entity_id, actor, payload)
           SELECT 1, id, '2026-11-01T00:00:00.000Z', 'x', 'x', 'x', 'system', '{}' FROM host;
         INSERT INTO environments (id, kind, created_event_id) VALUES ('env_1', 'local', 1);
         INSERT INTO agent_sessions
           (id, environment_id, harness, project, cwd, state, created_event_id, updated_event_id)
         VALUES ('agent_1', 'env_1', 'codex', 'p', '/', 'running', 1, 1),
                ('agent_2', 'env_1', 'codex', 'p', '/', 'running', 1, 1);
         INSERT INTO agent_prompts (agent_id, text) VALUES ('agent_1', ''), ('agent_2', 'words');",
    )
    .unwrap();
    drop(db);
    let store = crate::Store::open(&path).unwrap();
    let reads = store.reads();
    assert_eq!(
        ["agent_1", "agent_2", "agent_3"].map(|agent| reads.told_words(agent).unwrap()),
        [false, true, true]
    );
}

#[test]
fn keeps_a_prompt_from_before_parts_were_kept_whole() {
    let upgrade = "2026-12-26-agent-prompts-parts";
    crate::fixture::upgrades_through("2026-12-26-agent-prompts-parts");
    let dir = crate::testing::TempDir::new("agent-prompts-parts");
    let path = dir.db("bazhen.db");
    let before = MIGRATIONS.iter().position(|m| m.name == upgrade).unwrap();
    drop(crate::Store::open_with(&path, MIGRATIONS.get(..before).unwrap()).unwrap());
    let db = Connection::open(&path).unwrap();
    db.execute_batch(
        "INSERT INTO events (id, host_id, ts, type, entity_type, entity_id, actor, payload)
           SELECT 1, id, '2026-11-01T00:00:00.000Z', 'x', 'x', 'x', 'system', '{}' FROM host;
         INSERT INTO environments (id, kind, created_event_id) VALUES ('env_1', 'local', 1);
         INSERT INTO agent_sessions
           (id, environment_id, harness, project, cwd, state, created_event_id, updated_event_id)
         VALUES ('agent_1', 'env_1', 'codex', 'p', '/', 'running', 1, 1),
                ('agent_2', 'env_1', 'codex', 'p', '/', 'running', 1, 1);
         INSERT INTO agent_prompts (agent_id, text) VALUES ('agent_1', 'words');",
    )
    .unwrap();
    drop(db);
    let mut store = crate::Store::open(&path).unwrap();
    let parted = crate::Prompt::default()
        .with("shared", "a")
        .with("own", "b");
    store
        .write(|w| w.give_prompt("agent_2", parted.clone()))
        .unwrap();
    let kept = |store: &crate::Store, agent| store.reads().kept_prompt(agent).unwrap();
    assert_eq!(
        ["agent_1", "agent_2", "agent_3"].map(|agent| kept(&store, agent)),
        [Some("words".into()), Some(parted), None]
    );
    let after = crate::Prompt::default()
        .with("own", "c")
        .with("worktree", "d");
    store
        .write(|w| w.replace_prompt("agent_2", &after, "hash"))
        .unwrap();
    assert_eq!(kept(&store, "agent_2"), Some(after));
}

#[test]
fn leaves_each_device_its_own_look_in_a_database_from_before_the_one_theme() {
    let upgraded = crate::fixture::upgrades_through("2026-12-26-theme").store;
    let expected = crate::Themed {
        chosen: bazhen_protocol::theme::Theme::System,
        look: bazhen_protocol::shells::TuiTheme::Dark,
    };
    assert_eq!(upgraded.reads().themed().unwrap(), expected);
}

#[test]
fn reads_agents_from_before_efforts_as_launched_with_none() {
    crate::fixture::upgrades_through("2026-12-27-agent-effort");
    let dir = crate::testing::TempDir::new("agent-effort");
    let path = dir.db("bazhen.db");
    let before = MIGRATIONS
        .iter()
        .position(|m| m.name == "2026-12-27-agent-effort")
        .unwrap();
    drop(crate::Store::open_with(&path, MIGRATIONS.get(..before).unwrap()).unwrap());
    let db = Connection::open(&path).unwrap();
    db.execute_batch(
        "INSERT INTO events (id, host_id, ts, type, entity_type, entity_id, actor, payload)
           SELECT 1, id, '2026-11-01T00:00:00.000Z', 'x', 'x', 'x', 'system', '{}' FROM host;
         INSERT INTO environments (id, kind, created_event_id) VALUES ('env_1', 'local', 1);
         INSERT INTO agent_sessions
           (id, environment_id, harness, project, cwd, state, created_event_id, updated_event_id)
         VALUES ('agent_1', 'env_1', 'codex', 'p', '/', 'running', 1, 1);",
    )
    .unwrap();
    drop(db);
    let store = crate::Store::open(&path).unwrap();
    let launch = store.reads().agent_launch("agent_1").unwrap().unwrap();
    assert_eq!(launch.effort, None);
}

#[test]
fn marks_the_answers_from_before_whose_body_names_their_item_and_no_other_mail() {
    let upgrade = "2026-12-27-mailbox-answers";
    crate::fixture::upgrades_through("2026-12-27-mailbox-answers");
    let dir = crate::testing::TempDir::new("mailbox-answers");
    let path = dir.db("bazhen.db");
    let before = MIGRATIONS.iter().position(|m| m.name == upgrade).unwrap();
    drop(crate::Store::open_with(&path, MIGRATIONS.get(..before).unwrap()).unwrap());
    let db = Connection::open(&path).unwrap();
    db.execute_batch(
        "INSERT INTO events (id, host_id, ts, type, entity_type, entity_id, actor, payload)
           SELECT 1, id, '2026-11-01T00:00:00.000Z', 'x', 'x', 'x', 'system', '{}' FROM host;
         INSERT INTO environments (id, kind, created_event_id) VALUES ('env_1', 'local', 1);
         INSERT INTO agent_sessions
           (id, environment_id, harness, project, cwd, state, created_event_id, updated_event_id)
         VALUES ('agent_1', 'env_1', 'codex', 'p', '/', 'running', 1, 1);
         INSERT INTO attention_items
           (id, agent_session_id, state, summary, main_agent, created_event_id, updated_event_id)
         VALUES ('attn_1', 'agent_1', 'closed', 'Ship?', 1, 1, 1),
                ('attn_2', 'agent_1', 'closed', 'Pin?', 1, 1, 1);",
    )
    .unwrap();
    let answer = "The human answered \"Pin?\" (attn_2). In their words, each line quoted:\n> ok";
    let mail = [
        ("msg_1", answer, Some(false)),
        ("msg_2", "ok", Some(false)),
        ("msg_3", answer, Some(true)),
        ("msg_4", answer, None),
    ];
    for (id, body, composed) in mail {
        db.execute(
            "INSERT INTO mailbox (id, agent_session_id, body, state, created_event_id,
               updated_event_id, composed)
             VALUES (?, 'agent_1', ?, 'delivered', 1, 1, ?)",
            (id, body, composed),
        )
        .unwrap();
    }
    drop(db);
    drop(crate::Store::open(&path).unwrap());
    let db = Connection::open(&path).unwrap();
    let marked: Vec<Option<String>> = db
        .prepare("SELECT answers FROM mailbox ORDER BY id")
        .unwrap()
        .query_map((), |row| row.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(marked, [Some("attn_2".to_owned()), None, None, None]);
}

#[test]
fn revokes_the_browsers_paired_by_a_cookie_and_keeps_what_points_to_them() {
    crate::fixture::upgrades_through("2026-12-27-device-keys");
    let before = MIGRATIONS
        .iter()
        .position(|m| m.name == "2026-12-27-device-keys")
        .unwrap();
    let dir = crate::testing::TempDir::new("device-keys");
    let path = dir.db("bazhen.db");
    drop(crate::Store::open_with(&path, MIGRATIONS.get(..before).unwrap()).unwrap());
    let db = Connection::open(&path).unwrap();
    // The first confirmed a program and dismissed a notice, so rows of two tables point to it.
    db.execute_batch(
        "PRAGMA foreign_keys = ON;
         INSERT INTO events (host_id, ts, type, entity_type, entity_id, actor, payload)
           SELECT id, 't1', 'notice.opened', 'notice', 'ntc_1', 'system', '{}' FROM host;
         INSERT INTO devices
             (id, name, token_hash, paired_at, last_seen_at, revoked_at, secure, origin)
           VALUES ('dev_1', 'Phone', 'h1', 't1', 't2', NULL, 1, 'https://a'),
                  ('dev_2', 'Lost', 'h2', 't1', 't2', 't9', 1, NULL),
                  ('dev_00000000000070008000000000000000', 'Desktop app', 'h3', 't1', 't2',
                    NULL, 0, NULL);
         INSERT INTO program_confirmations (name, file, time_limit_seconds, sha256, text, at,
             device_id, device_name, device_paired_at)
           VALUES ('notify', 'f', 1, 's', 'x', 't3', 'dev_1', 'Phone', 't1');
         INSERT INTO notices (id, kind, state, close_reason, summary, closed_from_device,
             created_event_id, updated_event_id)
           VALUES ('ntc_1', 'program_failed', 'closed', 'dismissed', 's', 'dev_1', 1, 1);",
    )
    .unwrap();
    drop(db);
    let store = crate::Store::open_with(&path, MIGRATIONS.get(..=before).unwrap()).unwrap();
    let of = |sql: &str| crate::fixture::rows(&store.db, sql, ());
    let devices = "SELECT id, name, kind, public_key, here, paired_at, last_seen_at, origin,
      revoked_at IS NOT NULL AS revoked FROM devices ORDER BY id DESC";
    let device = |id: &str, name: &str, kind: &str, here: i64, origin: Option<&str>| {
        serde_json::json!({
            "id": id, "name": name, "kind": kind, "public_key": null, "here": here,
            "paired_at": "t1", "last_seen_at": "t2", "origin": origin,
            "revoked": i64::from(kind == "browser"),
        })
    };
    assert_eq!(
        of(devices),
        [
            device("dev_2", "Lost", "browser", 0, None),
            device("dev_1", "Phone", "browser", 0, Some("https://a")),
            device(
                "dev_00000000000070008000000000000000",
                "Desktop app",
                "desktop",
                1,
                None
            ),
        ]
    );
    assert_eq!(
        of("SELECT revoked_at FROM devices WHERE id = 'dev_2'"),
        [serde_json::json!({ "revoked_at": "t9" })]
    );
    assert_eq!(
        of(
            "SELECT d.name FROM program_confirmations p JOIN devices d ON d.id = p.device_id
            UNION ALL
            SELECT d.name FROM notices n JOIN devices d ON d.id = n.closed_from_device"
        ),
        [
            serde_json::json!({ "name": "Phone" }),
            serde_json::json!({ "name": "Phone" })
        ]
    );
    // What pointed to the table still does: a row there may name no device that isn't one.
    assert_eq!(
        of("PRAGMA foreign_key_check"),
        Vec::<serde_json::Value>::new()
    );
    let stray = "UPDATE program_confirmations SET device_id = 'dev_none'";
    assert!(store.db.execute(stray, ()).is_err());
}

#[test]
fn draws_a_theme_chosen_before_colours_were_in_bazhens_own() {
    let upgrade = "2026-12-27-theme-colours";
    crate::fixture::upgrades_through("2026-12-27-theme-colours");
    let dir = crate::testing::TempDir::new("theme-colours");
    let path = dir.db("bazhen.db");
    let before = MIGRATIONS.iter().position(|m| m.name == upgrade).unwrap();
    drop(crate::Store::open_with(&path, MIGRATIONS.get(..before).unwrap()).unwrap());
    let db = Connection::open(&path).unwrap();
    db.execute_batch("UPDATE theme SET chosen = 'light', look = 'light'")
        .unwrap();
    drop(db);
    let store = crate::Store::open(&path).unwrap();
    let expected = crate::Drawn {
        look: bazhen_protocol::shells::TuiTheme::Light,
        colours: bazhen_protocol::theme::Colours::Bazhen,
    };
    assert_eq!(store.reads().drawn().unwrap(), expected);
}

#[test]
fn keeps_every_device_from_before_other_computers_with_no_apps_id() {
    crate::fixture::upgrades_through("2026-12-28-device-apps");
    let before = MIGRATIONS
        .iter()
        .position(|m| m.name == "2026-12-28-device-apps")
        .unwrap();
    let dir = crate::testing::TempDir::new("device-apps");
    let path = dir.db("bazhen.db");
    drop(crate::Store::open_with(&path, MIGRATIONS.get(..before).unwrap()).unwrap());
    let db = Connection::open(&path).unwrap();
    // The first confirmed a program, so a row of another table points to it.
    db.execute_batch(
        "PRAGMA foreign_keys = ON;
         INSERT INTO devices
             (id, name, kind, public_key, here, paired_at, last_seen_at, revoked_at, origin)
           VALUES ('dev_1', 'Phone', 'browser', x'01', 0, 't1', 't2', NULL, 'https://a'),
                  ('dev_2', 'Lost', 'browser', x'02', 1, 't1', 't2', 't9', NULL),
                  ('dev_00000000000070008000000000000000', 'Desktop app', 'desktop', NULL, 1, 't1',
                    't2', NULL, NULL);
         INSERT INTO program_confirmations (name, file, time_limit_seconds, sha256, text, at,
             device_id, device_name, device_paired_at)
           VALUES ('notify', 'f', 1, 's', 'x', 't3', 'dev_1', 'Phone', 't1');",
    )
    .unwrap();
    let devices = "SELECT id, name, kind, hex(public_key) AS key, here, paired_at, last_seen_at,
      revoked_at, origin FROM devices ORDER BY id";
    let was = crate::fixture::rows(&db, devices, ());
    drop(db);
    let store = crate::Store::open_with(&path, MIGRATIONS.get(..=before).unwrap()).unwrap();
    let of = |sql: &str| crate::fixture::rows(&store.db, sql, ());
    assert_eq!((was.len(), of(devices)), (3, was));
    assert_eq!(
        of("SELECT count(app_id_hash) AS known FROM devices"),
        [serde_json::json!({ "known": 0 })]
    );
    assert_eq!(
        of("PRAGMA foreign_key_check"),
        Vec::<serde_json::Value>::new()
    );
}

#[test]
fn keeps_all_mail_from_before_other_computers_as_no_other_computers() {
    use bazhen_protocol::ids::AgentId;
    use bazhen_protocol::mail::MessageSender;

    crate::fixture::upgrades_through("2026-12-28-mail-away");
    let before = MIGRATIONS
        .iter()
        .position(|m| m.name == "2026-12-28-mail-away")
        .unwrap();
    let dir = crate::testing::TempDir::new("mail-away");
    let path = dir.db("bazhen.db");
    drop(crate::Store::open_with(&path, MIGRATIONS.get(..before).unwrap()).unwrap());
    let db = Connection::open(&path).unwrap();
    let agent = "agent_01900000000070008000000000000001";
    db.execute_batch(&format!(
        "INSERT INTO events (id, host_id, ts, type, entity_type, entity_id, actor, payload)
           SELECT 1, id, '2026-11-01T00:00:00.000Z', 'x', 'x', 'x', 'system', '{{}}' FROM host;
         INSERT INTO environments (id, kind, created_event_id) VALUES ('env_1', 'local', 1);
         INSERT INTO agent_sessions
           (id, environment_id, harness, project, cwd, state, created_event_id, updated_event_id)
         VALUES ('{agent}', 'env_1', 'codex', 'p', '/', 'running', 1, 1);
         INSERT INTO mailbox (id, agent_session_id, body, state, created_event_id,
           updated_event_id, from_agent_id, composed, words)
         VALUES ('msg_01900000000070008000000000000001', '{agent}', 'a', 'queued', 1, 1, NULL, 0,
                  NULL),
                ('msg_01900000000070008000000000000002', '{agent}', 'b', 'seen', 1, 1, NULL, 1,
                  NULL),
                ('msg_01900000000070008000000000000003', '{agent}', 'c', 'delivered', 1, 1,
                  '{agent}', NULL, 'w'),
                ('msg_01900000000070008000000000000004', '{agent}', 'd', 'delivered', 1, 1, NULL,
                  NULL, NULL);"
    ))
    .unwrap();
    let mail = "SELECT id, agent_session_id, body, state, from_agent_id, composed, words
      FROM mailbox ORDER BY id";
    let was = crate::fixture::rows(&db, mail, ());
    drop(db);
    let store = crate::Store::open(&path).unwrap();
    assert_eq!(
        (was.len(), crate::fixture::rows(&store.db, mail, ())),
        (4, was)
    );
    let senders: Vec<MessageSender> = store
        .reads()
        .agent_messages(agent, 9)
        .unwrap()
        .into_iter()
        .map(|message| message.sender)
        .collect();
    let itself = MessageSender::Agent {
        agent_id: AgentId::parse(agent).unwrap(),
    };
    assert_eq!(senders.len(), 4);
    for sender in [
        MessageSender::Human,
        MessageSender::Bazhen,
        MessageSender::Unknown,
        itself,
    ] {
        assert!(senders.contains(&sender), "{sender:?}: {senders:?}");
    }
}

#[test]
fn leaves_the_store_as_it_was_where_the_tables_of_other_computers_fail_half_way() {
    let name = "2026-12-28-mail-away";
    let at = MIGRATIONS.iter().position(|m| m.name == name).unwrap();
    let before = MIGRATIONS.get(..at).unwrap();
    let dir = crate::testing::TempDir::new("mail-away-half");
    let path = dir.db("bazhen.db");
    drop(crate::Store::open_with(&path, before).unwrap());
    // Its last table is there already, so all its other statements run before it fails.
    let db = Connection::open(&path).unwrap();
    db.execute_batch("CREATE TABLE away_taken (a INTEGER) STRICT;")
        .unwrap();
    let schema = "SELECT name, sql FROM sqlite_schema ORDER BY name";
    let was = crate::fixture::rows(&db, schema, ());
    assert!(matches!(
        crate::Store::open_with(&path, MIGRATIONS.get(..=at).unwrap()),
        Err(crate::OpenError::NotUpgraded { .. })
    ));
    assert_eq!(crate::fixture::rows(&db, schema, ()), was);
    drop(db);
    let older = crate::Store::open_with(&path, before).unwrap();
    assert!(!older.applied_migrations().unwrap().contains(name));
}

#[test]
fn keeps_every_device_as_it_was_but_for_where_it_was_paired() {
    let upgrade = "2026-12-28-device-here-dropped";
    crate::fixture::upgrades_through("2026-12-28-device-here-dropped");
    let before = MIGRATIONS.iter().position(|m| m.name == upgrade).unwrap();
    let dir = crate::testing::TempDir::new("device-here-dropped");
    let path = dir.db("bazhen.db");
    drop(crate::Store::open_with(&path, MIGRATIONS.get(..before).unwrap()).unwrap());
    let db = Connection::open(&path).unwrap();
    // The first confirmed a program, so a row of another table points to it.
    db.execute_batch(
        "PRAGMA foreign_keys = ON;
         INSERT INTO devices
             (id, name, kind, public_key, here, paired_at, last_seen_at, revoked_at, origin,
              app_id_hash)
           VALUES ('dev_1', 'Laptop', 'browser', x'01', 1, 't1', 't2', NULL, 'http://a', NULL),
                  ('dev_2', 'Lost', 'browser', x'02', 0, 't1', 't2', 't9', NULL, NULL),
                  ('dev_3', 'PC', 'computer', NULL, 0, 't1', 't2', NULL, NULL, 'h'),
                  ('dev_00000000000070008000000000000000', 'Desktop app', 'desktop', NULL, 1, 't1',
                    't2', NULL, NULL, NULL);
         INSERT INTO program_confirmations (name, file, time_limit_seconds, sha256, text, at,
             device_id, device_name, device_paired_at)
           VALUES ('notify', 'f', 1, 's', 'x', 't3', 'dev_1', 'Laptop', 't1');",
    )
    .unwrap();
    let devices = "SELECT id, name, kind, hex(public_key) AS key, paired_at, last_seen_at,
      revoked_at, origin, app_id_hash FROM devices ORDER BY id";
    let was = crate::fixture::rows(&db, devices, ());
    drop(db);
    let store = crate::Store::open(&path).unwrap();
    let of = |sql: &str| crate::fixture::rows(&store.db, sql, ());
    assert_eq!((was.len(), of(devices)), (4, was));
    assert_eq!(
        of("SELECT count(*) AS n FROM pragma_table_info('devices') WHERE name = 'here'"),
        [serde_json::json!({ "n": 0 })]
    );
    assert_eq!(
        of("PRAGMA foreign_key_check"),
        Vec::<serde_json::Value>::new()
    );
}

#[test]
fn reads_agents_from_before_remote_ones_as_at_work_on_this_computer() {
    crate::fixture::upgrades_through("2026-12-28-agent-remote");
    let dir = crate::testing::TempDir::new("agent-remote");
    let path = dir.db("bazhen.db");
    let before = MIGRATIONS
        .iter()
        .position(|m| m.name == "2026-12-28-agent-remote")
        .unwrap();
    drop(crate::Store::open_with(&path, MIGRATIONS.get(..before).unwrap()).unwrap());
    let db = Connection::open(&path).unwrap();
    db.execute_batch(
        "INSERT INTO events (id, host_id, ts, type, entity_type, entity_id, actor, payload)
           SELECT 1, id, '2026-11-01T00:00:00.000Z', 'x', 'x', 'x', 'system', '{}' FROM host;
         INSERT INTO environments (id, kind, created_event_id) VALUES ('env_1', 'local', 1);
         INSERT INTO agent_sessions
           (id, environment_id, harness, project, cwd, state, created_event_id, updated_event_id)
         VALUES ('agent_1', 'env_1', 'codex', 'p', '/', 'running', 1, 1);",
    )
    .unwrap();
    drop(db);
    let store = crate::Store::open(&path).unwrap();
    let launch = store.reads().agent_launch("agent_1").unwrap().unwrap();
    assert_eq!(launch.remote, None);
}

#[test]
fn keeps_every_computer_known_and_no_sender_told_from_before_either_was_kept() {
    let upgrade = "2026-12-28-computers-forgotten";
    crate::fixture::upgrades_through("2026-12-28-computers-forgotten");
    let before = MIGRATIONS.iter().position(|m| m.name == upgrade).unwrap();
    let dir = crate::testing::TempDir::new("computers-forgotten");
    let path = dir.db("bazhen.db");
    drop(crate::Store::open_with(&path, MIGRATIONS.get(..before).unwrap()).unwrap());
    let db = Connection::open(&path).unwrap();
    db.execute_batch(
        "INSERT INTO events (host_id, ts, type, entity_type, entity_id, actor, payload)
           SELECT id, 't', 'x', 'x', 'x', 'system', '{}' FROM host;
         INSERT INTO environments (id, kind, created_event_id) VALUES ('env_1', 'local', 1);
         INSERT INTO agent_sessions (id, environment_id, harness, project, cwd, state, name,
             created_event_id, updated_event_id)
           VALUES ('agent_1', 'env_1', 'codex', 'p', '/w', 'running', 'ada', 1, 1);
         INSERT INTO computers (id, name, host, greeted_at) VALUES ('host_2', 'Mac', 'mac', 't');
         INSERT INTO away_sent (id, computer_id, computer_name, from_agent_id, sent_to, text,
             state, created_event_id, updated_event_id)
           VALUES ('msg_1', 'host_2', 'mac', 'agent_1', 'bob', 'hi', 'waiting', 1, 1);",
    )
    .unwrap();
    drop(db);
    let store = crate::Store::open(&path).unwrap();
    assert_eq!(
        crate::fixture::rows(
            &store.db,
            "SELECT c.name, c.forgotten_at, s.text, s.told FROM computers c
             JOIN away_sent s ON s.computer_id = c.id",
            ()
        ),
        [serde_json::json!({ "name": "Mac", "forgotten_at": null, "text": "hi", "told": 0 })]
    );
}

#[test]
fn lists_what_was_sent_to_other_computers_before_it_was_read_by_agent() {
    let upgrade = "2026-12-28-away-sent-by-agent";
    crate::fixture::upgrades_through("2026-12-28-away-sent-by-agent");
    let before = MIGRATIONS.iter().position(|m| m.name == upgrade).unwrap();
    let dir = crate::testing::TempDir::new("away-sent-by-agent");
    let path = dir.db("bazhen.db");
    drop(crate::Store::open_with(&path, MIGRATIONS.get(..before).unwrap()).unwrap());
    let db = Connection::open(&path).unwrap();
    db.execute_batch(
        "INSERT INTO events (host_id, ts, type, entity_type, entity_id, actor, payload)
           SELECT id, 't', 'x', 'x', 'x', 'system', '{}' FROM host;
         INSERT INTO environments (id, kind, created_event_id) VALUES ('env_1', 'local', 1);
         INSERT INTO agent_sessions (id, environment_id, harness, project, cwd, state, name,
             created_event_id, updated_event_id)
           VALUES ('agent_01900000000070008000000000000001', 'env_1', 'codex', 'p', '/w', 'running', 'ada', 1, 1);
         INSERT INTO computers (id, name, host, greeted_at) VALUES
           ('host_01900000000070008000000000000001', 'Mac', 'mac', 't');
         INSERT INTO away_sent (id, computer_id, computer_name, from_agent_id, sent_to, text,
             state, created_event_id, updated_event_id)
           VALUES ('msg_01900000000070008000000000000001', 'host_01900000000070008000000000000001',
             'mac', 'agent_01900000000070008000000000000001', 'bob', 'hi', 'waiting', 1, 1);",
    )
    .unwrap();
    drop(db);
    let store = crate::Store::open(&path).unwrap();
    let plan = crate::fixture::rows(
        &store.db,
        "EXPLAIN QUERY PLAN SELECT text FROM away_sent
         WHERE from_agent_id = 'agent_01900000000070008000000000000001' AND created_event_id < 9 ORDER BY created_event_id DESC",
        (),
    );
    let page = store
        .reads()
        .message_page("agent_01900000000070008000000000000001", None, 9);
    let found: Vec<_> = plan.iter().map(|step| step["detail"].as_str()).collect();
    assert_eq!(
        (page.unwrap().messages.len(), found),
        (
            1,
            vec![Some(
                "SEARCH away_sent USING INDEX away_sent_from \
                 (from_agent_id=? AND created_event_id<?)"
            )]
        )
    );
}

#[test]
fn keeps_every_computer_the_human_connected_as_it_was_before_an_entry_kept_the_one_before() {
    let upgrade = "2026-12-28-computer-links-before";
    crate::fixture::upgrades_through("2026-12-28-computer-links-before");
    let before = MIGRATIONS.iter().position(|m| m.name == upgrade).unwrap();
    let dir = crate::testing::TempDir::new("computer-links-before");
    let path = dir.db("bazhen.db");
    drop(crate::Store::open_with(&path, MIGRATIONS.get(..before).unwrap()).unwrap());
    let db = Connection::open(&path).unwrap();
    db.execute_batch(
        "INSERT INTO computers (id, name, host, greeted_at) VALUES
           ('host_01900000000070008000000000000001', 'Mac', 'mac', 't');
         INSERT INTO computer_links (name, destination, connected_at, computer_id) VALUES
           ('mac', 'my-mac', 't', 'host_01900000000070008000000000000001'),
           ('box', 'my-box', 't', NULL);",
    )
    .unwrap();
    drop(db);
    let store = crate::Store::open_with(&path, MIGRATIONS.get(..=before).unwrap()).unwrap();
    let links = crate::fixture::rows(
        &store.db,
        "SELECT name, destination, computer_id, before_id FROM computer_links ORDER BY name",
        (),
    );
    let mac = "host_01900000000070008000000000000001";
    assert_eq!(
        links,
        [
            serde_json::json!({ "name": "box", "destination": "my-box", "computer_id": null,
                "before_id": null }),
            serde_json::json!({ "name": "mac", "destination": "my-mac", "computer_id": mac,
                "before_id": null }),
        ]
    );
}

/// `mac`, which answered, `box`, which didn't, and a computer that connected by itself.
const LINKS_BY_NAME: &str = "INSERT INTO computers (id, name, host, greeted_at) VALUES
       ('host_01900000000070008000000000000001', 'Mac', 'mac', 't'),
       ('host_01900000000070008000000000000002', 'Lab', 'lab', 't');
     INSERT INTO computer_links (name, destination, connected_at, computer_id) VALUES
       ('mac', 'my-mac', 't', 'host_01900000000070008000000000000001'),
       ('box', 'my-box', 't', NULL);";

#[test]
fn drops_what_config_toml_named_and_forgets_the_computers_that_answered_there() {
    let upgrade = "2026-12-28-computer-links-by-id";
    crate::fixture::upgrades_through("2026-12-28-computer-links-by-id");
    let before = MIGRATIONS.iter().position(|m| m.name == upgrade).unwrap();
    let dir = crate::testing::TempDir::new("computer-links-by-id");
    let path = dir.db("bazhen.db");
    drop(crate::Store::open_with(&path, MIGRATIONS.get(..before).unwrap()).unwrap());
    let db = Connection::open(&path).unwrap();
    db.execute_batch(LINKS_BY_NAME).unwrap();
    drop(db);
    let computers = crate::Store::open(&path)
        .unwrap()
        .reads()
        .computers()
        .unwrap();
    assert_eq!(computers.links, []);
    let known: Vec<_> = computers.known.iter().map(|c| c.host.as_str()).collect();
    assert_eq!(known, ["lab"]);
}

#[test]
fn has_no_plugin_confirmed_in_a_database_from_before_them() {
    let upgraded = crate::fixture::upgrades_through("2026-12-28-plugin-confirmations");
    let reads = upgraded.store.reads();
    assert_eq!(reads.newest_plugin_changes().unwrap(), []);
    assert_eq!(reads.plugin_in_force("tickets").unwrap(), None);
}

#[test]
fn has_no_name_for_this_computer_in_a_database_from_before_it_was_kept() {
    let upgraded = crate::fixture::upgrades_through("2026-12-29-computer-name");
    assert_eq!(upgraded.store.reads().computer_name().unwrap(), None);
}

#[test]
fn wants_the_look_and_has_heard_nothing_in_a_database_from_before_it() {
    let upgraded = crate::fixture::upgrades_through("2026-12-29-updates");
    let kept = upgraded.store.reads().updates().unwrap();
    assert_eq!(
        kept,
        crate::updates::Updates {
            look: true,
            looked_at: None,
            failed: None,
            heard: None,
            closed: None,
        }
    );
}

#[test]
fn still_shows_the_notices_of_programs_once_what_was_confirmed_of_them_is_gone() {
    use bazhen_protocol::ids::DeviceId;
    use bazhen_protocol::mail::AttentionAction;

    let upgrade = "2026-12-29-programs-dropped";
    crate::fixture::upgrades_through("2026-12-29-programs-dropped");
    let before = MIGRATIONS.iter().position(|m| m.name == upgrade).unwrap();
    let dir = crate::testing::TempDir::new("programs-dropped");
    let path = dir.db("bazhen.db");
    drop(crate::Store::open_with(&path, MIGRATIONS.get(..before).unwrap()).unwrap());
    let db = Connection::open(&path).unwrap();
    let phone = "dev_01900000000070008000000000000001";
    let notice = |n: u8| format!("ntc_0190000000007000800000000000000{n}");
    let [confirmed, stopped, failed] = [1, 2, 3].map(notice);
    db.execute_batch(&format!(
        "PRAGMA foreign_keys = ON;
         INSERT INTO events (host_id, ts, type, entity_type, entity_id, actor, payload)
           SELECT id, '2026-12-28T00:00:00.000Z', 'x', 'x', 'x', 'system', '{{}}' FROM host;
         INSERT INTO devices (id, name, kind, public_key, paired_at, last_seen_at)
           VALUES ('{phone}', 'Phone', 'browser', x'01', '2026-12-28T00:00:00.000Z',
             '2026-12-28T00:00:00.000Z');
         INSERT INTO program_confirmations (name, file, time_limit_seconds, sha256, text, at,
             device_id, device_name, device_paired_at)
           VALUES ('links', '/l', 10, 's', 'x', 't2', '{phone}', 'Phone', 't1'),
                  ('notify', '/n', 10, 's', 'x', 't3', '{phone}', 'Phone', 't1'),
                  ('notify', '/n', 10, 's', NULL, 't4', '{phone}', 'Phone', 't1');
         INSERT INTO notices (id, kind, state, summary, created_event_id, updated_event_id)
           VALUES ('{confirmed}', 'program_confirmed', 'open', 'links was confirmed', 1, 1),
                  ('{stopped}', 'program_stopped', 'open', 'notify was stopped', 1, 1),
                  ('{failed}', 'program_failed', 'open', 'links fails', 1, 1);"
    ))
    .unwrap();
    drop(db);
    let mut store = crate::Store::open(&path).unwrap();
    assert_eq!(
        crate::fixture::rows(
            &store.db,
            "SELECT name FROM sqlite_schema WHERE name LIKE 'program%'",
            ()
        ),
        Vec::<serde_json::Value>::new()
    );
    let shown = |store: &crate::Store| {
        let args = bazhen_protocol::views::NeedsYouArgs { closed: 0 };
        let device = crate::ViewerClass::Device;
        let view =
            store
                .reads()
                .needs_you(device, args, &store.kinds(), &crate::testing::NoActions);
        let mut rows = view.unwrap().lists.open;
        rows.sort_by(|one, other| one.id.cmp(&other.id));
        rows.into_iter()
            .map(|row| (row.id, row.label, row.summary, row.actions))
            .collect::<Vec<_>>()
    };
    let row = |id: &str, label: &str, title: &str| {
        (
            id.to_owned(),
            label.to_owned(),
            title.to_owned(),
            vec![AttentionAction::Dismiss],
        )
    };
    assert_eq!(
        shown(&store),
        [
            row(&confirmed, "Program confirmed", "links was confirmed"),
            row(&stopped, "Program stopped", "notify was stopped"),
            row(&failed, "Program failed", "links fails"),
        ]
    );
    for notice in [confirmed, stopped, failed] {
        store
            .dismiss_notice(&crate::Dismissal {
                key: notice.clone(),
                notice,
                by: crate::Viewer::Device(DeviceId::parse(phone).unwrap()),
                from_device: None,
            })
            .unwrap();
    }
    assert_eq!(shown(&store), []);
}

#[test]
fn moves_the_preset_label_even_for_closed_agents_and_overwrites_a_conflicting_key() {
    crate::fixture::upgrades_through("2027-01-01-agent-preset-label");
    let dir = crate::testing::TempDir::new("agent-preset-label");
    let path = dir.db("bazhen.db");
    let at = MIGRATIONS
        .iter()
        .position(|m| m.name == "2027-01-01-agent-preset-label")
        .unwrap();
    let old = crate::Store::open_with(&path, MIGRATIONS.get(..at).unwrap()).unwrap();
    old.db
        .execute_batch(
            "INSERT INTO events (id, host_id, ts, type, entity_type, entity_id, actor, payload)
           SELECT 1, id, '2026-11-01T00:00:00.000Z', 'x', 'x', 'x', 'system', '{}' FROM host;
         INSERT INTO environments (id, kind, created_event_id) VALUES ('env_1', 'local', 1);
         INSERT INTO agent_sessions
           (id, environment_id, harness, project, cwd, state, created_event_id, updated_event_id)
         VALUES ('a', 'env_1', 'codex', 'p', '/', 'running', 1, 1),
                ('b', 'env_1', 'codex', 'p', '/', 'closed', 1, 1);
         INSERT INTO agent_labels (agent_id, key, value)
         VALUES ('a', 'role', 'worker'), ('a', 'preset', 'other'),
                ('b', 'role', 'coordinator'), ('b', 'task', 't-1');",
        )
        .unwrap();
    drop(old);
    let store = crate::Store::open_with(&path, MIGRATIONS.get(..=at).unwrap()).unwrap();
    let labels = |id| {
        let launch = store.reads().agent_launch(id).unwrap().unwrap();
        serde_json::to_string(&launch.labels).unwrap()
    };
    assert_eq!(
        [labels("a"), labels("b")],
        [
            r#"{"preset":"worker"}"#,
            r#"{"preset":"coordinator","task":"t-1"}"#
        ]
    );
}
