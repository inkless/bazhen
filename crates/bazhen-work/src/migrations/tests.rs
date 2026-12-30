//! The upgrade tests of the work layer's migrations.

use bazhen_daemon::testing::TempDir;
use bazhen_store::{Segment, Store};
use rusqlite::Connection;

const HUMAN_TASK: &str = "task_0190a7b2c3d47e8f9a0b1c2d3e4f5a61";
const SUBTASK: &str = "task_0190a7b2c3d47e8f9a0b1c2d3e4f5a62";
const AGENT: &str = "agent_0190a7b2c3d47e8f9a0b1c2d3e4f5a63";
const GRANT: &str = "asg_0190a7b2c3d47e8f9a0b1c2d3e4f5a64";
const UNDER: &str = "asg_0190a7b2c3d47e8f9a0b1c2d3e4f5a65";

fn work() -> Segment {
    let work = crate::layer();
    Segment {
        name: work.name,
        owns: work.owns,
        adopts: work.adopts,
        migrations: work.migrations,
        events: work.events,
        attention: &[],
    }
}

/// Appends an event as the core did, answering its id.
fn event(db: &Connection, ts: &str, kind: &str, entity: &str, actor: &str) -> i64 {
    db.execute(
        "INSERT INTO events (host_id, ts, type, entity_type, entity_id, actor, payload)
         VALUES ((SELECT id FROM host), ?, ?, ?, ?, ?, '{}')",
        (ts, kind, kind.split('.').next().unwrap(), entity, actor),
    )
    .unwrap();
    db.last_insert_rowid()
}

/// A store the core's task tables hold a task of the human's and an agent's subtask of it
/// in, delegated under the agent's role on the first, with a note each, as the core made them.
fn upgraded(dir: &TempDir) -> Connection {
    let path = cores(dir);
    drop(Store::open_layered(&path, &[work()]).unwrap());
    Connection::open(&path).unwrap()
}

/// The store [`upgraded`] upgrades, as the core left it.
fn cores(dir: &TempDir) -> std::path::PathBuf {
    let path = dir.path().join("bazhen.db");
    drop(Store::open_layered(&path, &[]).unwrap());
    let db = Connection::open(&path).unwrap();
    let launched = event(
        &db,
        "2026-12-01T09:59:59.000Z",
        "agent.launched",
        AGENT,
        "user",
    );
    db.execute(
        "INSERT INTO environments (id, kind, created_event_id) VALUES ('env_local', 'local', ?)",
        [launched],
    )
    .unwrap();
    db.execute(
        "INSERT INTO agent_sessions (id, environment_id, harness, project, cwd, state,
           created_event_id, updated_event_id)
         VALUES (?, 'env_local', 'claude', 'p', '/r', 'running', ?, ?)",
        (AGENT, launched, launched),
    )
    .unwrap();
    let made = event(
        &db,
        "2026-12-01T10:00:00.000Z",
        "task.created",
        HUMAN_TASK,
        "human",
    );
    db.execute(
        "INSERT INTO tasks (id, title, brief, state, created_event_id, updated_event_id)
         VALUES (?, 'Ship', 'Ship it.', 'open', ?, ?)",
        (HUMAN_TASK, made, made),
    )
    .unwrap();
    let granted = event(
        &db,
        "2026-12-01T10:00:01.000Z",
        "assignment.granted",
        GRANT,
        "user",
    );
    db.execute(
        "INSERT INTO assignments (id, task_id, agent_session_id, role, state,
           created_event_id, updated_event_id)
         VALUES (?, ?, ?, 'lead', 'active', ?, ?)",
        (GRANT, HUMAN_TASK, AGENT, granted, granted),
    )
    .unwrap();
    let made = event(
        &db,
        "2026-12-01T10:00:02.000Z",
        "task.created",
        SUBTASK,
        AGENT,
    );
    db.execute(
        "INSERT INTO tasks (id, title, brief, state, owner_agent_id, parent_task_id,
           delegated_from, created_event_id, updated_event_id)
         VALUES (?, 'Test', 'Test it.', 'open', ?, ?, ?, ?, ?)",
        (SUBTASK, AGENT, HUMAN_TASK, GRANT, made, made),
    )
    .unwrap();
    let granted = event(
        &db,
        "2026-12-01T10:00:03.000Z",
        "assignment.granted",
        UNDER,
        AGENT,
    );
    db.execute(
        "INSERT INTO assignments (id, task_id, agent_session_id, role, parent_assignment_id,
           state, created_event_id, updated_event_id)
         VALUES (?, ?, ?, 'worker', ?, 'active', ?, ?)",
        (UNDER, SUBTASK, AGENT, GRANT, granted, granted),
    )
    .unwrap();
    for (ts, task, agent, role) in [
        ("2026-12-01T10:00:04.000Z", HUMAN_TASK, None, None),
        (
            "2026-12-01T10:00:05.000Z",
            SUBTASK,
            Some(AGENT),
            Some("worker"),
        ),
    ] {
        let noted = event(&db, ts, "task.noted", task, agent.unwrap_or("human"));
        db.execute(
            "INSERT INTO task_notes (event_id, task_id, agent_session_id, author_role, text,
               handoff)
             VALUES (?, ?, ?, ?, 'Noted.', 0)",
            (noted, task, agent, role),
        )
        .unwrap();
    }
    path
}

