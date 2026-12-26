//! The event stream, `/v1/events`: the frames the daemon sends on it. An event is read as far as
//! its envelope; its payload is kept as it came, so an event type this build doesn't know reads
//! like any other.

use serde::{Deserialize, Serialize};

#[cfg(feature = "schema")]
pub mod typed;

use crate::agents::{EnvironmentKind, HarnessId};
use crate::ids::{
    AgentId, AssignmentId, AttachmentId, DeviceId, EnvironmentId, TaskId, TerminalId,
};
use crate::notices::{NoticeCloseReason, NoticeCloser, NoticeDevice, NoticeReopener};
use crate::nullable::Nullable;
use crate::record::Record;
use crate::shells::TuiTheme;
use crate::stream::AttachmentMode;

/// Why the stream couldn't resume from a cursor: older than retention, or not from this store.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "lowercase")]
pub enum ResetReason {
    Stale,
    Foreign,
}

impl ResetReason {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Stale => "stale",
            Self::Foreign => "foreign",
        }
    }
}

/// An event type the daemon records: the entity its events are about, and the top-level payload
/// keys a client is sent, in the order they are sent. The rest of a payload never leaves the
/// daemon: a task's brief, a message's body.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EventKind {
    pub name: &'static str,
    pub entity: &'static str,
    pub streamed: &'static [&'static str],
    /// The actor a layer's event of this type names the human by.
    pub human: HumanActor,
}

/// The names the human is recorded by, and the only ones: a layer picks one for each of its
/// event types, and records no other name, an agent's least of all, as the human's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HumanActor {
    /// `user`, as the core's own events name the human.
    User,
    /// `human`, as the core's task events did before the work layer took them over, kept so
    /// their wire doesn't change.
    Human,
}

impl HumanActor {
    /// The actor as an event records it.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::User => "user",
            Self::Human => "human",
        }
    }
}

const fn registered(
    name: &'static str,
    entity: &'static str,
    streamed: &'static [&'static str],
) -> EventKind {
    EventKind {
        name,
        entity,
        streamed,
        human: HumanActor::User,
    }
}

/// A type of the work layer's, whose events name the human `human`, as the core's tasks did.
const fn of_work(
    name: &'static str,
    entity: &'static str,
    streamed: &'static [&'static str],
) -> EventKind {
    EventKind {
        human: HumanActor::Human,
        ..registered(name, entity, streamed)
    }
}

