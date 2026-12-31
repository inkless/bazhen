//! The daemon's SQLite seam: the one database a home has, opened privately and migrated to the
//! schema the TypeScript daemon gave it, so a database that daemon wrote opens here. Blocking, as
//! `SQLite` is: an async caller runs it on a thread of its own.

mod agent_events;
#[cfg(test)]
mod agent_events_fixture;
mod agent_notes;
mod agent_snapshot;
mod agents;
mod approver;
mod attachments;
mod attention;
mod away;
#[cfg(test)]
mod commute;
mod copies;
mod cost_reads;
mod costs;
mod devices;
mod events;
#[cfg(test)]
mod events_fixture;
#[cfg(test)]
mod fixture;
mod gate;
mod hooks;
mod mail;
mod mail_events;
mod mailbox;
mod migrations;
mod needs;
mod notices;
pub mod nudge;
mod owners;
mod plugins;
mod private;
mod projections;
mod prompts;
mod readiness;
#[cfg(test)]
mod redaction;
mod shipped;
mod snapshot;
mod terminals;
#[cfg(test)]
mod testing;
mod theme;
mod updates;
mod views;
pub mod writer;

use std::cell::Cell;
use std::collections::BTreeSet;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use bazhen_protocol::ids::HostId;
use rusqlite::{Connection, OpenFlags, OptionalExtension, TransactionBehavior};
use serde::Serialize;
use serde::de::DeserializeOwned;

pub use agent_events::AgentChange;
pub use agent_notes::EarlierNote;
pub use agent_snapshot::{AgentView, AttentionView, Evidence, Listener, OpenAttention};
pub use agents::{
    AgentLaunch, InFolder, LabelRefused, LiveTerminal, PinError, Rename, RenameError, UsedFolder,
};
pub use approver::{Approver, Because, SwitchError};
pub use attention::{Asked, AttentionItem, AttentionKindSpec, Unanswered, mint as mint_attention};
pub use away::{
    AwayChange, AwaySent, ComputerLink, Computers, Connected, Named, NewAway, OtherComputer, Taken,
    Unnamed,
};
/// Every event type, with the payload keys a frame of it keeps.
pub use bazhen_protocol::events::{EVENT_KINDS, EventKind, HumanActor};
pub use copies::{
    CARRIED, Carry, Fit, NotCarried, NotPutBack, Opened, Since, carry, copy_to_go_back_to, fit,
    put_back, since, try_carry,
};
pub use cost_reads::AgentCosts;
pub use devices::{
    BROWSER_IDLE, Computer, DeviceRow, DismissError, Dismissal, NewDevice, PairError, Paired,
    RevokeError, Revoked, TOUCH_EVERY, Viewer, is_desktop,
};
pub use events::{
    Actor, AppendError, FrameError, Kinds, LayerActor, LayerEvent, NewEvent, OnceError, Page,
    Reads, Recorded, StoredEvent, TerminalChange, Writer, id_shaped,
};
pub use gate::{CoreReads, Gated, LaunchedWith, Owner};
pub use hooks::{AgentBinding, MAX_TRANSCRIPT_PATH};
pub use mail::IN_FLIGHT;
pub use mail_events::{AttentionChange, MailChange};
pub use mailbox::{
    Mail, Message, MessageState, NewMail, ObservedSend, ObservedText, Sender, Sent, TurnAfterMail,
};
pub use migrations::{MIGRATIONS, Migration, NUMBERED_MIGRATIONS};
pub use needs::{ReopenError, Reopening};
pub use plugins::{
    ConfirmedPlugin, PluginChange, PluginError, PluginFile, PluginPage, WholePlugin,
};
pub use prompts::Prompt;
pub use readiness::{REQUESTS, STARTS, Waiting};
pub use shipped::unlike_shipped;
pub use snapshot::{Fill, LayerReads, OpeningGiveUp, SnapshotError, SnapshotView};
pub use terminals::{AgentTerminal, RuntimeRow, ShellRow, start_unsettled, takes_exit};
pub use theme::{Drawn, Themed};
pub use updates::Updates;
pub use views::agent::AgentSources;
pub use views::{ViewError, ViewerClass, cut as row_text, cut_exact};

/// What `schema_version` holds once migrations are named: past every version a build that
/// numbered them supports, so such a build refuses the database rather than re-run its first.
pub const NAMED_MIGRATIONS_VERSION: i64 = 1000;