#[test]
fn refuses_to_adopt_a_task_or_a_note_whose_event_has_gone_and_keeps_the_core_s_tables() {
    // The core's keys keep an event its rows name; a store edited without them is all that loses
    // one. The subtask goes alone, nothing else naming it, so no other key refuses its loss.
    let lone = format!(
        "DELETE FROM task_notes WHERE task_id = '{SUBTASK}';
         DELETE FROM assignments WHERE id = '{UNDER}';
         DELETE FROM events WHERE id = (SELECT created_event_id FROM tasks WHERE id = '{SUBTASK}');"
    );
    let note = format!(
        "DELETE FROM events WHERE id = (SELECT max(event_id) FROM task_notes WHERE task_id = '{SUBTASK}');"
    );
    for (gone, edit, kept) in [("task", lone, ["2", "1"]), ("note", note, ["2", "2"])] {
        let dir = TempDir::try_new(&format!("adopt-{gone}")).unwrap();
        let path = cores(&dir);
        let db = Connection::open(&path).unwrap();
        db.execute_batch(&format!(
            "PRAGMA foreign_keys = OFF; {edit} PRAGMA foreign_keys = ON;"
        ))
        .unwrap();
        drop(db);
        let opened = Store::open_layered(&path, &[work()]).map(drop);
        let left = rows(
            &Connection::open(&path).unwrap(),
            "SELECT CAST((SELECT count(*) FROM tasks) AS TEXT),
               CAST((SELECT count(*) FROM task_notes) AS TEXT),
               CAST((SELECT count(*) FROM pragma_table_info('tasks')
                 WHERE name = 'created_by') AS TEXT)",
        );
        assert_eq!(
            (opened.is_err(), left),
            (
                true,
                vec![vec![
                    Some(kept[0].into()),
                    Some(kept[1].into()),
                    Some("0".into())
                ]]
            ),
            "{gone}"
        );
    }
}

