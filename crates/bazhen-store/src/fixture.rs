//! The Rust store against the golden of the TypeScript one (packages/protocol/fixtures/store/):
//! what the TypeScript daemon ran, recorded from it and frozen when the Rust daemon took over. The
//! same migrations through the golden's last, each with code where it has code, the same pragmas,
//! the same schema from any starting point, and the same rows from each migration with code of its
//! own. Nothing writes the golden any more, so a migration after it is tested here natively: each
//! one names its upgrade test in `PAST_THE_GOLDEN`, and fails here until it does.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use crate::testing::TempDir;
use crate::{
    MIGRATIONS, Migration, NAMED_MIGRATIONS_VERSION, NUMBERED_MIGRATIONS, OpenError, PRAGMAS, Store,
};
use rusqlite::Connection;
use serde_json::{Value, json};

/// The migrations the golden records, by name: every one shipped when the TypeScript daemon's
/// history was frozen.
const IN_THE_GOLDEN: &[&str] = &[
    "2026-11-01-host-events-terminals",
    "2026-11-11-agent-sessions",
    "2026-11-11-attachments-and-leases",
    "2026-11-12-mailbox-and-attention",
    "2026-11-12-mailbox-first-offered",
    "2026-11-12-event-log-epoch",
    "2026-11-12-terminal-exit",
    "2026-11-12-harness-versions",
    "2026-11-12-activity-latest",
    "2026-11-12-mailbox-failures",
    "2026-11-12-terminal-theme",
    "2026-11-12-agent-usage",
    "2026-11-12-shell-terminals",
    "2026-11-12-attention-kinds",
    "2026-11-13-shell-names",
    "2026-11-13-tasks-and-assignments",
    "2026-11-13-devices",
    "2026-11-13-shell-foreground",
    "2026-11-13-task-delegated-from",
    "2026-11-13-agent-transcript",
    "2026-11-13-agent-launched-by",
    "2026-11-15-notices",
    "2026-11-15-shell-last-command",
    "2026-11-15-agent-names",
    "2026-11-15-observed-messages",
    "2026-11-15-task-notes",
    "2026-11-15-terminal-runtime-kind",
    "2026-11-15-terminal-restart-protocol",
    "2026-11-16-agent-tokens",
    "2026-11-16-agent-roles",
    "2026-11-18-agent-compact-window",
    "2026-11-18-mailbox-sender-and-settled",
    "2026-11-25-device-forwarded",
];

