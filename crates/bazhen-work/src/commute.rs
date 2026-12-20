//! A database runs the core's migrations and a layer's as it finds them missing, so one that ran
//! the work layer's after only some of the core's runs the rest of the core's after them. Each
//! such order must leave the schema a fresh database has, core then layer, or a layer table would
//! differ by when the database was made: a layer's migrations must commute with every core
//! migration after them.

use std::path::{Path, PathBuf};

use bazhen_store::{MIGRATIONS, Migration, Segment, Store};
use rusqlite::Connection;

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

/// Each object of the schema at `path`, as `SQLite` keeps it: its type, name, table and SQL.
fn schema_of(path: &Path) -> Vec<[Option<String>; 4]> {
    let db = Connection::open(path).unwrap();
    let mut objects = db
        .prepare("SELECT type, name, tbl_name, sql FROM sqlite_master ORDER BY type, name")
        .unwrap();
    objects
        .query_map((), |row| {
            Ok([row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?])
        })
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

/// How many core migrations a database had run when it ran `layer`'s, for each such database that
/// couldn't run them then, or whose schema, once it ran the rest of the core's, isn't a fresh
/// database's. A database runs them only once the core made what they adopt, as each database
/// did that ran every core migration of its day.
fn not_commuting(layer: Segment) -> Vec<usize> {
    let dir = TempDir::new(layer.name);
    let fresh = dir.0.join("fresh.db");
    drop(Store::open_layered(&fresh, &[layer]).unwrap());
    let fresh = schema_of(&fresh);
    (adopted_by(layer)..MIGRATIONS.len())
        .filter(|&ran| {
            let path = dir.0.join(format!("{ran}.db"));
            Store::open_segments(&path, &MIGRATIONS[..ran], &[layer]).is_err()
                || Store::open_layered(&path, &[layer]).is_err()
                || schema_of(&path) != fresh
        })
        .collect()
}

/// How many core migrations make every table `layer` adopts. Before them the store refuses the
/// layer, as adopting what no core migration makes, and no database runs an adopting migration
/// then: each that runs one had run every core migration of its day, these among them.
fn adopted_by(layer: Segment) -> usize {
    let dir = TempDir::new(&format!("{}-adopted", layer.name));
    (0..=MIGRATIONS.len())
        .find(|&ran| {
            let path = dir.0.join(format!("{ran}.db"));
            drop(Store::open_segments(&path, &MIGRATIONS[..ran], &[]).unwrap());
            let db = Connection::open(path).unwrap();
            layer.adopts.iter().all(|name| {
                db.query_row(
                    "SELECT count(*) FROM sqlite_master WHERE name = ?",
                    [name],
                    |row| row.get::<_, i64>(0),
                )
                .unwrap()
                    == 1
            })
        })
        .unwrap()
}

#[test]
fn the_work_layer_s_migrations_commute_with_every_core_migration_after_them() {
    let work = crate::layer();
    assert_eq!(
        not_commuting(Segment {
            name: work.name,
            owns: work.owns,
            adopts: work.adopts,
            migrations: work.migrations,
            events: work.events,
            attention: &[],
        }),
        Vec::<usize>::new()
    );
}

/// A layer table copying `mailbox`'s columns as they stand, which later core migrations add to.
const COPYING_A_CORE_TABLE: &[Migration] = &[Migration {
    name: "2026-12-13-copied",
    sql: "CREATE TABLE copied AS SELECT * FROM mailbox",
    run: None,
}];

#[test]
fn finds_a_layer_table_copying_a_core_table_s_columns_not_commuting() {
    let found = not_commuting(Segment {
        name: "copied",
        owns: &["copied"],
        adopts: &[],
        migrations: COPYING_A_CORE_TABLE,
        events: &[],
        attention: &[],
    });
    let last_added_to = MIGRATIONS
        .iter()
        .position(|m| m.name == "2026-12-13-mailbox-words")
        .unwrap();
    assert_eq!(found, (0..=last_added_to).collect::<Vec<_>>());
}
