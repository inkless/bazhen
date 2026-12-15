//! The event log: every change is an event appended with its projection in one transaction, read
//! back in id order from a cursor, and retired once old unless a projection still points at it.

use std::cell::Cell;
use std::num::NonZeroU32;

use bazhen_protocol::events::{
    AttachmentEnded, AttachmentStarted, DevicePaired, DeviceRevoked, EnvironmentHarnessVersion,
    EnvironmentRegistered, EventKind, LeaseGranted, NoticeClosed, NoticeOpened, ResetReason,
    TaskCreated, TerminalClosed, TerminalCwdChanged, TerminalFailed, TerminalForegroundChanged,
    TerminalIncarnation, TerminalNeedsRestart, TerminalNoted, TerminalOpened, TerminalRenamed,
    event_kind,
};
use bazhen_protocol::ids::{
    AgentId, AssignmentId, AttachmentId, AttentionId, DeviceId, EnvironmentId, MessageId, NoticeId,
    ObservedId, TaskId, TerminalId, is_id,
};
use bazhen_protocol::record::Record;
use rusqlite::{Connection, OptionalExtension, Transaction};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::value::RawValue;

use bazhen_protocol::mail_events::MessageObserved;

use crate::agent_events::AgentChange;
use crate::mail_events::{AttentionChange, MailChange};
use crate::projections;
use crate::task_events::{AssignmentChange, TaskChange};

/// An event this build records, with the entity it is about and who it came from: an agent's id,
/// or a word naming the human or the system. A device's events and a notice's closing come from
/// the human, `user`, and a notice opens from the `system`, as the TypeScript daemon recorded them.
#[derive(Debug, Clone, PartialEq)]
pub enum NewEvent {
    TaskCreated {
        task: TaskId,
        actor: String,
        payload: TaskCreated,
    },
    DevicePaired {
        device: DeviceId,
        payload: DevicePaired,
    },
    DeviceRevoked {
        device: DeviceId,
    },
    NoticeOpened {
        notice: NoticeId,
        payload: NoticeOpened,
    },
    NoticeClosed {
        notice: NoticeId,
        payload: NoticeClosed,
    },
    /// An environment terminals run in, which the `system` registers.
    EnvironmentRegistered {
        environment: EnvironmentId,
        payload: EnvironmentRegistered,
    },
    /// A harness's own server answered in an environment on a version other than the last one
    /// recorded there, which the `system` records.
    HarnessVersion {
        environment: EnvironmentId,
        payload: EnvironmentHarnessVersion,
    },
    /// A change to a terminal, from the human or from the `system`.
    Terminal {
        terminal: TerminalId,
        actor: Actor,
        change: TerminalChange,
    },
    /// A view of a terminal began, which the `system` records for audit, with no terminal bytes.
    AttachmentStarted {
        attachment: AttachmentId,
        payload: AttachmentStarted,
    },
    /// A view ended, and the lease with it if it held it.
    AttachmentEnded {
        attachment: AttachmentId,
        payload: AttachmentEnded,
    },
    /// A terminal's lease went to an attachment.
    LeaseGranted {
        terminal: TerminalId,
        payload: LeaseGranted,
    },
    /// A change to an agent, from the human, an agent, or the `system`.
    Agent {
        agent: AgentId,
        actor: String,
        change: AgentChange,
    },
    /// A change to a message in an agent's mailbox.
    Mail {
        message: MessageId,
        actor: String,
        change: MailChange,
    },
    /// A message one agent sent another through its harness's own channel.
    MessageObserved {
        observed: ObservedId,
        actor: String,
        payload: MessageObserved,
    },
    /// A change to an item for the human.
    Attention {
        attention: AttentionId,
        actor: String,
        change: AttentionChange,
    },
    /// A change to a task after its creation.
    Task {
        task: TaskId,
        actor: String,
        change: TaskChange,
    },
    /// A change to an assignment.
    Assignment {
        assignment: AssignmentId,
        actor: String,
        change: AssignmentChange,
    },
}

/// Who a layer's write came from: the human, the daemon's own work, or an agent by its id, as
/// the core's events about tasks name an agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LayerActor {
    User,
    System,
    Agent(AgentId),
}

impl LayerActor {
    #[must_use]
    pub fn as_str(&self) -> &str {
        match self {
            Self::User => "user",
            Self::System => "system",
            Self::Agent(agent) => agent.as_str(),
        }
    }
}

/// Who a terminal's change came from: the human's command, or the daemon's own finding.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Actor {
    User,
    System,
}

impl Actor {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::User => "user",
            Self::System => "system",
        }
    }
}

/// What a `terminal.*` event records, with its payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TerminalChange {
    Opened(TerminalOpened),
    Running(TerminalIncarnation),
    Failed(TerminalFailed),
    ProcessAdopted(TerminalIncarnation),
    Lost,
    Closing,
    Closed(TerminalClosed),
    Renamed(TerminalRenamed),
    ForegroundChanged(TerminalForegroundChanged),
    CwdChanged(TerminalCwdChanged),
    NeedsRestart(TerminalNeedsRestart),
    RestartCleared,
    /// A linked shell made standalone: it no longer closes with its agent.
    Unlinked,
}

impl TerminalChange {
    pub(crate) fn name(&self) -> &'static str {
        match self {
            Self::Opened(_) => "terminal.opened",
            Self::Running(_) => "terminal.running",
            Self::Failed(_) => "terminal.failed",
            Self::ProcessAdopted(_) => "terminal.process_adopted",
            Self::Lost => "terminal.lost",
            Self::Closing => "terminal.closing",
            Self::Closed(_) => "terminal.closed",
            Self::Renamed(_) => "terminal.renamed",
            Self::ForegroundChanged(_) => "terminal.foreground_changed",
            Self::CwdChanged(_) => "terminal.cwd_changed",
            Self::NeedsRestart(_) => "terminal.needs_restart",
            Self::RestartCleared => "terminal.restart_cleared",
            Self::Unlinked => "terminal.unlinked",
        }
    }

    fn payload(&self) -> serde_json::Result<String> {
        match self {
            Self::Opened(payload) => serde_json::to_string(payload),
            Self::Running(payload) | Self::ProcessAdopted(payload) => {
                serde_json::to_string(payload)
            }
            Self::Failed(payload) => serde_json::to_string(payload),
            Self::Closed(payload) => serde_json::to_string(payload),
            Self::Renamed(payload) => serde_json::to_string(payload),
            Self::ForegroundChanged(payload) => serde_json::to_string(payload),
            Self::CwdChanged(payload) => serde_json::to_string(payload),
            Self::NeedsRestart(payload) => serde_json::to_string(payload),
            Self::Lost | Self::Closing | Self::RestartCleared | Self::Unlinked => {
                serde_json::to_string(&TerminalNoted {})
            }
        }
    }
}

