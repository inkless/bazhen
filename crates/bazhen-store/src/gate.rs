//! What SQL from outside the core may touch. A layer's statements are prepared with the gate armed
//! to what it owns: `SQLite` asks the authorizer about every table a statement reads or writes as
//! it prepares it, and the gate refuses any other table, a view or trigger the layer doesn't own,
//! any schema change and anything that would reach past the transaction. The gate is disarmed
//! once the statement is prepared, so the core's own statements, in the same transaction too, run
//! as before. Every connection the store opens has it.
//!
//! A layer's migrations run with the gate armed to its schema: they may make, change and drop
//! only what the layer owns, an index or trigger only on a table it owns, write only its own rows,
//! and read any table but what proves a caller or answers one, so a layer can fill a table from
//! the core's; no pragma, attachment or transaction. Renaming names only the old name to the
//! gate, so the store also checks what each migration changed in the schema, read before and
//! after it (`owners`).
//!
//! `SQLite` prepares a statement again when the schema changed after it was prepared, with the
//! gate disarmed by then. That statement is the same text the gate passed, and only migrations
//! change the schema, all run as the store opens, before any layer's statement is prepared.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use rusqlite::hooks::{AuthAction, AuthContext, Authorization};
use rusqlite::{Connection, Params, Row, Statement};

use bazhen_protocol::agents::{HarnessId, PermissionMode};
use bazhen_protocol::events::EventKind;
use bazhen_protocol::ids::AgentId;
use bazhen_protocol::names::LabelWord;
use jiff::Timestamp;
use jiff::civil::Date;

use crate::attention::{AttentionItem, Unanswered};
use crate::cost_reads::AgentCosts;
use crate::events::Reads;

/// What the statement being prepared may do, or none while no layer's is.
pub(crate) type Gate = Arc<Mutex<Option<Policy>>>;

/// What the gate lets a layer's statement do, with the names it owns.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Policy {
    /// Its rows, as its code reads and writes them.
    Rows(&'static [&'static str]),
    /// Its schema, as its migrations make it.
    Schema(&'static [&'static str]),
}

/// What a layer the store opened with owns: the tables, views and triggers it declared, which the
/// store checked no other segment owns. Only the store makes one.
#[derive(Debug, Clone, Copy)]
pub struct Owner {
    owns: &'static [&'static str],
    adopts: bool,
    pub(crate) events: &'static [EventKind],
    pub(crate) attention: &'static [crate::AttentionKindSpec],
}

impl Owner {
    /// Whether it raises items of `kind`.
    #[must_use]
    pub fn raises(self, kind: &bazhen_protocol::mail::AttentionKind) -> bool {
        self.attention.iter().any(|it| it.name == kind.as_str())
    }

    pub(crate) const fn new(
        (owns, adopts): (&'static [&'static str], &'static [&'static str]),
        events: &'static [EventKind],
        attention: &'static [crate::AttentionKindSpec],
    ) -> Self {
        Self {
            owns,
            adopts: !adopts.is_empty(),
            events,
            attention,
        }
    }

    /// Whether the layer adopts a table a core migration made, so took over the routes that
    /// wrote it, and with them the idempotency keys their callers gave the core. It says only
    /// whether, not which: a layer adopting any table is answered every key the core answered.
    #[must_use]
    pub const fn adopts(&self) -> bool {
        self.adopts
    }
}

/// Sets the gate's authorizer on `db`, disarmed.
pub(crate) fn install(db: &mut Connection) -> rusqlite::Result<Gate> {
    let gate = Gate::default();
    let held = Arc::clone(&gate);
    db.authorizer(Some(move |context: AuthContext<'_>| {
        held_by(&held).map_or(Authorization::Allow, |policy| match policy {
            Policy::Rows(owns) => decide(owns, &context),
            Policy::Schema(owns) => decide_schema(owns, &context),
        })
    }))?;
    Ok(gate)
}

/// The gate's setting. Nothing panics while holding it, and a setting is whole either way.
fn held_by(gate: &Gate) -> Option<Policy> {
    *lock(gate)
}

fn lock(gate: &Gate) -> MutexGuard<'_, Option<Policy>> {
    gate.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whether a statement that may touch `owns` may take `context`'s action: read or write a row of
/// a table of its own, select, recurse or call a function, by itself or through a view, trigger
/// or CTE of its own; nothing else.
///
/// SQLite names the view, trigger or CTE a read goes through, so a layer's recursive query names
/// its CTE among what it owns. That widens nothing: each read inside one is still held to the
/// layer's own tables, as every statement's is, whether the body was vetted when a migration made
/// a view or written as the query ran.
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

/// What in the core's tables proves a caller or answers one, by table and column, or the whole
/// table: device and agent tokens' hashes, a shell's report token's, idempotent answers, and the
/// prompts layers gave the agents they launched. No layer's migration reads it.
const SECRET: &[(&str, Option<&str>)] = &[
    ("devices", None),
    ("idempotency_keys", None),
    ("agent_prompts", None),
    ("agent_sessions", Some("token_hash")),
    ("terminals", Some("report_token_hash")),
];