/// Each pragma the store sets on opening a database, as the TypeScript store set them, and why:
/// NORMAL loses only what an OS crash would, a shell's last command is zeroed in its page once
/// replaced, and the WAL is truncated after each checkpoint rather than keep old frames.
const PRAGMAS: [(&str, &str); 6] = [
    ("journal_mode", "WAL"),
    ("synchronous", "NORMAL"),
    ("foreign_keys", "ON"),
    ("busy_timeout", "5000"),
    ("secure_delete", "FAST"),
    ("journal_size_limit", "0"),
];

/// Why a database wasn't opened.
#[derive(Debug, thiserror::Error)]
pub enum OpenError {
    /// The database or a journal beside it is something this user mustn't take over.
    #[error("refusing to open {} as Bazhen's database: {reason}", path.display())]
    Unsafe { path: PathBuf, reason: String },
    /// The database has run migrations this build doesn't know, so a newer build wrote it.
    #[error("database has migrations this build doesn't know, from a newer one: {}", .0.join(", "))]
    SchemaTooNew(Vec<String>),
    /// Migrations would change the database, and it couldn't be copied first, so none ran.
    #[error("the database at {} can't be copied: {reason}", path.display())]
    NotCopied { path: PathBuf, reason: String },
    /// Another process ran migrations on the database between this open's reading which had run
    /// and its running the rest, so it ran none.
    #[error("another process upgraded the database meanwhile")]
    UpgradedMeanwhile,
    /// The database was copied to `copy`, then a migration, or what opening it does after them,
    /// failed. None of it stays: the database is as it was.
    #[error("the database can't be upgraded: {why}")]
    NotUpgraded { copy: PathBuf, why: Box<OpenError> },
    /// The database's host id isn't one, so whatever wrote it wasn't a Bazhen daemon.
    #[error("database's host id isn't one: {0:?}")]
    HostId(String),
    /// Two segments name the same migration or table, or a layer's migrations or what it owns
    /// reach past it, or a layer's migration left what no segment owns: each said in a line.
    #[error("the store's layers clash: {}", .0.join("; "))]
    Layers(Vec<String>),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Sqlite(#[from] rusqlite::Error),
}

/// An open database, migrated, with this installation's host id. Dropping it closes the database,
/// checkpointing its WAL.
#[derive(Debug)]
pub struct Store {
    db: Connection,
    gate: gate::Gate,
    layers: Vec<Segment>,
    host: Option<HostId>,
    missed: Vec<String>,
    copy: Option<PathBuf>,
    /// Every event a projection still points at; retention keeps them, as it keeps projections.
    referenced: String,
    kinds: Arc<Kinds>,
}

/// The layer a segment's migrations run as, by name and what it owns; none for the core's.
type RunsAs = Option<(&'static str, &'static [&'static str])>;

impl Store {
    /// The database at `path`, made private and migrated through every migration.
    ///
    /// # Errors
    ///
    /// [`OpenError`]: a file this user mustn't take over, a newer build's database, or `SQLite`'s.
    pub fn open(path: &Path) -> Result<Self, OpenError> {
        Self::open_with(path, MIGRATIONS)
    }

    /// The database at `path`, migrated through the core's migrations, then each layer's in turn.
    ///
    /// # Errors
    ///
    /// As [`Store::open`]; a newer build's database is one that has run a migration no segment
    /// names. Before it opens anything, it refuses layers that clash: [`OpenError::Layers`].
    pub fn open_layered(path: &Path, layers: &[Segment]) -> Result<Self, OpenError> {
        Self::open_segments(path, MIGRATIONS, layers)
    }

    /// The database at `path`, migrated through `migrations` only.
    ///
    /// # Errors
    ///
    /// As [`Store::open`].
    pub fn open_with(path: &Path, migrations: &[Migration]) -> Result<Self, OpenError> {
        Self::open_segments(path, migrations, &[])
    }

    /// The database at `path`, migrated through `core` as the core's migrations, then each of
    /// `layers` in turn, as `open_layered` does: for a test of a layer's migrations against the
    /// core's at each point. Only such a test calls it: the daemon opens with the core's own
    /// migrations, through `open_layered`.
    ///
    /// # Errors
    ///
    /// As [`Store::open_layered`].
    #[doc(hidden)]
    pub fn open_segments(
        path: &Path,
        core: &[Migration],
        layers: &[Segment],
    ) -> Result<Self, OpenError> {
        let clashes = owners::clashes(core, layers)?;
        if !clashes.is_empty() {
            return Err(OpenError::Layers(clashes));
        }
        private::keep_private(path, rustix::process::getuid().as_raw())?;
        let mut db = Connection::open(path)?;
        let gate = gate::install(&mut db)?;
        for (pragma, value) in PRAGMAS {
            db.pragma_update_and_check(None, pragma, value, |_| Ok(()))
                .optional()?;
        }
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS schema_version (version INTEGER NOT NULL) STRICT",
        )?;
        let mut store = Self {
            db,
            gate,
            layers: layers.to_vec(),
            host: None,
            missed: Vec::new(),
            copy: None,
            referenced: String::new(),
            kinds: Arc::new(Kinds::new(layers)),
        };
        copies::clear_partial(path);
        let done = ran(&store.db)?;
        let unknown = unknown(&done, core, layers);
        if !unknown.is_empty() {
            return Err(OpenError::SchemaTooNew(unknown));
        }
        let upgrades = !done.is_empty()
            && core
                .iter()
                .chain(layers.iter().flat_map(|layer| layer.migrations))
                .any(|m| !done.contains(m.name));
        if upgrades {
            let copy = copies::make(&store.db, path)?;
            store.ready(core, &done).map_err(|why| match why {
                OpenError::UpgradedMeanwhile => why,
                why => OpenError::NotUpgraded {
                    copy: copy.clone(),
                    why: Box::new(why),
                },
            })?;
            copies::keep_newest(&store.db, path, &copy);
            store.copy = Some(copy);
        } else {
            store.ready(core, &done)?;
        }
        Ok(store)
    }

    /// Runs the migrations not in `done`, and reads what the store keeps in memory, in one
    /// transaction: whatever fails or ends the process leaves the database as it was, for the
    /// build that ran on it before.
    fn ready(&mut self, core: &[Migration], done: &BTreeSet<String>) -> Result<(), OpenError> {
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        // Daemons with run folders of their own share no lock, so `done` may be out of date.
        if ran(&tx)? != *done {
            return Err(OpenError::UpgradedMeanwhile);
        }
        self.missed = migrate(&tx, &self.gate, (core, &self.layers), done)?;
        self.host = ensure_host(&tx)?;
        self.referenced = events::referenced_events(&tx)?;
        Ok(tx.commit()?)
    }

    /// Reads of the database on this connection.
    pub fn reads(&self) -> Reads<'_> {
        Reads(&self.db)
    }

    /// The event types its events may have, the core's and those of each layer it opened with:
    /// what a frame of one of its events is read against.
    #[must_use]
    pub fn kinds(&self) -> Arc<Kinds> {
        Arc::clone(&self.kinds)
    }

    /// Runs `write` in one transaction, committed only when it answers `Ok`.
    ///
    /// # Errors
    ///
    /// `write`'s, or `SQLite`'s beginning or committing.
    pub fn write<T, E: From<rusqlite::Error>>(
        &mut self,
        write: impl FnOnce(&Writer<'_>) -> Result<T, E>,
    ) -> Result<T, E> {
        let (out, scrub) = {
            let writer = Writer {
                tx: self
                    .db
                    .transaction_with_behavior(TransactionBehavior::Immediate)?,
                host: self.host.as_ref().map(HostId::as_str),
                scrub: Cell::new(false),
                gate: &self.gate,
                kinds: &self.kinds,
            };
            let out = write(&writer)?;
            let scrub = writer.scrub.get();
            writer.tx.commit()?;
            (out, scrub)
        };
        if scrub {
            self.scrub_journal();
        }
        Ok(out)
    }

    /// Writes the WAL into the database and truncates it, so a shell's cleared line, zeroed in the
    /// database's page by `secure_delete`, keeps no earlier copy in the journal. A reader holding
    /// the WAL open leaves it for the next checkpoint, which `journal_size_limit` truncates as
    /// well.
    fn scrub_journal(&self) {
        let truncated = self
            .db
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", (), |row| {
                row.get::<_, i64>(0)
            });
        if let Err(err) = truncated {
            // The line is cleared and committed either way; only its earlier copy waits for the
            // next checkpoint.
            tracing::warn!(
                "the WAL could not be truncated after a shell's line was cleared: {err}"
            );
        }
    }