impl NewEvent {
    pub(crate) fn name(&self) -> &'static str {
        match self {
            Self::TaskCreated { .. } => "task.created",
            Self::DevicePaired { .. } => "device.paired",
            Self::DeviceRevoked { .. } => "device.revoked",
            Self::NoticeOpened { .. } => "notice.opened",
            Self::NoticeClosed { .. } => "notice.closed",
            Self::EnvironmentRegistered { .. } => "environment.registered",
            Self::HarnessVersion { .. } => "environment.harness_version",
            Self::Terminal { change, .. } => change.name(),
            Self::AttachmentStarted { .. } => "attachment.started",
            Self::AttachmentEnded { .. } => "attachment.ended",
            Self::LeaseGranted { .. } => "lease.granted",
            Self::Agent { change, .. } => change.name(),
            Self::Mail { change, .. } => change.name(),
            Self::MessageObserved { .. } => "message.observed",
            Self::Attention { change, .. } => change.name(),
            Self::Task { change, .. } => change.name(),
            Self::Assignment { change, .. } => change.name(),
        }
    }

    fn entity_id(&self) -> &str {
        match self {
            Self::TaskCreated { task, .. } | Self::Task { task, .. } => task.as_str(),
            Self::DevicePaired { device, .. } | Self::DeviceRevoked { device } => device.as_str(),
            Self::NoticeOpened { notice, .. } | Self::NoticeClosed { notice, .. } => {
                notice.as_str()
            }
            Self::EnvironmentRegistered { environment, .. }
            | Self::HarnessVersion { environment, .. } => environment.as_str(),
            Self::Terminal { terminal, .. } | Self::LeaseGranted { terminal, .. } => {
                terminal.as_str()
            }
            Self::AttachmentStarted { attachment, .. }
            | Self::AttachmentEnded { attachment, .. } => attachment.as_str(),
            Self::Agent { agent, .. } => agent.as_str(),
            Self::Mail { message, .. } => message.as_str(),
            Self::MessageObserved { observed, .. } => observed.as_str(),
            Self::Attention { attention, .. } => attention.as_str(),
            Self::Assignment { assignment, .. } => assignment.as_str(),
        }
    }

    fn actor(&self) -> &str {
        match self {
            Self::TaskCreated { actor, .. }
            | Self::Agent { actor, .. }
            | Self::Mail { actor, .. }
            | Self::MessageObserved { actor, .. }
            | Self::Attention { actor, .. }
            | Self::Task { actor, .. }
            | Self::Assignment { actor, .. } => actor,
            Self::DevicePaired { .. } | Self::DeviceRevoked { .. } | Self::NoticeClosed { .. } => {
                "user"
            }
            Self::NoticeOpened { .. }
            | Self::EnvironmentRegistered { .. }
            | Self::HarnessVersion { .. }
            | Self::AttachmentStarted { .. }
            | Self::AttachmentEnded { .. }
            | Self::LeaseGranted { .. } => "system",
            Self::Terminal { actor, .. } => actor.as_str(),
        }
    }

    fn payload(&self) -> serde_json::Result<String> {
        match self {
            Self::TaskCreated { payload, .. } => serde_json::to_string(payload),
            Self::DevicePaired { payload, .. } => serde_json::to_string(payload),
            Self::DeviceRevoked { .. } => serde_json::to_string(&DeviceRevoked {}),
            Self::NoticeOpened { payload, .. } => serde_json::to_string(payload),
            Self::NoticeClosed { payload, .. } => serde_json::to_string(payload),
            Self::EnvironmentRegistered { payload, .. } => serde_json::to_string(payload),
            Self::HarnessVersion { payload, .. } => serde_json::to_string(payload),
            Self::Terminal { change, .. } => change.payload(),
            Self::AttachmentStarted { payload, .. } => serde_json::to_string(payload),
            Self::AttachmentEnded { payload, .. } => serde_json::to_string(payload),
            Self::LeaseGranted { payload, .. } => serde_json::to_string(payload),
            Self::Agent { change, .. } => change.payload(),
            Self::Mail { change, .. } => change.payload(),
            Self::MessageObserved { payload, .. } => serde_json::to_string(payload),
            Self::Attention { change, .. } => change.payload(),
            Self::Task { change, .. } => change.payload(),
            Self::Assignment { change, .. } => change.payload(),
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum AppendError {
    /// The schema has no host yet, so no event can be stamped with one.
    #[error("the database has no host to stamp events with")]
    NoHost,
    /// The projection refused the event, and nothing of it was recorded.
    #[error("{event} refused: {reason}")]
    Refused { event: &'static str, reason: String },
    /// No random bytes could be read to mint a new entity's id.
    #[error("no id can be minted: {0}")]
    NoId(#[source] std::io::Error),
    #[error(transparent)]
    Json(#[from] bazhen_json::Unquoted),
    #[error(transparent)]
    Sqlite(#[from] rusqlite::Error),
}

impl From<serde_json::Error> for AppendError {
    fn from(err: serde_json::Error) -> Self {
        Self::Json(err.into())
    }
}

/// A write transaction: what it appends commits or rolls back with what else it wrote.
#[derive(Debug)]
pub struct Writer<'a> {
    pub(crate) tx: Transaction<'a>,
    pub(crate) host: Option<&'a str>,
    /// Whether a shell's kept line was cleared, so the journal's earlier copy of it is scrubbed
    /// once this commits.
    pub(crate) scrub: Cell<bool>,
    pub(crate) gate: &'a crate::gate::Gate,
    /// The event types and kinds of item the store opened with.
    pub(crate) kinds: &'a Kinds,
}

impl Writer<'_> {
    /// Appends `event` and applies it to the read models, answering its id, then opens or closes
    /// the items for the human it causes, in the same transaction.
    ///
    /// # Errors
    ///
    /// [`AppendError`]. The event's row may already be written: returned out of
    /// [`Store::write`](crate::Store::write), the error rolls the whole transaction back, so a
    /// caller that swallows it instead commits an event without its projection.
    pub fn append(&self, event: &NewEvent) -> Result<u64, AppendError> {
        let id = self.record(event)?;
        crate::attention::react(self, event)?;
        Ok(id)
    }

    /// Appends `event` and applies it to the read models, as the TypeScript store's append did,
    /// which left the items it causes to the inbox.
    pub(crate) fn record(&self, event: &NewEvent) -> Result<u64, AppendError> {
        let host = self.host.ok_or(AppendError::NoHost)?;
        let kind = event_kind(event.name()).ok_or_else(|| AppendError::Refused {
            event: event.name(),
            reason: "the type isn't registered".to_owned(),
        })?;
        let ts = crate::now();
        let id = self.insert(
            host,
            &ts,
            kind,
            event.entity_id(),
            event.actor(),
            &event.payload()?,
        )?;
        if let NewEvent::Terminal {
            terminal,
            change: TerminalChange::Closed(_) | TerminalChange::Failed(_),
            ..
        } = event
            && Reads(&self.tx).keeps_last_command(terminal.as_str())?
        {
            self.scrub.set(true);
        }
        projections::project(&self.tx, &projections::At { id, ts: &ts, host }, event)?;
        Ok(id)
    }

    /// Appends `event`, of a type the layer `owner` is registered as appending, from `actor`,
    /// answering its id.
    /// The core's read models and items for the human never follow from it.
    ///
    /// # Errors
    ///
    /// [`AppendError`]: refused for a type `owner` doesn't append. As with
    /// [`Writer::append`], returned out of [`Store::write`](crate::Store::write) it rolls the
    /// whole transaction back.
    pub fn append_layer(
        &self,
        owner: crate::Owner,
        actor: &LayerActor,
        event: &LayerEvent,
    ) -> Result<u64, AppendError> {
        let host = self.host.ok_or(AppendError::NoHost)?;
        let kind = owner
            .events
            .iter()
            .find(|kind| kind.name == event.kind)
            .ok_or_else(|| AppendError::Refused {
                event: event.kind,
                reason: "the layer doesn't append that type".to_owned(),
            })?;
        if !id_shaped(&event.entity_id) {
            return Err(AppendError::Refused {
                event: kind.name,
                reason: "its entity's id isn't an id".to_owned(),
            });
        }
        let payload = serde_json::to_string(&event.payload)?;
        self.insert(
            host,
            &crate::now(),
            kind,
            &event.entity_id,
            actor.as_str(),
            &payload,
        )
    }

    fn insert(
        &self,
        host: &str,
        ts: &str,
        kind: &EventKind,
        entity_id: &str,
        actor: &str,
        payload: &str,
    ) -> Result<u64, AppendError> {
        self.tx.execute(
            "INSERT INTO events (host_id, ts, type, entity_type, entity_id, actor, causation_id,
               correlation_id, payload) VALUES (?, ?, ?, ?, ?, ?, NULL, NULL, ?)",
            (host, ts, kind.name, kind.entity, entity_id, actor, payload),
        )?;
        u64::try_from(self.tx.last_insert_rowid()).map_err(|_| AppendError::Refused {
            event: kind.name,
            reason: "its id isn't positive".to_owned(),
        })
    }

    /// The answer first given to `key`, if it was given for `request`, as
    /// [`Store::once`](crate::Store::once) replays it, for a caller whose answer comes after work
    /// it does outside the transaction.
    ///
    /// # Errors
    ///
    /// [`OnceError::Conflict`] when the key was first used for another request.
    pub fn replay<R: DeserializeOwned>(
        &self,
        key: &str,
        request: &str,
    ) -> Result<Option<R>, OnceError> {
        replay(&self.tx, key, request)
    }

    /// Records `response` as the answer to `key` for `request`, for [`Writer::replay`].
    ///
    /// # Errors
    ///
    /// `SQLite`'s, or `serde_json`'s writing the answer.
    pub fn answered<R: Serialize>(
        &self,
        key: &str,
        request: &str,
        response: &R,
    ) -> Result<(), OnceError> {
        answered(&self.tx, key, request, response)
    }

    /// What `key` was first answered with, as it was recorded, for a command that records more
    /// than its answer under its key, as a launch records its request and whether it failed.
    ///
    /// # Errors
    ///
    /// `SQLite`'s, or a record that isn't JSON.
    pub fn recall(&self, key: &str) -> Result<Option<serde_json::Value>, OnceError> {
        let kept: Option<String> = self
            .tx
            .query_row(
                "SELECT response FROM idempotency_keys WHERE key = ?",
                [key],
                |row| row.get(0),
            )
            .optional()?;
        kept.map(|kept| {
            bazhen_json::from_slice(kept.as_bytes()).map_err(|source| OnceError::Unreadable {
                key: key.to_owned(),
                source: source.into(),
            })
        })
        .transpose()
    }

    /// Records `record` under `key`, in place of whatever was, for [`Writer::recall`].
    ///
    /// # Errors
    ///
    /// `SQLite`'s, or `serde_json`'s writing it.
    pub fn remember<R: Serialize>(&self, key: &str, record: &R) -> Result<(), OnceError> {
        self.tx.execute(
            "INSERT OR REPLACE INTO idempotency_keys (key, response) VALUES (?, ?)",
            (key, serde_json::to_string(record)?),
        )?;
        Ok(())
    }

    /// The read models as this transaction sees them.
    pub fn reads(&self) -> Reads<'_> {
        Reads(&self.tx)
    }

    /// Writes and reads from outside the core, of what `owner` owns alone, in this transaction.
    pub fn gated(&self, owner: crate::Owner) -> crate::Gated<'_> {
        crate::Gated::new(&self.tx, self.gate, owner)
    }

    /// The connection, for reading inside the transaction.
    pub fn connection(&self) -> &Connection {
        &self.tx
    }

    /// Runs `step` as a part of this transaction that may fail alone: where it errs, all it wrote
    /// is undone, and the transaction goes on without it. Answers what `step` answered.
    ///
    /// # Errors
    ///
    /// `SQLite`'s, in marking the step or undoing it: the transaction can't be trusted then, and
    /// its caller is to return the error.
    pub fn undoable<T, E>(
        &self,
        step: impl FnOnce(&Self) -> Result<T, E>,
    ) -> rusqlite::Result<Result<T, E>> {
        let scrub = self.scrub.get();
        self.tx.execute_batch("SAVEPOINT undoable")?;
        let out = step(self);
        if out.is_ok() {
            self.tx.execute_batch("RELEASE undoable")?;
        } else {
            self.tx
                .execute_batch("ROLLBACK TO undoable; RELEASE undoable")?;
            self.scrub.set(scrub);
        }
        Ok(out)
    }
}

/// An event of a type a layer appends, about the entity of that type with `entity_id`, an id as
/// the daemon's are, a lowercase prefix, `_`, then a `UUIDv7`. Who it came from isn't the
/// layer's to say: the daemon gives it with the layer's handle.
#[derive(Clone, PartialEq)]
pub struct LayerEvent {
    pub kind: &'static str,
    pub entity_id: String,
    pub payload: serde_json::Map<String, serde_json::Value>,
}

/// Whether `text` is an id as the daemon's are: a lowercase prefix, `_`, then a `UUIDv7`.
#[must_use]
pub fn id_shaped(text: &str) -> bool {
    text.split_once('_').is_some_and(|(prefix, _)| {
        !prefix.is_empty() && prefix.bytes().all(|b| b.is_ascii_lowercase()) && is_id(prefix, text)
    })
}

/// By its type and entity alone: its payload may hold what a human wrote.
impl std::fmt::Debug for LayerEvent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LayerEvent")
            .field("kind", &self.kind)
            .field("entity_id", &self.entity_id)
            .finish_non_exhaustive()
    }
}