/// Whether any of `table` proves or answers a caller, so no layer may own it.
pub(crate) fn holds_secrets(table: &str) -> bool {
    SECRET.iter().any(|(t, _)| t.eq_ignore_ascii_case(table))
}

fn secret(table: &str, column: &str) -> bool {
    SECRET.iter().any(|(t, c)| {
        t.eq_ignore_ascii_case(table) && c.is_none_or(|c| c.eq_ignore_ascii_case(column))
    })
}

/// Whether `index` is the name `SQLite` gives the index it makes itself for a `PRIMARY KEY` or
/// `UNIQUE` of `table` that isn't its rowid: `sqlite_autoindex_`, the table's name, `_`, then a
/// number. No statement can name its own index so, as `SQLite` keeps names that begin `sqlite_`.
/// `table` is the one the authorizer says the index is on, never read from the name, which can't
/// tell table `a`'s from table `a_b`'s.
fn automatic(index: &str, table: &str) -> bool {
    let index = index.to_ascii_lowercase();
    let number = index
        .strip_prefix("sqlite_autoindex_")
        .and_then(|rest| rest.strip_prefix(&table.to_ascii_lowercase()))
        .and_then(|rest| rest.strip_prefix('_'));
    number.is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

/// Whether a migration of a layer owning `owns` may take `context`'s action: make, alter or drop
/// what it owns, an index or trigger on a table it owns, the index `SQLite` makes itself for one's
/// key, write its own rows and the schema's rows
/// that record it, check its own table, and read any table but [`SECRET`]'s; nothing else.
fn decide_schema(owns: &[&str], context: &AuthContext<'_>) -> Authorization {
    let owned = |name: &str| owns.iter().any(|o| o.eq_ignore_ascii_case(name));
    let main = matches!(context.database_name, None | Some("main"));
    // A schema change reads and rewrites the schema's own table, in `temp` too when it renames.
    let schema = |table: &str| {
        [
            "sqlite_master",
            "sqlite_schema",
            "sqlite_temp_master",
            "sqlite_temp_schema",
        ]
        .iter()
        .any(|t| t.eq_ignore_ascii_case(table))
    };
    let allowed = match context.action {
        AuthAction::CreateTable { table_name: name }
        | AuthAction::DropTable { table_name: name }
        | AuthAction::CreateView { view_name: name }
        | AuthAction::DropView { view_name: name } => main && owned(name),
        // Dropping a column names it where the database would be; the action names the database.
        AuthAction::AlterTable {
            database_name,
            table_name,
        } => database_name == "main" && owned(table_name),
        AuthAction::CreateIndex {
            index_name,
            table_name,
        } => main && owned(table_name) && (owned(index_name) || automatic(index_name, table_name)),
        AuthAction::DropIndex {
            index_name,
            table_name,
        } => main && owned(index_name) && owned(table_name),
        AuthAction::CreateTrigger {
            trigger_name,
            table_name,
        }
        | AuthAction::DropTrigger {
            trigger_name,
            table_name,
        } => main && owned(trigger_name) && owned(table_name),
        AuthAction::Insert { table_name }
        | AuthAction::Update { table_name, .. }
        | AuthAction::Delete { table_name } => schema(table_name) || (main && owned(table_name)),
        AuthAction::Read {
            table_name,
            column_name,
        } => (main && !secret(table_name, column_name)) || schema(table_name),
        // Building an index again orders its rows afresh, which changes no row.
        AuthAction::Reindex { index_name } => main && owned(index_name),
        // Adding a column to a strict table checks the rows it holds, reading them alone.
        AuthAction::Pragma {
            pragma_name,
            pragma_value,
        } => main && pragma_name == "quick_check" && pragma_value.is_some_and(owned),
        AuthAction::Select | AuthAction::Recursive | AuthAction::Function { .. } => true,
        _ => false,
    };
    if allowed {
        Authorization::Allow
    } else {
        Authorization::Deny
    }
}

/// The gate armed to `policy` until dropped, an unwinding panic or an early return too.
struct Armed<'g>(&'g Gate);

impl<'g> Armed<'g> {
    fn new(gate: &'g Gate, policy: Policy) -> Self {
        *lock(gate) = Some(policy);
        Self(gate)
    }
}

/// Runs `migrate`, a migration of a layer owning `owns`, with the gate armed to its schema.
pub(crate) fn migrating<T>(
    gate: &Gate,
    owns: &'static [&'static str],
    migrate: impl FnOnce() -> T,
) -> T {
    let _armed = Armed::new(gate, Policy::Schema(owns));
    migrate()
}

impl Drop for Armed<'_> {
    fn drop(&mut self) {
        *lock(self.0) = None;
    }
}