    /// Runs `write` as [`Store::write`] does, its commit flushed to disk before this answers, so
    /// no crash of the machine loses it.
    ///
    /// # Errors
    ///
    /// As [`Store::write`], or `SQLite`'s setting how commits are flushed.
    pub fn write_durable<T, E: From<rusqlite::Error>>(
        &mut self,
        write: impl FnOnce(&Writer<'_>) -> Result<T, E>,
    ) -> Result<T, E> {
        self.db.pragma_update(None, "synchronous", "FULL")?;
        let out = self.write(write);
        let restored = self.db.pragma_update(None, "synchronous", "NORMAL");
        let out = out?;
        restored?;
        Ok(out)
    }

    /// Runs a mutation once per idempotency key: a repeat of the same `request` gets the first
    /// answer, and the same key for another request is refused. `request` is the request's JSON
    /// text, as the TypeScript daemon wrote it, so a key it recorded replays here. The answer is
    /// recorded in the transaction that makes the mutation.
    ///
    /// # Errors
    ///
    /// `mutate`'s, or [`OnceError`] as `E`.
    pub fn once<R, E>(
        &mut self,
        key: &str,
        request: &str,
        mutate: impl FnOnce(&Writer<'_>) -> Result<R, E>,
    ) -> Result<R, E>
    where
        R: Serialize + DeserializeOwned,
        E: From<OnceError> + From<rusqlite::Error>,
    {
        self.write(|writer| {
            if let Some(prior) = events::replay(writer.connection(), key, request)? {
                return Ok(prior);
            }
            let response = mutate(writer)?;
            events::answered(writer.connection(), key, request, &response)?;
            Ok(response)
        })
    }

    /// Retires up to `limit` events recorded before `cutoff`, and answers whether more may wait.
    ///
    /// # Errors
    ///
    /// `SQLite`'s; nothing is retired then.
    pub fn prune_batch(
        &mut self,
        cutoff: jiff::Timestamp,
        limit: std::num::NonZeroU32,
    ) -> rusqlite::Result<bool> {
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let more = events::prune_batch(&tx, &self.referenced, &iso(cutoff), limit)?;
        tx.commit()?;
        Ok(more)
    }

    /// This installation's host id, minted on first open; none while the schema has no host.
    pub fn host_id(&self) -> Option<&HostId> {
        self.host.as_ref()
    }

    /// The migrations this open ran after later ones the database had already run, which the
    /// daemon says it did.
    pub fn missed(&self) -> &[String] {
        &self.missed
    }

    /// The copy this open made before it upgraded the database; none if it upgraded nothing.
    pub fn copy(&self) -> Option<&Path> {
        self.copy.as_deref()
    }

    /// The names of the migrations the database has run.
    ///
    /// # Errors
    ///
    /// `SQLite`'s.
    pub fn applied_migrations(&self) -> Result<BTreeSet<String>, rusqlite::Error> {
        applied(&self.db)
    }

    /// What the layer named `layer` owns, if the store opened with it.
    pub fn owner(&self, layer: &str) -> Option<Owner> {
        self.owners()
            .find(|(name, _)| *name == layer)
            .map(|(_, owner)| owner)
    }

    /// Each layer the store opened with, by name, with what it owns.
    pub fn owners(&self) -> impl Iterator<Item = (&'static str, Owner)> + '_ {
        self.layers.iter().map(|s| {
            (
                s.name,
                Owner::new((s.owns, s.adopts), s.events, s.attention),
            )
        })
    }
}

/// Runs each migration of `core`, then of each of `layers`, that isn't in `done`. Those it ran
/// after later ones the database had already run.
fn migrate(
    tx: &Connection,
    gate: &gate::Gate,
    (core, layers): (&[Migration], &[Segment]),
    done: &BTreeSet<String>,
) -> Result<Vec<String>, OpenError> {
    name_numbered_migrations(tx)?;
    // The core's, its schema ungated, then each layer's, gated to what the layer owns.
    let segments: Vec<(&[Migration], RunsAs)> = std::iter::once((core, None))
        .chain(
            layers
                .iter()
                .map(|s| (s.migrations, Some((s.name, s.owns)))),
        )
        .collect();
    let pending = segments.iter().flat_map(|(migrations, owns)| {
        migrations
            .iter()
            .filter(|m| !done.contains(m.name))
            .map(move |m| (m, *owns))
    });
    for (m, owns) in pending {
        match owns {
            Some((layer, owns)) => {
                let before = owners::schema(tx)?;
                gate::migrating(gate, owns, || tx.execute_batch(m.sql))?;
                let left = owners::left_behind(tx, layer, m.name, &before, layers)?;
                if !left.is_empty() {
                    return Err(OpenError::Layers(left));
                }
            }
            None => tx.execute_batch(m.sql)?,
        }
        if let Some(run) = m.run {
            run(tx)?;
        }
        tx.execute(
            "INSERT INTO migrations (name, applied_at) VALUES (?, ?)",
            (m.name, now()),
        )?;
    }
    Ok(segments
        .iter()
        .flat_map(|(migrations, _)| hole_fills(migrations, done))
        .collect())
}

fn ensure_host(db: &Connection) -> Result<Option<HostId>, OpenError> {
    if !has_table(db, "host")? {
        return Ok(None);
    }
    if let Some(id) = host_of(db)? {
        return HostId::parse(&id).map(Some).ok_or(OpenError::HostId(id));
    }
    let id = HostId::mint(now_ms(), urandom()?);
    db.execute(
        "INSERT INTO host (id, created_at) VALUES (?, ?)",
        (id.as_str(), now()),
    )?;
    Ok(Some(id))
}

/// A connection that only reads a database the daemon's [`Store`] opened, for reads that mustn't
/// wait behind its writes.
#[derive(Debug)]
pub struct Reader {
    db: Connection,
    gate: gate::Gate,
}

impl Reader {
    /// A read-only connection to the database at `path`.
    ///
    /// # Errors
    ///
    /// `SQLite`'s.
    pub fn open(path: &Path) -> rusqlite::Result<Self> {
        let mut db = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        db.busy_timeout(std::time::Duration::from_secs(5))?;
        let gate = gate::install(&mut db)?;
        Ok(Self { db, gate })
    }

    pub fn reads(&self) -> Reads<'_> {
        Reads(&self.db)
    }

    /// Runs `job`, reads from outside the core of what `owner` owns alone, in one snapshot: every
    /// statement it runs reads the database as the first did, whatever the writer commits
    /// meanwhile. The snapshot is a read transaction the store opens and rolls back, which the
    /// gate keeps `job` from ending or nesting. It holds the write-ahead log's frames from that
    /// first read for as long as `job` runs, so a job does its reads and returns: it waits on
    /// nothing else.
    ///
    /// # Errors
    ///
    /// `SQLite`'s, opening the transaction; what `job` answers is its own.
    pub fn gated<T>(&self, owner: Owner, job: impl FnOnce(&Gated<'_>) -> T) -> rusqlite::Result<T> {
        let snapshot = self.db.unchecked_transaction()?;
        let read = job(&Gated::new(&snapshot, &self.gate, owner));
        snapshot.rollback()?;
        Ok(read)
    }
}

fn applied(db: &Connection) -> Result<BTreeSet<String>, rusqlite::Error> {
    db.prepare("SELECT name FROM migrations")?
        .query_map((), |row| row.get(0))?
        .collect()
}

fn has_table(db: &Connection, name: &str) -> Result<bool, rusqlite::Error> {
    db.query_row(
        "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1)",
        [name],
        |row| row.get(0),
    )
}

/// The host id a database holds, as it is written there; none before one is minted.
fn host_of(db: &Connection) -> Result<Option<String>, rusqlite::Error> {
    if !has_table(db, "host")? {
        return Ok(None);
    }
    db.query_row("SELECT id FROM host LIMIT 1", (), |row| row.get(0))
        .optional()
}

/// The migrations a database has run, by name, whichever runner ran them: read without writing.
fn ran(db: &Connection) -> Result<BTreeSet<String>, OpenError> {
    let mut ran = if has_table(db, "migrations")? {
        applied(db)?
    } else {
        BTreeSet::new()
    };
    ran.extend(numbered(db)?.iter().map(|&name| name.to_owned()));
    Ok(ran)
}

/// The migrations in `ran` that neither `core` nor any of `layers` names.
fn unknown(ran: &BTreeSet<String>, core: &[Migration], layers: &[Segment]) -> Vec<String> {
    let known: BTreeSet<&str> = core
        .iter()
        .chain(layers.iter().flat_map(|layer| layer.migrations))
        .map(|m| m.name)
        .collect();
    ran.iter()
        .filter(|name| !known.contains(name.as_str()))
        .cloned()
        .collect()
}

/// The migrations a database the numbering runner left at version n has run: the first n. None
/// once they are named.
fn numbered(db: &Connection) -> Result<&'static [&'static str], OpenError> {
    if !has_table(db, "schema_version")? {
        return Ok(&[]);
    }
    let version: i64 = db.query_row(
        "SELECT coalesce(max(version), 0) FROM schema_version",
        (),
        |row| row.get(0),
    )?;
    if version == NAMED_MIGRATIONS_VERSION {
        return Ok(&[]);
    }
    usize::try_from(version)
        .ok()
        .and_then(|v| NUMBERED_MIGRATIONS.get(..v))
        .ok_or_else(|| OpenError::SchemaTooNew(vec![format!("version {version}")]))
}

/// Records, by name, the migrations the numbering runner ran, then marks `schema_version` so that
/// runner refuses the database.
fn name_numbered_migrations(db: &Connection) -> Result<(), OpenError> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS migrations (name TEXT PRIMARY KEY, applied_at TEXT NOT NULL) STRICT",
    )?;
    let numbered = numbered(db)?;
    let at = now();
    for name in numbered {
        db.execute(
            "INSERT OR IGNORE INTO migrations (name, applied_at) VALUES (?, ?)",
            (name, &at),
        )?;
    }
    db.execute("DELETE FROM schema_version", ())?;
    db.execute(
        "INSERT INTO schema_version (version) VALUES (?)",
        [NAMED_MIGRATIONS_VERSION],
    )?;
    Ok(())
}