/// Every event type the daemon's core records. With [`WORK_EVENT_KINDS`], the store's fixture holds
/// them to those the TypeScript daemon registered.
pub const EVENT_KINDS: &[EventKind] = &[
    registered("environment.registered", "environment", &["kind"]),
    registered(
        "environment.harness_version",
        "environment",
        &["harness", "version", "previous"],
    ),
    registered(
        "agent.launched",
        "agent",
        &[
            "environmentId",
            "harness",
            "project",
            "cwd",
            "terminalId",
            "launchedBy",
            "name",
            "nameOrdinal",
            "runtime",
            "promptHash",
            "compactWindowTokens",
        ],
    ),
    registered("agent.renamed", "agent", &["name", "previous"]),
    registered(
        "agent.running",
        "agent",
        &["externalRef", "runtimeRef", "theme", "harnessName"],
    ),
    registered("agent.ready", "agent", &["sign"]),
    registered("agent.failed", "agent", &["reason", "detail"]),
    registered("agent.lost", "agent", &[]),
    registered("agent.process_adopted", "agent", &["runtimeRef"]),
    registered("agent.respawn_requested", "agent", &[]),
    registered(
        "agent.respawned",
        "agent",
        &[
            "externalRef",
            "runtimeRef",
            "theme",
            "harnessName",
            "promptHash",
        ],
    ),
    registered("agent.respawn_rejected", "agent", &["reason", "detail"]),
    registered(
        "agent.relaunch_requested",
        "agent",
        &["terminalId", "generation", "fresh", "runtime"],
    ),
    registered(
        "agent.relaunched",
        "agent",
        &[
            "externalRef",
            "runtimeRef",
            "theme",
            "harnessName",
            "promptHash",
        ],
    ),
    registered("agent.relaunch_rejected", "agent", &["reason", "detail"]),
    registered("agent.external_ref_updated", "agent", &["externalRef"]),
    registered("agent.transcript_recorded", "agent", &["sessionId"]),
    registered("agent.signalled", "agent", &["signal"]),
    registered(
        "agent.activity",
        "agent",
        &[
            "value",
            "source",
            "confidence",
            "observedAt",
            "detail",
            "resetsAt",
        ],
    ),
    registered(
        "agent.usage",
        "agent",
        &[
            "model",
            "contextUsedPercent",
            "contextWindowTokens",
            "limits",
        ],
    ),
    registered("agent.compacted", "agent", &["sign", "before", "hook"]),
    registered("agent.exited", "agent", &["exit"]),
    registered("agent.closing", "agent", &[]),
    registered("agent.closed", "agent", &[]),
    registered(
        "terminal.opened",
        "terminal",
        &[
            "environmentId",
            "cwd",
            "linkedAgentId",
            "theme",
            "restartOf",
            "runtime",
        ],
    ),
    registered("terminal.running", "terminal", &["runtimeRef"]),
    registered("terminal.failed", "terminal", &["reason"]),
    registered("terminal.process_adopted", "terminal", &["runtimeRef"]),
    registered("terminal.lost", "terminal", &[]),
    registered("terminal.closing", "terminal", &[]),
    registered("terminal.closed", "terminal", &["reason"]),
    registered("terminal.foreground_changed", "terminal", &["command"]),
    registered("terminal.cwd_changed", "terminal", &["cwd"]),
    registered("terminal.needs_restart", "terminal", &["protocol"]),
    registered("terminal.restart_cleared", "terminal", &[]),
    registered("terminal.unlinked", "terminal", &[]),
    registered("terminal.renamed", "terminal", &["name"]),
    registered("terminal.theme_changed", "terminal", &["theme"]),
    registered("attachment.started", "attachment", &["terminalId", "mode"]),
    registered("attachment.ended", "attachment", &["reason"]),
    registered("mailbox.queued", "message", &["agentId", "from"]),
    registered("mailbox.offered", "message", &["promptId"]),
    registered("mailbox.emitted", "message", &[]),
    registered("mailbox.seen", "message", &["promptId"]),
    registered("mailbox.delivered", "message", &[]),
    registered("mailbox.accepted", "message", &["offline"]),
    registered("mailbox.undeliverable", "message", &["reason"]),
    registered(
        "message.observed",
        "observed_message",
        &["from", "to", "summary", "accepted", "toolUseId"],
    ),
    registered("mailbox.requeued", "message", &["reason"]),
    registered(
        "attention.opened",
        "attention",
        &[
            "agentId",
            "summary",
            "kind",
            "taskId",
            "messageId",
            "toolUseId",
            "mainAgent",
            "detail",
        ],
    ),
    registered("attention.answered", "attention", &["decision"]),
    registered("attention.closed", "attention", &["reason"]),
    registered("attention.reopened", "attention", &[]),
    registered("device.paired", "device", &["name"]),
    registered("device.revoked", "device", &[]),
    registered("notice.opened", "notice", &["kind", "summary", "device"]),
    registered("notice.closed", "notice", &["reason", "by", "fromDevice"]),
    registered("notice.reopened", "notice", &["by", "fromDevice"]),
    registered("lease.granted", "terminal", &["attachmentId", "epoch"]),
];

