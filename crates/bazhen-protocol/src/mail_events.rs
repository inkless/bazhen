//! The payloads of the `mailbox.*`, `message.observed` and `attention.*` events, in the order the
//! TypeScript daemon wrote them: a key zod's schema marks optional is left out when absent, and
//! one it marks nullable is written null.

use serde::{Deserialize, Serialize};

use crate::ids::{AgentId, AttentionId, HostId, MessageId};
use crate::mail::{AttentionCloseReason, AttentionKind};
use crate::names::{AgentName, AgentRef, ComputerName};

/// The payload of `mailbox.queued`: a message for an agent, delivered at least once through its
/// harness. Its `Debug` shows neither the body nor the words: either may hold what someone typed.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "MailQueued", rename_all = "camelCase")]
pub struct MailQueued {
    pub agent_id: AgentId,
    pub body: String,
    /// The agent whose own words the body is, after a line naming it that the body starts with;
    /// absent for the human's mail, for mail Bazhen composes and for mail from another computer.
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
    /// The item for the human that the human answered with it; absent when it answers none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "AttentionId"))]
    pub answers: Option<AttentionId>,
    /// The agent of another computer that wrote it; absent for every other sender.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "AwaySender"))]
    pub away: Option<AwaySender>,
}

/// An agent of another computer, as that computer said it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "AwaySender", rename_all = "camelCase")]
pub struct AwaySender {
    pub computer: HostId,
    /// What that computer went by here as the message came.
    pub on: ComputerName,
    pub agent_id: AgentId,
    /// Absent for an agent from before agents had names.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "AgentName"))]
    pub name: Option<AgentName>,
}

/// The payload of `message.sent_away`: an agent wrote to one of another computer. The text is kept
/// with the message alone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "MessageSentAway")]
pub struct MessageSentAway {
    pub from: AgentId,
    pub computer: HostId,
    /// What that computer went by as it was written.
    pub on: ComputerName,
    /// The agent it is for, as its sender named it.
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub to: AgentRef,
}

/// Where a message to an agent of another computer stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum AwayState {
    /// Here, and not known to be there.
    Waiting,
    /// There, and its agent hasn't it yet, or not any more.
    Arrived,
    /// Its agent has it in a turn that isn't over.
    Read,
    Delivered,
    /// It was there, and its agent can't get it any more.
    Gone,
    /// That computer didn't take it, and won't.
    Refused,
}

impl AwayState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Waiting => "waiting",
            Self::Arrived => "arrived",
            Self::Read => "read",
            Self::Delivered => "delivered",
            Self::Gone => "gone",
            Self::Refused => "refused",
        }
    }

    /// Whether its sender has nothing to wait for: its agent has it, or can't get it any more.
    pub fn settled(self) -> bool {
        self == Self::Read || self.ended()
    }

    /// Whether it moves no more.
    pub fn ended(self) -> bool {
        matches!(self, Self::Delivered | Self::Gone | Self::Refused)
    }
}

/// The payload of `message.away_moved`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "MessageAwayMoved")]
pub struct MessageAwayMoved {
    pub state: AwayState,
    /// Why that computer didn't take it; absent where it did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "AwayRefused"))]
    pub refused: Option<AwayRefused>,
}

/// Why another computer didn't take a message. That computer says it by a code, which its Bazhen
/// chose: one this build doesn't know is `other`, so none of its own words come in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum AwayRefused {
    /// It couldn't be read as a message.
    BadMessage,
    /// No open agent there goes by what the sender wrote.
    NoAgent,
    AgentGone,
    /// The agent takes no messages.
    NoMail,
    Other,
    /// Given up here while it waited: the human disconnected that computer, or forgot it.
    Disconnected,
    /// Given up here while it waited: that computer was taken out of `config.toml`.
    Removed,
    /// Given up here while it waited: the human connected another Bazhen in that one's place.
    Replaced,
}

impl AwayRefused {
    /// What the code `code` of another computer's says. Never that a message was given up, which only
    /// this computer can say.
    #[must_use]
    pub fn of(code: &str) -> Self {
        match code {
            "bad_message" => Self::BadMessage,
            "no_agent" => Self::NoAgent,
            "agent_gone" => Self::AgentGone,
            "no_mail" => Self::NoMail,
            _ => Self::Other,
        }
    }

    /// Whether it was given up here, where that computer may not have had it, or lost only its word
    /// that it did.
    #[must_use]
    pub const fn given_up(self) -> bool {
        matches!(self, Self::Disconnected | Self::Removed | Self::Replaced)
    }

    /// Why a message to `to` on the computer `on` wasn't taken, for whoever sent it.
    #[must_use]
    pub fn why(self, to: &str, on: &ComputerName) -> String {
        let on = on.as_str();
        match self {
            Self::BadMessage => format!("Bazhen on {on} couldn't read it as a message"),
            Self::NoAgent => format!("{on} has no open agent {to}"),
            Self::AgentGone => format!("{to} on {on} is closed"),
            Self::NoMail => format!("{to} on {on} takes no messages"),
            Self::Other => format!("{on} didn't take it"),
            Self::Disconnected => format!("the human disconnected {on}"),
            Self::Removed => format!("{on} was taken out of config.toml"),
            Self::Replaced => format!("the human connected another Bazhen in the place of {on}"),
        }
    }
}

