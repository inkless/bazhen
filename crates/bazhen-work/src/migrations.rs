//! The work layer's migrations, in the order a database runs them, after the core's. One is never
//! edited, renamed or removed: it has run on users' databases, and the binary's `shipped.jsonl`
//! holds it there.

use bazhen_store::Migration;

pub(crate) const MIGRATIONS: &[Migration] = &[
    Migration {
        name: "2026-12-20-adopt-tasks",
        sql: include_str!("migrations/2026-12-20-adopt-tasks.sql"),
        run: None,
    },
    Migration {
        name: "2026-12-20-escalations",
        sql: include_str!("migrations/2026-12-20-escalations.sql"),
        run: None,
    },
];

/// The core's tables the layer takes over, and their indexes, which its first migration rebuilds.
pub(crate) const ADOPTS: &[&str] = &[
    "tasks",
    "assignments",
    "task_notes",
    "tasks_parent",
    "assignments_task",
    "assignments_agent",
    "assignments_parent",
    "task_notes_task",
    "task_notes_agent",
];

/// What the layer's SQL may touch: what it adopts, the tables its first migration rebuilds them
/// in, the tables it makes, and the names its recursive reads give their CTEs, since SQLite names
/// a CTE as what the reads inside it go through. Those last are [`SCRATCH`].
pub(crate) const OWNS: &[&str] = &[
    "tasks",
    "assignments",
    "task_notes",
    "tasks_parent",
    "assignments_task",
    "assignments_agent",
    "assignments_parent",
    "task_notes_task",
    "task_notes_agent",
    "tasks_new",
    "assignments_new",
    "task_notes_new",
    "escalations",
    "work_under",
    "work_up",
    "work_down",
];

/// What of [`OWNS`] no schema holds: the tables the first migration rebuilds the adopted ones in,
/// then names back, and the names the recursive reads give their CTEs.
pub(crate) const SCRATCH: &[&str] = &[
    "tasks_new",
    "assignments_new",
    "task_notes_new",
    "work_under",
    "work_up",
    "work_down",
];

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use bazhen_store::{Segment, Store};
    use rusqlite::Connection;

    const HUMAN_TASK: &str = "task_0190a7b2c3d47e8f9a0b1c2d3e4f5a61";
    const SUBTASK: &str = "task_0190a7b2c3d47e8f9a0b1c2d3e4f5a62";
    const AGENT: &str = "agent_0190a7b2c3d47e8f9a0b1c2d3e4f5a63";
    const GRANT: &str = "asg_0190a7b2c3d47e8f9a0b1c2d3e4f5a64";
    const UNDER: &str = "asg_0190a7b2c3d47e8f9a0b1c2d3e4f5a65";

    /// A directory of the test's own, removed when the test ends.
    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("bz-work-{name}-{}", std::process::id()));
            std::fs::create_dir(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            // A directory left in the temp dir costs nothing a test would see.
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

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
        let path = dir.0.join("bazhen.db");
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
        drop(db);
        drop(Store::open_layered(&path, &[work()]).unwrap());
        Connection::open(&path).unwrap()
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

    #[test]
    fn keeps_who_made_each_task_and_when_each_note_was_written_as_their_events_have_them() {
        let dir = TempDir::new("adopt-backfill");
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
        let dir = TempDir::new("adopt-keys");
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
}