/// The event types the work layer records: its tasks and who works on them, and its projects. The
/// work layer registers them, not the core; they are here because a client is sent them as it is
/// sent the core's. Only the work layer, through its `Layer.events`, this crate's schema and
/// the readers of its fixtures, and test stand-ins for the work layer name them: the daemon's and
/// the store's product code never does, so the core stays blind to which layer runs.
pub const WORK_EVENT_KINDS: &[EventKind] = &[
    of_work(
        "task.created",
        "task",
        &["title", "ownerAgentId", "parentTaskId", "delegatedFrom"],
    ),
    of_work("task.finished", "task", &["outcome"]),
    of_work("task.reopened", "task", &["ownerAgentId", "delegatedFrom"]),
    of_work(
        "task.owner_changed",
        "task",
        &["ownerAgentId", "delegatedFrom"],
    ),
    of_work("task.noted", "task", &["role"]),
    of_work("task.set", "task", &["waitsOn", "putOff"]),
    of_work("task.linked", "task", &["id"]),
    of_work("task.unlinked", "task", &["id"]),
    of_work(
        "assignment.granted",
        "assignment",
        &["taskId", "agentId", "role", "parentAssignmentId"],
    ),
    of_work("assignment.ended", "assignment", &["reason"]),
    of_work("project.created", "project", &["name", "folder"]),
    of_work("project.folder_changed", "project", &["folder"]),
    of_work("project.prefix_chosen", "project", &["prefix"]),
    of_work("project.worktrees_set", "project", &["worktrees"]),
    of_work("project.moved", "project", &["before"]),
    of_work("project.forgotten", "project", &[]),
];

/// The core's registered type named `name`.
pub fn event_kind(name: &str) -> Option<&'static EventKind> {
    EVENT_KINDS.iter().find(|kind| kind.name == name)
}

/// Every event type a client is sent: the core's, then the work layer's. For the schema of a frame
/// and what reads frames as a client does; the daemon's and the store's product code never call
/// it, as they know only the core's types and those their layers register.
pub fn sent_kinds() -> impl Iterator<Item = &'static EventKind> {
    EVENT_KINDS.iter().chain(WORK_EVENT_KINDS)
}

/// One event, as the stream sends it.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "schema",
    derive(schemars::JsonSchema),
    schemars(rename = "EventEnvelope")
)]
#[serde(remote = "Event", rename_all = "camelCase")]
pub struct Event {
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::EventId"))]
    pub id: u64,
    pub ts: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub entity_type: String,
    pub entity_id: String,
    pub actor: String,
    #[serde(deserialize_with = "Option::deserialize")]
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<crate::schema::EventId>")
    )]
    pub causation_id: Option<u64>,
    #[serde(deserialize_with = "Option::deserialize")]
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<String>"))]
    pub correlation_id: Option<String>,
    #[serde(deserialize_with = "bazhen_json::value")]
    pub payload: serde_json::Value,
}

/// A payload may hold a brief, a note or mail: it is never shown, and the event's kind names it.
impl std::fmt::Debug for Event {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Event")
            .field("id", &self.id)
            .field("ts", &self.ts)
            .field("kind", &self.kind)
            .field("entity_type", &self.entity_type)
            .field("entity_id", &self.entity_id)
            .field("actor", &self.actor)
            .field("causation_id", &self.causation_id)
            .field("correlation_id", &self.correlation_id)
            .field("payload", &format_args!("<withheld>"))
            .finish()
    }
}

/// A text frame the daemon sends on `/v1/events`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "schema",
    derive(schemars::JsonSchema),
    schemars(rename = "EventEnvelopeFrame")
)]
#[serde(remote = "EventFrame", tag = "type", rename_all = "lowercase")]
pub enum EventFrame {
    Event {
        event: Event,
    },
    /// The cursor can't be resumed: read `/v1/state` again, and resume from its cursor.
    Reset {
        reason: ResetReason,
    },
}

/// A text frame a client sends on `/v1/events`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "ClientEventFrame", tag = "type", rename_all = "lowercase")]
pub enum ClientEventFrame {
    /// Whether the client's page is in sight.
    Visibility { visible: bool },
}