/// The rows of `sql`, each column as text.
fn rows(db: &Connection, sql: &str) -> Vec<Vec<Option<String>>> {
    let mut statement = db.prepare(sql).unwrap();
    let width = statement.column_count();
    statement
        .query_map((), |row| {
            (0..width)
                .map(|i| row.get::<_, Option<String>>(i))
                .collect()
        })
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

/// The layer with only its migrations before the `n`th.
fn work_before(n: usize) -> Segment {
    let work = work();
    Segment {
        migrations: work.migrations.get(..n).unwrap(),
        ..work
    }
}

/// Opens a database at the layer's migration before `name`, after every core migration, and
/// upgrades it through `name`, as a build with it opens it. Asserts that it then records each
/// migration through `name`, missed none, and has the schema a fresh database migrated through
/// `name` has.
fn upgrades_through(name: &str) {
    let at = work()
        .migrations
        .iter()
        .position(|m| m.name == name)
        .unwrap_or_else(|| panic!("no migration {name}"));
    let dir = TempDir::try_new(&format!("upgrade-{name}")).unwrap();
    let fresh = dir.path().join("fresh.db");
    let fresh = Store::open_layered(&fresh, &[work_before(at + 1)]).unwrap();
    let path = dir.path().join("upgraded.db");
    drop(Store::open_layered(&path, &[work_before(at)]).unwrap());
    let upgraded = Store::open_layered(&path, &[work_before(at + 1)]).unwrap();
    assert_eq!(
        upgraded.applied_migrations().unwrap(),
        fresh.applied_migrations().unwrap(),
        "{name}"
    );
    assert_eq!(upgraded.missed(), [] as [String; 0], "{name}");
    let schema = "SELECT type, name, tbl_name, sql FROM sqlite_master ORDER BY type, name";
    assert_eq!(
        rows(&Connection::open(&path).unwrap(), schema),
        rows(
            &Connection::open(dir.path().join("fresh.db")).unwrap(),
            schema
        ),
        "{name}"
    );
}

#[test]
fn upgrades_through_the_adoption_of_the_core_s_task_tables() {
    upgrades_through("2026-12-20-adopt-tasks");
}

#[test]
fn upgrades_through_the_escalations_table() {
    upgrades_through("2026-12-20-escalations");
}

#[test]
fn keeps_who_made_each_task_and_when_each_note_was_written_as_their_events_have_them() {
    let dir = TempDir::try_new("adopt-backfill").unwrap();
    let db = upgraded(&dir);
    assert_eq!(
        rows(
            &db,
            "SELECT t.id, t.created_by, e.actor FROM tasks t
             JOIN events e ON e.id = t.created_event_id ORDER BY t.id"
        ),
        [
            [HUMAN_TASK, "human", "human"].map(|s| Some(s.to_owned())),
            [SUBTASK, AGENT, AGENT].map(|s| Some(s.to_owned())),
        ]
    );
    assert_eq!(
        rows(
            &db,
            "SELECT n.task_id, n.at, e.ts FROM task_notes n
             JOIN events e ON e.id = n.event_id ORDER BY n.event_id"
        ),
        [
            [
                HUMAN_TASK,
                "2026-12-01T10:00:04.000Z",
                "2026-12-01T10:00:04.000Z"
            ],
            [
                SUBTASK,
                "2026-12-01T10:00:05.000Z",
                "2026-12-01T10:00:05.000Z"
            ],
        ]
        .map(|row| row.map(|s| Some(s.to_owned())))
    );
}

#[test]
fn keeps_each_task_and_assignment_keyed_to_the_layer_s_rows_alone() {
    let dir = TempDir::try_new("adopt-keys").unwrap();
    let db = upgraded(&dir);
    assert_eq!(
        rows(
            &db,
            "SELECT id, parent_task_id, delegated_from, owner_agent_id FROM tasks ORDER BY id"
        ),
        [
            vec![Some(HUMAN_TASK.to_owned()), None, None, None],
            vec![
                Some(SUBTASK.to_owned()),
                Some(HUMAN_TASK.to_owned()),
                Some(GRANT.to_owned()),
                Some(AGENT.to_owned()),
            ],
        ]
    );
    assert_eq!(
        rows(
            &db,
            "SELECT m.name, f.\"from\", f.\"table\" FROM sqlite_master m,
               pragma_foreign_key_list(m.name) f
             WHERE m.name IN ('tasks', 'assignments', 'task_notes')
             ORDER BY m.name, f.\"from\""
        ),
        [
            ["assignments", "parent_assignment_id", "assignments"],
            ["assignments", "task_id", "tasks"],
            ["task_notes", "task_id", "tasks"],
            ["tasks", "delegated_from", "assignments"],
            ["tasks", "parent_task_id", "tasks"],
        ]
        .map(|row| row.map(|s| Some(s.to_owned())))
    );
    assert_eq!(rows(&db, "PRAGMA foreign_key_check"), Vec::<Vec<_>>::new());
}

#[test]
fn keeps_aside_each_note_an_agent_wrote_at_its_time_its_event_or_its_agent_gone_and_no_human_s() {
    upgrades_through("2026-12-22-agent-notes-to-file");
    let dir = TempDir::try_new("notes-aside").unwrap();
    let path = cores(&dir);
    let at = work()
        .migrations
        .iter()
        .position(|m| m.name == "2026-12-22-agent-notes-to-file")
        .unwrap();
    drop(Store::open_layered(&path, &[work_before(at)]).unwrap());
    let gone = "agent_0190a7b2c3d47e8f9a0b1c2d3e4f5a6f";
    let db = Connection::open(&path).unwrap();
    db.execute(
        "DELETE FROM events WHERE type = 'task.noted' AND actor = ?",
        [AGENT],
    )
    .unwrap();
    db.execute(
        "INSERT INTO task_notes (event_id, task_id, agent_session_id, author_role, text, handoff,
           at) VALUES (90, ?, ?, 'worker', 'Gone.', 1, '2026-12-01T11:00:00.000Z')",
        (SUBTASK, gone),
    )
    .unwrap();
    drop(db);
    drop(Store::open_layered(&path, &[work()]).unwrap());
    let aside = rows(
        &Connection::open(&path).unwrap(),
        "SELECT agent_session_id, task_id, text, at FROM agent_notes_to_file ORDER BY event_id",
    );
    let row = |agent: &str, text: &str, at: &str| {
        [agent, SUBTASK, text, at]
            .map(|s| Some(s.to_owned()))
            .to_vec()
    };
    assert_eq!(
        aside,
        [
            row(AGENT, "Noted.", "2026-12-01T10:00:05.000Z"),
            row(gone, "Gone.", "2026-12-01T11:00:00.000Z"),
        ]
    );
}

#[test]
fn upgrades_through_when_a_task_finished() {
    upgrades_through("2026-12-22-task-finished-at");
}

#[test]
fn upgrades_through_the_projects_table() {
    upgrades_through("2026-12-22-projects");
}

