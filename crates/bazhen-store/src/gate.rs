//! What SQL from outside the core may touch. A layer's statements are prepared with the gate armed
//! to what it owns: `SQLite` asks the authorizer about every table a statement reads or writes as
//! it prepares it, and the gate refuses any other table, a view or trigger the layer doesn't own,
//! any schema change and anything that would reach past the transaction. The gate is disarmed
//! once the statement is prepared, so the core's own statements, in the same transaction too, run
//! as before. Every connection the store opens has it.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use rusqlite::hooks::{AuthAction, AuthContext, Authorization};
use rusqlite::{Connection, Params, Row, Statement};

use crate::events::Reads;

/// What the statement being prepared may touch, or none while no layer's is.
pub(crate) type Gate = Arc<Mutex<Option<&'static [&'static str]>>>;

/// Sets the gate's authorizer on `db`, disarmed.
pub(crate) fn install(db: &mut Connection) -> rusqlite::Result<Gate> {
    let gate = Gate::default();
    let held = Arc::clone(&gate);
    db.authorizer(Some(move |context: AuthContext<'_>| {
        held_by(&held).map_or(Authorization::Allow, |owns| decide(owns, &context))
    }))?;
    Ok(gate)
}

/// The gate's setting. Nothing panics while holding it, and a setting is whole either way.
fn held_by(gate: &Gate) -> Option<&'static [&'static str]> {
    *lock(gate)
}

fn lock(gate: &Gate) -> MutexGuard<'_, Option<&'static [&'static str]>> {
    gate.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whether a statement that may touch `owns` may take `context`'s action: read or write a row of
/// a table of its own, select, recurse or call a function, by itself or through a view or trigger
/// of its own; nothing else.
fn decide(owns: &[&str], context: &AuthContext<'_>) -> Authorization {
    let owned = |name: &str| owns.iter().any(|o| o.eq_ignore_ascii_case(name));
    // `count(*)` reads a table with no database named. A layer can't attach one or make a
    // temporary table, so none named is `main`.
    let own = |table: &str| matches!(context.database_name, None | Some("main")) && owned(table);
    let through_own = context.accessor.is_none_or(owned);
    let allowed = through_own
        && match context.action {
            AuthAction::Read { table_name, .. }
            | AuthAction::Insert { table_name }
            | AuthAction::Update { table_name, .. }
            | AuthAction::Delete { table_name } => own(table_name),
            AuthAction::Select | AuthAction::Recursive | AuthAction::Function { .. } => true,
            _ => false,
        };
    if allowed {
        Authorization::Allow
    } else {
        Authorization::Deny
    }
}

/// The gate armed to `owns` until dropped, an unwinding panic or an early return too.
struct Armed<'g>(&'g Gate);

impl<'g> Armed<'g> {
    fn new(gate: &'g Gate, owns: &'static [&'static str]) -> Self {
        *lock(gate) = Some(owns);
        Self(gate)
    }
}

impl Drop for Armed<'_> {
    fn drop(&mut self) {
        *lock(self.0) = None;
    }
}

/// SQL from outside the core, on a connection the store opened: each statement may touch only
/// what `owns` names, and is one statement, prepared afresh so the gate always sees it. It offers
/// no connection, and rusqlite is built without its statement cache, so nothing prepared without
/// the gate reaches it.
#[derive(Debug)]
pub struct Gated<'c> {
    db: &'c Connection,
    gate: &'c Gate,
    owns: &'static [&'static str],
}

impl<'c> Gated<'c> {
    pub(crate) const fn new(
        db: &'c Connection,
        gate: &'c Gate,
        owns: &'static [&'static str],
    ) -> Self {
        Self { db, gate, owns }
    }

    fn prepare(&self, sql: &str) -> rusqlite::Result<Statement<'c>> {
        let _armed = Armed::new(self.gate, self.owns);
        self.db.prepare(sql)
    }

    /// Runs one statement, answering the rows it changed.
    ///
    /// # Errors
    ///
    /// `SQLite`'s, its authorization error for a table the layer doesn't own among them.
    pub fn execute(&self, sql: &str, params: impl Params) -> rusqlite::Result<usize> {
        self.prepare(sql)?.execute(params)
    }

    /// The first row of one query, read by `read`.
    ///
    /// # Errors
    ///
    /// As [`Gated::execute`], or `QueryReturnedNoRows`.
    pub fn query_row<T>(
        &self,
        sql: &str,
        params: impl Params,
        read: impl FnOnce(&Row<'_>) -> rusqlite::Result<T>,
    ) -> rusqlite::Result<T> {
        self.prepare(sql)?.query_row(params, read)
    }

    /// Every row of one query, each read by `read`.
    ///
    /// # Errors
    ///
    /// As [`Gated::execute`].
    pub fn query_map<T>(
        &self,
        sql: &str,
        params: impl Params,
        read: impl FnMut(&Row<'_>) -> rusqlite::Result<T>,
    ) -> rusqlite::Result<Vec<T>> {
        self.prepare(sql)?.query_map(params, read)?.collect()
    }

    /// The core's typed reads, on the same connection, in the same transaction.
    pub fn reads(&self) -> Reads<'c> {
        Reads(self.db)
    }
}

#[cfg(test)]
mod tests {
    use rusqlite::ErrorCode;

    use super::*;
    use crate::testing::TempDir;
    use crate::{Migration, Reader, Segment, Store};

    const NOTES: Migration = Migration {
        name: "2026-12-13-a-layers-notes",
        sql: "CREATE TABLE notes (id INTEGER PRIMARY KEY, body TEXT NOT NULL) STRICT;\n\
              CREATE VIEW recent AS SELECT body FROM notes;\n\
              CREATE VIEW unowned AS SELECT body FROM notes;\n",
        run: None,
    };
    const OWNS: &[&str] = &["notes", "recent"];