/// Each migration after the golden's, in `MIGRATIONS`' order, with the `#[test]` in
/// `migrations/tests.rs` that upgrades through it: a statement of its body calls
/// `crate::fixture::upgrades_through` with the migration's name.
const PAST_THE_GOLDEN: &[(&str, &str)] = &[
    (
        "2026-12-13-agent-last-start",
        "dates_each_agent_s_last_start_from_its_newest_launch_or_answered_respawn_or_relaunch",
    ),
    (
        "2026-12-13-attention-detail",
        "keeps_items_from_before_details_with_none_and_a_detail_after",
    ),
    (
        "2026-12-13-mailbox-words",
        "reads_mail_from_before_words_as_its_body_from_its_agent_or_a_sender_unknown",
    ),
    (
        "2026-12-13-agent-model-and-mode",
        "reads_agents_from_before_launch_options_as_launched_with_no_model_or_mode",
    ),
    (
        "2026-12-14-agent-prompts",
        "keeps_a_given_prompt_until_its_agent_goes",
    ),
    (
        "2026-12-14-agent-labels",
        "keeps_an_agents_labels_until_it_goes",
    ),
    (
        "2026-12-14-attention-closed-order",
        "finds_the_latest_closed_items_by_an_index_not_by_reading_every_item",
    ),
    (
        "2026-12-21-agent-state-changed",
        "dates_each_agent_s_last_state_change_from_its_latest_lamp_event_or_its_creation",
    ),
    (
        "2026-12-21-observed-by-agent",
        "finds_an_agents_newest_observed_messages_by_an_index_not_by_reading_every_message",
    ),
    (
        "2026-12-22-agent-notes",
        "keeps_an_agents_notes_until_it_goes",
    ),
    (
        "2026-12-22-agent-role-labels",
        "labels_each_agent_with_the_role_it_was_launched_in_unless_it_has_that_label",
    ),
    (
        "2026-12-22-terminal-size",
        "reads_a_terminal_from_before_sizes_as_of_a_size_unknown",
    ),
    (
        "2026-12-23-agent-costs",
        "keeps_what_an_agent_spent_once_it_goes",
    ),
    (
        "2026-12-23-agent-role-dropped",
        "keeps_each_agents_role_as_its_label_and_its_prompt_once_the_core_drops_its_own",
    ),
    (
        "2026-12-24-program-confirmations",
        "keeps_who_confirmed_a_program_as_the_device_was_named_then",
    ),
    (
        "2026-12-24-agent-launchers",
        "reads_agents_from_before_launchers_as_launched_through_none",
    ),
    (
        "2026-12-24-approver-switch",
        "has_the_approver_off_in_a_database_from_before_its_switch",
    ),
    (
        "2026-12-25-approver-of-bazhens-own",
        "switches_off_an_approver_left_on_from_before_and_forgets_its_script",
    ),
    (
        "2026-12-25-answers-list-dropped",
        "forgets_what_was_confirmed_of_answers_toml_and_no_program",
    ),
    (
        "2026-12-25-device-origin",
        "keeps_where_each_device_paired_from_and_no_notice_of_a_pairing",
    ),
    (
        "2026-12-26-agent-pins",
        "reads_agents_from_before_pins_as_not_pinned",
    ),
    (
        "2026-12-26-agent-prompts-told",
        "takes_an_agent_whose_kept_prompt_is_empty_as_told_nothing",
    ),
    (
        "2026-12-26-agent-prompts-parts",
        "keeps_a_prompt_from_before_parts_were_kept_whole",
    ),
    (
        "2026-12-26-theme",
        "leaves_each_device_its_own_look_in_a_database_from_before_the_one_theme",
    ),
    (
        "2026-12-27-agent-effort",
        "reads_agents_from_before_efforts_as_launched_with_none",
    ),
    (
        "2026-12-27-mailbox-answers",
        "marks_the_answers_from_before_whose_body_names_their_item_and_no_other_mail",
    ),
    (
        "2026-12-27-device-keys",
        "revokes_the_browsers_paired_by_a_cookie_and_keeps_what_points_to_them",
    ),
    (
        "2026-12-27-theme-colours",
        "draws_a_theme_chosen_before_colours_were_in_bazhens_own",
    ),
    (
        "2026-12-28-device-apps",
        "keeps_every_device_from_before_other_computers_with_no_apps_id",
    ),
    (
        "2026-12-28-mail-away",
        "keeps_all_mail_from_before_other_computers_as_no_other_computers",
    ),
    (
        "2026-12-28-device-here-dropped",
        "keeps_every_device_as_it_was_but_for_where_it_was_paired",
    ),
    (
        "2026-12-28-agent-remote",
        "reads_agents_from_before_remote_ones_as_at_work_on_this_computer",
    ),
    (
        "2026-12-28-computers-forgotten",
        "keeps_every_computer_known_and_no_sender_told_from_before_either_was_kept",
    ),
    (
        "2026-12-28-away-sent-by-agent",
        "lists_what_was_sent_to_other_computers_before_it_was_read_by_agent",
    ),
    (
        "2026-12-28-computer-links-before",
        "keeps_every_computer_the_human_connected_as_it_was_before_an_entry_kept_the_one_before",
    ),
    (
        "2026-12-28-computer-links-by-id",
        "drops_what_config_toml_named_and_forgets_the_computers_that_answered_there",
    ),
    (
        "2026-12-28-plugin-confirmations",
        "has_no_plugin_confirmed_in_a_database_from_before_them",
    ),
    (
        "2026-12-29-computer-name",
        "has_no_name_for_this_computer_in_a_database_from_before_it_was_kept",
    ),
    (
        "2026-12-29-updates",
        "wants_the_look_and_has_heard_nothing_in_a_database_from_before_it",
    ),
    (
        "2026-12-29-programs-dropped",
        "still_shows_the_notices_of_programs_once_what_was_confirmed_of_them_is_gone",
    ),
    (
        "2027-01-01-agent-preset-label",
        "moves_the_preset_label_even_for_closed_agents_and_overwrites_a_conflicting_key",
    ),
];

