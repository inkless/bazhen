//! Mail between agents, its states, and the items agents raise for the human.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::ids::{AgentId, AttentionId, HostId, MessageId, ObservedId};
use crate::mail_events::{ApprovalDecision, AwayRefused, AwayState};
use crate::names::{AgentName, AgentRef, ComputerName, Refused};
use crate::views::ObservedRow;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum MailboxState {
    Queued,
    Offered,
    Emitted,
    Seen,
    QueuedInCodex,
    Delivered,
    Undeliverable,
}

impl MailboxState {
    /// Where a waiting sender stops: the agent has the message in a prompt it read, or will never
    /// get it.
    pub fn settled(self) -> bool {
        matches!(self, Self::Seen | Self::Delivered | Self::Undeliverable)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Offered => "offered",
            Self::Emitted => "emitted",
            Self::Seen => "seen",
            Self::QueuedInCodex => "queued_in_codex",
            Self::Delivered => "delivered",
            Self::Undeliverable => "undeliverable",
        }
    }
}

/// The longest a sender may wait on its messages, in milliseconds.
pub const MESSAGE_WAIT_MAX_MS: u64 = 600_000;

/// The most messages one wait is on.
pub const MESSAGE_WAIT_MAX_MESSAGES: usize = 100;

/// The largest hook reply body a hook client takes; it fails open on a larger one.
pub const HOOK_REPLY_MAX_BYTES: usize = 1 << 20;

/// The hook client's own contract, apart from the build's protocol: a hook already running in an
/// agent's session outlives a daemon upgrade, so it keeps working while the major is the same.
/// Within a major, [`HookRequest`] and [`HookReply`] change only by addition, never renaming,
/// removing or tightening what has shipped, and the minor is bumped with each addition.
pub const HOOK_PROTOCOL_VERSION: &str = "1.0";

/// The `Content-Type` of a framed [`HookReply`].
pub const HOOK_REPLY_TYPE: &str = "application/vnd.bazhen.hook-reply";

/// A protocol's version, `<major>.<minor>`: the rule bazhen-holder-proto's `ProtocolVersion::new`
/// holds the holder's version to.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct ProtocolVersion(String);

impl ProtocolVersion {
    pub fn parse(text: &str) -> Option<Self> {
        let (major, minor) = text.split_once('.')?;
        let digits = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
        (digits(major) && digits(minor)).then(|| Self(text.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// What the hook client sends for every hook a harness runs, over the daemon's Unix socket
/// (foundation-design §5.6).
#[derive(Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "HookRequest", rename_all = "camelCase")]
pub struct HookRequest {
    pub protocol_version: ProtocolVersion,
    pub agent_id: AgentId,
    pub event: HookEvent,
    #[serde(deserialize_with = "crate::js_number::whole_signed")]
    pub pid: i64,
    #[serde(deserialize_with = "crate::js_number::whole_signed")]
    pub ppid: i64,
    /// The harness's own hook input, any JSON, null included: its text as the client sent it,
    /// which the harness's adapter reads as `JSON.parse` would. A lone surrogate's escape and any
    /// depth pass through, where reading it here as a value would refuse them.
    // The empty description keeps the doc out of the schema, which stays `true`: as an object
    // with a description and no type, the zod writer would refuse it.
    #[cfg_attr(
        feature = "schema",
        schemars(with = "serde_json::Value", description = "")
    )]
    pub payload: Box<serde_json::value::RawValue>,
}

/// A hook's payload is the harness's JSON, which may quote a prompt or a tool's input: it shows
/// only how long it is.
impl std::fmt::Debug for HookRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HookRequest")
            .field("protocol_version", &self.protocol_version)
            .field("agent_id", &self.agent_id)
            .field("event", &self.event)
            .field("pid", &self.pid)
            .field("ppid", &self.ppid)
            .field("payload", &self.payload.get().len())
            .finish()
    }
}

/// The hook a request is for, as the hook client names it: the harness's event, or `wait`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct HookEvent(String);

