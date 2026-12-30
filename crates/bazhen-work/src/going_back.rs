//! What of the layer a person who goes back to a copy of the database from before an upgrade is told of,
//! and what stays: a task's number is never given twice, as its folder in the notebook stays, and a project's
//! agents get no worktrees again where a person turned those off.

use bazhen_store::Carry;
use rusqlite::Connection;
use serde::Serialize;

/// The layer's.
pub const CARRIED: &[Carry] = &[
    // The numbers given since, with the prefixes made since. One of a project that has another in the copy
    // isn't the one its new tasks take.
    (
        "task_prefixes",
        "INSERT INTO main.task_prefixes (prefix, project_key, last, current)
         SELECT prefix, project_key, last, current AND NOT EXISTS (SELECT 1 FROM untouched.task_prefixes u
           WHERE u.current AND u.project_key IS n.project_key)
         FROM newer.task_prefixes n WHERE true
         ON CONFLICT (prefix) DO UPDATE SET last = max(last, excluded.last);",
    ),
    // One forgotten and saved again has another id.
    (
        "projects",
        "UPDATE main.projects SET worktrees = 0
         WHERE id IN (SELECT id FROM newer.projects WHERE NOT worktrees)
           OR name_key IN (SELECT name_key FROM newer.projects WHERE NOT worktrees);",
    ),
];

/// A task by its short id, or its own where it has none yet.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct NewTask {
    pub id: String,
    pub title: String,
}

/// The tasks of the database `main` in `db` that aren't in `untouched`, a copy of it, the oldest first.
///
/// # Errors
///
/// `SQLite`'s.
pub fn tasks_since(db: &Connection) -> rusqlite::Result<Vec<NewTask>> {
    db.prepare(
        "SELECT coalesce(short_prefix || '-' || short_number, id), title FROM main.tasks
         WHERE id NOT IN (SELECT id FROM untouched.tasks) ORDER BY created_event_id",
    )?
    .query_map((), |row| {
        Ok(NewTask {
            id: row.get(0)?,
            title: row.get(1)?,
        })
    })?
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Carries from `newer` to a copy, both filled by their SQL, and gives the prefixes as they are then:
    /// each with its project, last number and whether it is current.
    fn carried(untouched: &str, newer: &str) -> Vec<(String, Option<String>, i64, bool)> {
        let db = Connection::open_in_memory().unwrap();
        let table = "(prefix TEXT PRIMARY KEY, project_key TEXT, last INTEGER NOT NULL,
            current INTEGER NOT NULL) STRICT;";
        db.execute_batch("ATTACH ':memory:' AS untouched; ATTACH ':memory:' AS newer;")
            .unwrap();
        for (schema, rows) in [
            ("main", untouched),
            ("untouched", untouched),
            ("newer", newer),
        ] {
            db.execute_batch(&format!(
                "CREATE TABLE {schema}.task_prefixes {table}
                 CREATE UNIQUE INDEX {schema}.one ON task_prefixes (project_key) WHERE current = 1;
                 INSERT INTO {schema}.task_prefixes VALUES {rows};"
            ))
            .unwrap();
        }
        db.execute_batch(CARRIED[0].1).unwrap();
        db.prepare("SELECT * FROM main.task_prefixes ORDER BY prefix")
            .unwrap()
            .query_map((), |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
            })
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    }

    #[test]
    fn a_project_whose_worktrees_were_turned_off_since_has_none_after_going_back() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch("ATTACH ':memory:' AS newer;").unwrap();
        for (schema, rows) in [
            (
                "main",
                "('p1', 'on', 1), ('p2', 'off', 1), ('p3', 'anew', 1), ('p4', 'was', 0), ('p5', 'gone', 1)",
            ),
            (
                "newer",
                "('p1', 'on', 1), ('p2', 'called', 0), ('p6', 'anew', 0), ('p4', 'was', 1)",
            ),
        ] {
            db.execute_batch(&format!(
                "CREATE TABLE {schema}.projects (id TEXT PRIMARY KEY, name_key TEXT NOT NULL UNIQUE,
                   worktrees INTEGER NOT NULL) STRICT;
                 INSERT INTO {schema}.projects VALUES {rows};"
            ))
            .unwrap();
        }
        db.execute_batch(CARRIED[1].1).unwrap();
        let with: String = db
            .query_row(
                "SELECT group_concat(id, ' ' ORDER BY id) FROM main.projects WHERE worktrees",
                (),
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(with, "p1 p5");
    }

    #[test]
    fn no_tasks_number_is_given_twice_after_going_back() {
        let now = carried(
            "('T', NULL, 4, 1), ('LK', 'link', 7, 1), ('OLD', 'gone', 3, 1)",
            "('T', NULL, 9, 1), ('LK', 'link', 8, 0), ('LN', 'link', 2, 1), ('NEW', 'new', 5, 1)",
        );
        let row = |prefix: &str, project: Option<&str>, last, current| {
            (prefix.to_owned(), project.map(str::to_owned), last, current)
        };
        assert_eq!(
            now,
            [
                row("LK", Some("link"), 8, true),
                row("LN", Some("link"), 2, false),
                row("NEW", Some("new"), 5, true),
                row("OLD", Some("gone"), 3, true),
                row("T", None, 9, true),
            ]
        );
    }
}