/// The event types a store's events may have: the core's, then each layer's it opened with,
/// which the store checked no core type or other layer's shares a name with.
#[derive(Debug, Clone, Default)]
pub struct Kinds {
    layers: Vec<&'static [EventKind]>,
    attention: Vec<&'static [crate::AttentionKindSpec]>,
}

impl Kinds {
    /// The core's types and those of `layers`, unchecked for clashes, which the store checks as it
    /// opens: for a fuzz target framing a layer's type. The daemon's come from
    /// [`Store::kinds`](crate::Store::kinds).
    #[doc(hidden)]
    #[must_use]
    pub fn new(layers: &[crate::Segment]) -> Self {
        Self {
            layers: layers.iter().map(|layer| layer.events).collect(),
            attention: layers.iter().map(|layer| layer.attention).collect(),
        }
    }

    /// The core's types alone, as a store opened with no layer has.
    #[must_use]
    pub fn core() -> Self {
        Self::default()
    }

    /// The type named `name`, if a core or a layer's.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&'static EventKind> {
        event_kind(name).or_else(|| {
            self.layers
                .iter()
                .flat_map(|events| events.iter())
                .find(|kind| kind.name == name)
        })
    }

    /// The layer's kind of item named `name`, if a layer the store opened with declares one.
    #[must_use]
    pub fn attention(&self, name: &str) -> Option<&'static crate::AttentionKindSpec> {
        self.attention
            .iter()
            .flat_map(|kinds| kinds.iter())
            .find(|kind| kind.name == name)
    }
}

/// An event as stored: its payload is the text it was written as, whichever build wrote it.
#[derive(Clone, PartialEq, Eq)]
pub struct StoredEvent {
    pub id: u64,
    pub ts: String,
    pub kind: String,
    pub entity_type: String,
    pub entity_id: String,
    pub actor: String,
    pub causation_id: Option<i64>,
    pub correlation_id: Option<String>,
    pub payload: String,
}

/// A payload may hold a brief, a note or mail: it shows only how long its text is, and the event's
/// kind names it.
impl std::fmt::Debug for StoredEvent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StoredEvent")
            .field("id", &self.id)
            .field("ts", &self.ts)
            .field("kind", &self.kind)
            .field("entity_type", &self.entity_type)
            .field("entity_id", &self.entity_id)
            .field("actor", &self.actor)
            .field("causation_id", &self.causation_id)
            .field("correlation_id", &self.correlation_id)
            .field("payload", &self.payload.len())
            .finish()
    }
}

/// Why a stored event can't be sent.
#[derive(Debug, thiserror::Error)]
pub enum FrameError {
    #[error("event {id} is of type {kind}, which is about a {registered}, but names a {entity}")]
    OtherEntity {
        id: u64,
        kind: String,
        registered: String,
        entity: String,
    },
    #[error("event {id}'s payload isn't a JSON object: {source}")]
    Malformed {
        id: u64,
        source: bazhen_json::Unquoted,
    },
    #[error(transparent)]
    Json(#[from] bazhen_json::Unquoted),
}

impl From<serde_json::Error> for FrameError {
    fn from(err: serde_json::Error) -> Self {
        Self::Json(err.into())
    }
}

#[derive(Serialize)]
struct Frame<'a> {
    #[serde(rename = "type")]
    frame: &'static str,
    event: Envelope<'a>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Envelope<'a> {
    id: u64,
    ts: &'a str,
    #[serde(rename = "type")]
    kind: &'a str,
    entity_type: &'a str,
    entity_id: &'a str,
    actor: &'a str,
    causation_id: Option<i64>,
    correlation_id: Option<&'a str>,
    payload: Record<&'a RawValue>,
}

impl StoredEvent {
    /// The `event` frame the stream sends for it. Its payload keeps only the keys its type
    /// streams, in their order, so what a client mustn't see never leaves, whatever the values
    /// hold. Unlike the TypeScript daemon, which parsed each value with its schema, a value is
    /// sent as stored: only a row no daemon would have written differs, one whose value has
    /// another type, which TypeScript failed the stream on, a payload missing a key its type
    /// streams, as `{"brief":"x"}` for `task.created`, which TypeScript failed the stream on and
    /// this sends as `{}`, or a title stored untrimmed, which it sends trimmed.
    ///
    /// A type not among `kinds` is one a later build appends, a layer's or the core's, read back
    /// by this one: an event type needs no migration, so this build opens the database. It is
    /// sent with its type's name and a payload of `{}`, its stored payload unread, as no key of it
    /// is known to be one a client may see; the stream goes on past it, and a client that doesn't
    /// know the type reads the state again.
    ///
    /// # Errors
    ///
    /// [`FrameError`]: a known type stored about another entity than its own, which no daemon
    /// writes, as a shipped type's entity never changes, or a payload that isn't an object.
    pub fn frame(&self, kinds: &Kinds) -> Result<String, FrameError> {
        let payload = match kinds.get(&self.kind) {
            Some(kind) => self.streamed(kind)?,
            None => Vec::new(),
        };
        Ok(serde_json::to_string(&Frame {
            frame: "event",
            event: Envelope {
                id: self.id,
                ts: &self.ts,
                kind: &self.kind,
                entity_type: &self.entity_type,
                entity_id: &self.entity_id,
                actor: &self.actor,
                causation_id: self.causation_id,
                correlation_id: self.correlation_id.as_deref(),
                payload: Record::new(payload),
            },
        })?)
    }