/// SQL from outside the core, on a connection the store opened: each statement may touch only
/// what its [`Owner`] owns, and is one statement, prepared afresh so the gate always sees it. It offers
/// no connection, and rusqlite is built without its statement cache, so nothing prepared without
/// the gate reaches it.
#[derive(Debug)]
pub struct Gated<'c> {
    db: &'c Connection,
    gate: &'c Gate,
    owns: &'static [&'static str],
}

impl<'c> Gated<'c> {
    pub(crate) const fn new(db: &'c Connection, gate: &'c Gate, owner: Owner) -> Self {
        Self {
            db,
            gate,
            owns: owner.owns,
        }
    }

    fn prepare(&self, sql: &str) -> rusqlite::Result<Statement<'c>> {
        let _armed = Armed::new(self.gate, Policy::Rows(self.owns));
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

    /// What a layer reads of the core's rows, on the same connection, in the same transaction.
    pub fn reads(&self) -> CoreReads<'c> {
        CoreReads(Reads(self.db))
    }
}

/// The core's typed reads a layer may make: of an agent, where and how it runs and what it spent; of what
/// waits for the human, that it does, its kind and its project; and none of what proves a caller, answers
/// one, or was said to or by anyone.
#[derive(Debug, Clone, Copy)]
pub struct CoreReads<'c>(Reads<'c>);

impl CoreReads<'_> {
    /// As [`Reads::epoch`].
    ///
    /// # Errors
    ///
    /// `SQLite`'s.
    pub fn epoch(self) -> rusqlite::Result<String> {
        self.0.epoch()
    }

    /// As [`Reads::unanswered`]: of each its id, when it opened, its kind and its project, and no word
    /// of what is asked.
    ///
    /// # Errors
    ///
    /// The query's, or a column it can't read.
    pub fn unanswered(self) -> rusqlite::Result<Vec<Unanswered>> {
        self.0.unanswered()
    }

    /// As [`Reads::agent_state`].
    ///
    /// # Errors
    ///
    /// `SQLite`'s.
    pub fn agent_state(self, agent_id: &str) -> rusqlite::Result<Option<String>> {
        self.0.agent_state(agent_id)
    }

    /// As [`Reads::closed_by`].
    ///
    /// # Errors
    ///
    /// `SQLite`'s.
    pub fn closed_by(self, agent: &AgentId, by: &AgentId) -> rusqlite::Result<bool> {
        self.0.closed_by(agent, by)
    }

    /// As [`Reads::agent_launching`].
    ///
    /// # Errors
    ///
    /// `SQLite`'s.
    pub fn agent_launching(self, agent_id: &str) -> rusqlite::Result<bool> {
        self.0.agent_launching(agent_id)
    }

    /// As [`Reads::agent_project`].
    ///
    /// # Errors
    ///
    /// `SQLite`'s.
    pub fn agent_project(self, agent_id: &str) -> rusqlite::Result<Option<String>> {
        self.0.agent_project(agent_id)
    }

    /// As [`Reads::agent_cwd`].
    ///
    /// # Errors
    ///
    /// `SQLite`'s.
    pub fn agent_cwd(self, agent_id: &str) -> rusqlite::Result<Option<String>> {
        self.0.agent_cwd(agent_id)
    }

    /// As [`Reads::works_elsewhere`].
    ///
    /// # Errors
    ///
    /// `SQLite`'s.
    pub fn works_elsewhere(self, agent_id: &str) -> rusqlite::Result<bool> {
        self.0.works_elsewhere(agent_id)
    }

    /// As [`Reads::resolve_agent`]: the agent `reference` names by its id or its live name.
    ///
    /// # Errors
    ///
    /// `SQLite`'s.
    pub fn resolve_agent(self, reference: &str) -> rusqlite::Result<Option<String>> {
        self.0.resolve_agent(reference)
    }

    /// As [`Reads::agent_name_and_state`].
    ///
    /// # Errors
    ///
    /// `SQLite`'s.
    pub fn agent_name_and_state(
        self,
        agent_id: &str,
    ) -> rusqlite::Result<Option<(Option<String>, String)>> {
        self.0.agent_name_and_state(agent_id)
    }

    /// As [`Reads::launched_name`].
    ///
    /// # Errors
    ///
    /// `SQLite`'s.
    pub fn launched_name(self, agent_id: &str) -> rusqlite::Result<Option<String>> {
        self.0.launched_name(agent_id)
    }

    /// How the agent was launched, or `None` for an agent the store doesn't know.
    ///
    /// # Errors
    ///
    /// `SQLite`'s, or a row no launch could have written.
    pub fn launched_with(self, agent_id: &str) -> rusqlite::Result<Option<LaunchedWith>> {
        Ok(self.0.agent_launch(agent_id)?.map(|launch| LaunchedWith {
            harness: launch.harness,
            project: launch.project,
            cwd: launch.cwd,
            permission_mode: launch.permission_mode,
            labels: launch.labels,
        }))
    }

    /// As [`Reads::open_attention`]: the agent's open items, oldest first.
    ///
    /// # Errors
    ///
    /// The query's, or a column it can't read.
    pub fn open_attention(self, agent_id: &str) -> rusqlite::Result<Vec<AttentionItem>> {
        self.0.open_attention(agent_id)
    }

    /// As [`Reads::costs`]: the agents there from `since`, and what each spent from `first` to `last`.
    ///
    /// # Errors
    ///
    /// `SQLite`'s, or a stored row that doesn't read as the protocol's.
    pub fn costs(
        self,
        since: Timestamp,
        first: Date,
        last: Date,
    ) -> rusqlite::Result<Vec<AgentCosts>> {
        self.0.costs(since, first, last)
    }

    /// As [`Reads::latest_event_id`]: the newest event's id, or 0 for an empty log.
    ///
    /// # Errors
    ///
    /// `SQLite`'s.
    pub fn latest_event_id(self) -> rusqlite::Result<u64> {
        self.0.latest_event_id()
    }
}