/// The query that opens `/v1/events`: the client's protocol version, and the cursor `/v1/state`
/// or the last event it saw gave it. The stream resumes after `after`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "EventStreamQuery")]
pub struct EventStreamQuery {
    #[cfg_attr(feature = "schema", schemars(length(min = 1)))]
    pub epoch: String,
    #[cfg_attr(feature = "schema", schemars(regex(pattern = r"^\d+$")))]
    pub after: String,
}

impl EventStreamQuery {
    /// The query a stream's URL carries, as `/v1/events` reads it: a name given twice takes its
    /// last value, as `Object.fromEntries` does in the web client, and other names are ignored.
    /// `epoch` must be non-empty and `after` ASCII digits only, as the schema says; `after` stays
    /// text, since what a number past the largest id means is the store's to say.
    #[must_use]
    pub fn parse(query: &[(String, String)]) -> Option<Self> {
        let last = |name: &str| {
            query
                .iter()
                .rev()
                .find(|(key, _)| key == name)
                .map(|(_, value)| value.as_str())
        };
        let epoch = last("epoch").filter(|epoch| !epoch.is_empty())?;
        let after = last("after")
            .filter(|after| !after.is_empty() && after.bytes().all(|b| b.is_ascii_digit()))?;
        Some(Self {
            epoch: epoch.to_owned(),
            after: after.to_owned(),
        })
    }
}

/// The largest frame a client sends on `/v1/events`, which carries only whether its page is seen.
pub const EVENT_FRAME_MAX_BYTES: usize = 1024;

/// A page in sight says so this often on its event stream; one silent for twice as long counts as
/// out of sight.
pub const VISIBILITY_HEARTBEAT_MS: u64 = 30_000;

/// The payload of `task.created`, in the order the TypeScript daemon writes it.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "TaskCreated", rename_all = "camelCase")]
pub struct TaskCreated {
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::TaskTitle"))]
    pub title: String,
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::TaskBrief"))]
    pub brief: String,
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<AgentId>")
    )]
    pub owner_agent_id: Option<AgentId>,
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<TaskId>"))]
    pub parent_task_id: Option<TaskId>,
    /// The assignment an agent delegated it under; null when delegated as the parent's owner, and
    /// absent from a daemon from before the field.
    #[serde(
        default,
        skip_serializing_if = "Nullable::is_absent",
        deserialize_with = "Nullable::present"
    )]
    pub delegated_from: Nullable<AssignmentId>,
}

/// A brief is text an agent is told: it shows only how long it is.
impl std::fmt::Debug for TaskCreated {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TaskCreated")
            .field("title", &self.title)
            .field("brief", &self.brief.len())
            .field("owner_agent_id", &self.owner_agent_id)
            .field("parent_task_id", &self.parent_task_id)
            .field("delegated_from", &self.delegated_from)
            .finish()
    }
}

/// The payload of `device.paired`: never the token, its hash or the code it was paired with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "DevicePaired")]
pub struct DevicePaired {
    pub name: String,
}

/// The payload of `device.revoked`, which is empty.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "DeviceRevoked")]
pub struct DeviceRevoked {}

/// The payload of `notice.opened`, in the order the TypeScript daemon writes it.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "NoticeOpened")]
pub struct NoticeOpened {
    pub kind: String,
    pub summary: String,
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<NoticeDevice>")
    )]
    pub device: Option<NoticeDevice>,
}

/// A summary may quote what raised the notice: it shows only how long it is.
impl std::fmt::Debug for NoticeOpened {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NoticeOpened")
            .field("kind", &self.kind)
            .field("summary", &self.summary.len())
            .field("device", &self.device)
            .finish()
    }
}

/// The payload of `notice.closed`. `from_device` is the paired device that closed it; from the
/// socket it is advisory: the device whose shell the call came from, as its environment claimed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "NoticeClosed", rename_all = "camelCase")]
pub struct NoticeClosed {
    pub reason: NoticeCloseReason,
    pub by: NoticeCloser,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "DeviceId"))]
    pub from_device: Option<DeviceId>,
}

