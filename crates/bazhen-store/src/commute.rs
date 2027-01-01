//! Each migration run last, as a database that missed it runs it: after every migration a fresh
//! database runs after it. It must leave the schema a fresh database has, or a database that ran a
//! later migration first loses that one's work, so two migrations that don't commute fail here.
//! One that builds on an older one, as `BUILDS_ON` lists, can't run without it, so it runs after it
//! here too, and the older one is held only to the rest.
//! Schemas are compared by their shape, which a column added late can't change.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use crate::fixture::rows;
use crate::testing::TempDir;
use crate::{MIGRATIONS, Migration, NUMBERED_MIGRATIONS, Store};
use rusqlite::Connection;
use serde_json::{Value, json};

/// SQL as `SQLite` keeps it, without `--` comments, and with each run of whitespace one space.
fn squeezed(sql: Option<&str>) -> String {
    let uncommented: Vec<&str> = sql
        .unwrap_or_default()
        .lines()
        .map(|line| line.split_once("--").map_or(line, |(code, _)| code))
        .collect();
    uncommented
        .join("\n")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// The `CHECK` constraints in a table's `CREATE TABLE`, each as written from its `(` to the `)`
/// that closes it, sorted.
fn checks_of(sql: Option<&str>) -> Vec<String> {
    let text = squeezed(sql);
    let upper = text.to_ascii_uppercase();
    let bytes = text.as_bytes();
    let mut checks = Vec::new();
    let mut from = 0;
    while let Some(at) = upper.get(from..).and_then(|rest| rest.find("CHECK")) {
        let at = from + at;
        from = at + "CHECK".len();
        let word = |i: Option<usize>| {
            i.and_then(|i| bytes.get(i))
                .is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_')
        };
        if word(at.checked_sub(1)) || word(Some(from)) {
            continue;
        }
        let rest = text.get(from..).unwrap();
        let open = from + (rest.len() - rest.trim_start().len());
        if bytes.get(open) != Some(&b'(') {
            continue;
        }
        let mut depth = 0_u32;
        let mut end = text.len();
        for (i, b) in bytes.iter().enumerate().skip(open) {
            match b {
                b'(' => depth += 1,
                b')' => depth -= 1,
                _ => {}
            }
            if depth == 0 {
                end = i + 1;
                break;
            }
        }
        checks.push(text.get(open..end).unwrap().to_owned());
    }
    checks.sort();
    checks
}

/// Each object of a database's schema, by its type and name, as `shape_of` gives it.
type Shape = BTreeMap<(String, String), Value>;

/// A table's foreign keys, whatever order they were declared in: each one's columns, in its own
/// order, with the table they reference and what it does on update and delete.
fn foreign_keys_of(db: &Connection, table: &str) -> Vec<Value> {
    let mut keys: BTreeMap<i64, Vec<Value>> = BTreeMap::new();
    for mut column in rows(
        db,
        r#"SELECT id, seq, "table", "from", "to", on_update, on_delete, "match"
             FROM pragma_foreign_key_list(?) ORDER BY id, seq"#,
        [table],
    ) {
        let id = column["id"].as_i64().unwrap();
        column.as_object_mut().unwrap().remove("id");
        keys.entry(id).or_default().push(column);
    }
    let mut keys: Vec<Value> = keys.into_values().map(Value::Array).collect();
    keys.sort_by_key(Value::to_string);
    keys
}

/// What a database's schema means, whatever order its columns and foreign keys were added in, by
/// each object's type and name: each table's columns with their keys, whether it is `STRICT` or
/// `WITHOUT ROWID`, its foreign keys and its checks; each index's table, uniqueness, origin, keys
/// and condition; and each trigger and view as written.
fn shape_of(path: &Path) -> Shape {
    let db = Connection::open(path).unwrap();
    let objects = rows(
        &db,
        "SELECT type, name, tbl_name, sql FROM sqlite_master ORDER BY name",
        (),
    );
    objects
        .into_iter()
        .map(|object| {
            let kind = object["type"].as_str().unwrap();
            let name = object["name"].as_str().unwrap();
            let table = object["tbl_name"].as_str().unwrap();
            let sql = object["sql"].as_str();
            let shape = match kind {
                "table" => json!({
                    "type": kind,
                    "columns": rows(
                        &db,
                        r#"SELECT name, type, "notnull", dflt_value, pk FROM pragma_table_info(?)
                             ORDER BY name"#,
                        [name],
                    ),
                    "listed": rows(
                        &db,
                        "SELECT wr, strict FROM pragma_table_list WHERE schema = 'main' AND name = ?",
                        [name],
                    ),
                    "foreignKeys": foreign_keys_of(&db, name),
                    "checks": checks_of(sql),
                }),
                "index" => json!({
                    "type": kind,
                    "table": table,
                    "listed": rows(
                        &db,
                        r#"SELECT "unique", origin, partial FROM pragma_index_list(?) WHERE name = ?"#,
                        [table, name],
                    ),
                    "keys": rows(
                        &db,
                        r#"SELECT seqno, name, "desc", coll, "key" FROM pragma_index_xinfo(?)
                             ORDER BY seqno"#,
                        [name],
                    ),
                    "sql": squeezed(sql),
                }),
                _ => json!({ "type": kind, "table": table, "sql": squeezed(sql) }),
            };
            ((kind.to_owned(), name.to_owned()), shape)
        })
        .collect()
}

/// The shape of a database made by running `sql` on an empty one.
fn shape_of_sql(sql: &str) -> Shape {
    let dir = TempDir::new("shape");
    let path = dir.db("a.db");
    Connection::open(&path).unwrap().execute_batch(sql).unwrap();
    shape_of(&path)
}

/// Each migration that builds on an older one, with that one: it was on main when the newer was
/// written, so no database runs the newer without it.
const BUILDS_ON: &[(&str, &str)] = &[
    ("2026-12-22-agent-role-labels", "2026-12-14-agent-labels"),
    (
        "2026-12-23-agent-role-dropped",
        "2026-12-22-agent-role-labels",
    ),
    ("2026-12-23-agent-role-dropped", "2026-12-14-agent-labels"),
    (
        "2026-12-25-approver-of-bazhens-own",
        "2026-12-24-program-confirmations",
    ),
    (
        "2026-12-25-approver-of-bazhens-own",
        "2026-12-24-approver-switch",
    ),
    (
        "2026-12-25-answers-list-dropped",
        "2026-12-24-program-confirmations",
    ),
    ("2026-12-26-agent-prompts-told", "2026-12-14-agent-prompts"),
    ("2026-12-26-agent-prompts-parts", "2026-12-14-agent-prompts"),
    ("2026-12-27-mailbox-answers", "2026-12-13-mailbox-words"),
    ("2026-12-27-device-keys", "2026-11-25-device-forwarded"),
    ("2026-12-27-device-keys", "2026-12-25-device-origin"),
    ("2026-12-27-theme-colours", "2026-12-26-theme"),
    ("2026-12-28-device-apps", "2026-11-25-device-forwarded"),
    ("2026-12-28-device-apps", "2026-12-25-device-origin"),
    ("2026-12-28-device-apps", "2026-12-27-device-keys"),
    (
        "2026-12-28-device-here-dropped",
        "2026-11-25-device-forwarded",
    ),
    ("2026-12-28-device-here-dropped", "2026-12-25-device-origin"),
    ("2026-12-28-device-here-dropped", "2026-12-27-device-keys"),
    ("2026-12-28-computers-forgotten", "2026-12-28-mail-away"),
    ("2026-12-28-away-sent-by-agent", "2026-12-28-mail-away"),
    ("2026-12-28-computer-links-before", "2026-12-28-mail-away"),
    ("2026-12-28-computer-links-by-id", "2026-12-28-mail-away"),
    (
        "2026-12-28-computer-links-by-id",
        "2026-12-28-computers-forgotten",
    ),
    (
        "2026-12-28-computer-links-by-id",
        "2026-12-28-computer-links-before",
    ),
    (
        "2026-12-29-programs-dropped",
        "2026-12-24-program-confirmations",
    ),
    ("2026-12-29-programs-dropped", "2026-12-24-approver-switch"),
    (
        "2026-12-29-programs-dropped",
        "2026-12-25-approver-of-bazhens-own",
    ),
    (
        "2026-12-29-programs-dropped",
        "2026-12-25-answers-list-dropped",
    ),
    ("2027-01-01-agent-preset-label", "2026-12-14-agent-labels"),
];

/// The shape of a database that ran `migrations`, with `last`, if given, run after all the others
/// but those that build on it by `builds_on`, as a database that missed it runs it; or what
/// refused it.
fn shape_with_last(
    migrations: &[Migration],
    builds_on: &[(&str, &str)],
    last: Option<&str>,
) -> Result<Shape, String> {
    let dir = TempDir::new("last");
    let path = dir.db("a.db");
    if let Some(last) = last {
        let others: Vec<Migration> = migrations
            .iter()
            .copied()
            .filter(|m| m.name != last && !builds_on.contains(&(m.name, last)))
            .collect();
        drop(
            Store::open_with(&path, &others)
                .map_err(|err| format!("the others refused, without it: {err}"))?,
        );
    }
    drop(Store::open_with(&path, migrations).map_err(|err| format!("refused: {err}"))?);
    Ok(shape_of(&path))
}

/// Each of `runs_last` that, run after every other of `migrations`, leaves another schema than a
/// fresh database's: by its name, with the objects whose shapes differ, or what refused it.
fn not_commuting(
    migrations: &[Migration],
    builds_on: &[(&str, &str)],
    runs_last: &[&str],
) -> Vec<String> {
    let fresh = shape_with_last(migrations, builds_on, None).unwrap();
    runs_last
        .iter()
        .filter_map(
            |name| match shape_with_last(migrations, builds_on, Some(name)) {
                Err(err) => Some(format!("{name}: {err}")),
                Ok(shape) if shape == fresh => None,
                Ok(shape) => {
                    let differs: BTreeSet<String> = shape
                        .keys()
                        .chain(fresh.keys())
                        .filter(|object| shape.get(*object) != fresh.get(*object))
                        .map(|(kind, object)| format!("{kind} {object}"))
                        .collect();
                    Some(format!("{name}: {differs:?} differ"))
                }
            },
        )
        .collect()
}

/// Every named migration: those are what a database can miss. The numbering runner ran its
/// migrations in order, and a database it left records the first n and runs the rest in order, so
/// none of those ever runs late; several of them make tables later ones change, which can't run
/// without them. The newest runs last anyway, so its own case holds nothing until another ships.
/// Schemas only: a migration with code is held to the rows it makes by its own upgrade test.
#[test]
fn every_named_migration_gives_a_fresh_databases_schema_run_after_all_the_others() {
    let named: Vec<&str> = MIGRATIONS
        .iter()
        .skip(NUMBERED_MIGRATIONS.len())
        .map(|m| m.name)
        .collect();
    assert_ne!(named, [] as [&str; 0]);
    assert_eq!(
        not_commuting(MIGRATIONS, BUILDS_ON, &named),
        [] as [String; 0]
    );
}

#[test]
fn each_migration_said_to_build_on_another_is_refused_without_it() {
    let runs_without: Vec<_> = BUILDS_ON
        .iter()
        .filter(|entry| {
            let others: Vec<_> = BUILDS_ON.iter().copied().filter(|e| e != *entry).collect();
            shape_with_last(MIGRATIONS, &others, Some(entry.1)).is_ok()
        })
        .collect();
    assert_eq!(runs_without, [] as [&(&str, &str); 0]);
}

/// Written apart: the older rebuilds a table with the columns it knew, the newer adds one.
#[test]
fn finds_a_migration_that_undoes_a_later_one_when_it_runs_after_it() {
    let made = Migration {
        name: "2099-01-01-made",
        sql: "CREATE TABLE pair (id TEXT PRIMARY KEY, a INTEGER NOT NULL) STRICT;",
        run: None,
    };
    let rebuild = Migration {
        name: "2099-01-02-rebuild",
        sql: "CREATE TABLE pair_new (id TEXT PRIMARY KEY, a INTEGER NOT NULL) STRICT;
              INSERT INTO pair_new SELECT id, a FROM pair;
              DROP TABLE pair;
              ALTER TABLE pair_new RENAME TO pair;",
        run: None,
    };
    let added = Migration {
        name: "2099-01-03-added",
        sql: "ALTER TABLE pair ADD COLUMN color TEXT;",
        run: None,
    };
    let list: Vec<Migration> = MIGRATIONS
        .iter()
        .copied()
        .chain([made, rebuild, added])
        .collect();
    assert_eq!(
        not_commuting(&list, &[], &[rebuild.name, added.name]),
        [r#"2099-01-02-rebuild: {"table pair"} differ"#]
    );
}

#[test]
fn tells_schemas_apart_by_each_key_check_index_trigger_and_view_not_by_column_order() {
    const PARENT: &str = "CREATE TABLE p (id INTEGER PRIMARY KEY, k TEXT);";
    const WHOLE: &str = "a INTEGER, b INTEGER REFERENCES p (id), CHECK (a > 0)";
    // The trigger shares its table's name, as SQLite lets it, and hides none of its differences.
    const REST: &str = "CREATE INDEX t_a ON t (a) WHERE a > 1; \
         CREATE TRIGGER t AFTER INSERT ON t BEGIN SELECT 1; END; \
         CREATE VIEW v AS SELECT a FROM t;";
    let table = |columns: &str| format!("{PARENT} CREATE TABLE t ({columns});");
    let shape = shape_of_sql(&format!("{} {REST}", table(WHOLE)));
    assert_eq!(
        shape_of_sql(&format!(
            "{} {REST}",
            table("b INTEGER REFERENCES p (id), a INTEGER, CHECK (a > 0)")
        )),
        shape
    );
    let others = [
        format!("{} {REST}", table("a INTEGER, b INTEGER, CHECK (a > 0)")),
        format!("{} {REST}", table("a INTEGER, b INTEGER REFERENCES p (id)")),
        format!(
            "{} {REST}",
            table("a INTEGER PRIMARY KEY, b INTEGER REFERENCES p (id), CHECK (a > 0)")
        ),
        format!("{PARENT} CREATE TABLE t ({WHOLE}) STRICT; {REST}"),
        format!(
            "{} {}",
            table(WHOLE),
            REST.replace("CREATE INDEX", "CREATE UNIQUE INDEX")
        ),
        format!("{} {}", table(WHOLE), REST.replace(" WHERE a > 1", "")),
        format!(
            "{} {}",
            table(WHOLE),
            REST.replace("SELECT 1;", "SELECT 2;")
        ),
        format!(
            "{} {}",
            table(WHOLE),
            REST.replace("SELECT a FROM t", "SELECT b FROM t")
        ),
    ];
    for sql in others {
        assert_ne!(shape_of_sql(&sql), shape, "{sql}");
    }
    let keyed = |keys: &str| {
        shape_of_sql(&format!(
            "CREATE TABLE q (x INTEGER, y INTEGER, PRIMARY KEY (x, y)); \
             CREATE TABLE f (a INTEGER, b INTEGER, {keys});"
        ))
    };
    let singles = keyed("FOREIGN KEY (a) REFERENCES q (x), FOREIGN KEY (b) REFERENCES q (y)");
    assert_eq!(
        keyed("FOREIGN KEY (b) REFERENCES q (y), FOREIGN KEY (a) REFERENCES q (x)"),
        singles
    );
    assert_ne!(keyed("FOREIGN KEY (a, b) REFERENCES q (x, y)"), singles);
    // The same columns and keys, with no index of its own either way: only the rowid differs.
    assert_ne!(
        shape_of_sql("CREATE TABLE w (id INTEGER NOT NULL PRIMARY KEY, x TEXT);"),
        shape_of_sql("CREATE TABLE w (id INTEGER PRIMARY KEY, x TEXT) WITHOUT ROWID;")
    );
}