impl std::fmt::Debug for MailQueued {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Self {
            agent_id,
            body,
            from,
            words,
            composed,
            answers,
            away,
        } = self;
        f.debug_struct("MailQueued")
            .field("agent_id", agent_id)
            .field("body", &body.len())
            .field("from", from)
            .field("words", &words.as_ref().map(String::len))
            .field("composed", composed)
            .field("answers", answers)
            .field("away", away)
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
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "MessageObserved", rename_all = "camelCase")]
pub struct MessageObserved {
    pub from: AgentId,
    pub to: AgentId,
    /// The harness's own label for it, else its first line, at most 120 characters.
    pub summary: String,
    pub text: String,
    /// Whether the text was longer than is kept, so its end is missing. Absent in one recorded
    /// before this was.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "bool"))]
    pub cut: Option<bool>,
    /// Whether the harness said it was sent; nothing says it was read.
    pub accepted: bool,
    /// The tool call that sent it, which records it once.
    pub tool_use_id: String,
}

/// What an agent sent, and its summary, are mail: each shows only how long it is.
impl std::fmt::Debug for MessageObserved {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MessageObserved")
            .field("from", &self.from)
            .field("to", &self.to)
            .field("summary", &self.summary.len())
            .field("text", &self.text.len())
            .field("cut", &self.cut)
            .field("accepted", &self.accepted)
            .field("tool_use_id", &self.tool_use_id)
            .finish()
    }
}

/// The payload of `attention.opened`: something needs the human.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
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
    /// The questions with answers to pick from, where it has any.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub asks: Vec<crate::mail::AskedQuestion>,
}

/// A summary may quote a tool's input or the mail that raised it: it shows only how long it is.
impl std::fmt::Debug for AttentionOpened {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AttentionOpened")
            .field("agent_id", &self.agent_id)
            .field("summary", &self.summary.len())
            .field("kind", &self.kind)
            .field("task_id", &self.task_id)
            .field("message_id", &self.message_id)
            .field("tool_use_id", &self.tool_use_id)
            .field("main_agent", &self.main_agent)
            .field("detail", &self.detail)
            .field("asks", &self.asks)
            .finish()
    }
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
#[serde(remote = "AttentionAnswered", rename_all = "camelCase")]
pub struct AttentionAnswered {
    pub decision: ApprovalDecision,
    /// Whether the agent was given the denial's reason; absent when the answer had none. The words
    /// of a human's reason are kept nowhere.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "bool"))]
    pub reason_given: Option<bool>,
    /// The approver's one line of why, where it answered and not the human.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub because: Option<String>,
    /// The rules the approver answered by: `bazhen` for those Bazhen ships, or the first 12 hex
    /// digits of the SHA-256 of the user's own. Absent for the human's answer, and in events from
    /// when the approver was a script.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub rules: Option<String>,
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
    AwaySender,
    MessageSentAway,
    MessageAwayMoved,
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::redaction::hides_the_secret;

    #[test]
    fn queued_mail_shows_how_long_its_body_is_but_never_the_body() {
        let value: MailQueued = serde_json::from_str(
            r#"{
                "agentId": "agent_0190c3b2a1d47a3b8c1d2e3f4a5b6c7d",
                "body": "export TOKEN=s3cret",
                "from": null
            }"#,
        )
        .unwrap();
        hides_the_secret(&value, &["body: 19", "agent_id"]);
    }

    #[test]
    fn an_observed_message_shows_how_long_its_text_is_but_never_the_text() {
        let value: MessageObserved = serde_json::from_str(
            r#"{
                "from": "agent_0190c3b2a1d47a3b8c1d2e3f4a5b6c7d",
                "to": "agent_0190c3b2a1d47a3b8c1d2e3f4a5b6c8d",
                "summary": "export TOKEN=s3cret",
                "accepted": true,
                "toolUseId": "toolu_01",
                "text": "export TOKEN=s3cret"
            }"#,
        )
        .unwrap();
        hides_the_secret(&value, &["summary: 19", "text: 19", "toolu_01"]);
    }

    #[test]
    fn another_computer_can_say_every_reason_but_that_a_message_was_given_up_here() {
        let code = |why: AwayRefused| {
            let json = serde_json::to_value(why).unwrap();
            json.as_str().unwrap().to_owned()
        };
        let theirs = [
            AwayRefused::BadMessage,
            AwayRefused::NoAgent,
            AwayRefused::AgentGone,
            AwayRefused::NoMail,
            AwayRefused::Other,
        ];
        for why in theirs {
            assert_eq!((AwayRefused::of(&code(why)), why.given_up()), (why, false));
        }
        let ours = [
            AwayRefused::Disconnected,
            AwayRefused::Removed,
            AwayRefused::Replaced,
        ];
        for why in ours {
            assert_eq!(
                (AwayRefused::of(&code(why)), why.given_up()),
                (AwayRefused::Other, true)
            );
        }
    }

    #[test]
    fn an_opened_attention_shows_how_long_its_summary_is_but_never_the_summary() {
        let value: AttentionOpened = serde_json::from_str(
            r#"{
                "agentId": "agent_0190c3b2a1d47a3b8c1d2e3f4a5b6c7d",
                "summary": "export TOKEN=s3cret",
                "kind": "approval",
                "taskId": null,
                "messageId": null,
                "toolUseId": null,
                "mainAgent": true
            }"#,
        )
        .unwrap();
        hides_the_secret(&value, &["summary: 19", "main_agent: true"]);
    }
}