/// The payload of `notice.reopened`, which says who opened it again as `notice.closed` says who
/// dismissed it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "NoticeReopened", rename_all = "camelCase")]
pub struct NoticeReopened {
    pub by: NoticeReopener,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "DeviceId"))]
    pub from_device: Option<DeviceId>,
}

/// The payload of `environment.harness_version`: a harness's own server answers on a version
/// other than the last one recorded, as after a Codex self-update.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "EnvironmentHarnessVersion")]
pub struct EnvironmentHarnessVersion {
    pub harness: HarnessId,
    #[cfg_attr(feature = "schema", schemars(length(min = 1)))]
    pub version: String,
    /// `None` for the first version recorded.
    #[serde(deserialize_with = "Option::deserialize")]
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<String>"))]
    pub previous: Option<String>,
}

/// The payload of `environment.registered`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "EnvironmentRegistered")]
pub struct EnvironmentRegistered {
    pub kind: EnvironmentKind,
}

/// A runtime incarnation as an event records it: the runtime, and where it keeps the terminal,
/// every value a string, in the order the runtime wrote them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "RuntimeRefPayload")]
pub struct RuntimeRefPayload {
    pub runtime: String,
    pub locator: Record<String>,
}

/// The payload of `terminal.opened`, in the order the TypeScript daemon writes it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "TerminalOpened", rename_all = "camelCase")]
pub struct TerminalOpened {
    pub environment_id: EnvironmentId,
    pub cwd: String,
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<AgentId>")
    )]
    pub linked_agent_id: Option<AgentId>,
    /// The theme it is opened for, when one was named.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "TuiTheme"))]
    pub theme: Option<TuiTheme>,
    /// The lost shell it was opened to restart.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "TerminalId"))]
    pub restart_of: Option<TerminalId>,
    /// The runtime its terminal is created on; absent from an older daemon.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "String", length(min = 1)))]
    pub runtime: Option<String>,
}

/// The payload of `terminal.running` and of `terminal.process_adopted`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "TerminalIncarnation", rename_all = "camelCase")]
pub struct TerminalIncarnation {
    pub runtime_ref: RuntimeRefPayload,
}

/// Why a terminal failed: its runtime refused it, or the daemon died while opening it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum TerminalFailedReason {
    OpenRejected,
    DaemonRestart,
}

/// The payload of `terminal.failed`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "TerminalFailed")]
pub struct TerminalFailed {
    pub reason: TerminalFailedReason,
}

/// Why a terminal closed: the user closed it, its shell exited, the agent it was linked to
/// closed, or a new shell replaced the lost one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum TerminalClosedReason {
    User,
    Exited,
    AgentClosed,
    Restarted,
}

/// The payload of `terminal.closed`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "TerminalClosed")]
pub struct TerminalClosed {
    pub reason: TerminalClosedReason,
}

/// The payload of `terminal.foreground_changed`: what runs in the shell's foreground, by name, or
/// `None` at its prompt.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "TerminalForegroundChanged")]
pub struct TerminalForegroundChanged {
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<String>", length(max = crate::shells::PROGRAM_NAME_MAX))
    )]
    pub command: Option<String>,
}

/// The payload of `terminal.cwd_changed`: the directory the shell was seen in, once it differs
/// from the one last seen.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "TerminalCwdChanged")]
pub struct TerminalCwdChanged {
    pub cwd: String,
}

/// The payload of `terminal.needs_restart`: the versions the terminal's holder speaks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "TerminalNeedsRestart")]
pub struct TerminalNeedsRestart {
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::HolderVersionList")
    )]
    pub protocol: Vec<String>,
}

/// The payload of `terminal.renamed`: the name the user gave, or `None` once taken away.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "TerminalRenamed")]
pub struct TerminalRenamed {
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<String>"))]
    pub name: Option<String>,
}