#[test]
fn makes_no_project_of_the_labels_agents_have_and_leaves_the_agents_view_as_it_was() {
    let dir = TempDir::try_new("projects-labels").unwrap();
    let path = cores(&dir);
    // The view refuses the fixture's environment id and harness.
    Connection::open(&path)
        .unwrap()
        .execute_batch(
            "PRAGMA foreign_keys = OFF;
             UPDATE environments SET id = 'env_0190a7b2c3d47e8f9a0b1c2d3e4f5a60';
             UPDATE agent_sessions SET harness = 'claude-code',
               environment_id = 'env_0190a7b2c3d47e8f9a0b1c2d3e4f5a60';",
        )
        .unwrap();
    let at = work()
        .migrations
        .iter()
        .position(|m| m.name == "2026-12-22-projects")
        .unwrap();
    let agents = |store: &Store| {
        store
            .reads()
            .agent_list(bazhen_protocol::views::AgentListArgs::default(), None)
            .unwrap()
            .lists
    };
    let before = agents(&Store::open_layered(&path, &[work_before(at)]).unwrap());
    let after = agents(&Store::open_layered(&path, &[work()]).unwrap());
    let labels: Vec<&str> = before.groups.iter().map(|g| g.project.as_str()).collect();
    assert_eq!(labels, ["p"]);
    assert_eq!(after, before);
    assert_eq!(
        rows(
            &Connection::open(&path).unwrap(),
            "SELECT name FROM projects"
        ),
        Vec::<Vec<_>>::new()
    );
}

#[test]
fn upgrades_through_the_mark_on_the_subtasks_that_fell_to_the_human() {
    upgrades_through("2026-12-24-escalations-fell");
}

#[test]
fn keeps_each_escalation_open_before_the_mark_as_a_question_its_agent_asked() {
    const ASKED: &str = "attn_0190a7b2c3d47e8f9a0b1c2d3e4f5a66";
    let name = "2026-12-24-escalations-fell";
    let at = work().migrations.iter().position(|m| m.name == name);
    let dir = TempDir::try_new("escalations-fell").unwrap();
    let path = dir.path().join("a.db");
    drop(Store::open_layered(&path, &[work_before(at.unwrap())]).unwrap());
    let db = Connection::open(&path).unwrap();
    db.execute(
        "INSERT INTO escalations (attention_id, task_id) VALUES (?, ?)",
        [ASKED, SUBTASK],
    )
    .unwrap();
    drop(db);
    drop(Store::open_layered(&path, &[work()]).unwrap());
    assert_eq!(
        rows(
            &Connection::open(&path).unwrap(),
            "SELECT attention_id, task_id, CAST(fell AS TEXT) FROM escalations"
        ),
        [[ASKED, SUBTASK, "0"].map(|s| Some(s.to_owned()))]
    );
}

#[test]
fn upgrades_through_the_questions_table() {
    upgrades_through("2026-12-24-questions");
}

#[test]
fn upgrades_through_whom_a_question_is_asked_of_next() {
    upgrades_through("2026-12-24-question-turns");
}

#[test]
fn keeps_each_question_an_agent_has_at_the_upgrade_with_its_time_and_the_human_next() {
    const ASKED: &str = "attn_0190a7b2c3d47e8f9a0b1c2d3e4f5a66";
    let name = "2026-12-24-question-turns";
    let at = work().migrations.iter().position(|m| m.name == name);
    let dir = TempDir::try_new("question-turns").unwrap();
    let path = dir.path().join("a.db");
    drop(Store::open_layered(&path, &[work_before(at.unwrap())]).unwrap());
    let db = Connection::open(&path).unwrap();
    db.execute(
        "INSERT INTO questions (id, agent_id, text, asked_at, lead_id, left_ms)
         VALUES (?, 'asker', 'Pin 24?', '1', 'lead', 60000)",
        [ASKED],
    )
    .unwrap();
    drop(db);
    drop(Store::open_layered(&path, &[work()]).unwrap());
    assert_eq!(
        rows(
            &Connection::open(&path).unwrap(),
            "SELECT q.id, q.lead_id, CAST(q.left_ms AS TEXT), t.who
             FROM questions q LEFT JOIN question_turns t ON t.question_id = q.id
             WHERE q.attention_id IS NULL AND q.ended_at IS NULL"
        ),
        [[Some(ASKED), Some("lead"), Some("60000"), None].map(|s| s.map(str::to_owned))]
    );
}

#[test]
fn upgrades_through_who_is_asked_first() {
    upgrades_through("2026-12-25-asked-first");
}

#[test]
fn upgrades_through_what_a_task_is_planned_as() {
    upgrades_through("2026-12-25-task-plans");
}