impl HookEvent {
    pub fn parse(text: &str) -> Option<Self> {
        (!text.is_empty()).then(|| Self(text.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// One offer of a message, `<message id>-<offer id>`: plain token characters, so every client
/// echoes it verbatim.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct OfferToken(String);

impl OfferToken {
    pub fn parse(text: &str) -> Option<Self> {
        let (message, offer) = text.strip_prefix("msg_")?.split_once('-')?;
        let hex = message.len() == 32
            && message
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
        let plain = (1..=32).contains(&offer.len())
            && offer
                .bytes()
                .all(|b| b.is_ascii_digit() || b.is_ascii_lowercase());
        (hex && plain).then(|| Self(text.to_owned()))
    }

    /// The token for one offer of a message.
    pub fn of(message: &MessageId, offer: &str) -> Option<Self> {
        Self::parse(&format!("{message}-{offer}"))
    }

    /// The id of the message it is an offer of.
    pub fn message(&self) -> &str {
        self.0
            .split_once('-')
            .map_or(self.0.as_str(), |(message, _)| message)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// What the hook client prints and exits with, verbatim; it knows no harness format.
///
/// On the wire it is framed rather than JSON, so a client with no JSON parser can read it byte for
/// byte: `Content-Type` is [`HOOK_REPLY_TYPE`], `Content-Length` is set, `Bazhen-Exit-Code`
/// carries `exit_code`, `Bazhen-Offered` the comma-separated `offered` tokens,
/// `Bazhen-Stdout-Bytes` the UTF-8 length of `stdout`, and the body is `stdout` then `stderr`. A
/// client fails open on anything else, or on a body over [`HOOK_REPLY_MAX_BYTES`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "HookReply", rename_all = "camelCase")]
pub struct HookReply {
    pub exit_code: u8,
    pub stdout: String,
    pub stderr: String,
    /// One token per message this reply hands to the harness, which the client acks once it has
    /// written: the message's id and this offer's own, so an ack names the offer it confirms and a
    /// late one for an earlier offer of the same message confirms nothing.
    pub offered: Vec<OfferToken>,
}

/// A hook's output is the mail it hands an agent: it shows only how long each stream is.
impl std::fmt::Debug for HookReply {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HookReply")
            .field("exit_code", &self.exit_code)
            .field("stdout", &self.stdout.len())
            .field("stderr", &self.stderr.len())
            .field("offered", &self.offered)
            .finish()
    }
}

/// The hook client's word that it wrote a reply's offered messages.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "HookAck", rename_all = "camelCase")]
pub struct HookAck {
    pub agent_id: AgentId,
    pub offered: Vec<OfferToken>,
}

impl TryFrom<String> for ProtocolVersion {
    type Error = Refused;
    fn try_from(value: String) -> Result<Self, Refused> {
        Self::parse(&value).ok_or_else(|| Refused::new("a protocol version", value))
    }
}

impl TryFrom<String> for HookEvent {
    type Error = Refused;
    fn try_from(value: String) -> Result<Self, Refused> {
        Self::parse(&value).ok_or_else(|| Refused::new("a hook event", value))
    }
}

impl TryFrom<String> for OfferToken {
    type Error = Refused;
    fn try_from(value: String) -> Result<Self, Refused> {
        Self::parse(&value).ok_or_else(|| Refused::new("an offer token", value))
    }
}

impl From<ProtocolVersion> for String {
    fn from(version: ProtocolVersion) -> Self {
        version.0
    }
}

impl From<HookEvent> for String {
    fn from(event: HookEvent) -> Self {
        event.0
    }
}

impl From<OfferToken> for String {
    fn from(token: OfferToken) -> Self {
        token.0
    }
}

impl fmt::Display for OfferToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[cfg(feature = "schema")]
impl schemars::JsonSchema for ProtocolVersion {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "ProtocolVersion".into()
    }

    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({ "type": "string", "pattern": "^[0-9]+\\.[0-9]+$" })
    }
}

#[cfg(feature = "schema")]
impl schemars::JsonSchema for HookEvent {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "HookEvent".into()
    }

    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({ "type": "string", "minLength": 1 })
    }
}

#[cfg(feature = "schema")]
impl schemars::JsonSchema for OfferToken {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "OfferToken".into()
    }

    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "type": "string",
            "pattern": "^msg_[0-9a-f]{32}-[0-9a-z]{1,32}$",
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "Message", rename_all = "camelCase")]
pub struct Message {
    pub id: MessageId,
    pub agent_id: AgentId,
    pub state: MailboxState,
}

/// Who wrote a message: the human, an agent, Bazhen itself, as a task verb tells an agent what
/// happened, or an agent of another computer. `unknown` for mail from before senders were kept that no agent sent, which may be
/// the human's or Bazhen's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "MessageSender", tag = "kind", rename_all = "lowercase")]
pub enum MessageSender {
    Human,
    Agent {
        #[serde(rename = "agentId")]
        agent_id: AgentId,
    },
    Bazhen,
    /// By that computer's word, which is never that the human wrote it.
    Away {
        computer: HostId,
        /// What that computer went by here as the message came.
        on: ComputerName,
        #[serde(rename = "agentId")]
        agent_id: AgentId,
        /// Absent for an agent from before agents had names.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "schema", schemars(with = "AgentName"))]
        name: Option<AgentName>,
    },
    Unknown,
}

/// A message to or from one agent, as its screen shows it: who wrote it, their words, where it
/// stands and when. Only the user's own clients read it.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "AgentMessage", rename_all = "camelCase")]
pub struct AgentMessage {
    pub id: MessageId,
    /// The agent it was sent to.
    pub to: AgentId,
    pub sender: MessageSender,
    /// What the sender wrote: an agent's own words, without the lines naming it and the quoting
    /// that went to its reader.
    pub text: String,
    pub state: MailboxState,
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Timestamp"))]
    pub sent_at: String,
    /// When it was first seen by the agent, delivered, or given up on; null while it is on its
    /// way, again too when it was seen but goes back to the queue.
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<crate::schema::Timestamp>")
    )]
    pub settled_at: Option<String>,
    /// The item for the human that the human answered with it; absent when it answers none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "AttentionId"))]
    pub answers: Option<AttentionId>,
}

impl fmt::Debug for AgentMessage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self {
            id,
            to,
            sender,
            text: _,
            state,
            sent_at,
            settled_at,
            answers,
        } = self;
        f.debug_struct("AgentMessage")
            .field("id", id)
            .field("to", to)
            .field("sender", sender)
            .field("text", &"…")
            .field("state", state)
            .field("sent_at", sent_at)
            .field("settled_at", settled_at)
            .field("answers", answers)
            .finish()
    }
}

/// The most messages a page of `GET /v1/agents/{id}/messages` has.
pub const MESSAGES_PAGE: usize = 40;

