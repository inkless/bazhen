//! A database every migration has run on, the core's and the shipped layers', holds exactly the
//! AI workflow's tables, views and columns that `WORKFLOW_TABLES` in standards/crates.toml lists,
//! but those a layer owns: those whose names hold a `WORKFLOW_WORDS` word, matched as
//! crates/bazhen-standards/src/layers.rs matches a name, lower case and without `_`
//! (docs/standards/rust.md § Crates). The standards check holds the list to main, so it only
//! shrinks, as a layer adopts what the core held; it can't open SQLite, so the schema is read
//! here.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use bazhen_daemon::layer::Layer;
use rusqlite::Connection;

use crate::schema::{TempDir, texts};

/// Each table, with its columns.
type Schema = BTreeMap<String, BTreeSet<String>>;

fn holds_a_word(name: &str, words: &[String]) -> bool {
    let name: String = name
        .chars()
        .filter(|c| *c != '_')
        .flat_map(char::to_lowercase)
        .collect();
    words
        .iter()
        .any(|w| !w.is_empty() && name.contains(w.as_str()))
}

/// How the workflow tables and columns of `schema` differ from `listed`, each way.
fn differences(schema: &Schema, words: &[String], listed: &Schema) -> Vec<String> {
    let mut found = Schema::new();
    for (table, columns) in schema {
        let named: BTreeSet<String> = columns
            .iter()
            .filter(|c| holds_a_word(c, words))
            .cloned()
            .collect();
        if holds_a_word(table, words) || !named.is_empty() {
            found.insert(table.clone(), named);
        }
    }
    let mut out = Vec::new();
    for (table, columns) in &found {
        let Some(list) = listed.get(table) else {
            let columns: Vec<&str> = columns.iter().map(String::as_str).collect();
            out.push(format!(
                "WORKFLOW_TABLES doesn't list table {table}, columns [{}]",
                columns.join(", ")
            ));
            continue;
        };
        for column in columns.difference(list) {
            out.push(format!("WORKFLOW_TABLES doesn't list {table}.{column}"));
        }
    }
    for (table, columns) in listed {
        let Some(held) = found.get(table) else {
            out.push(format!(
                "WORKFLOW_TABLES lists table {table}, which holds no workflow name"
            ));
            continue;
        };
        for column in columns.difference(held) {
            out.push(format!(
                "WORKFLOW_TABLES lists {table}.{column}, which isn't a workflow column of it"
            ));
        }
    }
    out
}

/// The tables and views at `path`, with their columns, but those one of `layers` owns.
fn schema_of(path: &Path, layers: &[Layer]) -> Schema {
    let db = Connection::open(path).unwrap();
    let owned = |name: &str| {
        layers
            .iter()
            .any(|layer| layer.owns.iter().any(|own| own.eq_ignore_ascii_case(name)))
    };
    texts(
        &db,
        "SELECT name FROM sqlite_master WHERE type IN ('table', 'view') AND name NOT LIKE ?1",
        "sqlite_%",
    )
    .into_iter()
    .filter(|table| !owned(table))
    .map(|table| {
        let columns = texts(&db, "SELECT name FROM pragma_table_info(?1)", &table)
            .into_iter()
            .collect();
        (table, columns)
    })
    .collect()
}

/// `WORKFLOW_WORDS` and `WORKFLOW_TABLES` from standards/crates.toml.
fn lists() -> (Vec<String>, Schema) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../standards/crates.toml");
    let lists: toml::Table = std::fs::read_to_string(path).unwrap().parse().unwrap();
    let words = lists["WORKFLOW_WORDS"]
        .as_table()
        .unwrap()
        .keys()
        .cloned()
        .collect();
    let tables = lists["WORKFLOW_TABLES"]
        .as_table()
        .unwrap()
        .iter()
        .map(|(table, entry)| {
            let columns = entry["columns"]
                .as_array()
                .unwrap()
                .iter()
                .map(|c| c.as_str().unwrap().to_owned())
                .collect();
            (table.clone(), columns)
        })
        .collect();
    (words, tables)
}

#[test]
fn a_migrated_database_holds_the_workflow_tables_standards_lists() {
    let dir = TempDir::new("workflow-schema");
    let path = dir.migrated(&crate::LAYERS);
    let (words, listed) = lists();
    assert_eq!(
        differences(&schema_of(&path, &crate::LAYERS), &words, &listed),
        Vec::<String>::new()
    );
}

#[test]
fn takes_a_table_a_layer_owns_as_no_longer_the_core_s() {
    const BOARD: &[bazhen_store::Migration] = &[bazhen_store::Migration {
        name: "2026-12-13-task-board",
        sql: "CREATE TABLE task_board (id INTEGER PRIMARY KEY) STRICT",
        run: None,
    }];
    let boarding = [Layer {
        owns: &["task_board"],
        migrations: BOARD,
        ..Layer::named("boarding")
    }];
    let dir = TempDir::new("owned");
    let path = dir.migrated(&boarding);
    let (words, listed) = lists();
    let unlisted = |layers: &[Layer]| -> Vec<String> {
        differences(&schema_of(&path, layers), &words, &listed)
            .into_iter()
            .filter(|line| line.contains("task_board"))
            .collect()
    };
    assert_eq!(
        (unlisted(&boarding), unlisted(&[])),
        (
            Vec::new(),
            vec!["WORKFLOW_TABLES doesn't list table task_board, columns []".to_owned()]
        )
    );
}