/// The payload of `terminal.theme_changed`: the theme a running terminal is drawn in from now on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "TerminalThemeChanged")]
pub struct TerminalThemeChanged {
    pub theme: TuiTheme,
}

/// The payload of `terminal.lost`, `terminal.closing`, `terminal.restart_cleared` and
/// `terminal.unlinked`, which is empty.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "TerminalNoted")]
pub struct TerminalNoted {}

/// The payload of `agent.lost`, `agent.respawn_requested`, `agent.closing`, `agent.closed`,
/// `mailbox.emitted`, `mailbox.delivered`, `attention.reopened` and `project.forgotten`, which is
/// empty.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "Noted")]
pub struct Noted {}

/// The payload of `project.created`: its name and the folder its agents start in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "FolderNamed")]
pub struct FolderNamed {
    pub name: String,
    pub folder: String,
}

/// The payload of `project.folder_changed`: the folder its agents start in from now on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "FolderChanged")]
pub struct FolderChanged {
    pub folder: String,
}

/// The payload of `project.prefix_chosen`: the letters its new tasks' short ids start with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "PrefixChosen")]
pub struct PrefixChosen {
    pub prefix: String,
}

/// The payload of `project.worktrees_set`: whether an agent started on a task in it gets a git
/// worktree from now on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "WorktreesSet")]
pub struct WorktreesSet {
    pub worktrees: bool,
}

/// The payload of `project.moved`: the project it now comes right before in the human's order, or
/// none where it comes last.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "PlaceChanged")]
pub struct PlaceChanged {
    #[serde(deserialize_with = "Option::deserialize")]
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<String>"))]
    pub before: Option<String>,
}

/// The payload of `attachment.started`: a view of a terminal, watching or driving it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "AttachmentStarted", rename_all = "camelCase")]
pub struct AttachmentStarted {
    pub terminal_id: TerminalId,
    pub mode: AttachmentMode,
}

/// Why an attachment ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum AttachmentEndReason {
    ClientClosed,
    TerminalClosed,
    AttachFailed,
    DaemonRestart,
    Disconnected,
    EvictedSlow,
    TimedOut,
    Replaced,
}

/// The payload of `attachment.ended`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "AttachmentEnded")]
pub struct AttachmentEnded {
    pub reason: AttachmentEndReason,
}

/// The payload of `lease.granted`: the attachment that now drives the terminal, and the epoch its
/// input is typed under, higher than any granted on the terminal before.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "LeaseGranted", rename_all = "camelCase")]
pub struct LeaseGranted {
    pub attachment_id: AttachmentId,
    #[cfg_attr(feature = "schema", schemars(range(min = 1)))]
    pub epoch: u64,
}