/// A message an agent sent or was sent, by the way it went.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(
    remote = "ListedMessage",
    tag = "went",
    content = "message",
    rename_all = "snake_case"
)]
pub enum ListedMessage {
    /// Through the agent's mailbox.
    Mailed(AgentMessage),
    /// Through its harness's own channel.
    Observed(ObservedRow),
    /// To an agent of another computer. One from there came through the mailbox.
    Away(AwayMessage),
}

/// A message an agent sent to one of another computer, as its screen shows it.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "AwayMessage", rename_all = "camelCase")]
pub struct AwayMessage {
    pub id: MessageId,
    /// What that computer went by as the message was written.
    pub on: ComputerName,
    /// The agent's name there, or its id where it has none, or what the sender wrote until that
    /// computer has said who it is.
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub to: AgentRef,
    pub text: String,
    pub state: AwayState,
    /// Why it wasn't taken; absent where it was, or still may be.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "AwayRefused"))]
    pub refused: Option<AwayRefused>,
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Timestamp"))]
    pub sent_at: String,
}

/// Its text is mail: it shows only how long it is.
impl fmt::Debug for AwayMessage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AwayMessage")
            .field("id", &self.id)
            .field("on", &self.on)
            .field("to", &self.to)
            .field("text", &self.text.len())
            .field("state", &self.state)
            .field("refused", &self.refused)
            .field("sent_at", &self.sent_at)
            .finish()
    }
}

/// `GET /v1/agents/{id}/messages`: a page of the messages to and from the agent, whichever way each
/// went, the newest first. One nobody knows the sender of is left out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "AgentMessagesResponse")]
pub struct AgentMessagesResponse {
    #[cfg_attr(feature = "schema", schemars(length(max = MESSAGES_PAGE)))]
    pub messages: Vec<ListedMessage>,
    /// How many there are, on this page or not.
    pub count: u64,
    /// What `before` takes for the page after this one; null at the end.
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<u64>"))]
    pub next: Option<u64>,
}

/// A message one agent sent another through its harness's own channel.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "ObservedMessage")]
pub struct ObservedMessage {
    pub id: ObservedId,
    pub from: AgentId,
    pub to: AgentId,
    pub summary: String,
    pub accepted: bool,
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Timestamp"))]
    pub at: String,
}

/// A summary quotes the message an agent sent: it shows only how long it is.
impl std::fmt::Debug for ObservedMessage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ObservedMessage")
            .field("id", &self.id)
            .field("from", &self.from)
            .field("to", &self.to)
            .field("summary", &self.summary.len())
            .field("accepted", &self.accepted)
            .field("at", &self.at)
            .finish()
    }
}

/// `GET /v1/observed-messages/{id}`: what one agent sent another through its harness's own channel,
/// whole, for the human alone.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "ObservedTextResponse")]
pub struct ObservedTextResponse {
    pub text: String,
    /// Whether it was longer than is kept, so its end is missing.
    pub cut: bool,
}

/// What an agent sent is mail: it shows only how long it is.
impl std::fmt::Debug for ObservedTextResponse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ObservedTextResponse")
            .field("text", &self.text.len())
            .field("cut", &self.cut)
            .finish()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "lowercase")]
pub enum AttentionState {
    Open,
    Closed,
}

impl AttentionState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Closed => "closed",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum AttentionCloseReason {
    Answered,
    AnsweredInTui,
    TimedOut,
    Superseded,
    AgentClosed,
    Stale,
    Replied,
    Dismissed,
    Resent,
}

impl AttentionCloseReason {
    pub const ALL: [Self; 9] = [
        Self::Answered,
        Self::AnsweredInTui,
        Self::TimedOut,
        Self::Superseded,
        Self::AgentClosed,
        Self::Stale,
        Self::Replied,
        Self::Dismissed,
        Self::Resent,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Answered => "answered",
            Self::AnsweredInTui => "answered_in_tui",
            Self::TimedOut => "timed_out",
            Self::Superseded => "superseded",
            Self::AgentClosed => "agent_closed",
            Self::Stale => "stale",
            Self::Replied => "replied",
            Self::Dismissed => "dismissed",
            Self::Resent => "resent",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AttentionKind {
    Approval,
    Question,
    Failed,
    Undeliverable,
    /// The work layer's kind, which the core no longer raises: the POC's closed enum reads it, so
    /// it leaves the wire with the POC, as `StateSnapshot.tasks` does.
    Escalation,
    /// The work layer's kind, which the core no longer raises: the POC's closed enum reads it, so
    /// it leaves the wire with the POC, as `StateSnapshot.tasks` does.
    TaskDone,
    StuckStarting,
    /// A kind added after this build, kept as the daemon named it, so the whole answer it came in
    /// still reads and is written out again unchanged.
    #[serde(untagged)]
    Unknown(String),
}

impl AttentionKind {
    /// Every kind this build knows: all but `Unknown`.
    pub const KNOWN: [Self; 7] = [
        Self::Approval,
        Self::Question,
        Self::Failed,
        Self::Undeliverable,
        Self::Escalation,
        Self::TaskDone,
        Self::StuckStarting,
    ];

    /// The kinds the core raises: every known kind but `escalation`, which the work layer raises,
    /// and `task_done`, which it raised in earlier builds. Both leave the wire with the POC.
    pub const CORE: [Self; 5] = [
        Self::Approval,
        Self::Question,
        Self::Failed,
        Self::Undeliverable,
        Self::StuckStarting,
    ];

    /// The kind's name, as it is stored and written.
    pub fn as_str(&self) -> &str {
        match self {
            Self::Approval => "approval",
            Self::Question => "question",
            Self::Failed => "failed",
            Self::Undeliverable => "undeliverable",
            Self::Escalation => "escalation",
            Self::TaskDone => "task_done",
            Self::StuckStarting => "stuck_starting",
            Self::Unknown(name) => name,
        }
    }
}

/// The protocol's kinds, closed: `Unknown` lets this build read a newer daemon's answer, and the
/// protocol names no such kind.
#[cfg(feature = "schema")]
impl schemars::JsonSchema for AttentionKind {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "AttentionKind".into()
    }

    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        let names: Vec<&str> = Self::KNOWN.iter().map(Self::as_str).collect();
        schemars::json_schema!({ "type": "string", "enum": names })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "lowercase")]