const MIGRATION_TESTS: &str = include_str!("migrations/tests.rs");

/// The migrations the golden records, which the tests that compare with it run.
pub(crate) fn golden() -> &'static [Migration] {
    MIGRATIONS.get(..IN_THE_GOLDEN.len()).unwrap()
}

fn fixture() -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../packages/protocol/fixtures/store/typescript.json");
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn open(path: &Path, migrations: &[Migration]) -> Store {
    Store::open_with(path, migrations).unwrap()
}

fn json_of(value: rusqlite::types::ValueRef<'_>) -> Value {
    match value {
        rusqlite::types::ValueRef::Null => Value::Null,
        rusqlite::types::ValueRef::Integer(n) => json!(n),
        rusqlite::types::ValueRef::Text(t) => json!(std::str::from_utf8(t).unwrap()),
        other => panic!("unexpected {other:?}"),
    }
}

fn query(path: &Path, sql: &str) -> Vec<Value> {
    rows(&Connection::open(path).unwrap(), sql, ())
}

/// The rows `sql` gives with `params` bound, each an object of its columns by name.
pub(crate) fn rows(db: &Connection, sql: &str, params: impl rusqlite::Params) -> Vec<Value> {
    let mut stmt = db.prepare(sql).unwrap();
    let names: Vec<String> = stmt.column_names().map(str::to_owned).collect();
    stmt.query_map(params, |row| {
        let mut object = serde_json::Map::new();
        for (i, name) in names.iter().enumerate() {
            object.insert(name.clone(), json_of(row.get_ref(i)?));
        }
        Ok(Value::Object(object))
    })
    .unwrap()
    .collect::<Result<_, _>>()
    .unwrap()
}

fn schema(path: &Path) -> Value {
    Value::Array(query(
        path,
        "SELECT type, name, tbl_name, sql FROM sqlite_master ORDER BY type, name, tbl_name",
    ))
}

fn names(migrations: &[Migration]) -> BTreeSet<String> {
    migrations.iter().map(|m| m.name.to_owned()).collect()
}

fn index_of(name: &str) -> usize {
    MIGRATIONS.iter().position(|m| m.name == name).unwrap()
}

/// How a test past the golden upgrades through its migration: by `upgrades_through`'s full path,
/// which nothing in the test can shadow.
const UPGRADE: &str = "crate::fixture::upgrades_through(";

/// What `upgrades_through` leaves: the store it upgraded, still open, for the test to ask what
/// else the migration should have done.
pub(crate) struct Upgraded {
    pub(crate) store: Store,
    pub(crate) path: PathBuf,
    _dir: TempDir,
}

/// Opens a database at the migration before `name`, as a user's database that had every migration
/// before it, and upgrades it through `name`, as a build with it opens it. Asserts that it then
/// records each migration through `name`, missed none, and has the schema a fresh database
/// migrated through `name` has.
pub(crate) fn upgrades_through(name: &str) -> Upgraded {
    upgrades_through_in(MIGRATIONS, name)
}

fn upgrades_through_in(migrations: &[Migration], name: &str) -> Upgraded {
    let at = migrations
        .iter()
        .position(|m| m.name == name)
        .unwrap_or_else(|| panic!("no migration {name}"));
    let through = migrations.get(..=at).unwrap();
    let dir = TempDir::new("upgrade");
    let fresh = dir.db("fresh.db");
    drop(open(&fresh, through));
    let path = dir.db("upgraded.db");
    drop(open(&path, migrations.get(..at).unwrap()));
    let store = open(&path, through);
    assert_eq!(
        store.applied_migrations().unwrap(),
        names(through),
        "{name}"
    );
    assert_eq!(store.missed(), [] as [String; 0], "{name}");
    assert_eq!(schema(&path), schema(&fresh), "{name}");
    Upgraded {
        store,
        path,
        _dir: dir,
    }
}