    /// The keys of its payload that `kind`, its type, streams, in their order, with their values.
    fn streamed(&self, kind: &EventKind) -> Result<Vec<(String, &RawValue)>, FrameError> {
        if kind.entity != self.entity_type {
            return Err(FrameError::OtherEntity {
                id: self.id,
                kind: self.kind.clone(),
                registered: kind.entity.to_owned(),
                entity: self.entity_type.clone(),
            });
        }
        let stored: Record<&RawValue> =
            serde_json::from_str(&self.payload).map_err(|source| FrameError::Malformed {
                id: self.id,
                source: source.into(),
            })?;
        Ok(kind
            .streamed
            .iter()
            .filter_map(|key| {
                let (_, value) = stored.entries().iter().find(|(k, _)| k == key)?;
                Some(((*key).to_owned(), *value))
            })
            .collect())
    }
}

/// What a stream sends next from a cursor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Page {
    /// The cursor can't resume here: the client must start again from a snapshot.
    Reset(ResetReason),
    /// The events after the cursor, oldest first; none when it is at the newest.
    Events(Vec<StoredEvent>),
}

/// Reads of the log, on any connection to it.
#[derive(Debug, Clone, Copy)]
pub struct Reads<'a>(pub(crate) &'a Connection);

impl Reads<'_> {
    /// The epoch every cursor into this database carries.
    ///
    /// # Errors
    ///
    /// `SQLite`'s.
    pub fn epoch(self) -> rusqlite::Result<String> {
        self.0
            .query_row("SELECT epoch FROM event_log", (), |row| row.get(0))
    }

    /// The id of the newest event, or 0 for an empty log.
    ///
    /// # Errors
    ///
    /// `SQLite`'s.
    pub fn latest_event_id(self) -> rusqlite::Result<u64> {
        self.0
            .query_row("SELECT coalesce(max(id), 0) FROM events", (), |row| {
                unsigned(row, 0)
            })
    }

    /// The id of the newest event of `kind` about `entity`, if it has one.
    ///
    /// # Errors
    ///
    /// `SQLite`'s.
    pub fn last_event_id(self, entity: &str, kind: &str) -> rusqlite::Result<Option<u64>> {
        self.0
            .query_row(
                "SELECT max(id) FROM events WHERE entity_id = ? AND type = ?",
                (entity, kind),
                |row| row.get::<_, Option<i64>>(0),
            )?
            .map(|id| {
                u64::try_from(id).map_err(|_| rusqlite::Error::IntegralValueOutOfRange(0, id))
            })
            .transpose()
    }

    /// Up to `limit` events after `after`, oldest first.
    ///
    /// # Errors
    ///
    /// `SQLite`'s.
    pub fn events(self, after: u64, limit: u32) -> rusqlite::Result<Vec<StoredEvent>> {
        self.0
            .prepare(
                "SELECT id, ts, type, entity_type, entity_id, actor, causation_id, correlation_id,
                   payload FROM events WHERE id > ? ORDER BY id LIMIT ?",
            )?
            .query_map((int(after)?, limit), |row| {
                Ok(StoredEvent {
                    id: unsigned(row, 0)?,
                    ts: row.get(1)?,
                    kind: row.get(2)?,
                    entity_type: row.get(3)?,
                    entity_id: row.get(4)?,
                    actor: row.get(5)?,
                    causation_id: row.get(6)?,
                    correlation_id: row.get(7)?,
                    payload: row.get(8)?,
                })
            })?
            .collect()
    }

    /// The page a stream sends after `after` in `epoch`: up to `limit` events, unless the cursor
    /// can't resume. Read in one transaction, so retention can't retire what the page should
    /// hold between the check and the read.
    ///
    /// # Errors
    ///
    /// `SQLite`'s.
    pub fn page(self, epoch: &str, after: u64, limit: u32) -> rusqlite::Result<Page> {
        let tx = self.0.unchecked_transaction()?;
        let reads = Reads(&tx);
        let page = match reads.cursor_fault(epoch, after)? {
            Some(reason) => Page::Reset(reason),
            None => Page::Events(reads.events(after, limit)?),
        };
        tx.finish()?;
        Ok(page)
    }

    /// Why a stream can't resume after `after` in `epoch`, if it can't: the cursor names another
    /// database or an event this one never had, or retention has passed it.
    ///
    /// # Errors
    ///
    /// `SQLite`'s.
    pub fn cursor_fault(self, epoch: &str, after: u64) -> rusqlite::Result<Option<ResetReason>> {
        let (ours, pruned, newest): (String, u64, u64) = self.0.query_row(
            "SELECT epoch, pruned_through, (SELECT coalesce(max(id), 0) FROM events) FROM event_log",
            (),
            |row| Ok((row.get(0)?, unsigned(row, 1)?, unsigned(row, 2)?)),
        )?;
        Ok(if epoch != ours || after > newest {
            Some(ResetReason::Foreign)
        } else if after < pruned {
            Some(ResetReason::Stale)
        } else {
            None
        })
    }
}