/// A layer's part of the store: the tables, views and triggers it owns, and the migrations that
/// make them, run in their order after the core's. The database records every segment's in one
/// ledger; a hole is found within a segment, so a migration a segment adds isn't one the database
/// missed for another's having run.
#[derive(Debug, Clone, Copy)]
pub struct Segment {
    pub name: &'static str,
    /// What its SQL may touch, every table, view, trigger and index it makes named: names no core
    /// migration makes, but those it adopts, and no other layer owns.
    pub owns: &'static [&'static str],
    /// The core's tables it takes over, each one it owns: a core migration made it, no core table
    /// acts on a change to its rows, and none proves or answers a caller.
    pub adopts: &'static [&'static str],
    /// SQL alone, never `run`: a layer's migration changes only what the layer owns.
    pub migrations: &'static [Migration],
    /// The event types it appends, each named as no core type and no other layer's is. A frame of
    /// one keeps only the payload keys it streams.
    pub events: &'static [EventKind],
    /// The kinds of item for the human it raises, each named as no core kind and no other layer's
    /// is, labelled, and offering only reply and dismiss.
    pub attention: &'static [AttentionKindSpec],
}

/// The migrations a database hasn't run that come before one it has: run now, they follow
/// migrations a fresh database runs after them, which is safe only because parallel migrations
/// commute.
fn hole_fills(migrations: &[Migration], done: &BTreeSet<String>) -> Vec<String> {
    let last = migrations.iter().rposition(|m| done.contains(m.name));
    migrations
        .get(..last.unwrap_or(0))
        .unwrap_or_default()
        .iter()
        .filter(|m| !done.contains(m.name))
        .map(|m| m.name.to_owned())
        .collect()
}