    fn layered(dir: &TempDir) -> Store {
        let layer = Segment {
            name: "a layer",
            migrations: &[NOTES],
        };
        Store::open_layered(&dir.db("a.db"), &[layer]).unwrap()
    }

    fn denied(result: rusqlite::Result<usize>) -> bool {
        result.is_err_and(|e| {
            e.sqlite_error_code() == Some(ErrorCode::AuthorizationForStatementDenied)
        })
    }

    #[test]
    fn lets_a_layer_write_and_read_its_own_tables_and_views_beside_the_core_s_reads() {
        let dir = TempDir::new("gate-own");
        let mut store = layered(&dir);
        let (written, epoch, events) = store
            .write(|w| -> rusqlite::Result<_> {
                let gated = w.gated(OWNS);
                gated.execute("INSERT INTO notes (body) VALUES (?1)", ["a"])?;
                gated.execute("UPDATE notes SET body = body || 'b'", ())?;
                let written: Vec<String> =
                    gated.query_map("SELECT body FROM recent", (), |r| r.get(0))?;
                let epoch = gated.reads().epoch().is_ok();
                let events: i64 =
                    w.connection()
                        .query_row("SELECT count(*) FROM events", (), |r| r.get(0))?;
                Ok((written, epoch, events >= 0))
            })
            .unwrap();
        let reader = Reader::open(&dir.db("a.db")).unwrap();
        let read: String = reader
            .gated(OWNS)
            .query_row("SELECT body FROM notes", (), |r| r.get(0))
            .unwrap();
        assert_eq!(
            (written, epoch, events, read),
            (vec!["ab".to_owned()], true, true, "ab".to_owned())
        );
    }

    #[test]
    fn refuses_a_layer_anything_but_rows_of_its_own_as_an_authorization_denial() {
        let dir = TempDir::new("gate-refuses");
        let mut store = layered(&dir);
        let refused = [
            "PRAGMA foreign_keys = OFF",
            "PRAGMA user_version",
            "ATTACH DATABASE ':memory:' AS other",
            "DETACH DATABASE other",
            "CREATE TABLE more (x INTEGER)",
            "CREATE TEMP TABLE more (x INTEGER)",
            "DROP TABLE notes",
            "ALTER TABLE notes ADD COLUMN y TEXT",
            "CREATE INDEX notes_body ON notes (body)",
            "CREATE TRIGGER t AFTER INSERT ON notes BEGIN DELETE FROM notes; END",
            "SAVEPOINT s",
            "RELEASE s",
            "BEGIN",
            "COMMIT",
            "SELECT id FROM events",
            "SELECT count(*) FROM host",
            "DELETE FROM events",
            "INSERT INTO notes (body) SELECT id FROM events",
            "UPDATE terminals SET id = id",
            "SELECT body FROM unowned",
            "SELECT name FROM sqlite_master",
        ];
        let written: Vec<(&str, bool)> = store
            .write(|w| -> rusqlite::Result<_> {
                let gated = w.gated(OWNS);
                Ok(refused
                    .iter()
                    .map(|sql| (*sql, denied(gated.execute(sql, ()))))
                    .collect())
            })
            .unwrap();
        let reader = Reader::open(&dir.db("a.db")).unwrap();
        let read: Vec<(&str, bool)> = refused
            .iter()
            .map(|sql| (*sql, denied(reader.gated(OWNS).execute(sql, ()))))
            .collect();
        let all: Vec<(&str, bool)> = refused.iter().map(|sql| (*sql, true)).collect();
        assert_eq!((written, read), (all.clone(), all));
    }

    #[test]
    fn runs_one_statement_of_a_layer_s_at_a_time_and_checks_a_second_as_it_would_the_first() {
        let dir = TempDir::new("gate-one");
        let mut store = layered(&dir);
        let (two, reaching, notes) = store
            .write(|w| -> rusqlite::Result<_> {
                let gated = w.gated(OWNS);
                let two = gated.execute(
                    "INSERT INTO notes (body) VALUES ('a'); INSERT INTO notes (body) VALUES ('b')",
                    (),
                );
                let reaching = gated.execute(
                    "INSERT INTO notes (body) VALUES ('a'); DELETE FROM events",
                    (),
                );
                let notes: i64 = gated.query_row("SELECT count(*) FROM notes", (), |r| r.get(0))?;
                Ok((two, reaching, notes))
            })
            .unwrap();
        assert!(
            matches!(two, Err(rusqlite::Error::MultipleStatement)),
            "{two:?}"
        );
        assert_eq!((denied(reaching), notes), (true, 0));
    }

    #[test]
    fn disarms_the_gate_after_a_refusal_or_a_panic_while_armed() {
        let dir = TempDir::new("gate-panic");
        let mut store = layered(&dir);
        let refused = store.write(|w| -> rusqlite::Result<usize> {
            w.gated(OWNS).execute("DELETE FROM events", ())
        });
        let after_refusal = store.db.prepare("SELECT count(*) FROM events").is_ok();
        let gate = Arc::clone(&store.gate);
        let panicked = std::panic::catch_unwind(move || {
            let _armed = Armed::new(&gate, OWNS);
            panic!("while armed");
        });
        let after_panic = store
            .write(|w| -> rusqlite::Result<i64> {
                w.connection()
                    .query_row("SELECT count(*) FROM events", (), |r| r.get(0))
            })
            .is_ok();
        assert_eq!(
            (
                denied(refused),
                after_refusal,
                panicked.is_err(),
                after_panic
            ),
            (true, true, true, true)
        );
    }
}