pub enum AttentionAction {
    Allow,
    Deny,
    Reply,
    Resend,
    Dismiss,
}

/// A question of an item, with the answers its asker offers the human to pick from.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "AskedQuestion", rename_all = "camelCase")]
pub struct AskedQuestion {
    /// The question itself; null where the item's summary is it.
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<String>"))]
    pub question: Option<String>,
    pub options: Vec<AnswerOption>,
    /// Whether more than one may be picked.
    pub many: bool,
    /// Whether only what it offers answers it, and no words of the human's own.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub picks_only: bool,
}

/// An answer the human may pick.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "AnswerOption", rename_all = "camelCase")]
pub struct AnswerOption {
    /// The answer, as its asker is told it was picked.
    pub label: String,
    /// What picking it means, where the asker says.
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<String>"))]
    pub why: Option<String>,
    /// The one the asker recommends.
    pub recommended: bool,
}

/// A question may quote what an agent works on: it shows only how long its texts are.
impl fmt::Debug for AskedQuestion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AskedQuestion")
            .field("question", &self.question.as_ref().map(String::len))
            .field("options", &self.options)
            .field("many", &self.many)
            .field("picks_only", &self.picks_only)
            .finish()
    }
}

/// As [`AskedQuestion`]'s.
impl fmt::Debug for AnswerOption {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AnswerOption")
            .field("label", &self.label.len())
            .field("why", &self.why.as_ref().map(String::len))
            .field("recommended", &self.recommended)
            .finish()
    }
}

/// A field of an [`ApprovalDetail`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub enum ApprovalDetailField {
    Tool,
    Command,
    Path,
    Cwd,
    Files,
    Input,
}

/// The files a permission request would change, a renamed one by both its names.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "ApprovalFiles")]
pub struct ApprovalFiles {
    /// The first of them that fit, each whole.
    pub names: Vec<String>,
    /// How many there are, those not in `names` among them; null where its harness didn't say.
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<u64>"))]
    pub total: Option<u64>,
}

/// A name may hold a secret: only how many there are is said.
impl fmt::Debug for ApprovalFiles {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self { names, total } = self;
        f.debug_struct("ApprovalFiles")
            .field("names", &names.len())
            .field("total", total)
            .finish()
    }
}

/// Something a tool is called with, by its name there.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "ApprovalInput")]
pub struct ApprovalInput {
    pub name: String,
    /// Text as it is, and any other value as JSON.
    pub text: String,
    /// Whether `text` is only the start of it.
    pub cut: bool,
    /// Whether it takes away a guard the tool has otherwise, such as its sandbox.
    pub loosens: bool,
}

/// It may hold a secret, its name too: only how long each is is said.
impl fmt::Debug for ApprovalInput {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self {
            name,
            text,
            cut,
            loosens,
        } = self;
        f.debug_struct("ApprovalInput")
            .field("name", &name.len())
            .field("text", &text.len())
            .field("cut", cut)
            .field("loosens", loosens)
            .finish()
    }
}

/// What a permission request asks to do, as its harness said it. Each field is cut to a length
/// of its own, and `cut` names those that were.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "ApprovalDetail", rename_all = "camelCase")]
pub struct ApprovalDetail {
    /// The harness's name for the tool: Claude Code's, such as `Bash` or `Edit`, Codex's kind of
    /// request, `commandExecution` or `fileChange`, or opencode's action, such as `shell` or `edit`.
    pub tool: String,
    /// The command line it would run.
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<String>"))]
    pub command: Option<String>,
    /// The file or directory it acts on; for a request to change `files`, the directory it asks to
    /// write under from then on, if it asks that.
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<String>"))]
    pub path: Option<String>,
    /// The directory it would run in.
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<String>"))]
    pub cwd: Option<String>,
    /// The files it would change; null for a request that isn't to change files, and for one asked
    /// before the daemon kept them.
    #[serde(default)]
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<ApprovalFiles>")
    )]
    pub files: Option<ApprovalFiles>,
    /// What else the tool is called with, what loosens a guard first; empty for a request asked
    /// before the daemon kept it.
    #[serde(default)]
    pub input: Vec<ApprovalInput>,
    /// Why, in the agent's own words: its claim, never a fact of the request.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<String>"))]
    pub says: Option<String>,
    /// Whether the item's summary says all of `command`, or of `path` where there is none, so that
    /// a screen needn't say it again.
    #[serde(default)]
    pub titled: bool,
    pub cut: Vec<ApprovalDetailField>,
}