/// 16 random bytes from the kernel.
fn urandom() -> std::io::Result<[u8; 16]> {
    let mut random = [0u8; 16];
    std::fs::File::open("/dev/urandom")?.read_exact(&mut random)?;
    Ok(random)
}

/// Now, as `new Date().toISOString()` writes it.
pub(crate) fn now() -> String {
    iso(jiff::Timestamp::now())
}

/// `at` as `Date.prototype.toISOString` writes it, which is how every stored time is written, so
/// two compare as text as they do as times.
fn iso(at: jiff::Timestamp) -> String {
    format!("{at:.3}")
}

/// The time `ms` milliseconds after 1970, written so; empty for one no calendar has.
pub fn iso_ms(ms: i64) -> String {
    jiff::Timestamp::from_millisecond(ms).map_or_else(|_| String::new(), iso)
}

fn now_ms() -> u64 {
    u64::try_from(jiff::Timestamp::now().as_millisecond()).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn migration(name: &'static str, sql: &'static str) -> Migration {
        Migration {
            name,
            sql,
            run: None,
        }
    }

    const CORE_A: Migration = migration(
        "2026-01-01-core-a",
        "CREATE TABLE core_a (id INTEGER) STRICT; INSERT INTO core_a (id) VALUES (1);",
    );
    const CORE_B: Migration = migration(
        "2026-01-02-core-b",
        "CREATE TABLE core_b (id INTEGER) STRICT;",
    );
    const LAYER_W: Migration = migration(
        "2026-01-01-layer-w",
        "CREATE TABLE layer_w (id INTEGER) STRICT;",
    );
    const LAYER_X: Migration = migration(
        "2026-01-03-layer-x",
        "CREATE TABLE layer_x AS SELECT id FROM core_a;",
    );

    const fn layer(migrations: &'static [Migration]) -> [Segment; 1] {
        [Segment {
            name: "a layer",
            owns: &["layer_w", "layer_x", "notes"],
            adopts: &[],
            migrations,
            events: &[],
            attention: &[],
        }]
    }

    #[test]
    fn runs_a_layer_s_migrations_after_the_core_s_and_finds_holes_within_each_segment_alone() {
        let dir = testing::TempDir::new("segments");
        let path = dir.db("a.db");
        let first = Store::open_segments(&path, &[CORE_A], &layer(&[LAYER_X])).unwrap();
        let filled: i64 = first
            .db
            .query_row("SELECT count(*) FROM layer_x", (), |r| r.get(0))
            .unwrap();
        drop(first);
        let core_added =
            Store::open_segments(&path, &[CORE_A, CORE_B], &layer(&[LAYER_X])).unwrap();
        let core_missed = core_added.missed().to_vec();
        drop(core_added);
        let layer_hole =
            Store::open_segments(&path, &[CORE_A, CORE_B], &layer(&[LAYER_W, LAYER_X])).unwrap();
        assert_eq!(
            (filled, core_missed, layer_hole.missed().to_vec()),
            (1, Vec::<String>::new(), vec![LAYER_W.name.to_owned()])
        );
    }

    #[test]
    fn refuses_a_database_that_ran_a_migration_of_a_layer_this_build_lacks() {
        let dir = testing::TempDir::new("segments-unknown");
        let path = dir.db("a.db");
        drop(Store::open_segments(&path, &[CORE_A], &layer(&[LAYER_X])).unwrap());
        let without = Store::open_segments(&path, &[CORE_A], &layer(&[]));
        assert!(
            matches!(&without, Err(OpenError::SchemaTooNew(names)) if *names == [LAYER_X.name]),
            "{without:?}"
        );
    }

    #[test]
    fn runs_a_core_migration_added_after_a_layer_s_ran_without_calling_it_missed() {
        const NOTES: Migration = migration(
            "2026-12-13-a-layers-notes",
            "CREATE TABLE notes (id INTEGER) STRICT;",
        );
        let dir = testing::TempDir::new("segments-upgrade");
        let path = dir.db("a.db");
        let (last, earlier) = MIGRATIONS.split_last().unwrap();
        drop(Store::open_segments(&path, earlier, &layer(&[NOTES])).unwrap());
        let upgraded = Store::open_layered(&path, &layer(&[NOTES])).unwrap();
        let applied = upgraded.applied_migrations().unwrap();
        assert_eq!(
            (
                upgraded.missed().to_vec(),
                applied.contains(last.name),
                applied.contains(NOTES.name)
            ),
            (Vec::<String>::new(), true, true)
        );
    }

    #[test]
    fn refuses_layers_that_clash_before_it_opens_the_database() {
        let dir = testing::TempDir::new("segments-clash");
        let path = dir.db("a.db");
        let twice = [layer(&[LAYER_W])[0], layer(&[LAYER_X])[0]];
        let opened = Store::open_segments(&path, &[CORE_A], &twice);
        assert!(
            matches!(&opened, Err(OpenError::Layers(lines)) if lines.len() == 4),
            "{opened:?}"
        );
        assert!(!path.exists());
    }

    /// How many tables, indexes and views an upgrade left in the database at `path`.
    fn objects(path: &Path) -> i64 {
        Connection::open(path)
            .unwrap()
            .query_row(
                "SELECT count(*) FROM sqlite_master WHERE name <> 'schema_version'",
                (),
                |r| r.get(0),
            )
            .unwrap()
    }

    #[test]
    fn refuses_a_layer_s_migration_reaching_past_what_it_owns_and_keeps_none_of_the_upgrade() {
        const REACHING: Migration = migration(
            "2026-01-03-layer-reaching",
            "CREATE TABLE layer_x (id INTEGER) STRICT; DROP TABLE core_a;",
        );
        let dir = testing::TempDir::new("segments-reaching");
        let path = dir.db("a.db");
        let opened = Store::open_segments(&path, &[CORE_A], &layer(&[REACHING]));
        let denied = matches!(
            &opened,
            Err(OpenError::Sqlite(e))
                if e.sqlite_error_code() == Some(rusqlite::ErrorCode::AuthorizationForStatementDenied)
        );
        drop(opened);
        assert_eq!((denied, objects(&path)), (true, 0));
    }

    #[test]
    fn refuses_a_layer_s_migration_leaving_a_name_no_one_owns_or_a_key_acting_across_owners() {
        const KEYED: Migration = migration(
            "2026-01-03-layer-keyed",
            "CREATE TABLE layer_w (id INTEGER PRIMARY KEY) STRICT;
             CREATE TABLE layer_x (
                 w INTEGER REFERENCES layer_w(id) ON DELETE CASCADE,
                 a INTEGER REFERENCES core_a(id)
             ) STRICT;",
        );
        const RENAMED: Migration = migration(
            "2026-01-04-layer-renamed",
            "CREATE TABLE notes (id INTEGER) STRICT; ALTER TABLE notes RENAME TO stray;",
        );
        const CASCADING: Migration = migration(
            "2026-01-04-layer-cascading",
            "CREATE TABLE notes (a INTEGER REFERENCES core_a(id) ON UPDATE SET NULL) STRICT;",
        );
        let dir = testing::TempDir::new("segments-left");
        let opened = |name: &str, migrations: &'static [Migration]| {
            let path = dir.db(name);
            let opened = Store::open_segments(&path, &[CORE_A], &layer(migrations))
                .map(drop)
                .map_err(|e| e.to_string());
            (opened, objects(&path))
        };
        assert_eq!(
            [
                opened("r.db", &[KEYED, RENAMED]),
                opened("c.db", &[KEYED, CASCADING])
            ],
            [
                (
                    Err(
                        "the store's layers clash: migration 2026-01-04-layer-renamed makes \
                         table stray, which a layer doesn't own"
                            .to_owned()
                    ),
                    0
                ),
                (
                    Err(
                        "the store's layers clash: migration 2026-01-04-layer-cascading leaves \
                         notes keyed to core_a, which another owns, doing SET NULL on update"
                            .to_owned()
                    ),
                    0
                ),
            ]
        );
    }

    #[test]
    fn refuses_a_layer_s_migration_renaming_its_table_to_a_name_another_layer_or_the_core_owns() {
        const TO_PINS: Migration = migration(
            "2026-01-05-layer-to-pins",
            "CREATE TABLE notes (id INTEGER) STRICT; ALTER TABLE notes RENAME TO pins;",
        );
        const TO_CORE: Migration = migration(
            "2026-01-05-layer-to-core",
            "CREATE TABLE notes (id INTEGER) STRICT; ALTER TABLE notes RENAME TO core_b;",
        );
        let dir = testing::TempDir::new("segments-renamed");
        let opened = |name: &str, migrations: &'static [Migration]| {
            let path = dir.db(name);
            let layers = [
                layer(migrations)[0],
                Segment {
                    name: "pins",
                    owns: &["pins"],
                    adopts: &[],
                    migrations: &[],
                    events: &[],
                    attention: &[],
                },
            ];
            let opened = Store::open_segments(&path, &[CORE_A], &layers)
                .map(drop)
                .map_err(|e| e.to_string());
            (opened, objects(&path))
        };
        assert_eq!(
            [opened("p.db", &[TO_PINS]), opened("c.db", &[TO_CORE])],
            [
                (
                    Err(
                        "the store's layers clash: migration 2026-01-05-layer-to-pins makes table \
                         pins, which a layer doesn't own"
                            .to_owned()
                    ),
                    0
                ),
                (
                    Err(
                        "the store's layers clash: migration 2026-01-05-layer-to-core makes table \
                         core_b, which a layer doesn't own"
                            .to_owned()
                    ),
                    0
                ),
            ]
        );
    }

    #[test]
    fn runs_a_layer_s_migration_renaming_its_own_table_and_rewriting_its_own_view() {
        const NOTES: Migration = migration(
            "2026-01-03-layer-notes",
            "CREATE TABLE notes (id INTEGER PRIMARY KEY) STRICT;
             CREATE VIEW layer_w AS SELECT id FROM notes;",
        );
        const RENAMED: Migration = migration(
            "2026-01-04-layer-renamed",
            "ALTER TABLE notes RENAME TO layer_x;",
        );
        let dir = testing::TempDir::new("segments-own-renamed");
        let path = dir.db("a.db");
        let opened = Store::open_segments(&path, &[CORE_A], &layer(&[NOTES, RENAMED]));
        assert!(opened.is_ok(), "{opened:?}");
        drop(opened);
        let view: String = Connection::open(&path)
            .unwrap()
            .query_row(
                "SELECT sql FROM sqlite_master WHERE name = 'layer_w'",
                (),
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(view, "CREATE VIEW layer_w AS SELECT id FROM \"layer_x\"");
    }

    #[test]
    fn flushes_a_durable_write_as_it_commits_and_only_that_write() {
        let dir = testing::TempDir::new("durable");
        let mut store = Store::open(&dir.db("a.db")).unwrap();
        let synchronous = |db: &Connection| -> i64 {
            db.pragma_query_value(None, "synchronous", |row| row.get(0))
                .unwrap()
        };
        let during = store
            .write_durable(|w| -> rusqlite::Result<i64> { Ok(synchronous(w.connection())) })
            .unwrap();
        let failed: rusqlite::Result<()> =
            store.write_durable(|_| Err(rusqlite::Error::InvalidQuery));
        assert!(failed.is_err());
        // FULL is 2, NORMAL 1.
        assert_eq!((during, synchronous(&store.db)), (2, 1));
    }

    #[test]
    fn now_is_written_as_javascripts_iso_string() {
        let at = now();
        assert_eq!(at.len(), "2026-11-18T01:02:03.456Z".len(), "{at}");
        assert!(at.ends_with('Z') && at.get(19..20) == Some("."), "{at}");
    }
}