#[test]
fn puts_each_task_there_is_in_its_maker_s_project_its_parent_s_or_its_first_agent_s_in_one() {
    let dir = TempDir::try_new("task-projects").unwrap();
    let path = cores(&dir);
    let at = work()
        .migrations
        .iter()
        .position(|m| m.name == "2026-12-25-task-plans")
        .unwrap();
    drop(Store::open_layered(&path, &[work_before(at)]).unwrap());
    let db = Connection::open(&path).unwrap();
    // An agent's row stays when it closes; `gone` has none, as one a store lost.
    for (id, project, state) in [
        ("agent_none", "", "running"),
        ("agent_lark", "lark", "closed"),
        ("agent_fern", "fern", "closed"),
    ] {
        db.execute(
            "INSERT INTO agent_sessions (id, environment_id, harness, project, cwd, state,
               created_event_id, updated_event_id)
             VALUES (?, 'env_local', 'claude', ?, '/r', ?, 1, 1)",
            (id, project, state),
        )
        .unwrap();
    }
    // A subtask before its parent, by id and by age.
    db.execute_batch(
        "DELETE FROM task_notes; DELETE FROM assignments WHERE parent_assignment_id IS NOT NULL;
         DELETE FROM tasks WHERE parent_task_id IS NOT NULL;
         DELETE FROM assignments; DELETE FROM tasks;
         PRAGMA foreign_keys = OFF;
         INSERT INTO tasks (id, title, brief, state, parent_task_id, created_event_id,
           updated_event_id, created_by) VALUES
           ('a-below', 'T', '', 'open', 'z-given', 1, 1, 'human'),
           ('b-agents', 'T', '', 'done', NULL, 2, 2, 'agent_lark'),
           ('c-own', 'T', '', 'open', 'b-agents', 3, 3, 'agent_fern'),
           ('d-of-none', 'T', '', 'open', 'b-agents', 4, 4, 'agent_none'),
           ('e-of-gone', 'T', '', 'open', NULL, 5, 5, 'agent_gone'),
           ('f-untouched', 'T', '', 'open', NULL, 6, 6, 'human'),
           ('z-given', 'T', '', 'cancelled', NULL, 7, 7, 'human');
         INSERT INTO assignments (id, task_id, agent_session_id, role, state, created_event_id,
           updated_event_id) VALUES
           ('1', 'z-given', 'agent_fern', 'worker', 'ended', 30, 30),
           ('2', 'z-given', 'agent_lark', 'worker', 'ended', 20, 40),
           ('3', 'z-given', 'agent_none', 'worker', 'ended', 10, 50),
           ('4', 'b-agents', 'agent_fern', 'worker', 'ended', 11, 11),
           ('5', 'e-of-gone', 'agent_gone', 'worker', 'ended', 12, 12);
         PRAGMA foreign_keys = ON;",
    )
    .unwrap();
    drop(db);
    drop(Store::open_layered(&path, &[work()]).unwrap());
    let found = rows(
        &Connection::open(&path).unwrap(),
        "SELECT id, project, CAST(put_off AS TEXT) FROM tasks ORDER BY id",
    );
    let row = |id: &str, project: Option<&str>| {
        vec![
            Some(id.to_owned()),
            project.map(str::to_owned),
            Some("0".to_owned()),
        ]
    };
    assert_eq!(
        found,
        [
            row("a-below", Some("lark")),
            row("b-agents", Some("lark")),
            row("c-own", Some("fern")),
            row("d-of-none", Some("lark")),
            row("e-of-gone", None),
            row("f-untouched", None),
            row("z-given", Some("lark")),
        ]
    );
}

#[test]
fn upgrades_through_tasks_short_ids() {
    upgrades_through("2026-12-25-task-short-ids");
}

#[test]
fn upgrades_through_the_end_of_who_is_asked_first() {
    upgrades_through("2026-12-25-asked-first-dropped");
}

#[test]
fn drops_who_the_human_chose_to_be_asked_first_and_leaves_each_question_as_it_is() {
    let name = "2026-12-25-asked-first-dropped";
    let at = work().migrations.iter().position(|m| m.name == name);
    let dir = TempDir::try_new("asked-first-dropped").unwrap();
    let path = dir.path().join("bazhen.db");
    drop(Store::open_layered(&path, &[work_before(at.unwrap())]).unwrap());
    let db = Connection::open(&path).unwrap();
    db.execute_batch(
        "INSERT INTO asked_first (project, name, first) VALUES
           ('lark', 'plan', 'human'), ('fern', 'plan', 'agent');
         INSERT INTO questions (id, agent_id, task_id, name, text, asked_at, lead_id, left_ms,
             attention_id)
           VALUES
           ('att_agents', 'agent_a', 'task_a', 'plan', 'Ship it?', '2026-12-25T10:00:00.000Z', 'agent_l',
             60000, NULL),
           ('att_humans', 'agent_a', 'task_a', 'plan', 'Pin it?', '2026-12-25T10:00:00.000Z', 'agent_l',
             NULL, 'att_card');
         INSERT INTO question_turns (question_id, behind, who, time_ms) VALUES
           ('att_agents', 0, 'ann', 1000);",
    )
    .unwrap();
    let kept = |db: &Connection| {
        [
            "SELECT id, agent_id, task_id, name, text, asked_at, lead_id, CAST(left_ms AS TEXT),
               attention_id, answer, ended_at FROM questions ORDER BY id",
            "SELECT question_id, CAST(behind AS TEXT), who, CAST(time_ms AS TEXT)
             FROM question_turns",
        ]
        .map(|sql| rows(db, sql))
    };
    let before = kept(&db);
    drop(db);
    drop(Store::open_layered(&path, &[work()]).unwrap());
    let db = Connection::open(&path).unwrap();
    let there = "SELECT name FROM sqlite_master WHERE name = 'asked_first'";
    assert_eq!(rows(&db, there), Vec::<Vec<Option<String>>>::new());
    assert_eq!(before.each_ref().map(Vec::len), [2, 1]);
    assert_eq!(kept(&db), before);
}

