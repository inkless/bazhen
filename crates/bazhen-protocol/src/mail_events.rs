//! The payloads of the `mailbox.*`, `message.observed` and `attention.*` events, in the order the
//! TypeScript daemon wrote them: a key zod's schema marks optional is left out when absent, and
//! one it marks nullable is written null.

use serde::{Deserialize, Serialize};

use crate::ids::{AgentId, MessageId};
use crate::mail::{AttentionCloseReason, AttentionKind};

/// The payload of `mailbox.queued`: a message for an agent, delivered at least once through its
/// harness. Its `Debug` shows neither the body nor the words: either may hold what someone typed.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "MailQueued", rename_all = "camelCase")]
pub struct MailQueued {
    pub agent_id: AgentId,
    pub body: String,
    /// The agent whose own words the body is, after a line naming it that the body starts with;
    /// absent for the human's mail and for mail Bazhen composes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "AgentId"))]
    pub from: Option<AgentId>,
    /// What the sender wrote, when the body frames it: an agent's own message, or the human's to
    /// everyone on a task. Absent when the body is the words as written.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub words: Option<String>,
    /// Whether Bazhen wrote it, telling the agent what a task verb did: true for Bazhen's mail,
    /// false for the human's. Absent for an agent's, which `from` names, and in mail from before
    /// it was kept, whose sender nothing tells.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "bool"))]
    pub composed: Option<bool>,
}

impl std::fmt::Debug for MailQueued {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Self {
            agent_id,
            body: _,
            from,
            words,
            composed,
        } = self;
        f.debug_struct("MailQueued")
            .field("agent_id", agent_id)
            .field("body", &"…")
            .field("from", from)
            .field("words", &words.as_ref().map(|_| "…"))
            .field("composed", composed)
            .finish()
    }
}

/// The payload of `mailbox.offered`: a hook took the message to hand to the harness.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "MailOffered", rename_all = "camelCase")]
pub struct MailOffered {
    /// The prompt of the turn a fold's offer is folded into, whose Stop delivers it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub prompt_id: Option<String>,
}

/// The payload of `mailbox.seen`: a prompt carrying its id started, and that prompt's end
/// delivers it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "MailSeen", rename_all = "camelCase")]
pub struct MailSeen {
    pub prompt_id: String,
}

/// The payload of `mailbox.accepted`: `codex queue` stored it in Codex, on a live app-server or,
/// `offline`, in the Codex home.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "MailAccepted")]
pub struct MailAccepted {
    pub offline: bool,
}

/// Why a message will never reach its agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum UndeliverableReason {
    AgentClosed,
    GaveUp,
}

/// The payload of `mailbox.undeliverable`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "MailUndeliverable")]
pub struct MailUndeliverable {
    pub reason: UndeliverableReason,
}

/// Why a message went back to the queue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum RequeueReason {
    NotWritten,
    DaemonRestart,
    /// The session started over, as /clear does, before the agent saw it.
    SessionStarted,
    /// The turn carrying it ended in an API error.
    StopFailed,
    /// The turn that saw it ended with no Stop, as Esc ends one: another turn began.
    Interrupted,
    /// Written, but in no prompt by the second turn end, or a deadline while idle.
    NotSeen,
}

impl RequeueReason {
    /// Whether the agent's side caused it, which counts toward the re-offer cap.
    pub fn is_agent_failure(self) -> bool {
        matches!(self, Self::StopFailed | Self::Interrupted | Self::NotSeen)
    }
}

/// The payload of `mailbox.requeued`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "MailRequeued")]
pub struct MailRequeued {
    pub reason: RequeueReason,
}

/// The payload of `message.observed`: the agent sent another Bazhen agent a message through its
/// harness's own channel, which Bazhen sees sent but can't follow to delivery.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "MessageObserved", rename_all = "camelCase")]
pub struct MessageObserved {
    pub from: AgentId,
    pub to: AgentId,
    /// The harness's own label for it, else its first line, at most 120 characters.
    pub summary: String,
    pub text: String,
    /// Whether the harness said it was sent; nothing says it was read.
    pub accepted: bool,
    /// The tool call that sent it, which records it once.
    pub tool_use_id: String,
}

/// The payload of `attention.opened`: something needs the human.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "AttentionOpened", rename_all = "camelCase")]
pub struct AttentionOpened {
    pub agent_id: AgentId,
    pub summary: String,
    /// Absent on items recorded before kinds, which were all approvals.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "AttentionKind"))]
    pub kind: Option<AttentionKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub task_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "MessageId"))]
    pub message_id: Option<MessageId>,
    /// The tool call it is for, whose result closes it; null if no call was seen to start.
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<String>"))]
    pub tool_use_id: Option<String>,
    /// Asked by the agent itself, whose turn ending closes it, rather than by a subagent.
    pub main_agent: bool,
    /// What an approval asks to do, where its harness said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "crate::mail::ApprovalDetail"))]
    pub detail: Option<crate::mail::ApprovalDetail>,
}

/// The human's answer to an approval.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "lowercase")]
pub enum ApprovalDecision {
    Allow,
    Deny,
}

/// The payload of `attention.answered`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "AttentionAnswered")]
pub struct AttentionAnswered {
    pub decision: ApprovalDecision,
}

/// Why an item closed other than by the human's answer, which `attention.answered` records.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum AttentionClosedReason {
    AnsweredInTui,
    TimedOut,
    Superseded,
    AgentClosed,
    Stale,
    Replied,
    Dismissed,
    Resent,
}

impl AttentionClosedReason {
    /// The close reason it is, as the attention machine and the item's row name it.
    pub fn reason(self) -> AttentionCloseReason {
        match self {
            Self::AnsweredInTui => AttentionCloseReason::AnsweredInTui,
            Self::TimedOut => AttentionCloseReason::TimedOut,
            Self::Superseded => AttentionCloseReason::Superseded,
            Self::AgentClosed => AttentionCloseReason::AgentClosed,
            Self::Stale => AttentionCloseReason::Stale,
            Self::Replied => AttentionCloseReason::Replied,
            Self::Dismissed => AttentionCloseReason::Dismissed,
            Self::Resent => AttentionCloseReason::Resent,
        }
    }
}

/// The payload of `attention.closed`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "AttentionClosed")]
pub struct AttentionClosed {
    pub reason: AttentionClosedReason,
}

crate::object::objects!(
    MailQueued,
    MailOffered,
    MailSeen,
    MailAccepted,
    MailUndeliverable,
    MailRequeued,
    MessageObserved,
    AttentionOpened,
    AttentionAnswered,
    AttentionClosed,
);