/// Only the tool is said: a command or a path may hold a secret.
impl fmt::Debug for ApprovalDetail {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self {
            tool,
            command,
            path,
            cwd,
            files,
            input,
            says,
            titled,
            cut,
        } = self;
        f.debug_struct("ApprovalDetail")
            .field("tool", tool)
            .field("command", &command.as_ref().map(|_| "…"))
            .field("path", &path.as_ref().map(|_| "…"))
            .field("cwd", &cwd.as_ref().map(|_| "…"))
            .field("files", files)
            .field("input", input)
            .field("says", &says.as_ref().map(|_| "…"))
            .field("titled", titled)
            .field("cut", cut)
            .finish()
    }
}

/// Something an agent or a task raised for the human.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "Attention", rename_all = "camelCase")]
pub struct Attention {
    pub id: AttentionId,
    pub agent_id: AgentId,
    pub state: AttentionState,
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<AttentionCloseReason>")
    )]
    pub close_reason: Option<AttentionCloseReason>,
    pub summary: String,
    pub kind: AttentionKind,
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<String>"))]
    pub task_id: Option<String>,
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<MessageId>")
    )]
    pub message_id: Option<MessageId>,
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Timestamp"))]
    pub opened_at: String,
    pub actions: Vec<AttentionAction>,
    /// What an approval asks to do; null for any other kind, for one asked before the daemon
    /// kept it, and for an agent caller.
    #[serde(default)]
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<ApprovalDetail>")
    )]
    pub detail: Option<ApprovalDetail>,
}

/// A summary may quote a tool's input or the mail that raised it: it shows only how long it is.
impl std::fmt::Debug for Attention {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Attention")
            .field("id", &self.id)
            .field("agent_id", &self.agent_id)
            .field("state", &self.state)
            .field("close_reason", &self.close_reason)
            .field("summary", &self.summary.len())
            .field("kind", &self.kind)
            .field("task_id", &self.task_id)
            .field("message_id", &self.message_id)
            .field("opened_at", &self.opened_at)
            .field("actions", &self.actions)
            .field("detail", &self.detail)
            .finish()
    }
}

/// `POST /v1/agents/:id/messages`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "SendMessageRequest", rename_all = "camelCase")]
pub struct SendMessageRequest {
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::IdempotencyKey"))]
    pub idempotency_key: String,
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::MessageBody"))]
    pub body: String,
    /// The other computer whose agent the path names; absent for an agent of this one.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::nullable::optional"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "ComputerName"))]
    pub on: Option<ComputerName>,
}

/// A message's body is mail an agent or the human wrote: it shows only how long it is.
impl std::fmt::Debug for SendMessageRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SendMessageRequest")
            .field("idempotency_key", &self.idempotency_key)
            .field("body", &self.body.len())
            .field("on", &self.on)
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "SendMessageResponse", rename_all = "camelCase")]
pub struct SendMessageResponse {
    pub message_id: MessageId,
    #[cfg_attr(feature = "schema", schemars(with = "Vec<crate::schema::EventId>"))]
    pub event_ids: Vec<u64>,
}

/// `POST /v1/attention/:id/answer`: the decision on an approval, whoever makes it. It names no
/// harness, so anything outside a session can answer as the human does.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[cfg_attr(feature = "schema", schemars(extend("x-bazhen-check" = "reasonOnDenial")))]
#[serde(remote = "AnswerAttentionRequest", rename_all = "camelCase")]
pub struct AnswerAttentionRequest {
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::IdempotencyKey"))]
    pub idempotency_key: String,
    pub decision: ApprovalDecision,
    /// Why the human said no, in words for the agent. Only a denial takes one.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::nullable::optional"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::DenialReason"))]
    pub reason: Option<String>,
}

/// A denial's reason is the human's own words: it shows only how long it is.
impl std::fmt::Debug for AnswerAttentionRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AnswerAttentionRequest")
            .field("idempotency_key", &self.idempotency_key)
            .field("decision", &self.decision)
            .field("reason", &self.reason.as_ref().map(String::len))
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "AnswerAttentionResponse", rename_all = "camelCase")]
pub struct AnswerAttentionResponse {
    #[cfg_attr(feature = "schema", schemars(with = "Vec<crate::schema::EventId>"))]
    pub event_ids: Vec<u64>,
    /// Whether the agent was given the denial's reason; absent when the answer had none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "bool"))]
    pub reason_given: Option<bool>,
}

/// `POST /v1/attention/:id/reply`, to an item that offers `reply`: the answer to its question, or
/// else mail to the agent.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "ReplyAttentionRequest", rename_all = "camelCase")]
pub struct ReplyAttentionRequest {
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::IdempotencyKey"))]
    pub idempotency_key: String,
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::MessageBody"))]
    pub body: String,
    /// The same answer by question, one for each the item `asks` in its order; only for an item
    /// whose harness asked it, which takes them apart.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub answers: Vec<QuestionAnswer>,
}

/// The human's answer to one of an item's questions: what they picked, words of their own, or both.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "QuestionAnswer", rename_all = "camelCase")]
pub struct QuestionAnswer {
    /// The labels of the answers picked, of those the question offers.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub picks: Vec<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::nullable::optional"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::MessageBody"))]
    pub words: Option<String>,
}

/// An answer is what the human wrote and chose: it shows only how long it is.
impl fmt::Debug for QuestionAnswer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("QuestionAnswer")
            .field("picks", &self.picks.len())
            .field("words", &self.words.as_ref().map(String::len))
            .finish()
    }
}