/// `text` with each comment, and the inside of each string and char literal, blanked to spaces
/// byte for byte, newlines kept, so an offset into it is one into `text`.
fn code_of(text: &str) -> String {
    let src = text.as_bytes();
    let mut code = src.to_vec();
    let mut blank = |from: usize, to: usize| {
        for b in code.get_mut(from..to.min(src.len())).unwrap_or_default() {
            if *b != b'\n' {
                *b = b' ';
            }
        }
    };
    let at = |i: usize| src.get(i).copied().unwrap_or(0);
    let find = |i: usize, needle: &[u8]| {
        src.get(i..)
            .and_then(|rest| rest.windows(needle.len()).position(|w| w == needle))
            .map_or(src.len(), |n| i + n)
    };
    let mut i = 0;
    while i < src.len() {
        let in_word = i > 0 && (at(i - 1).is_ascii_alphanumeric() || at(i - 1) == b'_');
        let hashes = src
            .get(i + 1..)
            .map_or(0, |rest| rest.iter().take_while(|&&b| b == b'#').count());
        i = match (at(i), at(i + 1)) {
            (b'/', b'/') => {
                let end = find(i, b"\n");
                blank(i, end);
                end
            }
            (b'/', b'*') => {
                let (mut depth, mut j) = (0_u32, i);
                while j < src.len() {
                    match (at(j), at(j + 1)) {
                        (b'/', b'*') => (depth, j) = (depth + 1, j + 2),
                        (b'*', b'/') if depth == 1 => (depth, j) = (0, j + 2),
                        (b'*', b'/') => (depth, j) = (depth - 1, j + 2),
                        _ => j += 1,
                    }
                    if depth == 0 {
                        break;
                    }
                }
                blank(i, j);
                j
            }
            (b'r', _) if !in_word && at(i + 1 + hashes) == b'"' => {
                let close = [b"\"".to_vec(), vec![b'#'; hashes]].concat();
                let start = i + 2 + hashes;
                let end = find(start, &close);
                blank(start, end);
                end + close.len()
            }
            (b'"', _) => {
                let mut j = i + 1;
                while j < src.len() && at(j) != b'"' {
                    j += if at(j) == b'\\' { 2 } else { 1 };
                }
                blank(i + 1, j);
                j + 1
            }
            (b'\'', b'\\') => {
                let end = find(i + 3, b"'");
                blank(i + 1, end);
                end + 1
            }
            (b'\'', _) if at(i + 2) == b'\'' => {
                blank(i + 1, i + 2);
                i + 3
            }
            _ => i + 1,
        };
    }
    String::from_utf8(code).unwrap()
}

/// Whether the `fn test` of `tests`, read as `code`, is a test of its own that upgrades through
/// `migration`: `#[test]` its one attribute, no arguments, nothing returned but a `Result`, and a
/// statement of its body that calls `upgrades_through` with the migration's name, outside any
/// block, closure or comment.
fn upgrade_test_failure(tests: &str, code: &str, migration: &str, test: &str) -> Option<String> {
    let head = format!("\nfn {test}(");
    let Some(start) = code.find(&head).map(|n| n + 1) else {
        return Some(format!("{test} is no fn of migrations/tests.rs"));
    };
    let mut attributes = Vec::new();
    let mut before = code.get(..start).unwrap().trim_end();
    while let Some(open) = before.strip_suffix(']').and_then(|b| b.rfind("#[")) {
        attributes.push(before.get(open..).unwrap().replace(char::is_whitespace, ""));
        before = before.get(..open).unwrap().trim_end();
    }
    if attributes != ["#[test]"] {
        return Some(format!("{test} has {attributes:?}, not #[test] alone"));
    }
    let after = start + head.len() - 1;
    let brace = after + code.get(after..).unwrap().find('{').unwrap();
    let signature = code.get(after..brace).unwrap().trim();
    if signature != ")" && !signature.starts_with(") -> Result<") {
        return Some(format!(
            "{test} takes arguments, or returns other than a Result"
        ));
    }
    let mut depth = 0_u32;
    let mut statement_start = true;
    let call = format!("{UPGRADE}\"{migration}\")");
    for (i, c) in code.char_indices().skip_while(|(i, _)| *i <= brace) {
        if depth == 0
            && statement_start
            && code.get(i..).unwrap().starts_with(UPGRADE)
            && tests.get(i..).unwrap().starts_with(&call)
        {
            return None;
        }
        match c {
            '{' => depth += 1,
            '}' if depth == 0 => break,
            '}' => depth -= 1,
            _ => {}
        }
        if !c.is_whitespace() {
            statement_start = matches!(c, ';' | '{' | '}' | '=');
        }
    }
    Some(format!(
        "{test} doesn't call {call} as a statement of its own body"
    ))
}