/// Why a mutation under an idempotency key wasn't run or replayed.
#[derive(Debug, thiserror::Error)]
pub enum OnceError {
    /// The key was first used for another request.
    #[error("idempotency key {0:?} was already used for another request")]
    Conflict(String),
    #[error("the answer kept for idempotency key {key:?} can't be read: {source}")]
    Unreadable {
        key: String,
        source: bazhen_json::Unquoted,
    },
    #[error(transparent)]
    Json(#[from] bazhen_json::Unquoted),
    #[error(transparent)]
    Sqlite(#[from] rusqlite::Error),
}

impl From<serde_json::Error> for OnceError {
    fn from(err: serde_json::Error) -> Self {
        Self::Json(err.into())
    }
}

#[derive(Serialize)]
struct Answer<'a, R> {
    request: &'a str,
    response: &'a R,
}

#[derive(serde::Deserialize)]
struct Kept {
    #[serde(default, deserialize_with = "bazhen_json::value")]
    request: serde_json::Value,
    #[serde(deserialize_with = "bazhen_json::value")]
    response: serde_json::Value,
}

/// The answer first given to `key`, if it was given for `request`.
pub(crate) fn replay<R: DeserializeOwned>(
    db: &Connection,
    key: &str,
    request: &str,
) -> Result<Option<R>, OnceError> {
    let kept: Option<String> = db
        .query_row(
            "SELECT response FROM idempotency_keys WHERE key = ?",
            [key],
            |row| row.get(0),
        )
        .optional()?;
    let Some(kept) = kept else { return Ok(None) };
    let unreadable = |source: serde_json::Error| OnceError::Unreadable {
        key: key.to_owned(),
        source: source.into(),
    };
    let kept: Kept = serde_json::from_str(&kept).map_err(unreadable)?;
    if kept.request.as_str() != Some(request) {
        return Err(OnceError::Conflict(key.to_owned()));
    }
    serde_json::from_value(kept.response)
        .map(Some)
        .map_err(unreadable)
}

/// Records `response` as the answer to `key` for `request`, as the TypeScript daemon recorded it.
pub(crate) fn answered<R: Serialize>(
    db: &Connection,
    key: &str,
    request: &str,
    response: &R,
) -> Result<(), OnceError> {
    db.execute(
        "INSERT OR REPLACE INTO idempotency_keys (key, response) VALUES (?, ?)",
        (key, serde_json::to_string(&Answer { request, response })?),
    )?;
    Ok(())
}

const QUOTE: char = '"';

fn quoted(name: &str) -> String {
    format!("{QUOTE}{}{QUOTE}", name.replace(QUOTE, "\"\""))
}

/// One query for every event id a projection column points at, read from the schema's foreign
/// keys, so a table added later is kept without retention having to know about it.
pub(crate) fn referenced_events(db: &Connection) -> rusqlite::Result<String> {
    let columns: Vec<(String, String)> = db
        .prepare(
            "SELECT m.name, f.\"from\" FROM sqlite_master m, pragma_foreign_key_list(m.name) f
             WHERE m.type = 'table' AND f.\"table\" = 'events' ORDER BY m.name, f.\"from\"",
        )?
        .query_map((), |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    // NOT IN over a NULL is never true, which would keep every event.
    let selects: Vec<String> = columns
        .iter()
        .map(|(table, column)| {
            let column = quoted(column);
            format!(
                "SELECT {column} FROM {} WHERE {column} IS NOT NULL",
                quoted(table)
            )
        })
        .collect();
    Ok(if selects.is_empty() {
        "SELECT NULL WHERE 0".to_owned()
    } else {
        selects.join(" UNION ")
    })
}

/// Retires up to `limit` events recorded before `cutoff` (an ISO timestamp), walking up from where
/// retention last stopped, and answers whether any may remain. Events a projection points at
/// stay, and so does the newest: ids are max(id) + 1, so deleting it would hand out ids retention
/// has passed. Events kept earlier are looked at again each time, and go once nothing points at
/// them.
pub(crate) fn prune_batch(
    tx: &Transaction<'_>,
    referenced: &str,
    cutoff: &str,
    limit: NonZeroU32,
) -> rusqlite::Result<bool> {
    let from = tx.query_row("SELECT pruned_through FROM event_log", (), |row| {
        unsigned(row, 0)
    })?;
    let rows: Vec<(u64, String)> = tx
        .prepare("SELECT id, ts FROM events WHERE id > ? ORDER BY id LIMIT ?")?
        .query_map((int(from)?, limit.get()), |row| {
            Ok((unsigned(row, 0)?, row.get(1)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let young = rows.iter().position(|(_, ts)| ts.as_str() >= cutoff);
    let expired = rows.get(..young.unwrap_or(rows.len())).unwrap_or_default();
    let through = expired.last().map_or(from, |(id, _)| *id);
    tx.execute(
        &format!(
            "DELETE FROM events WHERE id <= ?
               AND id <> (SELECT max(id) FROM events) AND id NOT IN ({referenced})"
        ),
        [int(through)?],
    )?;
    tx.execute("UPDATE event_log SET pruned_through = ?", [int(through)?])?;
    Ok(young.is_none() && rows.len() == usize::try_from(limit.get()).unwrap_or(usize::MAX))
}

/// Column `idx` of `row`, an integer the schema keeps at zero or above.
pub(crate) fn unsigned(row: &rusqlite::Row<'_>, idx: usize) -> rusqlite::Result<u64> {
    let n: i64 = row.get(idx)?;
    u64::try_from(n).map_err(|err| {
        rusqlite::Error::FromSqlConversionFailure(
            idx,
            rusqlite::types::Type::Integer,
            Box::new(err),
        )
    })
}

/// The same, for a column that may be null.
pub(crate) fn unsigned_or_null(
    row: &rusqlite::Row<'_>,
    idx: usize,
) -> rusqlite::Result<Option<u64>> {
    let n: Option<i64> = row.get(idx)?;
    n.map(|n| {
        u64::try_from(n).map_err(|err| {
            rusqlite::Error::FromSqlConversionFailure(
                idx,
                rusqlite::types::Type::Integer,
                Box::new(err),
            )
        })
    })
    .transpose()
}

/// `n` as `SQLite` stores an integer.
pub(crate) fn int(n: u64) -> rusqlite::Result<i64> {
    i64::try_from(n).map_err(|err| rusqlite::Error::ToSqlConversionFailure(Box::new(err)))
}

#[cfg(test)]
mod tests {
    use crate::redaction::hides_the_secret;
    use bazhen_protocol::ids::TaskId;
    use bazhen_protocol::nullable::Nullable;

    use super::*;
    use crate::testing::TempDir;
    use crate::{MIGRATIONS, Store};

    const OLD: &str = "2000-01-01T00:00:00.000Z";
    const CUTOFF: &str = "2020-01-01T00:00:00.000Z";

    fn at(iso: &str) -> jiff::Timestamp {
        iso.parse().unwrap()
    }

    fn task(n: u8) -> TaskId {
        TaskId::mint(1, [n; 16])
    }

    fn created(task: TaskId, parent: Option<TaskId>) -> NewEvent {
        NewEvent::TaskCreated {
            task,
            actor: "human".to_owned(),
            payload: TaskCreated {
                title: "Ship".to_owned(),
                brief: "the brief".to_owned(),
                owner_agent_id: None,
                parent_task_id: parent,
                delegated_from: Nullable::Null,
            },
        }
    }

    fn append(store: &mut Store, event: &NewEvent) -> u64 {
        store.write(|w| w.append(event)).unwrap()
    }

    #[test]
    fn undoes_a_step_that_fails_and_keeps_what_the_transaction_wrote_around_it() {
        let dir = TempDir::new("undoable");
        let mut store = Store::open(&dir.db("undoable.db")).unwrap();
        let written = store
            .write(|w| {
                let before = w.append(&created(task(1), None))?;
                let failed = w.undoable(|w| {
                    w.append(&created(task(2), None))?;
                    Err::<(), _>(AppendError::Refused {
                        event: "task.created",
                        reason: "a step that fails".to_owned(),
                    })
                })?;
                let kept = w.undoable(|w| w.append(&created(task(3), None)))??;
                let after = w.append(&created(task(4), None))?;
                Ok::<_, AppendError>((before, failed.is_err(), kept, after))
            })
            .unwrap();
        let tasks: Vec<String> = store
            .db
            .prepare("SELECT id FROM tasks ORDER BY created_event_id")
            .unwrap()
            .query_map((), |row| row.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert_eq!(
            (written, ids(&store), tasks),
            (
                (1, true, 2, 3),
                vec![1, 2, 3],
                [1, 3, 4].map(|n| task(n).as_str().to_owned()).to_vec()
            )
        );
    }

    #[test]
    fn gives_the_newest_event_of_a_kind_about_an_entity_and_none_when_it_has_none() {
        let dir = TempDir::new("last-event");
        let store = Store::open(&dir.db("last.db")).unwrap();
        let rows =
            [("a", "x"), ("b", "x"), ("a", "x"), ("a", "y"), ("b", "y")].map(|(entity, kind)| {
                format!(
                    "INSERT INTO events (host_id, ts, type, entity_type, entity_id, actor, payload)
                     SELECT id, '{OLD}', '{kind}', 'agent', '{entity}', 'system', '{{}}' FROM host;"
                )
            });
        store.db.execute_batch(&rows.concat()).unwrap();
        let last = |entity: &str, kind: &str| store.reads().last_event_id(entity, kind).unwrap();
        assert_eq!(
            [
                last("a", "x"),
                last("b", "x"),
                last("a", "y"),
                last("a", "z"),
                last("c", "x")
            ],
            [Some(3), Some(2), Some(4), None, None]
        );
    }

    /// An event of a type this build doesn't append, which no projection points at.
    fn visit(store: &Store) -> u64 {
        store
            .db
            .execute(
                "INSERT INTO events (host_id, ts, type, entity_type, entity_id, actor, payload)
                 VALUES ((SELECT id FROM host), ?, 'attachment.ended', 'attachment', 'att_1',
                   'system', '{\"reason\":\"client_closed\"}')",
                [crate::now()],
            )
            .unwrap();
        u64::try_from(store.db.last_insert_rowid()).unwrap()
    }

    fn age(store: &Store) {
        store.db.execute("UPDATE events SET ts = ?", [OLD]).unwrap();
    }

    fn ids(store: &Store) -> Vec<u64> {
        store
            .reads()
            .events(0, 500)
            .unwrap()
            .iter()
            .map(|e| e.id)
            .collect()
    }

    fn stored(kind: &str, entity: &str, payload: &str) -> StoredEvent {
        StoredEvent {
            id: 7,
            ts: "2026-11-01T00:00:00.000Z".to_owned(),
            kind: kind.to_owned(),
            entity_type: entity.to_owned(),
            entity_id: "task_1".to_owned(),
            actor: "human".to_owned(),
            causation_id: None,
            correlation_id: None,
            payload: payload.to_owned(),
        }
    }

    fn streamed_payload(event: &StoredEvent) -> String {
        let frame = event.frame(&crate::Kinds::core()).unwrap();
        let (_, payload) = frame.split_once(r#""payload":"#).unwrap();
        payload.strip_suffix("}}").unwrap().to_owned()
    }

    #[test]
    fn gives_each_database_its_own_epoch_kept_across_reopen() {
        let dir = TempDir::new("epoch");
        let first = Store::open(&dir.db("a.db")).unwrap();
        let epoch = first.reads().epoch().unwrap();
        drop(first);
        let again = Store::open(&dir.db("a.db")).unwrap();
        let other = Store::open(&dir.db("b.db")).unwrap();
        assert!(
            epoch.len() == 32 && epoch.bytes().all(|b| b.is_ascii_hexdigit()),
            "{epoch}"
        );
        assert_eq!(again.reads().epoch().unwrap(), epoch);
        assert_ne!(other.reads().epoch().unwrap(), epoch);
    }

    #[test]
    fn mints_an_epoch_for_a_database_upgraded_from_schema_5_resumable_from_its_newest_event() {
        let dir = TempDir::new("epoch-upgrade");
        let path = dir.db("bazhen.db");
        let v5 = Store::open_with(&path, MIGRATIONS.get(..5).unwrap()).unwrap();
        let newest = visit(&v5);
        drop(v5);
        let upgraded = Store::open(&path).unwrap();
        let epoch = upgraded.reads().epoch().unwrap();
        assert_eq!(upgraded.reads().latest_event_id().unwrap(), newest);
        assert_eq!(upgraded.reads().cursor_fault(&epoch, newest).unwrap(), None);
    }

    #[test]
    fn keeps_a_task_created_without_delegated_from_without_it_and_projects_it_as_null() {
        let dir = TempDir::new("delegated-from");
        let mut store = Store::open(&dir.db("bazhen.db")).unwrap();
        let with = |n: u8, from: Nullable<AssignmentId>| {
            let NewEvent::TaskCreated {
                task,
                actor,
                mut payload,
            } = created(task(n), None)
            else {
                panic!("created makes a task.created")
            };
            payload.delegated_from = from;
            NewEvent::TaskCreated {
                task,
                actor,
                payload,
            }
        };
        append(&mut store, &with(1, Nullable::Absent));
        append(&mut store, &with(2, Nullable::Null));
        let kept: Vec<(String, Option<String>)> = store
            .db
            .prepare(
                "SELECT e.payload, t.delegated_from FROM tasks t
                 JOIN events e ON e.id = t.created_event_id ORDER BY e.id",
            )
            .unwrap()
            .query_map((), |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        let payload =
            r#"{"title":"Ship","brief":"the brief","ownerAgentId":null,"parentTaskId":null"#;
        assert_eq!(
            kept,
            [
                (format!("{payload}}}"), None),
                (format!(r#"{payload},"delegatedFrom":null}}"#), None),
            ]
        );
    }

    #[test]
    fn reads_back_each_event_whole_payload_included() {
        let dir = TempDir::new("read-back");
        let mut store = Store::open(&dir.db("bazhen.db")).unwrap();
        let id = append(&mut store, &created(task(1), None));
        let events = store.reads().events(0, 500).unwrap();
        let [event] = events.as_slice() else {
            panic!("{events:?}")
        };
        assert_eq!(
            (
                event.id,
                event.kind.as_str(),
                event.entity_type.as_str(),
                event.entity_id.as_str()
            ),
            (id, "task.created", "task", task(1).as_str())
        );
        assert_eq!(
            (
                event.actor.as_str(),
                event.causation_id,
                event.correlation_id.as_deref()
            ),
            ("human", None, None)
        );
        assert_eq!(
            event.payload,
            r#"{"title":"Ship","brief":"the brief","ownerAgentId":null,"parentTaskId":null,"delegatedFrom":null}"#
        );
        assert_eq!(store.host_id().map(|h| h.as_str().to_owned()), {
            let host: String = store
                .db
                .query_row("SELECT host_id FROM events", (), |r| r.get(0))
                .unwrap();
            Some(host)
        });
    }

    #[test]
    fn pages_events_after_a_cursor_in_id_order() {
        let dir = TempDir::new("pages");
        let mut store = Store::open(&dir.db("bazhen.db")).unwrap();
        for n in 1..=5 {
            append(&mut store, &created(task(n), None));
        }
        let page: Vec<u64> = store
            .reads()
            .events(2, 2)
            .unwrap()
            .iter()
            .map(|e| e.id)
            .collect();
        assert_eq!(page, [3, 4]);
        assert_eq!(store.reads().latest_event_id().unwrap(), 5);
    }

    #[test]
    fn records_no_event_when_its_projection_refuses_it() {
        let dir = TempDir::new("refused");
        let mut store = Store::open(&dir.db("bazhen.db")).unwrap();
        let orphan = created(task(2), Some(task(9)));
        assert!(matches!(
            store.write(|w| w.append(&orphan)),
            Err(AppendError::Sqlite(_))
        ));
        assert_eq!(store.reads().latest_event_id().unwrap(), 0);
    }

    #[test]
    fn keeps_nothing_a_write_appended_when_it_then_fails() {
        let dir = TempDir::new("rolled-back");
        let mut store = Store::open(&dir.db("bazhen.db")).unwrap();
        let failed: Result<(), AppendError> = store.write(|w| {
            w.append(&created(task(1), None))?;
            Err(AppendError::NoHost)
        });
        assert!(failed.is_err());
        let tasks: i64 = store
            .db
            .query_row("SELECT count(*) FROM tasks", (), |r| r.get(0))
            .unwrap();
        assert_eq!((store.reads().latest_event_id().unwrap(), tasks), (0, 0));
    }

    #[test]
    fn calls_a_cursor_foreign_when_it_names_another_store_or_an_event_this_one_never_had() {
        let dir = TempDir::new("foreign");
        let mut store = Store::open(&dir.db("bazhen.db")).unwrap();
        let newest = append(&mut store, &created(task(1), None));
        let reads = store.reads();
        let epoch = reads.epoch().unwrap();
        let faults = [
            reads.cursor_fault(&"0".repeat(32), newest).unwrap(),
            reads.cursor_fault(&epoch, newest + 1).unwrap(),
            reads.cursor_fault(&epoch, newest).unwrap(),
            reads.cursor_fault(&epoch, 0).unwrap(),
        ];
        assert_eq!(
            faults,
            [
                Some(ResetReason::Foreign),
                Some(ResetReason::Foreign),
                None,
                None
            ]
        );
    }

    #[test]
    fn retires_old_events_no_projection_points_at_and_keeps_those_one_does() {
        let dir = TempDir::new("retire");
        let mut store = Store::open(&dir.db("bazhen.db")).unwrap();
        let kept = append(&mut store, &created(task(1), None));
        visit(&store);
        let ended = visit(&store);
        age(&store);
        let young = visit(&store);
        assert!(
            !store
                .prune_batch(at(CUTOFF), NonZeroU32::new(1000).unwrap())
                .unwrap()
        );
        assert_eq!(ids(&store), [kept, young]);
        let epoch = store.reads().epoch().unwrap();
        let reads = store.reads();
        assert_eq!(
            [
                reads.cursor_fault(&epoch, ended - 1).unwrap(),
                reads.cursor_fault(&epoch, ended).unwrap()
            ],
            [Some(ResetReason::Stale), None]
        );
    }

    #[test]
    fn retires_an_event_recorded_before_the_cutoff_and_keeps_one_recorded_at_it() {
        let dir = TempDir::new("cutoff");
        let mut store = Store::open(&dir.db("bazhen.db")).unwrap();
        let ids = [visit(&store), visit(&store), visit(&store)];
        let times = [
            "2019-12-31T23:59:59.999Z",
            CUTOFF,
            "2000-01-01T00:00:00.000Z",
        ];
        for (id, ts) in ids.iter().zip(times) {
            store
                .db
                .execute(
                    "UPDATE events SET ts = ? WHERE id = ?",
                    (ts, int(*id).unwrap()),
                )
                .unwrap();
        }
        store
            .prune_batch(at(CUTOFF), NonZeroU32::new(1000).unwrap())
            .unwrap();
        assert_eq!(super::tests::ids(&store), [ids[1], ids[2]]);
    }

    #[test]
    fn pages_from_a_cursor_or_says_why_it_cant_in_one_read() {
        let dir = TempDir::new("page");
        let mut store = Store::open(&dir.db("bazhen.db")).unwrap();
        let first = visit(&store);
        let second = visit(&store);
        let newest = append(&mut store, &created(task(1), None));
        let epoch = store.reads().epoch().unwrap();
        let page = |after| match store.reads().page(&epoch, after, 1).unwrap() {
            Page::Events(events) => Ok(events.iter().map(|e| e.id).collect::<Vec<_>>()),
            Page::Reset(reason) => Err(reason),
        };
        assert_eq!(
            [page(0), page(second), page(newest), page(newest + 1)],
            [
                Ok(vec![first]),
                Ok(vec![newest]),
                Ok(vec![]),
                Err(ResetReason::Foreign)
            ]
        );
    }

    #[test]
    fn refuses_a_task_whose_title_or_brief_the_typescript_projection_would_refuse() {
        let dir = TempDir::new("refused-title");
        let mut store = Store::open(&dir.db("bazhen.db")).unwrap();
        let with = |title: &str, brief: &str| {
            let NewEvent::TaskCreated {
                task,
                actor,
                mut payload,
            } = created(task(1), None)
            else {
                panic!("created makes a task.created")
            };
            payload.title = title.to_owned();
            payload.brief = brief.to_owned();
            NewEvent::TaskCreated {
                task,
                actor,
                payload,
            }
        };
        for event in [with(" Ship", "b"), with("", "b"), with("Ship", "")] {
            let refused = store.write(|w| w.append(&event));
            assert!(
                matches!(refused, Err(AppendError::Refused { .. })),
                "{event:?}"
            );
        }
        assert_eq!(store.reads().latest_event_id().unwrap(), 0);
    }

    #[test]
    fn never_retires_the_newest_event_so_later_ids_stay_above_what_retention_passed() {
        let dir = TempDir::new("newest");
        let mut store = Store::open(&dir.db("bazhen.db")).unwrap();
        visit(&store);
        let newest = visit(&store);
        age(&store);
        store
            .prune_batch(
                at("2100-01-01T00:00:00.000Z"),
                NonZeroU32::new(1000).unwrap(),
            )
            .unwrap();
        assert_eq!(ids(&store), [newest]);
        assert_eq!(append(&mut store, &created(task(1), None)), newest + 1);
        let epoch = store.reads().epoch().unwrap();
        assert_eq!(store.reads().cursor_fault(&epoch, newest).unwrap(), None);
    }

    #[test]
    fn retires_a_long_backlog_in_bounded_batches_each_moving_the_watermark_up() {
        let dir = TempDir::new("batches");
        let mut store = Store::open(&dir.db("bazhen.db")).unwrap();
        let ids: Vec<u64> = (0..10).map(|_| visit(&store)).collect();
        age(&store);
        let epoch = store.reads().epoch().unwrap();
        let watched = ids[5];
        let mut faults = Vec::new();
        while store
            .prune_batch(at(CUTOFF), NonZeroU32::new(2).unwrap())
            .unwrap()
        {
            faults.push(store.reads().cursor_fault(&epoch, watched).unwrap());
        }
        let stale = Some(ResetReason::Stale);
        assert_eq!(faults, [None, None, None, stale, stale]);
        assert_eq!(store.reads().cursor_fault(&epoch, ids[9]).unwrap(), None);
    }

    #[test]
    fn streams_only_a_types_streamed_keys_in_its_order_whatever_the_values_hold() {
        let corrupt = stored(
            "task.created",
            "task",
            r#"{"brief":{"secret":true},"extra":1,"parentTaskId":7,"title":["x"],"title":"t"}"#,
        );
        assert_eq!(
            streamed_payload(&corrupt),
            r#"{"title":"t","parentTaskId":7}"#
        );
        let unported = stored(
            "mailbox.queued",
            "message",
            r#"{"body":"hi","from":{"z":1,"a":2.50},"agentId":"agent_1"}"#,
        );
        assert_eq!(
            streamed_payload(&unported),
            r#"{"agentId":"agent_1","from":{"z":1,"a":2.50}}"#
        );
    }

    #[test]
    fn refuses_to_stream_a_known_type_about_another_entity_or_a_payload_that_isnt_an_object() {
        let refusals = [
            stored("task.created", "agent", "{}").frame(&crate::Kinds::core()),
            stored("task.created", "task", r#""brief""#).frame(&crate::Kinds::core()),
            stored("task.created", "task", "{").frame(&crate::Kinds::core()),
        ];
        assert!(
            matches!(&refusals[0], Err(FrameError::OtherEntity { registered, entity, .. })
                if registered == "task" && entity == "agent"),
            "{:?}",
            refusals[0]
        );
        assert!(matches!(refusals[1], Err(FrameError::Malformed { .. })));
        assert!(matches!(refusals[2], Err(FrameError::Malformed { .. })));
    }

    #[test]
    fn frames_a_type_this_build_does_not_know_by_its_name_with_none_of_its_stored_payload() {
        for payload in [r#"{"brief":"s3cret","title":"s3cret"}"#, r#""s3cret"#] {
            let frame = stored("task.exploded", "task", payload)
                .frame(&crate::Kinds::core())
                .unwrap();
            assert!(!frame.contains("s3cret"), "{frame}");
            let frame: serde_json::Value = serde_json::from_str(&frame).unwrap();
            assert_eq!(
                frame,
                serde_json::json!({
                    "type": "event",
                    "event": {
                        "id": 7,
                        "ts": "2026-11-01T00:00:00.000Z",
                        "type": "task.exploded",
                        "entityType": "task",
                        "entityId": "task_1",
                        "actor": "human",
                        "causationId": null,
                        "correlationId": null,
                        "payload": {},
                    },
                })
            );
        }
    }

    #[test]
    fn refuses_to_stream_a_payload_that_isnt_an_object_without_quoting_it() {
        let refused = stored("task.created", "task", r#""s3cret""#)
            .frame(&crate::Kinds::core())
            .unwrap_err();
        let told = [format!("{refused}"), format!("{refused:?}")];
        assert!(told.iter().all(|told| !told.contains("s3cret")), "{told:?}");
        assert_eq!(
            told[0],
            "event 7's payload isn't a JSON object: a value it can't read, at line 1 column 8"
        );
    }

    #[test]
    fn answers_a_repeated_key_with_its_first_answer_and_refuses_it_for_another_request() {
        let dir = TempDir::new("once");
        let mut store = Store::open(&dir.db("bazhen.db")).unwrap();
        let mut runs = 0;
        let mut create = |store: &mut Store, request: &str| {
            store.once("k", request, |w| -> Result<u64, OnceError> {
                runs += 1;
                Ok(w.append(&created(task(runs), None)).unwrap())
            })
        };
        let first = create(&mut store, r#"{"caller":null}"#).unwrap();
        let again = create(&mut store, r#"{"caller":null}"#).unwrap();
        let other = create(&mut store, r#"{"caller":"agent_1"}"#);
        assert_eq!((first, again), (1, 1));
        assert!(matches!(other, Err(OnceError::Conflict(_))));
        assert_eq!(store.reads().latest_event_id().unwrap(), 1);
    }

    #[test]
    fn records_no_answer_for_a_mutation_that_failed() {
        let dir = TempDir::new("once-failed");
        let mut store = Store::open(&dir.db("bazhen.db")).unwrap();
        let failed: Result<u64, OnceError> =
            store.once("k", "{}", |_| Err(OnceError::Conflict("inner".to_owned())));
        assert!(failed.is_err());
        let ran: Result<u64, OnceError> = store.once("k", "{}", |_| Ok(5));
        assert_eq!(ran.unwrap(), 5);
    }

    #[test]
    fn refuses_to_replay_a_kept_answer_that_holds_no_response() {
        let dir = TempDir::new("once-unanswered");
        let mut store = Store::open(&dir.db("bazhen.db")).unwrap();
        store
            .db
            .execute(
                "INSERT INTO idempotency_keys (key, response) VALUES ('k', '{\"request\":\"{}\"}')",
                (),
            )
            .unwrap();
        let replayed: Result<Option<u64>, OnceError> =
            store.once("k", "{}", |_| panic!("a repeat runs nothing"));
        assert!(
            matches!(replayed, Err(OnceError::Unreadable { ref key, .. }) if key == "k"),
            "{replayed:?}"
        );
    }

    #[test]
    fn refuses_to_replay_a_kept_answer_that_doesnt_read_without_quoting_it() {
        let dir = TempDir::new("once-unreadable");
        let mut store = Store::open(&dir.db("bazhen.db")).unwrap();
        store
            .db
            .execute(
                "INSERT INTO idempotency_keys (key, response) \
                 VALUES ('k', '{\"request\":\"{}\",\"response\":\"s3cret\"}')",
                (),
            )
            .unwrap();
        let replayed: Result<Option<u64>, OnceError> =
            store.once("k", "{}", |_| panic!("a repeat runs nothing"));
        let refused = replayed.unwrap_err();
        let told = [format!("{refused}"), format!("{refused:?}")];
        assert!(told.iter().all(|told| !told.contains("s3cret")), "{told:?}");
        assert_eq!(
            told[0],
            "the answer kept for idempotency key \"k\" can't be read: a value it can't read"
        );
    }

    mod any_row {
        use bazhen_protocol::events::EVENT_KINDS;
        use proptest::prelude::*;

        use super::*;

        /// A payload of keys a type streams and keys it doesn't, with any JSON values.
        fn payload() -> impl Strategy<Value = String> {
            let key = prop_oneof![
                Just("title"),
                Just("brief"),
                Just("body"),
                Just("text"),
                Just("note"),
                Just("agentId"),
                Just("path"),
                Just("secret"),
                Just("ti\\u0074le"),
            ];
            let value = prop_oneof![
                Just("null"),
                Just("7"),
                Just("\"s\""),
                Just("[1,{\"a\":2}]"),
                Just("{\"x\":\"y\"}"),
            ];
            prop::collection::vec((key, value), 0..8).prop_map(|pairs| {
                let fields: Vec<String> =
                    pairs.iter().map(|(k, v)| format!("\"{k}\":{v}")).collect();
                format!("{{{}}}", fields.join(","))
            })
        }

        proptest! {
            #[test]
            fn sends_only_the_keys_its_type_streams_whatever_a_row_holds(
                kind in prop::sample::select(EVENT_KINDS.to_vec()),
                payload in payload(),
            ) {
                let event = StoredEvent { kind: kind.name.to_owned(), entity_type: kind.entity.to_owned(), ..stored("", "", &payload) };
                let frame: serde_json::Value = serde_json::from_str(&event.frame(&crate::Kinds::core()).unwrap()).unwrap();
                let sent = frame["event"]["payload"].as_object().unwrap();
                prop_assert!(sent.keys().all(|k| kind.streamed.contains(&k.as_str())), "{frame}");
            }

            #[test]
            fn refuses_or_frames_any_text_without_panicking(payload in ".{0,40}") {
                let _ = stored("task.created", "task", &payload).frame(&crate::Kinds::core());
            }
        }
    }

    #[test]
    fn replays_an_answer_holding_a_key_named_like_serde_json_raw_value_as_it_was_given() {
        type Env = std::collections::BTreeMap<String, std::collections::BTreeMap<String, String>>;
        let dir = TempDir::new("once-raw-value-key");
        let mut store = Store::open(&dir.db("bazhen.db")).unwrap();
        let env = |value: &str| -> Env {
            [(
                "env".to_owned(),
                [
                    (
                        "$serde_json::private::RawValue".to_owned(),
                        value.to_owned(),
                    ),
                    ("A".to_owned(), "1".to_owned()),
                ]
                .into(),
            )]
            .into()
        };
        for (n, value) in ["[", r#"{"A":"1"}"#].into_iter().enumerate() {
            let key = format!("k{n}");
            let first: Env = store
                .once(&key, "{}", |_| Ok::<_, OnceError>(env(value)))
                .unwrap();
            let again: Env = store
                .once(&key, "{}", |_| -> Result<Env, OnceError> {
                    panic!("a repeat runs nothing")
                })
                .unwrap();
            assert_eq!(again, first, "{value}");
        }
    }

    #[test]
    fn replays_a_kept_answer_only_for_the_request_its_row_names_as_rows_kept_before_read() {
        let dir = TempDir::new("once-kept-rows");
        let mut store = Store::open(&dir.db("bazhen.db")).unwrap();
        let rows = [
            (r#"{"request":"{}","response":5}"#, Some(5)),
            (r#"{"response":5}"#, None),
            (r#"{"request":null,"response":5}"#, None),
            (r#"{"request":7,"response":5}"#, None),
            (r#"{"request":"{\"caller\":null}","response":5}"#, None),
        ];
        for (n, (row, replays)) in rows.into_iter().enumerate() {
            let key = format!("k{n}");
            store
                .db
                .execute(
                    "INSERT INTO idempotency_keys (key, response) VALUES (?, ?)",
                    (&key, row),
                )
                .unwrap();
            let replayed: Result<u64, OnceError> =
                store.once(&key, "{}", |_| panic!("a repeat runs nothing"));
            match replays {
                Some(answer) => assert_eq!(replayed.unwrap(), answer, "{row}"),
                None => assert!(matches!(replayed, Err(OnceError::Conflict(_))), "{row}"),
            }
        }
    }

    #[test]
    fn a_stored_event_shows_how_long_its_payload_is_but_never_the_payload() {
        let event = StoredEvent {
            id: 100,
            ts: "2026-11-16T12:00:00.000Z".to_owned(),
            kind: "task.created".to_owned(),
            entity_type: "task".to_owned(),
            entity_id: "task_0190c3b2a1d47a3b8c1d2e3f4a5b6c7d".to_owned(),
            actor: "user".to_owned(),
            causation_id: None,
            correlation_id: None,
            payload: r#"{"brief":"export TOKEN=s3cret"}"#.to_owned(),
        };
        hides_the_secret(&event, &["payload: 31", "task.created"]);
    }

    const KEPT: EventKind = EventKind {
        name: "note.kept",
        entity: "note",
        streamed: &["title"],
    };

    const NOTES: crate::Segment = crate::Segment {
        name: "notes",
        owns: &[],
        adopts: &[],
        migrations: &[],
        events: &[KEPT],
        attention: &[],
    };

    fn kept(kind: &'static str) -> LayerEvent {
        let payload = serde_json::json!({"title": "Ship", "body": "s3cret"});
        LayerEvent {
            kind,
            entity_id: NOTE.to_owned(),
            payload: payload.as_object().unwrap().clone(),
        }
    }

    const NOTE: &str = "note_0190a7b2c3d47e8f9a0b1c2d3e4f5a6b";

    #[test]
    fn frames_a_layer_s_event_with_only_the_keys_its_type_streams() {
        let dir = TempDir::new("layer-event");
        let mut store = Store::open_layered(&dir.db("a.db"), &[NOTES]).unwrap();
        let owner = store.owner("notes").unwrap();
        let id = store
            .write(|w| w.append_layer(owner, &LayerActor::User, &kept("note.kept")))
            .unwrap();
        let event = store.reads().events(id - 1, 1).unwrap().remove(0);
        let frame: serde_json::Value =
            serde_json::from_str(&event.frame(&store.kinds()).unwrap()).unwrap();
        assert_eq!(
            (&frame["event"]["type"], &frame["event"]["entityType"]),
            (&serde_json::json!("note.kept"), &serde_json::json!("note"))
        );
        assert_eq!(
            frame["event"]["payload"],
            serde_json::json!({"title": "Ship"})
        );
        let unknown: serde_json::Value =
            serde_json::from_str(&event.frame(&Kinds::core()).unwrap()).unwrap();
        assert_eq!(
            (&unknown["event"]["type"], &unknown["event"]["payload"]),
            (&serde_json::json!("note.kept"), &serde_json::json!({}))
        );
    }

    #[test]
    fn refuses_a_layer_an_event_of_a_type_it_does_not_append_and_writes_none() {
        let dir = TempDir::new("layer-event-refused");
        let mut store = Store::open_layered(&dir.db("a.db"), &[NOTES]).unwrap();
        let owner = store.owner("notes").unwrap();
        let before = store.reads().latest_event_id().unwrap();
        for kind in ["task.created", "note.lost"] {
            let refused = store.write(|w| w.append_layer(owner, &LayerActor::User, &kept(kind)));
            assert!(
                matches!(refused, Err(AppendError::Refused { event, .. }) if event == kind),
                "{refused:?}"
            );
        }
        assert_eq!(store.reads().latest_event_id().unwrap(), before);
    }

    #[test]
    fn refuses_a_layer_event_whose_entity_id_isnt_an_id_and_writes_none() {
        let dir = TempDir::new("layer-event-id");
        let mut store = Store::open_layered(&dir.db("a.db"), &[NOTES]).unwrap();
        let owner = store.owner("notes").unwrap();
        let before = store.reads().latest_event_id().unwrap();
        for entity_id in [
            "",
            "note-1",
            "_0190a7b2c3d47e8f9a0b1c2d3e4f5a6b",
            "Note_0190a7b2c3d47e8f9a0b1c2d3e4f5a6b",
            "note_0190a7b2c3d46e8f9a0b1c2d3e4f5a6b",
            "note_0190a7b2c3d47e8f9a0b1c2d3e4f5a6b\nforged",
        ] {
            let event = LayerEvent {
                entity_id: entity_id.to_owned(),
                ..kept("note.kept")
            };
            let refused = store.write(|w| w.append_layer(owner, &LayerActor::User, &event));
            assert!(
                matches!(&refused, Err(AppendError::Refused { reason, .. }) if reason.contains("id")),
                "{entity_id:?}: {refused:?}"
            );
        }
        assert_eq!(store.reads().latest_event_id().unwrap(), before);
    }

    #[test]
    fn shows_a_layer_event_by_its_type_and_entity_alone() {
        hides_the_secret(
            &kept("note.kept"),
            &["\"note.kept\"", &format!("\"{NOTE}\"")],
        );
    }
}