/// A reply's body is mail the human wrote: it shows only how long it is.
impl std::fmt::Debug for ReplyAttentionRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ReplyAttentionRequest")
            .field("idempotency_key", &self.idempotency_key)
            .field("body", &self.body.len())
            .field("answers", &self.answers)
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "ReplyAttentionResponse", rename_all = "camelCase")]
pub struct ReplyAttentionResponse {
    /// The message carrying the reply, whose delivery the mailbox reports; null when the reply
    /// went to the harness as the answer to the question it asked.
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<MessageId>")
    )]
    pub message_id: Option<MessageId>,
    #[cfg_attr(feature = "schema", schemars(with = "Vec<crate::schema::EventId>"))]
    pub event_ids: Vec<u64>,
}

/// `POST /v1/attention/:id/dismiss`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "DismissAttentionRequest", rename_all = "camelCase")]
pub struct DismissAttentionRequest {
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::IdempotencyKey"))]
    pub idempotency_key: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "DismissAttentionResponse", rename_all = "camelCase")]
pub struct DismissAttentionResponse {
    #[cfg_attr(feature = "schema", schemars(with = "Vec<crate::schema::EventId>"))]
    pub event_ids: Vec<u64>,
}

/// `POST /v1/attention/:id/resend`: sends an undelivered message's text again, as a new message
/// with attempts of its own. The one given up on stays undeliverable, as every final state does.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "ResendAttentionRequest", rename_all = "camelCase")]
pub struct ResendAttentionRequest {
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::IdempotencyKey"))]
    pub idempotency_key: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "ResendAttentionResponse", rename_all = "camelCase")]
pub struct ResendAttentionResponse {
    /// The new message carrying the text again.
    pub message_id: MessageId,
    #[cfg_attr(feature = "schema", schemars(with = "Vec<crate::schema::EventId>"))]
    pub event_ids: Vec<u64>,
}

/// `POST /v1/messages/wait`: answered once every message is settled, or at `timeout_ms`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "WaitMessagesRequest", rename_all = "camelCase")]
pub struct WaitMessagesRequest {
    #[cfg_attr(
        feature = "schema",
        schemars(length(min = 1, max = crate::mail::MESSAGE_WAIT_MAX_MESSAGES))
    )]
    pub message_ids: Vec<MessageId>,
    #[serde(deserialize_with = "crate::js_number::whole")]
    #[cfg_attr(feature = "schema", schemars(range(max = crate::mail::MESSAGE_WAIT_MAX_MS)))]
    pub timeout_ms: u64,
    /// What each is waited on to be; settled unless given.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::nullable::optional"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "MessageCondition"))]
    pub until: Option<MessageCondition>,
}

/// What a message is waited on to be.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum MessageCondition {
    /// Its agent has it, or can't get it any more.
    #[default]
    Settled,
    /// It is in the store of its agent's computer, or won't be. One to another computer is waited on
    /// no longer once that one isn't connected, as nothing arrives there then.
    Arrived,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "WaitMessagesResponse")]
pub struct WaitMessagesResponse {
    pub messages: Vec<Message>,
    /// Those of the messages asked after that went to agents of other computers.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub away: Vec<AwayMail>,
}

/// Where a message to an agent of another computer stands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "AwayMail")]
pub struct AwayMail {
    pub id: MessageId,
    /// What that computer went by as the message was written.
    pub on: ComputerName,
    /// The agent's name there, or its id where it has none, or what the sender wrote until that
    /// computer has said who it is.
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub to: AgentRef,
    pub state: AwayState,
    /// Why it wasn't taken; absent where it was, or still may be.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "AwayRefused"))]
    pub refused: Option<AwayRefused>,
    /// Whether that computer is connected now.
    pub connected: bool,
    /// Why not, where this computer is the one that connects to it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "AwayHeld"))]
    pub held: Option<AwayHeld>,
}

/// Why this computer isn't connected to another that it connects to over ssh. Agents read it, so it
/// is one of these and never ssh's own words, which name a host, a user or a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum AwayHeld {
    /// A try is under way, or about to be.
    Connecting,
    /// It is off, asleep or out of reach, or ssh failed for another reason.
    Unreachable,
    /// No Bazhen runs there now.
    NotRunning,
    /// No `bazhen` was found there.
    NoBazhen,
    /// This computer has no `ssh`.
    NoSsh,
    /// ssh has no key that is let in there.
    NotLetIn,
    /// ssh doesn't know that computer's key, or it changed.
    HostUnknown,
    /// This Bazhen is the older of two whose messages differ.
    OlderHere,
    /// That Bazhen is the older of two whose messages differ.
    OlderThere,
    /// Another Bazhen answers there than the one that was connected.
    AnotherComputer,
    /// This computer's name is taken there, by that one itself or by another.
    NameTaken,
    /// That Bazhen refused the line, or what it says can't be read.
    Refused,
    /// The human hasn't pressed Connect since its entry in `config.toml` changed.
    NotConnected,
}

impl AwayHeld {
    /// Why a message to `on` waits, as a reader is told it, with what has it go on: it goes by itself,
    /// or the human must do something first.
    #[must_use]
    pub fn why(self, on: &ComputerName) -> String {
        let goes = match self {
            Self::Connecting => "It goes by itself once it has.",
            Self::Unreachable => "It goes by itself once it can.",
            Self::NotRunning => "It goes by itself once it is.",
            _ => "Only the human can mend that.",
        };
        format!("{}. {goes}", self.reason(on))
    }