/// What is wrong with how the migrations after the golden's, `past`, are tested: `table` must list
/// each of them in order, with a test of `tests` that upgrades through it.
fn untested(past: &[&str], table: &[(&str, &str)], tests: &str) -> Vec<String> {
    let mut out = Vec::new();
    let listed: Vec<&str> = table.iter().map(|(migration, _)| *migration).collect();
    if listed != past {
        out.push(format!(
            "MIGRATIONS has {past:?} after the golden, and PAST_THE_GOLDEN lists {listed:?}"
        ));
    }
    let code = code_of(tests);
    if code.contains("#![") {
        out.push("migrations/tests.rs has an inner attribute, which can compile it out".to_owned());
    }
    for (migration, test) in table {
        out.extend(upgrade_test_failure(tests, &code, migration, test));
    }
    out
}

#[test]
fn the_golden_records_exactly_the_migrations_shipped_when_it_froze() {
    let recorded: Vec<Value> = fixture()["migrations"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["name"].clone())
        .collect();
    assert_eq!(
        recorded,
        IN_THE_GOLDEN.iter().map(|n| json!(n)).collect::<Vec<_>>()
    );
}

#[test]
fn each_migration_past_the_golden_names_an_upgrade_test_of_its_own() {
    let ours: Vec<&str> = MIGRATIONS.iter().map(|m| m.name).collect();
    let (shipped, past) = ours.split_at(IN_THE_GOLDEN.len().min(ours.len()));
    assert_eq!(shipped, IN_THE_GOLDEN);
    assert_eq!(
        untested(past, PAST_THE_GOLDEN, MIGRATION_TESTS),
        [] as [String; 0]
    );
}

/// Tests as `migrations/tests.rs` might hold them, each upgrading through `b` or seeming to.
const SEEMING: &str = r#"
#[test]
fn upgrades() {
    crate::fixture::upgrades_through("b");
}

#[test]
fn upgrades_and_returns() -> Result<(), String> {
    let up = crate::fixture::upgrades_through("b");
    drop(up);
    Ok(())
}

#[test]
fn in_a_comment() {
    // crate::fixture::upgrades_through("b");
    /* crate::fixture::upgrades_through("b"); */
}

#[test]
fn in_a_string() {
    let _ = "crate::fixture::upgrades_through(\"b\")";
}

#[test]
fn only_names_it() {
    let _ = "b";
    assert!(MIGRATIONS.iter().any(|m| m.name == "b"));
}

#[cfg(any())]
#[test]
fn compiled_out() {
    crate::fixture::upgrades_through("b");
}

#[test]
fn through_another() {
    crate::fixture::upgrades_through("c");
}

#[test]
fn in_a_closure() {
    let _later = || crate::fixture::upgrades_through("b");
}

#[test]
fn in_a_branch() {
    if false {
        crate::fixture::upgrades_through("b");
    }
}

#[test]
fn shadowed() {
    upgrades_through("b");
}

#[test]
fn takes_an_argument(_: u8) {
    crate::fixture::upgrades_through("b");
}

fn not_a_test() {
    crate::fixture::upgrades_through("b");
}
"#;