#[test]
fn upgrades_through_the_projects_places() {
    upgrades_through("2026-12-25-project-places");
}

#[test]
fn puts_the_projects_there_are_in_the_order_of_their_names_in_any_case() {
    let dir = TempDir::try_new("project-places").unwrap();
    let path = cores(&dir);
    let at = work()
        .migrations
        .iter()
        .position(|m| m.name == "2026-12-25-project-places")
        .unwrap();
    drop(Store::open_layered(&path, &[work_before(at)]).unwrap());
    Connection::open(&path)
        .unwrap()
        .execute_batch(
            "INSERT INTO projects (id, name, name_key, folder, created_at) VALUES
               ('p1', 'zeta', 'zeta', '/z', '2026-12-22T12:00:00.000Z'),
               ('p2', 'Beta', 'beta', '/b', '2026-12-22T12:00:01.000Z'),
               ('p3', 'alpha', 'alpha', '/a', '2026-12-22T12:00:02.000Z');",
        )
        .unwrap();
    drop(Store::open_layered(&path, &[work()]).unwrap());
    let row = |name: &str, place: &str| vec![Some(name.to_owned()), Some(place.to_owned())];
    assert_eq!(
        rows(
            &Connection::open(&path).unwrap(),
            "SELECT name, CAST(place AS TEXT) FROM projects ORDER BY place"
        ),
        [row("alpha", "1"), row("Beta", "2"), row("zeta", "3")]
    );
}

#[test]
fn upgrades_through_handoff_notes_made_plain() {
    upgrades_through("2026-12-25-handoff-notes-plain");
}

#[test]
fn keeps_a_note_marked_as_a_handoff_as_a_note_like_any_other() {
    let dir = TempDir::try_new("handoff-notes-plain").unwrap();
    let path = cores(&dir);
    let at = work()
        .migrations
        .iter()
        .position(|m| m.name == "2026-12-25-handoff-notes-plain")
        .unwrap();
    drop(Store::open_layered(&path, &[work_before(at)]).unwrap());
    let db = Connection::open(&path).unwrap();
    db.execute_batch(&format!(
        "INSERT INTO task_notes (event_id, task_id, agent_session_id, author_role, text, handoff,
             at) VALUES
           (90, '{SUBTASK}', '{AGENT}', 'worker', 'Begin at CI.', 1, '2026-12-01T11:00:00.000Z'),
           (91, '{SUBTASK}', NULL, NULL, 'Go on.', 0, '2026-12-01T12:00:00.000Z');"
    ))
    .unwrap();
    let notes = "SELECT CAST(event_id AS TEXT), task_id, agent_session_id, author_role, text, at
         FROM task_notes ORDER BY event_id";
    let before = rows(&db, notes);
    drop(db);
    drop(Store::open_layered(&path, &[work()]).unwrap());
    let db = Connection::open(&path).unwrap();
    let marks = "SELECT name FROM pragma_table_info('task_notes') WHERE name = 'handoff'";
    assert_eq!(rows(&db, marks), Vec::<Vec<Option<String>>>::new());
    let index = "SELECT name FROM pragma_index_info('task_notes_task') ORDER BY seqno";
    assert_eq!(
        rows(&db, index),
        ["task_id", "event_id"].map(|column| vec![Some(column.to_owned())])
    );
    assert_eq!(before.len(), 4);
    assert_eq!(rows(&db, notes), before);
}

#[test]
fn upgrades_through_the_names_made_projects() {
    upgrades_through("2026-12-25-names-made-projects");
}

