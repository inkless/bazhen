//! Core and layer migrations commute only while each layer keeps to its own tables: a layer
//! table's foreign keys point only at `events` or the layer's own tables, so the core stays free to
//! rebuild any other, and every name a layer owns is in the schema, so every table has one owner,
//! a layer or else the core. Held here over the layers the binary ships, on a migrated database.

use std::path::{Path, PathBuf};

use bazhen_daemon::layer::Layer;
use bazhen_store::{Segment, Store};
use rusqlite::Connection;

/// A directory of the test's own, removed when the test ends.
pub(crate) struct TempDir(PathBuf);

impl TempDir {
    pub(crate) fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("bz-bin-{name}-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        Self(dir)
    }

    /// A database in it migrated for the core and `layers`.
    pub(crate) fn migrated(&self, layers: &[Layer]) -> PathBuf {
        let path = self.0.join("bazhen.db");
        let segments: Vec<Segment> = layers
            .iter()
            .map(|layer| Segment {
                name: layer.name,
                owns: layer.owns,
                adopts: layer.adopts,
                migrations: layer.migrations,
                events: layer.events,
                attention: &[],
            })
            .collect();
        drop(Store::open_layered(&path, &segments).unwrap());
        path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        // A directory left in the temp dir costs nothing a test would see.
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The text column `sql` answers, each row.
pub(crate) fn texts(db: &Connection, sql: &str, param: &str) -> Vec<String> {
    let mut statement = db.prepare(sql).unwrap();
    statement
        .query_map([param], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

fn owned_by(layer: &Layer, table: &str) -> bool {
    layer.owns.iter().any(|own| own.eq_ignore_ascii_case(table))
}

/// Each foreign key of a layer's table at `path` that points at neither `events` nor a table of
/// the layer's own; each name a layer owns that the schema hasn't, but those it says are scratch;
/// and each it says is scratch that it doesn't own, or that the schema holds.
fn reaching_out(path: &Path, layers: &[Layer]) -> Vec<String> {
    let db = Connection::open(path).unwrap();
    let mut out = Vec::new();
    for layer in layers {
        for name in layer.scratch {
            let named = texts(&db, "SELECT name FROM sqlite_master WHERE name = ?1", name);
            if !layer.owns.contains(name) {
                out.push(format!(
                    "layer {} has {name} as scratch, but doesn't own it",
                    layer.name
                ));
            } else if !named.is_empty() {
                out.push(format!(
                    "layer {} has {name} as scratch, which is there",
                    layer.name
                ));
            }
        }
        for table in layer.owns {
            let named = texts(&db, "SELECT name FROM sqlite_master WHERE name = ?1", table);
            if named.is_empty() && !layer.scratch.contains(table) {
                out.push(format!(
                    "layer {} owns {table}, which isn't there",
                    layer.name
                ));
            }
            for to in texts(
                &db,
                r#"SELECT "table" FROM pragma_foreign_key_list(?1)"#,
                table,
            ) {
                if !to.eq_ignore_ascii_case("events") && !owned_by(layer, &to) {
                    out.push(format!(
                        "{}'s table {table} has a foreign key to {to}, which isn't its own",
                        layer.name
                    ));
                }
            }
        }
    }
    out
}

#[test]
fn the_shipped_layers_keep_to_their_own_tables() {
    let dir = TempDir::new("shipped");
    assert_eq!(
        reaching_out(&dir.migrated(&crate::LAYERS), &crate::LAYERS),
        Vec::<String>::new()
    );
}

const NOTES: &[bazhen_store::Migration] = &[bazhen_store::Migration {
    name: "2026-12-13-notes",
    sql: "CREATE TABLE notes (
              id INTEGER PRIMARY KEY,
              event_id INTEGER REFERENCES events(id),
              parent INTEGER REFERENCES notes(id),
              terminal_id TEXT REFERENCES terminals(id)
          )",
    run: None,
}];

#[test]
fn finds_a_layer_table_keyed_to_a_core_table_and_a_name_owned_but_not_there() {
    let layers = [Layer {
        owns: &["notes", "ghost"],
        migrations: NOTES,
        ..Layer::named("notes")
    }];
    let dir = TempDir::new("reaching");
    assert_eq!(
        reaching_out(&dir.migrated(&layers), &layers),
        [
            "notes's table notes has a foreign key to terminals, which isn't its own",
            "layer notes owns ghost, which isn't there",
        ]
    );
}
