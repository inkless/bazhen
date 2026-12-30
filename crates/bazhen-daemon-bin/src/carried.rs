//! What `bazhen rollback` carries into the copy it goes back to, held to every table of every layer: a new
//! one needs an answer here, or in the `CARRIED` of the crate that makes it. It can't see a table that a
//! later version drops, though a copy from before still has it with all it allows, nor a new column of one
//! that has its answer: whoever makes such a migration answers for it there.

use bazhen_store::CARRIED;
use rusqlite::Connection;

use crate::LAYERS;
use crate::schema::TempDir;

/// Every table that holds nothing a person can take away, and why.
const NOTHING_TO_CARRY: &[(&str, &str)] = &[
    ("activity_latest", "what agents did last"),
    ("agent_costs", "what agents spent"),
    ("agent_labels", "what scripts call an agent"),
    (
        "agent_name_counters",
        "names, which a later agent may have too",
    ),
    ("agent_notes", "what agents wrote"),
    ("agent_notes_folders", "where an agent's notes are"),
    ("agent_notes_to_file", "notes on their way into files"),
    ("agent_prompts", "what an agent was started with"),
    (
        "agent_sessions",
        "one closed since is lost: nothing starts it but a person",
    ),
    ("asked_pages", "what was asked, to be answered again"),
    ("assignments", "who works on what"),
    (
        "attachments_open",
        "who looks at a terminal, none after a start",
    ),
    (
        "attention_items",
        "what waits for the person: an answer is of its moment",
    ),
    ("away_sent", "messages, each sent once by its id"),
    ("away_taken", "messages, each taken once by its id"),
    ("environments", "where terminals run"),
    ("escalations", "what waits for the person"),
    ("event_log", "how far the events go back"),
    ("events", "what happened"),
    ("harness_versions", "what is installed"),
    ("host", "what this computer is called"),
    ("idempotency_keys", "answers to give again"),
    ("leases", "who types in a terminal, nobody after a start"),
    ("mailbox", "messages"),
    ("migrations", "what the copy has run"),
    ("notebook_opened", "which files were read last"),
    ("notebook_pinned", "which files stand first"),
    ("notices", "what the person was told"),
    ("observed_messages", "messages"),
    (
        "plugin_files",
        "the files of what was confirmed, which run only while that is in force",
    ),
    ("project_names_to_make", "names on their way"),
    ("question_turns", "who was asked"),
    ("questions", "what waits for an answer"),
    ("schema_version", "what the copy has run"),
    ("session_totals", "what sessions spent"),
    ("task_links", "addresses"),
    ("task_notes", "what agents wrote"),
    ("task_waits", "what waits for what"),
    ("tasks", "work"),
    ("terminals", "one closed since is gone, and is found so"),
    ("theme", "colors"),
];

#[test]
fn each_table_of_every_layer_is_carried_or_holds_nothing_to_take_away() {
    let dir = TempDir::new("carried-tables");
    let path = dir.migrated(&LAYERS);
    let db = Connection::open(path).unwrap();
    let mut tables: Vec<String> = db
        .prepare("SELECT name FROM sqlite_schema WHERE type = 'table' AND name NOT LIKE 'sqlite_%'")
        .unwrap()
        .query_map((), |row| row.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    tables.sort();
    let carried = CARRIED.iter().chain(bazhen_work::CARRIED);
    let mut answered: Vec<_> = carried
        .chain(NOTHING_TO_CARRY)
        .map(|(table, _)| (*table).to_owned())
        .collect();
    answered.sort();
    assert_eq!(
        tables, answered,
        "can a person take away what a new table holds? See CARRIED in bazhen-store"
    );
}