#[test]
fn keeps_aside_each_name_live_agents_run_under_with_each_folder_and_the_first_agent_there() {
    let name = "2026-12-25-names-made-projects";
    let at = work().migrations.iter().position(|m| m.name == name);
    let dir = TempDir::try_new("names-made").unwrap();
    let path = cores(&dir);
    drop(Store::open_layered(&path, &[work_before(at.unwrap())]).unwrap());
    let db = Connection::open(&path).unwrap();
    db.execute("UPDATE agent_sessions SET state = 'closed'", ())
        .unwrap();
    let mut started = Vec::new();
    for (n, (project, cwd, state)) in [
        ("playground", "/w/playground", "closed"),
        ("playground", "/w/playground", "running"),
        ("bazhen-uat", "/bazhen-uat", "lost"),
        ("playground", "/w/playground", "starting"),
        ("playground", "/w/tree", "running"),
        ("", "/w/playground", "running"),
        ("ended", "/w/ended", "failed"),
    ]
    .into_iter()
    .enumerate()
    {
        let agent = format!("agent_0190a7b2c3d47e8f9a0b1c2d3e4f5b{n:02}");
        let ts = "2026-12-02T10:00:00.000Z";
        let launched = event(&db, ts, "agent.launched", &agent, "user");
        db.execute(
            "INSERT INTO agent_sessions (id, environment_id, harness, project, cwd, state,
               created_event_id, updated_event_id)
             VALUES (?1, 'env_local', 'claude', ?2, ?3, ?4, ?5, ?5)",
            (&agent, project, cwd, state, launched),
        )
        .unwrap();
        started.push(launched.to_string());
    }
    drop(db);
    drop(Store::open_layered(&path, &[work()]).unwrap());
    let kept = rows(
        &Connection::open(&path).unwrap(),
        "SELECT name, folder, CAST(started AS TEXT) FROM project_names_to_make ORDER BY started",
    );
    assert_eq!(
        kept,
        [
            ["playground", "/w/playground", &started[1]],
            ["bazhen-uat", "/bazhen-uat", &started[2]],
            ["playground", "/w/tree", &started[4]],
        ]
        .map(|row| row.map(|column| Some(column.to_owned())))
    );
}

#[test]
fn upgrades_through_the_links_on_a_task() {
    upgrades_through("2026-12-25-task-links");
}

#[test]
fn upgrades_through_the_projects_worktrees() {
    upgrades_through("2026-12-25-project-worktrees");
}

#[test]
fn turns_worktrees_on_for_the_projects_there_are() {
    let dir = TempDir::try_new("project-worktrees").unwrap();
    let path = cores(&dir);
    let at = work()
        .migrations
        .iter()
        .position(|m| m.name == "2026-12-25-project-worktrees")
        .unwrap();
    drop(Store::open_layered(&path, &[work_before(at)]).unwrap());
    Connection::open(&path)
        .unwrap()
        .execute_batch(
            "INSERT INTO projects (id, name, name_key, folder, created_at) VALUES
               ('p1', 'app', 'app', '/a', '2026-12-22T12:00:00.000Z');",
        )
        .unwrap();
    drop(Store::open_layered(&path, &[work()]).unwrap());
    assert_eq!(
        rows(
            &Connection::open(&path).unwrap(),
            "SELECT name, CAST(worktrees AS TEXT) FROM projects"
        ),
        [["app", "1"].map(|s| Some(s.to_owned()))]
    );
}

#[test]
fn upgrades_through_who_finished_a_task() {
    upgrades_through("2026-12-26-task-finished-by");
}

#[test]
fn names_who_finished_each_task_last_as_its_event_has_it_and_no_one_for_an_open_one_or_none() {
    let dir = TempDir::try_new("finished-by").unwrap();
    let path = cores(&dir);
    let name = "2026-12-26-task-finished-by";
    let at = work().migrations.iter().position(|m| m.name == name);
    drop(Store::open_layered(&path, &[work_before(at.unwrap())]).unwrap());
    let db = Connection::open(&path).unwrap();
    db.execute_batch(
        "INSERT INTO tasks (id, title, brief, state, created_event_id, updated_event_id,
           created_by) VALUES
           ('a-users', 'T', '', 'done', 1, 1, 'human'),
           ('b-again', 'T', '', 'cancelled', 1, 1, 'human'),
           ('c-open-again', 'T', '', 'open', 1, 1, 'human'),
           ('d-event-gone', 'T', '', 'done', 1, 1, 'human');",
    )
    .unwrap();
    for (task, by) in [
        ("a-users", "user"),
        ("b-again", "human"),
        ("b-again", AGENT),
        ("c-open-again", AGENT),
    ] {
        event(&db, "2026-12-26T10:00:00.000Z", "task.finished", task, by);
    }
    drop(db);
    drop(Store::open_layered(&path, &[work()]).unwrap());
    let row = |id: &str, by: Option<&str>| vec![Some(id.to_owned()), by.map(str::to_owned)];
    assert_eq!(
        rows(
            &Connection::open(&path).unwrap(),
            "SELECT id, finished_by FROM tasks WHERE id LIKE '_-%' ORDER BY id"
        ),
        [
            row("a-users", Some("human")),
            row("b-again", Some(AGENT)),
            row("c-open-again", None),
            row("d-event-gone", None),
        ]
    );
}