/// How an agent was launched, as a layer reads it: its harness, its project and directory, what
/// it may do unasked, and its labels.
#[derive(Clone, PartialEq, Eq)]
pub struct LaunchedWith {
    pub harness: HarnessId,
    pub project: String,
    /// The directory it was launched in, as resolved.
    pub cwd: String,
    /// What every start lets it do unasked; none for the harness's own setting.
    pub permission_mode: Option<PermissionMode>,
    /// What the layer that launched it labelled it with.
    pub labels: BTreeMap<LabelWord, LabelWord>,
}

/// Its project and directory are named by a person, and a directory holds their home's: it shows
/// only how long each is.
impl std::fmt::Debug for LaunchedWith {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LaunchedWith")
            .field("harness", &self.harness)
            .field("project", &self.project.len())
            .field("cwd", &self.cwd.len())
            .field("permission_mode", &self.permission_mode)
            .field("labels", &self.labels)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use bazhen_protocol::agents::StateSnapshot;
    use bazhen_protocol::mail::{ApprovalDetail, AskedQuestion, AttentionKind};
    use rusqlite::ErrorCode;

    use super::*;
    use crate::attention::Asked;
    use crate::testing::TempDir;
    use crate::{Migration, Reader, Segment, Store};

    #[test]
    fn shows_how_an_agent_was_launched_without_its_project_or_directory() {
        let launched = LaunchedWith {
            harness: HarnessId::Codex,
            project: "payroll".to_owned(),
            cwd: "/home/dana/payroll".to_owned(),
            permission_mode: None,
            labels: BTreeMap::new(),
        };
        assert_eq!(
            format!("{launched:?}"),
            "LaunchedWith { harness: Codex, project: 7, cwd: 18, permission_mode: None, labels: {} }"
        );
    }

    const NOTES: Migration = Migration {
        name: "2026-12-13-a-layers-notes",
        sql: "CREATE TABLE notes (id INTEGER PRIMARY KEY, body TEXT NOT NULL) STRICT;\n\
              CREATE VIEW recent AS SELECT body FROM notes;\n\
              CREATE TABLE pinned (id INTEGER PRIMARY KEY) STRICT;\n\
              CREATE TRIGGER pinned_purge AFTER INSERT ON pinned BEGIN DELETE FROM events; END;\n\
              CREATE TABLE counted (id INTEGER PRIMARY KEY) STRICT;\n\
              CREATE TABLE tally (n INTEGER NOT NULL) STRICT;\n\
              CREATE TRIGGER counted_tally AFTER INSERT ON counted \
                BEGIN INSERT INTO tally (n) VALUES (new.id); END;\n\
              CREATE VIEW over_core AS SELECT id FROM terminals;\n",
        run: None,
    };
    const OWNS: &[&str] = &[
        "notes",
        "recent",
        "pinned",
        "pinned_purge",
        "counted",
        "tally",
        "counted_tally",
        "over_core",
        "walk",
    ];
    const LAYER: Segment = Segment {
        name: "a layer",
        owns: OWNS,
        adopts: &[],
        migrations: &[NOTES],
        events: &[],
        attention: &[],
    };

    /// A store with the layer, and a view over its notes that the core made, which it doesn't own.
    fn layered(dir: &TempDir) -> (Store, Owner) {
        let store = Store::open_layered(&dir.db("a.db"), &[LAYER]).unwrap();
        store
            .db
            .execute_batch("CREATE VIEW unowned AS SELECT body FROM notes")
            .unwrap();
        let owner = store.owner(LAYER.name).unwrap();
        (store, owner)
    }

    fn denied<T>(result: rusqlite::Result<T>) -> bool {
        result.is_err_and(|e| {
            e.sqlite_error_code() == Some(ErrorCode::AuthorizationForStatementDenied)
        })
    }