    /// Why a message to `on` waits, alone.
    #[must_use]
    pub fn reason(self, on: &ComputerName) -> String {
        let on = on.as_str();
        match self {
            Self::Connecting => format!("Bazhen is still connecting to {on}"),
            Self::Unreachable => format!("{on} can't be reached"),
            Self::NotRunning => format!("Bazhen isn't running on {on}"),
            Self::NoBazhen => format!("no Bazhen was found on {on}"),
            Self::NoSsh => format!("this computer has no ssh to reach {on} by"),
            Self::NotLetIn => {
                format!("ssh can't log in to {on}, as none of its keys is let in there")
            }
            Self::HostUnknown => {
                format!("ssh can't log in to {on}, as it doesn't know that computer's key")
            }
            Self::OlderHere => {
                format!("Bazhen here is older than the one on {on}, and must be updated")
            }
            Self::OlderThere => {
                format!("Bazhen on {on} is older than the one here, and must be updated")
            }
            Self::AnotherComputer => {
                format!("another Bazhen answers there than the {on} that was connected")
            }
            Self::NameTaken => format!("this computer's name is taken on {on}"),
            Self::Refused => format!("Bazhen on {on} doesn't take the line"),
            Self::NotConnected => {
                format!("{on} isn't connected: its entry in config.toml changed")
            }
        }
    }
}