#[test]
fn upgrades_through_an_assignment_with_no_preset() {
    upgrades_through("2026-12-26-assignment-preset-optional");
}

/// A store at the migration before the one that lets an assignment have no preset, holding
/// assignments active, ended and given again, one delegated under another and a task under one.
fn held_before_no_preset(dir: &TempDir) -> std::path::PathBuf {
    let path = cores(dir);
    let name = "2026-12-26-task-finished-by";
    let at = work().migrations.iter().position(|m| m.name == name);
    drop(Store::open_layered(&path, &[work_before(at.unwrap() + 1)]).unwrap());
    Connection::open(&path)
        .unwrap()
        .execute_batch(&format!(
            "UPDATE assignments SET state = 'ended', end_reason = 'task_finished'
               WHERE id = '{UNDER}';
             INSERT INTO assignments (id, task_id, agent_session_id, role, state,
               created_event_id, updated_event_id)
             SELECT 'asg_again', task_id, agent_session_id, 'retired-preset', 'active',
               created_event_id, updated_event_id FROM assignments WHERE id = '{UNDER}';"
        ))
        .unwrap();
    path
}

/// Every row of the adopted tables, and the schema, keys and indexes around them; all but the
/// declaration of the assignments table itself, which the migration changes.
fn held(path: &std::path::Path) -> Vec<Vec<Vec<Option<String>>>> {
    let db = Connection::open(path).unwrap();
    [
        "SELECT id, task_id, agent_session_id, role, parent_assignment_id, state, end_reason,
           CAST(created_event_id AS TEXT), CAST(updated_event_id AS TEXT)
         FROM assignments ORDER BY id",
        "SELECT id, delegated_from FROM tasks ORDER BY id",
        "SELECT CAST(event_id AS TEXT), task_id, author_role, text FROM task_notes ORDER BY 1",
        "SELECT type, name, tbl_name, sql FROM sqlite_master WHERE name <> 'assignments'
         ORDER BY type, name",
        "SELECT name, type, CAST(pk AS TEXT) FROM pragma_table_info('assignments') ORDER BY name",
        "SELECT \"table\", \"from\", \"to\", on_delete FROM pragma_foreign_key_list('assignments')
         ORDER BY \"from\"",
        "SELECT \"table\" FROM pragma_foreign_key_check",
    ]
    .map(|sql| rows(&db, sql))
    .to_vec()
}

fn preset_required(path: &std::path::Path) -> Vec<Vec<Option<String>>> {
    rows(
        &Connection::open(path).unwrap(),
        "SELECT CAST(\"notnull\" AS TEXT) FROM pragma_table_info('assignments')
         WHERE name = 'role'",
    )
}

#[test]
fn lets_an_assignment_have_no_preset_and_keeps_every_row_key_and_index() {
    let dir = TempDir::try_new("no-preset").unwrap();
    let path = held_before_no_preset(&dir);
    let before = held(&path);
    let name = "2026-12-26-assignment-preset-optional";
    let at = work().migrations.iter().position(|m| m.name == name);
    drop(Store::open_layered(&path, &[work_before(at.unwrap() + 1)]).unwrap());
    assert_eq!(
        (held(&path), preset_required(&path)),
        (before, vec![vec![Some("0".to_owned())]])
    );
}

#[test]
fn keeps_the_assignments_as_they_were_when_letting_one_have_no_preset_fails_halfway() {
    let dir = TempDir::try_new("no-preset-halfway").unwrap();
    let path = held_before_no_preset(&dir);
    Connection::open(&path)
        .unwrap()
        .execute_batch(
            "CREATE TRIGGER refuses BEFORE UPDATE ON assignments WHEN new.id = 'asg_again'
             BEGIN SELECT RAISE(ABORT, 'refused'); END",
        )
        .unwrap();
    let before = held(&path);
    let opened = Store::open_layered(&path, &[work()]).map(drop);
    assert_eq!(
        (opened.is_err(), held(&path), preset_required(&path)),
        (true, before, vec![vec![Some("1".to_owned())]])
    );
}

#[test]
fn upgrades_through_the_pages_opened_last() {
    upgrades_through("2026-12-27-notebook-opened");
}

#[test]
fn upgrades_through_the_folders_set_on_agents() {
    upgrades_through("2026-12-28-agent-notes-folders");
}

#[test]
fn upgrades_through_the_questions_about_pages() {
    upgrades_through("2026-12-29-asked-pages");
}

#[test]
fn upgrades_through_the_files_pinned() {
    upgrades_through("2026-12-29-notebook-pinned");
}
