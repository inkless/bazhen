//! A database every migration has run on holds exactly the AI workflow's tables, views and
//! columns that `WORKFLOW_TABLES` in standards/crates.toml lists: those whose names hold a
//! `WORKFLOW_WORDS` word, matched as crates/bazhen-standards/src/layers.rs matches a name, lower
//! case and without `_` (docs/standards/rust.md § Crates). The standards check holds the list to
//! main, so it only shrinks; it can't open SQLite, so the schema is read here.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use rusqlite::Connection;

use crate::Store;
use crate::fixture::rows;
use crate::testing::TempDir;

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

fn schema_of(path: &Path) -> Schema {
    let db = Connection::open(path).unwrap();
    let tables = rows(
        &db,
        "SELECT name FROM sqlite_master WHERE type IN ('table', 'view') AND name NOT LIKE 'sqlite_%'",
        (),
    );
    tables
        .iter()
        .map(|t| {
            let table = t["name"].as_str().unwrap().to_owned();
            let columns = rows(&db, "SELECT name FROM pragma_table_info(?)", [&table])
                .iter()
                .map(|c| c["name"].as_str().unwrap().to_owned())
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

fn schema(tables: &[(&str, &[&str])]) -> Schema {
    tables
        .iter()
        .map(|&(t, columns)| {
            (
                t.to_owned(),
                columns.iter().map(|&c| c.to_owned()).collect(),
            )
        })
        .collect()
}

#[test]
fn a_migrated_database_holds_the_workflow_tables_standards_lists() {
    let dir = TempDir::new("workflow-schema");
    let path = dir.db("store.db");
    drop(Store::open(&path).unwrap());
    let (words, listed) = lists();
    assert_eq!(
        differences(&schema_of(&path), &words, &listed),
        Vec::<String>::new()
    );
}

#[test]
fn finds_an_unlisted_workflow_table_or_column_and_a_stale_listed_one() {
    let words = ["task".to_owned(), "role".to_owned()];
    let now = schema(&[
        ("tasks", &["id", "title"]),
        ("agents", &["id", "role", "parent_task_id"]),
        ("terminals", &["id"]),
    ]);
    let listed = schema(&[("tasks", &[]), ("agents", &["role", "parent_task_id"])]);
    assert_eq!(differences(&now, &words, &listed), Vec::<String>::new());
    let planted = schema(&[
        ("tasks", &["id", "title"]),
        ("agents", &["id", "role", "parent_task_id", "task_note"]),
        ("roles", &["id"]),
        ("terminals", &["id"]),
    ]);
    assert_eq!(
        differences(&planted, &words, &listed),
        [
            "WORKFLOW_TABLES doesn't list agents.task_note",
            "WORKFLOW_TABLES doesn't list table roles, columns []",
        ]
    );
    let gone = schema(&[("agents", &["id", "role"]), ("terminals", &["id"])]);
    assert_eq!(
        differences(&gone, &words, &listed),
        [
            "WORKFLOW_TABLES lists agents.parent_task_id, which isn't a workflow column of it",
            "WORKFLOW_TABLES lists table tasks, which holds no workflow name",
        ]
    );
}

#[test]
fn reads_views_as_well_as_tables() {
    let dir = TempDir::new("workflow-schema-views");
    let path = dir.db("store.db");
    let db = Connection::open(&path).unwrap();
    db.execute_batch(
        "CREATE TABLE terminals (id TEXT, title TEXT);
         CREATE VIEW open_tasks AS SELECT id, title AS task_title FROM terminals;",
    )
    .unwrap();
    drop(db);
    assert_eq!(
        schema_of(&path),
        schema(&[
            ("open_tasks", &["id", "task_title"]),
            ("terminals", &["id", "title"]),
        ])
    );
}