#[test]
fn refuses_a_migration_past_the_golden_unless_a_test_of_its_own_upgrades_through_it() {
    let judged = |test: &str| untested(&["b"], &[("b", test)], SEEMING);
    assert_eq!(untested(&[], &[], SEEMING), [] as [String; 0]);
    assert_eq!(judged("upgrades"), [] as [String; 0]);
    assert_eq!(judged("upgrades_and_returns"), [] as [String; 0]);
    let not_called = |test: &str| {
        [format!(
            "{test} doesn't call crate::fixture::upgrades_through(\"b\") as a statement of its \
             own body"
        )]
    };
    for test in [
        "in_a_comment",
        "in_a_string",
        "only_names_it",
        "through_another",
        "in_a_closure",
        "in_a_branch",
        "shadowed",
    ] {
        assert_eq!(judged(test), not_called(test), "{test}");
    }
    assert_eq!(
        judged("compiled_out"),
        [r##"compiled_out has ["#[test]", "#[cfg(any())]"], not #[test] alone"##]
    );
    assert_eq!(
        judged("not_a_test"),
        ["not_a_test has [], not #[test] alone"]
    );
    assert_eq!(
        judged("takes_an_argument"),
        ["takes_an_argument takes arguments, or returns other than a Result"]
    );
    assert_eq!(
        judged("missing"),
        ["missing is no fn of migrations/tests.rs"]
    );
    assert_eq!(
        untested(&["b"], &[], SEEMING),
        [r#"MIGRATIONS has ["b"] after the golden, and PAST_THE_GOLDEN lists []"#]
    );
    assert_eq!(
        untested(&[], &[], &format!("#![cfg(any())]\n{SEEMING}")),
        ["migrations/tests.rs has an inner attribute, which can compile it out"]
    );
}

/// A migration that makes a table of another name each time it runs, so a database upgraded
/// through it never ends as a fresh one does.
fn drifts(db: &Connection) -> rusqlite::Result<()> {
    static RUNS: AtomicU32 = AtomicU32::new(0);
    let n = RUNS.fetch_add(1, Ordering::Relaxed);
    db.execute_batch(&format!("CREATE TABLE drift_{n} (a INTEGER) STRICT"))
}

#[test]
fn upgrading_through_a_migration_ends_as_a_fresh_database_does_or_fails() {
    let up = upgrades_through(IN_THE_GOLDEN.last().unwrap());
    assert_eq!(up.store.applied_migrations().unwrap(), names(golden()));
    assert_eq!(schema(&up.path), fixture()["schema"]);
    drop(up);
    let drifting = Migration {
        name: "2099-01-01-drifts",
        sql: "",
        run: Some(drifts),
    };
    let list: Vec<Migration> = golden().iter().copied().chain([drifting]).collect();
    let refused = std::panic::catch_unwind(|| drop(upgrades_through_in(&list, drifting.name)));
    let Err(said) = refused else {
        panic!("upgraded through a migration that leaves another schema than a fresh database's");
    };
    let said = said.downcast::<String>().unwrap();
    assert!(
        said.contains("drift_0") && said.contains("drift_1"),
        "{said}"
    );
}

#[test]
fn runs_the_typescript_daemons_migrations_byte_for_byte_in_its_order() {
    let fixture = fixture();
    let ours: Vec<Value> = golden()
        .iter()
        .map(|m| json!({ "name": m.name, "sql": m.sql, "run": m.run.is_some() }))
        .collect();
    assert_eq!(Value::Array(ours), fixture["migrations"]);
    assert_eq!(json!(NUMBERED_MIGRATIONS), fixture["numbered"]);
    assert_eq!(
        json!(NAMED_MIGRATIONS_VERSION),
        fixture["namedMigrationsVersion"]
    );
}

#[test]
fn a_fresh_database_gets_the_typescript_daemons_schema_and_a_host() {
    let dir = TempDir::new("fresh");
    let path = dir.db("a.db");
    let store = open(&path, golden());
    assert_eq!(store.applied_migrations().unwrap(), names(golden()));
    assert_eq!(store.missed(), [] as [String; 0]);
    let host = store.host_id().unwrap().clone();
    drop(store);
    assert_eq!(schema(&path), fixture()["schema"]);
    let again = Store::open(&path).unwrap();
    assert_eq!(again.host_id(), Some(&host));
    assert_eq!(
        query(&path, "SELECT count(*) AS n FROM host"),
        [json!({"n": 1})]
    );
}

#[test]
fn a_database_migrated_part_way_ends_with_the_same_schema() {
    let fixture = fixture();
    let dir = TempDir::new("partway");
    for upto in 0..golden().len() {
        let path = dir.db(&format!("{upto}.db"));
        drop(open(&path, golden().get(..upto).unwrap()));
        let store = open(&path, golden());
        assert_eq!(store.missed(), [] as [String; 0], "from {upto}");
        drop(store);
        assert_eq!(schema(&path), fixture["schema"], "from {upto}");
    }
}

#[test]
fn opens_a_database_with_the_typescript_daemons_pragmas_as_sqlite_reads_them_back() {
    let fixture = fixture();
    let ours: Vec<Value> = PRAGMAS
        .iter()
        .map(|(name, value)| json!({ "name": name, "value": value }))
        .collect();
    let theirs: Vec<Value> = fixture["pragmas"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| json!({ "name": p["name"], "value": p["value"] }))
        .collect();
    assert_eq!(ours, theirs);
    let dir = TempDir::new("pragmas");
    let store = Store::open(&dir.db("a.db")).unwrap();
    for pragma in fixture["pragmas"].as_array().unwrap() {
        let name = pragma["name"].as_str().unwrap();
        let read = store
            .db
            .pragma_query_value(None, name, |row| Ok(json_of(row.get_ref(0)?)))
            .unwrap();
        assert_eq!(read, pragma["reads"], "{name}");
    }
}

/// Each migration with code, run on the rows the TypeScript fixture seeded before it, ends with
/// the rows the TypeScript migration made of them; and each such migration has a seed.
#[test]
fn each_migration_with_code_makes_what_the_typescript_one_did_of_a_databases_rows() {
    let fixture = fixture();
    let hooks = fixture["hooks"].as_object().unwrap();
    let hooked: Vec<&str> = golden()
        .iter()
        .filter(|m| m.run.is_some())
        .map(|m| m.name)
        .collect();
    assert_eq!(hooks.keys().map(String::as_str).collect::<Vec<_>>(), hooked);
    let dir = TempDir::new("hooks");
    for (name, hook) in hooks {
        let path = dir.db(&format!("{name}.db"));
        drop(open(&path, MIGRATIONS.get(..index_of(name)).unwrap()));
        Connection::open(&path)
            .unwrap()
            .execute_batch(hook["seed"].as_str().unwrap())
            .unwrap();
        drop(open(&path, golden()));
        for result in hook["results"].as_array().unwrap() {
            let sql = result["sql"].as_str().unwrap();
            assert_eq!(json!(query(&path, sql)), result["rows"], "{name}: {sql}");
        }
    }
}

#[test]
fn refuses_a_database_whose_host_id_isnt_one() {
    let dir = TempDir::new("host");
    let path = dir.db("a.db");
    drop(open(&path, MIGRATIONS));
    Connection::open(&path)
        .unwrap()
        .execute("UPDATE host SET id = 'host_nope'", ())
        .unwrap();
    assert_eq!(
        Store::open(&path).unwrap_err().to_string(),
        "database's host id isn't one: \"host_nope\""
    );
}

/// A database as the runner that numbered migrations left it at `version`: the first `version`
/// run, and each recorded by its number in `schema_version`.
fn numbered_at(path: &Path, version: usize) {
    let mut db = Connection::open(path).unwrap();
    db.execute_batch(
        "PRAGMA foreign_keys = ON; CREATE TABLE schema_version (version INTEGER NOT NULL) STRICT",
    )
    .unwrap();
    for (i, m) in MIGRATIONS.iter().take(version).enumerate() {
        let tx = db.transaction().unwrap();
        tx.execute_batch(m.sql).unwrap();
        if let Some(run) = m.run {
            run(&tx).unwrap();
        }
        tx.execute(
            "INSERT INTO schema_version (version) VALUES (?)",
            [i64::try_from(i).unwrap() + 1],
        )
        .unwrap();
        tx.commit().unwrap();
    }
}

#[test]
fn upgrades_a_database_the_numbering_runner_left_at_any_version() {
    let fixture = fixture();
    let dir = TempDir::new("numbered");
    for version in 0..=NUMBERED_MIGRATIONS.len() {
        let path = dir.db(&format!("{version}.db"));
        numbered_at(&path, version);
        let store = open(&path, golden());
        assert_eq!(
            store.applied_migrations().unwrap(),
            names(golden()),
            "{version}"
        );
        drop(store);
        assert_eq!(schema(&path), fixture["schema"], "{version}");
        assert_eq!(
            query(&path, "SELECT version FROM schema_version"),
            [json!({ "version": NAMED_MIGRATIONS_VERSION })]
        );
    }
}

#[test]
fn refuses_a_database_the_numbering_runner_left_past_its_last_changing_nothing() {
    let dir = TempDir::new("past");
    let path = dir.db("a.db");
    numbered_at(&path, NUMBERED_MIGRATIONS.len());
    let past = i64::try_from(NUMBERED_MIGRATIONS.len()).unwrap() + 1;
    Connection::open(&path)
        .unwrap()
        .execute("UPDATE schema_version SET version = ?", [past])
        .unwrap();
    let before = schema(&path);
    let err = Store::open(&path).unwrap_err();
    assert!(
        matches!(&err, OpenError::SchemaTooNew(unknown) if *unknown == [format!("version {past}")]),
        "{err:?}"
    );
    assert_eq!(schema(&path), before);
}

#[test]
fn refuses_a_database_with_a_migration_this_build_doesnt_know() {
    let dir = TempDir::new("newer");
    let path = dir.db("a.db");
    drop(open(&path, MIGRATIONS));
    Connection::open(&path)
        .unwrap()
        .execute(
            "INSERT INTO migrations (name, applied_at) VALUES ('2099-01-01-later', 'x')",
            (),
        )
        .unwrap();
    let err = Store::open(&path).unwrap_err();
    assert_eq!(
        err.to_string(),
        "database has migrations this build doesn't know, from a newer one: 2099-01-01-later"
    );
}

#[test]
fn runs_a_migration_the_database_missed_after_later_ones_and_says_which() {
    let dir = TempDir::new("missed");
    let path = dir.db("a.db");
    let missed = "2026-11-15-terminal-runtime-kind";
    let without: Vec<Migration> = MIGRATIONS
        .iter()
        .copied()
        .filter(|m| m.name != missed)
        .collect();
    drop(open(&path, &without));
    let store = Store::open(&path).unwrap();
    assert_eq!(store.missed(), [missed]);
    assert_eq!(store.applied_migrations().unwrap(), names(MIGRATIONS));
    drop(store);
}

#[test]
fn keeps_nothing_of_an_upgrade_whose_second_migration_fails_partway() {
    let dir = TempDir::new("fails");
    let path = dir.db("a.db");
    drop(open(&path, golden()));
    let ran = Migration {
        name: "2098-01-01-runs",
        sql: "CREATE TABLE whole (a INTEGER) STRICT;",
        run: None,
    };
    let failing = Migration {
        name: "2099-01-01-fails",
        sql: "CREATE TABLE half (a INTEGER) STRICT; SELECT * FROM nowhere;",
        run: None,
    };
    let list: Vec<Migration> = golden().iter().copied().chain([ran, failing]).collect();
    assert!(matches!(
        Store::open_with(&path, &list),
        Err(OpenError::NotUpgraded { why, .. }) if matches!(*why, OpenError::Sqlite(_))
    ));
    assert_eq!(schema(&path), fixture()["schema"]);
    let store = Store::open(&path).unwrap();
    assert_eq!(store.applied_migrations().unwrap(), names(MIGRATIONS));
}