crate::object::objects!(
    Event,
    EventFrame,
    ClientEventFrame,
    EventStreamQuery,
    TaskCreated,
    DevicePaired,
    DeviceRevoked,
    NoticeOpened,
    NoticeClosed,
    NoticeReopened,
    EnvironmentHarnessVersion,
    EnvironmentRegistered,
    RuntimeRefPayload,
    TerminalOpened,
    TerminalIncarnation,
    TerminalFailed,
    TerminalClosed,
    TerminalForegroundChanged,
    TerminalCwdChanged,
    TerminalNeedsRestart,
    TerminalRenamed,
    TerminalThemeChanged,
    TerminalNoted,
    Noted,
    FolderNamed,
    FolderChanged,
    PrefixChosen,
    WorktreesSet,
    PlaceChanged,
    AttachmentStarted,
    AttachmentEnded,
    LeaseGranted,
);

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::{
        EVENT_KINDS, Event, EventFrame, EventStreamQuery, HumanActor, NoticeOpened, TaskCreated,
        WORK_EVENT_KINDS,
    };

    #[test]
    fn names_the_human_user_in_the_core_s_events_and_human_in_the_work_layer_s_as_the_core_did() {
        let named = |kinds: &[super::EventKind]| -> Vec<&str> {
            let mut names: Vec<&str> = kinds.iter().map(|kind| kind.human.as_str()).collect();
            names.dedup();
            names
        };
        assert_eq!(
            (named(EVENT_KINDS), named(WORK_EVENT_KINDS)),
            (vec!["user"], vec!["human"])
        );
        assert_eq!(
            [HumanActor::User, HumanActor::Human].map(HumanActor::as_str),
            ["user", "human"]
        );
    }
    use crate::redaction::hides_the_secret;

    #[test]
    fn a_task_created_keeps_its_delegated_from_absent_null_or_a_value_as_it_came() {
        let base = json!({
            "title": "Port events",
            "brief": "b",
            "ownerAgentId": null,
            "parentTaskId": null,
        });
        let with = |from: Option<Value>| {
            let mut payload = base.clone();
            if let Some(from) = from {
                payload["delegatedFrom"] = from;
            }
            payload
        };
        for payload in [
            with(None),
            with(Some(Value::Null)),
            with(Some(json!("asgn_0190c3b2a1d47a3b8c1d2e3f4a5b6c7d"))),
        ] {
            let decoded: TaskCreated = serde_json::from_value(payload.clone()).unwrap();
            assert_eq!(serde_json::to_value(&decoded).unwrap(), payload);
        }
    }

    #[test]
    fn an_event_payload_keyed_like_serde_json_raw_value_is_that_object() {
        let payload = json!({ "$serde_json::private::RawValue": r#"{"a":1}"# });
        let frame = json!({
            "type": "event",
            "event": {
                "id": 1,
                "ts": "2026-12-07T00:00:00.000Z",
                "type": "task.noted",
                "entityType": "task",
                "entityId": "task_1",
                "actor": "user",
                "causationId": null,
                "correlationId": null,
                "payload": payload,
            },
        });
        let read: EventFrame =
            crate::wire::from_slice(&serde_json::to_vec(&frame).unwrap()).unwrap();
        assert_eq!(serde_json::to_value(&read).unwrap(), frame);
    }

    /// `EventStreamQuery`'s rules as its published schema states them: the fields it requires, the
    /// shortest `epoch`, and the pattern `after` matches. The pattern is an ECMAScript one, whose
    /// `\d` is ASCII only, so it is compiled without Unicode.
    struct Published {
        required: Vec<String>,
        epoch_min_chars: usize,
        after: regex_automata::meta::Regex,
    }

    fn published() -> Published {
        let schema = serde_json::to_value(
            crate::schema::generator().into_root_schema_for::<EventStreamQuery>(),
        )
        .unwrap();
        let property = |name: &str| schema["properties"][name].clone();
        let pattern = property("after")["pattern"].as_str().unwrap().to_owned();
        Published {
            required: serde_json::from_value(schema["required"].clone()).unwrap(),
            epoch_min_chars: usize::try_from(property("epoch")["minLength"].as_u64().unwrap())
                .unwrap(),
            after: regex_automata::meta::Regex::builder()
                .syntax(
                    regex_automata::util::syntax::Config::new()
                        .unicode(false)
                        .utf8(false),
                )
                .build(&pattern)
                .unwrap(),
        }
    }

    fn pairs(query: &[(&str, &str)]) -> Vec<(String, String)> {
        query
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect()
    }

    /// Whether the schema takes the query once a repeated name is read as its last value.
    fn schema_takes(published: &Published, query: &[(String, String)]) -> bool {
        let last = |name: &str| {
            query
                .iter()
                .rev()
                .find(|(key, _)| key == name)
                .map(|(_, value)| value.as_str())
        };
        let (epoch, after) = (last("epoch"), last("after"));
        let present =
            |name: &str| published.required.iter().all(|r| r != name) || last(name).is_some();
        present("epoch")
            && present("after")
            && epoch.is_none_or(|epoch| epoch.chars().count() >= published.epoch_min_chars)
            && after.is_none_or(|after| published.after.is_match(after))
    }

    #[test]
    fn the_schema_requires_both_names_and_has_a_pattern_that_takes_only_ascii_digits() {
        let published = published();
        assert_eq!(
            {
                let mut required = published.required.clone();
                required.sort();
                required
            },
            ["after", "epoch"]
        );
        let takes = |after: &str| {
            EventStreamQuery::parse(&pairs(&[("epoch", "e"), ("after", after)])).is_some()
        };
        for after in ["0", "41", "007"] {
            assert!(published.after.is_match(after), "{after}");
            assert!(takes(after), "{after}");
        }
        for after in ["", "-1", "+1", "1.0", "1 ", "\u{0661}", "\u{ff11}", "1\n"] {
            assert!(!published.after.is_match(after), "{after:?}");
            assert!(!takes(after), "{after:?}");
        }
    }

    #[test]
    fn reads_a_query_as_the_last_of_each_name_and_refuses_what_the_schema_refuses() {
        let query = EventStreamQuery::parse(&pairs(&[
            ("epoch", "a"),
            ("after", "1"),
            ("after", "2"),
            ("v", "9"),
        ]));
        assert_eq!(
            query,
            Some(EventStreamQuery {
                epoch: "a".to_owned(),
                after: "2".to_owned()
            })
        );
        for refused in [
            pairs(&[("after", "1")]),
            pairs(&[("epoch", "e")]),
            pairs(&[("epoch", ""), ("after", "1")]),
            pairs(&[("epoch", "e"), ("after", "")]),
            pairs(&[("epoch", "e"), ("after", "-1")]),
            pairs(&[("epoch", "e"), ("after", "1"), ("after", "x")]),
            pairs(&[("epoch", "e"), ("after", "\u{0661}")]),
        ] {
            assert_eq!(EventStreamQuery::parse(&refused), None, "{refused:?}");
        }
    }

    proptest::proptest! {
        #[test]
        fn takes_a_query_exactly_when_the_published_schema_does(
            query in proptest::collection::vec(
                (
                    proptest::sample::select(vec!["epoch", "after", "v"]),
                    proptest::string::string_regex("[0-9a-z+ \\-\u{0661}\u{ff11}\n]{0,4}").unwrap(),
                ),
                0..5,
            ),
        ) {
            let query: Vec<(String, String)> =
                query.into_iter().map(|(k, v)| (k.to_owned(), v)).collect();
            proptest::prop_assert_eq!(
                EventStreamQuery::parse(&query).is_some(),
                schema_takes(&published(), &query),
                "{:?}",
                query
            );
        }
    }

    #[test]
    fn an_event_never_shows_its_payload() {
        let value: Event = serde_json::from_str(
            r#"{
                "id": 100,
                "ts": "2026-11-16T12:00:00.000Z",
                "type": "task.created",
                "entityType": "task",
                "entityId": "task_0190c3b2a1d47a3b8c1d2e3f4a5b6c7d",
                "actor": "user",
                "causationId": null,
                "correlationId": null,
                "payload": {"brief": "export TOKEN=s3cret"}
            }"#,
        )
        .unwrap();
        hides_the_secret(&value, &["payload: <withheld>", "task.created"]);
    }

    #[test]
    fn a_created_task_shows_how_long_its_brief_is_but_never_the_brief() {
        let value: TaskCreated = serde_json::from_str(
            r#"{
                "title": "Port events",
                "brief": "export TOKEN=s3cret",
                "ownerAgentId": null,
                "parentTaskId": null,
                "delegatedFrom": null
            }"#,
        )
        .unwrap();
        hides_the_secret(&value, &["brief: 19", "Port events"]);
    }

    #[test]
    fn an_opened_notice_shows_how_long_its_summary_is_but_never_the_summary() {
        let value: NoticeOpened = serde_json::from_str(
            r#"{"kind": "device_paired", "summary": "export TOKEN=s3cret", "device": null}"#,
        )
        .unwrap();
        hides_the_secret(&value, &["summary: 19", "device_paired"]);
    }
}