    #[test]
    fn lets_a_layer_write_and_read_its_own_tables_and_views_beside_the_core_s_reads() {
        let dir = TempDir::new("gate-own");
        let (mut store, owner) = layered(&dir);
        let (written, epoch, events) = store
            .write(|w| -> rusqlite::Result<_> {
                let gated = w.gated(owner);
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
            .gated(owner, |gated| {
                gated.query_row("SELECT body FROM notes", (), |r| r.get(0))
            })
            .unwrap()
            .unwrap();
        assert_eq!(
            (written, epoch, events, read),
            (vec!["ab".to_owned()], true, true, "ab".to_owned())
        );
    }

    #[test]
    fn tells_a_layer_that_a_request_waits_its_kind_and_its_project_and_no_text_of_it() {
        let dir = TempDir::new("gate-unanswered");
        let (mut store, owner) = layered(&dir);
        let agent = AgentId::parse("agent_01900000000070008000000000000001").unwrap();
        store
            .db
            .execute_batch(&format!(
                "INSERT INTO events (host_id, ts, type, entity_type, entity_id, actor, payload)
                   SELECT id, '2026-11-20T00:00:00.000Z', 'x', 'x', 'x', 'system', '{{}}' FROM host;
                 INSERT INTO environments (id, kind, created_event_id) VALUES ('env_local', 'local', 1);
                 INSERT INTO agent_sessions (id, environment_id, harness, project, cwd, state,
                   created_event_id, updated_event_id)
                 VALUES ('{}', 'env_local', 'claude-code', 'proj', '/s3cret', 'running', 1, 1)",
                agent.as_str()
            ))
            .unwrap();
        let text = || Some("s3cret".to_owned());
        let asked = Asked {
            kind: AttentionKind::Question,
            summary: "s3cret",
            detail: Some(ApprovalDetail {
                tool: "s3cret".to_owned(),
                command: text(),
                path: text(),
                cwd: text(),
                files: None,
                input: Vec::new(),
                says: text(),
                titled: false,
                cut: Vec::new(),
            }),
            asks: vec![AskedQuestion {
                question: text(),
                options: Vec::new(),
                many: false,
                picks_only: false,
            }],
            tool_use_id: text(),
            main_agent: true,
        };
        let id = store
            .write(|w| w.ask_attention(&agent, asked))
            .unwrap()
            .unwrap();
        let (open, newest) = Reader::open(&dir.db("a.db"))
            .unwrap()
            .gated(owner, |gated| {
                let reads = gated.reads();
                (
                    reads.unanswered().unwrap(),
                    reads.latest_event_id().unwrap(),
                )
            })
            .unwrap();
        // Every field by name: one more, and this no longer builds.
        let [
            Unanswered {
                id: listed,
                event,
                opened_ms: Some(_),
                kind: AttentionKind::Question,
                project: Some(project),
            },
        ] = open.as_slice()
        else {
            panic!("{open:?}");
        };
        assert_eq!(
            (listed, *event, project.as_str()),
            (&id, newest, "proj"),
            "and nothing of what is asked"
        );
    }

    #[test]
    fn reads_a_layer_s_job_in_one_snapshot_whatever_commits_between_its_statements() {
        let dir = TempDir::new("gate-snapshot");
        let (mut store, owner) = layered(&dir);
        let reader = Reader::open(&dir.db("a.db")).unwrap();
        let count = |gated: &Gated<'_>| -> i64 {
            gated
                .query_row("SELECT count(*) FROM notes", (), |r| r.get(0))
                .unwrap()
        };
        let (before, after) = reader
            .gated(owner, |gated| {
                let before = count(gated);
                store
                    .write(|w| {
                        w.gated(owner)
                            .execute("INSERT INTO notes (body) VALUES ('a')", ())
                    })
                    .unwrap();
                (before, count(gated))
            })
            .unwrap();
        let next = reader.gated(owner, count).unwrap();
        assert_eq!((before, after, next), (0, 0, 1));
    }

    #[test]
    fn reads_what_a_layer_adds_to_a_snapshot_in_the_snapshots_transaction_whatever_commits_meanwhile()
     {
        let dir = TempDir::new("gate-fill");
        let (mut store, owner) = layered(&dir);
        let reader = Reader::open(&dir.db("a.db")).unwrap();
        let count = |gated: &Gated<'_>| -> rusqlite::Result<i64> {
            gated.query_row("SELECT count(*) FROM notes", (), |r| r.get(0))
        };
        let mut seen = None;
        let mut fill = |reads: &crate::LayerReads<'_>, _: &mut StateSnapshot| {
            store
                .write(|w| {
                    w.gated(owner)
                        .execute("INSERT INTO notes (body) VALUES ('a')", ())
                })
                .unwrap();
            seen = Some(count(&reads.gated(owner)).map_err(|e| e.to_string())?);
            Ok(())
        };
        reader
            .snapshot_with_layers(&crate::testing::view(), None, None, &mut fill)
            .unwrap();
        let next = reader.gated(owner, count).unwrap().unwrap();
        assert_eq!((seen, next), (Some(0), 1));
    }

    #[test]
    fn refuses_a_layer_anything_but_rows_of_its_own_as_an_authorization_denial() {
        let dir = TempDir::new("gate-refuses");
        let (mut store, owner) = layered(&dir);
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
            "ROLLBACK",
            "END",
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
                let gated = w.gated(owner);
                Ok(refused
                    .iter()
                    .map(|sql| (*sql, denied(gated.execute(sql, ()))))
                    .collect())
            })
            .unwrap();
        let reader = Reader::open(&dir.db("a.db")).unwrap();
        let read: Vec<(&str, bool)> = refused
            .iter()
            .map(|sql| {
                let refused = reader.gated(owner, |gated| gated.execute(sql, ())).unwrap();
                (*sql, denied(refused))
            })
            .collect();
        let all: Vec<(&str, bool)> = refused.iter().map(|sql| (*sql, true)).collect();
        assert_eq!((written, read), (all.clone(), all));
    }

    #[test]
    fn runs_one_statement_of_a_layer_s_at_a_time_and_checks_a_second_as_it_would_the_first() {
        let dir = TempDir::new("gate-one");
        let (mut store, owner) = layered(&dir);
        let (two, reaching, notes) = store
            .write(|w| -> rusqlite::Result<_> {
                let gated = w.gated(owner);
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
        let (mut store, owner) = layered(&dir);
        let refused = store.write(|w| -> rusqlite::Result<usize> {
            w.gated(owner).execute("DELETE FROM events", ())
        });
        let after_refusal = store.db.prepare("SELECT count(*) FROM events").is_ok();
        let gate = Arc::clone(&store.gate);
        let panicked = std::panic::catch_unwind(move || {
            let _armed = Armed::new(&gate, Policy::Rows(OWNS));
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

    #[test]
    fn holds_a_layer_s_triggers_and_views_to_its_own_tables_as_its_statements_are() {
        let dir = TempDir::new("gate-accessor");
        let (mut store, owner) = layered(&dir);
        let (purged, tally) = store
            .write(|w| -> rusqlite::Result<_> {
                let gated = w.gated(owner);
                let purged = denied(gated.execute("INSERT INTO pinned (id) VALUES (1)", ()));
                gated.execute("INSERT INTO counted (id) VALUES (7)", ())?;
                let tally: i64 = gated.query_row("SELECT n FROM tally", (), |r| r.get(0))?;
                Ok((purged, tally))
            })
            .unwrap();
        let reader = Reader::open(&dir.db("a.db")).unwrap();
        let over_core = reader
            .gated(owner, |gated| {
                gated.query_row("SELECT count(*) FROM over_core", (), |r| r.get::<_, i64>(0))
            })
            .unwrap();
        assert_eq!((purged, tally, denied(over_core)), (true, 7, true));
    }

    #[test]
    fn reads_a_layer_s_rows_through_a_cte_it_names_among_what_it_owns_and_no_core_row() {
        let dir = TempDir::new("gate-cte");
        let (mut store, _) = layered(&dir);
        store
            .write(|w| {
                w.connection()
                    .execute("INSERT INTO notes (id, body) VALUES (1, 'a'), (2, 'b')", ())
            })
            .unwrap();
        let owner = store.owner(LAYER.name).unwrap();
        let walked = |sql: &'static str| {
            Reader::open(&dir.db("a.db"))
                .unwrap()
                .gated(owner, |gated| {
                    gated.query_row(sql, (), |r| r.get::<_, i64>(0))
                })
                .unwrap()
        };
        let own = walked(
            "WITH RECURSIVE walk (id) AS (
               SELECT id FROM notes WHERE id = 1
               UNION SELECT n.id FROM notes n JOIN walk ON n.id = walk.id + 1
             ) SELECT count(*) FROM walk",
        );
        let core = walked(
            "WITH RECURSIVE walk (id) AS (
               SELECT rowid FROM agent_sessions
               UNION SELECT id FROM walk WHERE id < 0
             ) SELECT count(*) FROM walk",
        );
        let unowned = walked(
            "WITH RECURSIVE other (id) AS (
               SELECT id FROM notes WHERE id = 1
               UNION SELECT n.id FROM notes n JOIN other ON n.id = other.id + 1
             ) SELECT count(*) FROM other",
        );
        assert_eq!(
            (own.ok(), denied(core), denied(unowned)),
            (Some(2), true, true)
        );
    }

    #[test]
    fn refuses_a_layer_s_migration_reading_the_prompts_layers_gave_their_agents() {
        let dir = TempDir::new("gate-prompts");
        let (mut store, _) = layered(&dir);
        let tx = store.db.transaction().unwrap();
        let copied = migrating(&store.gate, OWNS, || {
            tx.execute_batch("INSERT INTO notes (body) SELECT text FROM agent_prompts")
        });
        let shown = format!("{copied:?}");
        assert!(denied(copied), "{shown}");
    }

    #[test]
    fn reads_an_agent_s_state_project_and_directory_for_a_layer() {
        let dir = TempDir::new("gate-core-reads");
        let (store, owner) = layered(&dir);
        store
            .db
            .execute_batch(
                "INSERT INTO events (id, host_id, ts, type, entity_type, entity_id, actor, payload)
                   SELECT 1, id, '2026-11-01T00:00:00.000Z', 'x', 'x', 'x', 'system', '{}' FROM host;
                 INSERT INTO environments (id, kind, created_event_id) VALUES ('env_1', 'local', 1);
                 INSERT INTO agent_sessions
                   (id, environment_id, harness, project, cwd, state, created_event_id,
                    updated_event_id)
                 VALUES ('agent_1', 'env_1', 'codex', 'p', '/r', 'running', 1, 1);",
            )
            .unwrap();
        let reader = Reader::open(&dir.db("a.db")).unwrap();
        reader
            .gated(owner, |gated| {
                let reads = gated.reads();
                let read = |agent: &str| {
                    (
                        reads.agent_state(agent).unwrap(),
                        reads.agent_project(agent).unwrap(),
                        reads.agent_cwd(agent).unwrap(),
                    )
                };
                let some = |text: &str| Some(text.to_owned());
                assert_eq!(
                    (read("agent_1"), read("agent_2"), reads.epoch().unwrap()),
                    (
                        (some("running"), some("p"), some("/r")),
                        (None, None, None),
                        reader.reads().epoch().unwrap()
                    )
                );
            })
            .unwrap();
    }

    #[test]
    fn reads_an_agent_by_name_its_launch_its_open_items_and_the_newest_event_for_a_layer() {
        use bazhen_protocol::agents::{HarnessId, PermissionMode};
        use bazhen_protocol::ids::AgentId;
        use bazhen_protocol::mail::AttentionKind;

        let dir = TempDir::new("gate-core-reads-more");
        let (mut store, owner) = layered(&dir);
        let agent = AgentId::mint(1, [1; 16]);
        store
            .db
            .execute(
                "INSERT INTO events (id, host_id, ts, type, entity_type, entity_id, actor, payload)
                   SELECT 1, id, '2026-11-01T00:00:00.000Z', 'x', 'x', 'x', 'system', '{}' FROM host",
                (),
            )
            .unwrap();
        store
            .db
            .execute_batch(&format!(
                "INSERT INTO environments (id, kind, created_event_id) VALUES ('env_1', 'local', 1);
                 INSERT INTO agent_sessions
                   (id, environment_id, harness, project, cwd, state, name, permission_mode,
                    created_event_id, updated_event_id)
                 VALUES ('{agent}', 'env_1', 'codex', 'p', '/r', 'running', 'scout', 'readOnly',
                   1, 1);
                 INSERT INTO agent_labels (agent_id, key, value)
                   VALUES ('{agent}', 'role', 'reviewer');"
            ))
            .unwrap();
        let (item, newest) = store
            .write(|w| {
                w.open_attention(crate::attention::raised(
                    &agent,
                    AttentionKind::Escalation,
                    "stuck",
                    None,
                ))
            })
            .unwrap();
        let reader = Reader::open(&dir.db("a.db")).unwrap();
        reader
            .gated(owner, |gated| {
                let reads = gated.reads();
                let id = |found: Option<String>| found.unwrap_or_default();
                assert_eq!(
                    (
                        [
                            id(reads.resolve_agent("scout").unwrap()),
                            id(reads.resolve_agent(agent.as_str()).unwrap())
                        ],
                        reads.agent_name_and_state(agent.as_str()).unwrap(),
                        reads.launched_with(agent.as_str()).unwrap(),
                        reads
                            .open_attention(agent.as_str())
                            .unwrap()
                            .into_iter()
                            .map(|item| item.id)
                            .collect::<Vec<_>>(),
                        reads.latest_event_id().unwrap(),
                    ),
                    (
                        [agent.as_str().to_owned(), agent.as_str().to_owned()],
                        Some((Some("scout".to_owned()), "running".to_owned())),
                        Some(LaunchedWith {
                            harness: HarnessId::parse("codex").unwrap(),
                            project: "p".to_owned(),
                            cwd: "/r".to_owned(),
                            permission_mode: Some(PermissionMode::ReadOnly),
                            labels: [(
                                LabelWord::parse("role").unwrap(),
                                LabelWord::parse("reviewer").unwrap(),
                            )]
                            .into(),
                        }),
                        vec![item],
                        newest,
                    )
                );
                assert_eq!(
                    (
                        reads.resolve_agent("nobody").unwrap(),
                        reads.launched_with("agent_2").unwrap(),
                        reads.open_attention("agent_2").unwrap(),
                    ),
                    (None, None, Vec::new())
                );
            })
            .unwrap();
    }

    #[test]
    fn lets_a_layer_s_migration_make_a_table_of_its_own_keyed_by_text_or_unique() {
        const KEYED: &[&str] = &["notes", "keyed", "keyed_new", "pair_x"];
        let dir = TempDir::new("gate-keyed");
        let (mut store, _) = layered(&dir);
        let tx = store.db.transaction().unwrap();
        let made = migrating(&store.gate, KEYED, || {
            tx.execute_batch(
                "CREATE TABLE keyed_new (id TEXT PRIMARY KEY, code TEXT UNIQUE) STRICT;
                 INSERT INTO keyed_new VALUES ('a', 'b');
                 ALTER TABLE keyed_new RENAME TO keyed;",
            )
        });
        let stray = migrating(&store.gate, KEYED, || {
            tx.execute_batch("CREATE TABLE stray (id TEXT PRIMARY KEY) STRICT")
        });
        // Owning `pair_x` is no claim on `pair`, though `pair`'s index would read as `pair_x`'s.
        let underscored = migrating(&store.gate, KEYED, || {
            tx.execute_batch("CREATE TABLE pair_x (id TEXT PRIMARY KEY) STRICT")
        });
        let prefix = migrating(&store.gate, KEYED, || {
            tx.execute_batch("CREATE TABLE pair (x TEXT UNIQUE) STRICT")
        });
        let indexes: Vec<String> = tx
            .prepare("SELECT name FROM sqlite_master WHERE tbl_name = 'keyed' ORDER BY name")
            .unwrap()
            .query_map((), |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        drop(tx);
        assert!(made.is_ok(), "{made:?}");
        assert!(denied(stray), "a table it doesn't own stays refused");
        assert!(underscored.is_ok(), "{underscored:?}");
        assert!(
            denied(prefix),
            "a table named as a prefix of its own stays refused"
        );
        assert_eq!(
            indexes,
            [
                "keyed",
                "sqlite_autoindex_keyed_1",
                "sqlite_autoindex_keyed_2"
            ]
        );
    }

    #[test]
    fn lets_a_layer_s_migration_change_only_what_it_owns_and_read_the_rest() {
        const MORE: &[&str] = &["notes", "more", "more_v", "more_t", "more_new", "more_body"];
        let dir = TempDir::new("gate-schema");
        let (mut store, _) = layered(&dir);
        let allowed = [
            "CREATE TABLE more (id INTEGER PRIMARY KEY, body TEXT) STRICT",
            "INSERT INTO more (body) SELECT body FROM notes",
            "INSERT INTO more (id) SELECT id FROM terminals",
            "CREATE INDEX more_body ON more (body)",
            "REINDEX more_body",
            "INSERT INTO more (body) SELECT id FROM agent_sessions",
            "ALTER TABLE more ADD COLUMN extra TEXT",
            "ALTER TABLE more RENAME COLUMN extra TO spare",
            "ALTER TABLE more DROP COLUMN spare",
            "CREATE VIEW more_v AS SELECT body FROM more",
            "CREATE TRIGGER more_t AFTER DELETE ON more BEGIN DELETE FROM notes; END",
            "DROP TRIGGER more_t",
            "DROP VIEW more_v",
            "DROP INDEX more_body",
            "CREATE TABLE more_new (id INTEGER PRIMARY KEY) STRICT",
            "INSERT INTO more_new (id) SELECT id FROM more",
            "DROP TABLE more",
            "ALTER TABLE more_new RENAME TO more",
        ];
        let refused = [
            "CREATE TABLE stray (id INTEGER)",
            "CREATE TEMP TABLE more_temp (id INTEGER)",
            "DROP TABLE terminals",
            "ALTER TABLE terminals ADD COLUMN y TEXT",
            "ALTER TABLE events RENAME TO old_events",
            "CREATE INDEX terminals_more ON terminals (id)",
            "CREATE INDEX stray_i ON more (body)",
            "REINDEX agent_sessions_token",
            "INSERT INTO notes (body) SELECT name FROM devices",
            "INSERT INTO notes (body) SELECT response FROM idempotency_keys",
            "INSERT INTO notes (body) SELECT token_hash FROM agent_sessions",
            "INSERT INTO notes (body) SELECT report_token_hash FROM terminals",
            "CREATE VIEW stray_v AS SELECT 1",
            "DROP VIEW unowned",
            "CREATE TRIGGER more_t AFTER INSERT ON events BEGIN SELECT 1; END",
            "CREATE TRIGGER stray_t AFTER INSERT ON notes BEGIN SELECT 1; END",
            "DELETE FROM events",
            "UPDATE terminals SET id = id",
            "PRAGMA writable_schema = ON",
            "PRAGMA foreign_keys = OFF",
            "ATTACH DATABASE ':memory:' AS other",
            "ANALYZE notes",
            "SAVEPOINT s",
        ];
        let tx = store.db.transaction().unwrap();
        let ran: Vec<(&str, bool)> = allowed
            .iter()
            .map(|sql| {
                (
                    *sql,
                    migrating(&store.gate, MORE, || tx.execute_batch(sql)).is_ok(),
                )
            })
            .collect();
        let held: Vec<(&str, bool)> = refused
            .iter()
            .map(|sql| {
                (
                    *sql,
                    denied(migrating(&store.gate, MORE, || tx.execute_batch(sql))),
                )
            })
            .collect();
        drop(tx);
        assert_eq!(
            (ran, held),
            (
                allowed.iter().map(|sql| (*sql, true)).collect(),
                refused.iter().map(|sql| (*sql, true)).collect()
            )
        );
    }
}