crate::object::objects!(
    HookRequest,
    HookReply,
    HookAck,
    Message,
    MessageSender,
    AgentMessage,
    ListedMessage,
    AwayMessage,
    AgentMessagesResponse,
    ObservedMessage,
    ObservedTextResponse,
    ApprovalDetail,
    AskedQuestion,
    AnswerOption,
    ApprovalFiles,
    ApprovalInput,
    Attention,
    SendMessageRequest,
    SendMessageResponse,
    AnswerAttentionRequest,
    AnswerAttentionResponse,
    ReplyAttentionRequest,
    QuestionAnswer,
    ReplyAttentionResponse,
    DismissAttentionRequest,
    DismissAttentionResponse,
    ResendAttentionRequest,
    ResendAttentionResponse,
    WaitMessagesRequest,
    WaitMessagesResponse,
    AwayMail,
);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::redaction::hides_the_secret;

    #[test]
    fn an_attention_kind_newer_than_this_build_reads_and_writes_as_the_daemon_named_it() {
        let kind: AttentionKind = serde_json::from_str(r#""a_kind_from_later""#).unwrap();
        assert_eq!(kind, AttentionKind::Unknown("a_kind_from_later".to_owned()));
        assert_eq!(
            serde_json::to_string(&kind).unwrap(),
            r#""a_kind_from_later""#
        );
        let known: AttentionKind = serde_json::from_str(r#""stuck_starting""#).unwrap();
        assert_eq!(known, AttentionKind::StuckStarting);
    }

    #[test]
    fn a_message_sent_to_another_computer_shows_how_long_its_text_is_but_never_the_text() {
        let sent = AwayMessage {
            id: MessageId::parse("msg_01900000000070008000000000000001").unwrap(),
            on: ComputerName::parse("mac").unwrap(),
            to: AgentRef::parse("bob").unwrap(),
            text: "export TOKEN=s3cret".to_owned(),
            state: AwayState::Waiting,
            refused: None,
            sent_at: "2026-12-28T10:00:00.000Z".to_owned(),
        };
        hides_the_secret(&sent, &["text: 19", "bob", "Waiting"]);
    }

    #[test]
    fn a_message_that_waits_goes_by_itself_or_only_once_the_human_has_done_something() {
        let mac = ComputerName::parse("mac").unwrap();
        let why = |held: AwayHeld| held.why(&mac);
        assert_eq!(
            [
                AwayHeld::Connecting,
                AwayHeld::Unreachable,
                AwayHeld::NotRunning,
                AwayHeld::NotLetIn
            ]
            .map(why),
            [
                "Bazhen is still connecting to mac. It goes by itself once it has.",
                "mac can't be reached. It goes by itself once it can.",
                "Bazhen isn't running on mac. It goes by itself once it is.",
                "ssh can't log in to mac, as none of its keys is let in there. Only the human can \
                 mend that.",
            ]
        );
        for held in [
            AwayHeld::NoBazhen,
            AwayHeld::NoSsh,
            AwayHeld::HostUnknown,
            AwayHeld::OlderHere,
            AwayHeld::OlderThere,
            AwayHeld::AnotherComputer,
            AwayHeld::NameTaken,
            AwayHeld::Refused,
            AwayHeld::NotConnected,
        ] {
            let why = why(held);
            assert!(why.ends_with(". Only the human can mend that."), "{why}");
            assert!(why.contains("mac"), "{why}");
        }
    }

    #[test]
    fn a_sender_on_another_computer_is_read_whole_or_not_at_all() {
        let written = r#"{"kind":"away","computer":"host_01900000000070008000000000000001","on":"mac","agentId":"agent_01900000000070008000000000000001","name":"ada"}"#;
        let sender: MessageSender = serde_json::from_str(written).unwrap();
        assert_eq!(serde_json::to_string(&sender).unwrap(), written);
        for broken in [
            written.replace(r#""on":"mac""#, r#""on":"the mac""#),
            written.replace("host_", "agent_"),
            written.replace(r#""name":"ada""#, r#""name":"the human""#),
            written.replace(r#","on":"mac""#, ""),
        ] {
            assert!(
                serde_json::from_str::<MessageSender>(&broken).is_err(),
                "{broken}"
            );
        }
    }

    #[test]
    fn shows_no_words_of_a_message_in_debug() {
        let agent = AgentId::parse("agent_01900000000070008000000000000001").unwrap();
        let message = AgentMessage {
            id: MessageId::parse("msg_01900000000070008000000000000001").unwrap(),
            to: agent.clone(),
            sender: MessageSender::Human,
            text: "token s3cret".to_owned(),
            state: MailboxState::Queued,
            sent_at: "2026-12-13T12:00:00.000Z".to_owned(),
            settled_at: None,
            answers: None,
        };
        let queued = crate::mail_events::MailQueued {
            agent_id: agent,
            body: "From a peer: token s3cret".to_owned(),
            from: None,
            words: Some("token s3cret".to_owned()),
            composed: Some(false),
            answers: None,
            away: None,
        };
        let shown = format!("{message:?} {queued:?}");
        assert!(!shown.contains("s3cret"), "{shown}");
    }

    #[test]
    fn names_each_attention_kind_as_it_is_written() {
        let unknown = AttentionKind::Unknown("a_kind_from_later".to_owned());
        for kind in AttentionKind::KNOWN.into_iter().chain([unknown]) {
            let written = serde_json::to_value(&kind).unwrap();
            assert_eq!(written.as_str(), Some(kind.as_str()), "{kind:?}");
        }
    }

    #[test]
    fn a_message_shows_how_long_its_body_is_but_never_the_body() {
        let value: SendMessageRequest =
            serde_json::from_str(r#"{"idempotencyKey": "k1", "body": "export TOKEN=s3cret"}"#)
                .unwrap();
        hides_the_secret(&value, &["body: 19", "idempotency_key"]);
    }

    #[test]
    fn an_answer_shows_how_long_its_reason_is_but_never_the_reason() {
        let value: AnswerAttentionRequest = serde_json::from_str(
            r#"{"idempotencyKey": "k1", "decision": "deny", "reason": "export TOKEN=s3cret"}"#,
        )
        .unwrap();
        hides_the_secret(&value, &["reason: Some(19)", "decision", "idempotency_key"]);
    }

    #[test]
    fn a_reply_shows_how_long_its_body_is_but_never_the_body() {
        let value: ReplyAttentionRequest =
            serde_json::from_str(r#"{"idempotencyKey": "k1", "body": "export TOKEN=s3cret"}"#)
                .unwrap();
        hides_the_secret(&value, &["body: 19", "idempotency_key"]);
    }

    #[test]
    fn a_hook_shows_how_long_its_payload_is_but_never_the_payload() {
        let value: HookRequest = serde_json::from_str(
            r#"{
                "protocolVersion": "1.0",
                "agentId": "agent_0190c3b2a1d47a3b8c1d2e3f4a5b6c7d",
                "event": "UserPromptSubmit",
                "pid": 42,
                "ppid": 41,
                "payload": {"prompt": "export TOKEN=s3cret"}
            }"#,
        )
        .unwrap();
        hides_the_secret(&value, &["payload: 33", "UserPromptSubmit"]);
    }

    #[test]
    fn a_hook_reply_shows_how_long_its_output_is_but_never_the_output() {
        let value: HookReply = serde_json::from_str(
            r#"{"exitCode": 2, "stdout": "", "stderr": "export TOKEN=s3cret", "offered": []}"#,
        )
        .unwrap();
        hides_the_secret(&value, &["stderr: 19", "stdout: 0", "exit_code: 2"]);
    }

    #[test]
    fn an_observed_message_shows_how_long_its_summary_is_but_never_the_summary() {
        let value: ObservedMessage = serde_json::from_str(
            r#"{
                "id": "obs_0190c3b2a1d47a3b8c1d2e3f4a5b6c7d",
                "from": "agent_0190c3b2a1d47a3b8c1d2e3f4a5b6c7d",
                "to": "agent_0190c3b2a1d47a3b8c1d2e3f4a5b6c8d",
                "summary": "export TOKEN=s3cret",
                "accepted": true,
                "at": "2026-11-16T12:00:00.000Z"
            }"#,
        )
        .unwrap();
        hides_the_secret(&value, &["summary: 19", "accepted: true"]);
    }

    #[test]
    fn an_observed_messages_text_shows_how_long_it_is_but_never_the_text() {
        let value = ObservedTextResponse {
            text: "export TOKEN=s3cret".to_owned(),
            cut: false,
        };
        hides_the_secret(&value, &["text: 19", "cut: false"]);
    }

    #[test]
    fn an_attention_shows_how_long_its_summary_is_but_never_the_summary() {
        let value: Attention = serde_json::from_str(
            r#"{
                "id": "attn_0190c3b2a1d47a3b8c1d2e3f4a5b6c7d",
                "agentId": "agent_0190c3b2a1d47a3b8c1d2e3f4a5b6c7d",
                "state": "open",
                "closeReason": null,
                "summary": "export TOKEN=s3cret",
                "kind": "approval",
                "taskId": null,
                "messageId": null,
                "openedAt": "2026-11-16T12:00:00.000Z",
                "actions": ["allow"]
            }"#,
        )
        .unwrap();
        hides_the_secret(&value, &["summary: 19", "Approval"]);
    }
}
