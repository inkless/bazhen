//! Items for the human: opened, answered and closed, and the items another event opens or closes
//! in the transaction that records it, so no crash can leave one without the other.

use bazhen_protocol::agents::AgentState;
use bazhen_protocol::ids::{AgentId, AttentionId, MessageId};
use bazhen_protocol::mail::{ApprovalDetail, AskedQuestion, AttentionAction, AttentionKind};
use bazhen_protocol::mail_events::{
    ApprovalDecision, AttentionAnswered, AttentionClosed, AttentionClosedReason, AttentionOpened,
    MailUndeliverable, UndeliverableReason,
};
use bazhen_protocol::views::Tone;
use rusqlite::OptionalExtension as _;

use crate::Because;
use crate::agent_events::AgentChange;
use crate::events::{AppendError, NewEvent};
use crate::mail_events::{AttentionChange, MailChange};
use crate::{Reads, Writer};

/// Kinds a harness request stands behind: only that request, or the TUI, settles them.
const HARNESS_HELD: [AttentionKind; 2] = [AttentionKind::Approval, AttentionKind::Question];

/// Kinds that tell the human something whether or not the agent that raised them is still there.
/// They stay open until the human dismisses them.
const HUMAN_HELD: [AttentionKind; 2] = [AttentionKind::Escalation, AttentionKind::TaskDone];

/// The kind older builds told the human of an agent gone quiet with, which nothing raises now.
const RETIRED_QUIET: &str = "quiet";

/// A kind of item a layer raises for the human, declared with the layer and named as no core kind
/// and no other layer's is. Every caller sees an item of it, an agent too: its name and actions are
/// what the layer was built with, and its summary is what the layer raised it saying.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AttentionKindSpec {
    /// The kind's name on the wire.
    pub name: &'static str,
    /// What a screen calls the kind, as it names a core kind: "Approval", "Task done".
    pub label: &'static str,
    /// How a screen draws the kind.
    pub tone: Tone,
    /// What the human can do about one: only reply and dismiss, the verbs the core serves for any
    /// item. The others stand behind a harness's request or a stored message a layer's item lacks.
    pub actions: &'static [AttentionAction],
    /// Whether an item stays open once its agent closes, until the human dismisses it.
    pub held: bool,
}

/// The actions a layer's kind may offer.
pub(crate) const LAYER_ACTIONS: [AttentionAction; 2] =
    [AttentionAction::Reply, AttentionAction::Dismiss];

/// What a mail given up on opens, for the human to reply, send it again or dismiss.
const UNDELIVERABLE: &str = "A message could not be delivered";

/// What a failed turn opens when its harness gives no error.
const TURN_FAILED: &str = "A turn failed";

/// An item a harness asks of the human.
pub struct Asked<'a> {
    pub kind: AttentionKind,
    pub summary: &'a str,
    /// What an approval asks to do.
    pub detail: Option<ApprovalDetail>,
    /// What a question asks, with the answers it offers.
    pub asks: Vec<AskedQuestion>,
    /// The tool call it is about, if one was seen to start.
    pub tool_use_id: Option<String>,
    /// Asked by the agent itself, rather than by a subagent.
    pub main_agent: bool,
}

/// A summary may quote a tool's input: it shows only how long it is.
impl std::fmt::Debug for Asked<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Asked")
            .field("kind", &self.kind)
            .field("summary", &self.summary.len())
            .field("detail", &self.detail)
            .field("asks", &self.asks)
            .field("tool_use_id", &self.tool_use_id)
            .field("main_agent", &self.main_agent)
            .finish()
    }
}

/// One item for the human, as the store records it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttentionItem {
    pub id: AttentionId,
    pub agent: AgentId,
    pub kind: AttentionKind,
    pub open: bool,
    /// The message it is about, for mail that could not be delivered.
    pub message_id: Option<MessageId>,
    /// Its agent's state; none for an agent the store no longer has.
    pub agent_state: Option<AgentState>,
    /// The task it is about, as recorded: not parsed, so a value that names no task matches no
    /// other item's, and none at all only another without one.
    pub task_id: Option<String>,
}

/// An open item, as what tells the human of it outside the app needs it: never its summary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unanswered {
    pub id: AttentionId,
    /// The event that opened it.
    pub event: u64,
    /// When it opened, in milliseconds since the epoch; none where the store's time doesn't read.
    pub opened_ms: Option<i64>,
    pub kind: AttentionKind,
    /// The project of its agent, if it is in one.
    pub project: Option<String>,
}

impl Reads<'_> {
    /// Every open item, oldest first.
    ///
    /// # Errors
    ///
    /// The query's, or a column it can't read.
    pub fn unanswered(self) -> rusqlite::Result<Vec<Unanswered>> {
        self.0
            .prepare(
                "SELECT i.id, i.created_event_id, opened.ts, i.kind, nullif(a.project, '')
                 FROM attention_items i JOIN events opened ON opened.id = i.created_event_id
                   LEFT JOIN agent_sessions a ON a.id = i.agent_session_id
                 WHERE i.state = 'open' ORDER BY i.created_event_id",
            )?
            .query_map((), |row| {
                let id: String = row.get(0)?;
                let opened: String = row.get(2)?;
                Ok(Unanswered {
                    id: AttentionId::parse(&id)
                        .ok_or_else(|| unreadable(0, "not an attention id"))?,
                    event: crate::events::unsigned(row, 1)?,
                    opened_ms: bazhen_protocol::time::timestamp_ms(&opened),
                    kind: word(3, row.get(3)?)?,
                    project: row.get(4)?,
                })
            })?
            .collect()
    }

    /// The item `id`, if the store has it.
    ///
    /// # Errors
    ///
    /// The query's, or a column it can't read.
    pub fn attention_item(self, id: &str) -> rusqlite::Result<Option<AttentionItem>> {
        self.0
            .query_row(
                "SELECT i.id, i.agent_session_id, i.kind, i.state = 'open', i.message_id, a.state,
                        i.task_id
                 FROM attention_items i LEFT JOIN agent_sessions a ON a.id = i.agent_session_id
                 WHERE i.id = ?",
                [id],
                item,
            )
            .optional()
    }

    /// What the item `id` says, as the inbox shows it.
    ///
    /// # Errors
    ///
    /// The query's.
    pub fn attention_summary(self, id: &AttentionId) -> rusqlite::Result<Option<String>> {
        self.0
            .query_row(
                "SELECT summary FROM attention_items WHERE id = ?",
                [id.as_str()],
                |row| row.get(0),
            )
            .optional()
    }

    /// `agent`'s open items, oldest first.
    ///
    /// # Errors
    ///
    /// The query's, or a column it can't read.
    pub fn open_attention(self, agent: &str) -> rusqlite::Result<Vec<AttentionItem>> {
        self.0
            .prepare(
                "SELECT i.id, i.agent_session_id, i.kind, 1, i.message_id, a.state, i.task_id
                 FROM attention_items i LEFT JOIN agent_sessions a ON a.id = i.agent_session_id
                 WHERE i.agent_session_id = ? AND i.state = 'open' ORDER BY i.created_event_id",
            )?
            .query_map([agent], item)?
            .collect()
    }
}

fn item(row: &rusqlite::Row<'_>) -> rusqlite::Result<AttentionItem> {
    let id: String = row.get(0)?;
    let agent: String = row.get(1)?;
    let kind: String = row.get(2)?;
    Ok(AttentionItem {
        id: AttentionId::parse(&id).ok_or_else(|| unreadable(0, "not an attention id"))?,
        agent: AgentId::parse(&agent).ok_or_else(|| unreadable(1, "not an agent id"))?,
        kind: word(2, kind)?,
        open: row.get(3)?,
        message_id: row
            .get::<_, Option<String>>(4)?
            .map(|id| MessageId::parse(&id).ok_or_else(|| unreadable(4, "not a message id")))
            .transpose()?,
        agent_state: row
            .get::<_, Option<String>>(5)?
            .map(|state| word(5, state))
            .transpose()?,
        task_id: row.get(6)?,
    })
}

/// The column's text as the protocol's word for it.
fn word<T: serde::de::DeserializeOwned>(at: usize, text: String) -> rusqlite::Result<T> {
    serde_json::from_value(serde_json::Value::String(text)).map_err(|err| {
        rusqlite::Error::FromSqlConversionFailure(at, rusqlite::types::Type::Text, Box::new(err))
    })
}

fn unreadable(at: usize, why: &'static str) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(at, rusqlite::types::Type::Text, why.into())
}

/// An id for an item yet to open.
///
/// # Errors
///
/// No random bytes for it.
pub fn mint() -> Result<AttentionId, AppendError> {
    let random = crate::urandom().map_err(AppendError::NoId)?;
    Ok(AttentionId::mint(crate::now_ms(), random))
}

impl Writer<'_> {
    /// Opens an item for the human; answers its id and its event's.
    ///
    /// # Errors
    ///
    /// The append's, or no random bytes for the id.
    pub fn open_attention(
        &self,
        opened: AttentionOpened,
    ) -> Result<(AttentionId, u64), AppendError> {
        let attention = mint()?;
        let id = self.open_as(&attention, opened)?;
        Ok((attention, id))
    }

    fn open_as(
        &self,
        attention: &AttentionId,
        opened: AttentionOpened,
    ) -> Result<u64, AppendError> {
        self.append(&NewEvent::Attention {
            attention: attention.clone(),
            actor: "system".to_owned(),
            change: AttentionChange::Opened(Box::new(opened)),
        })
    }

    /// Opens an item of the kind `kind` that `owner` raises, about `agent`, from `actor`, saying
    /// `summary` and offering the answers in `asks`; answers its id. A layer raises only its own
    /// kinds.
    ///
    /// # Errors
    ///
    /// [`AppendError::Refused`] for a kind `owner` doesn't raise; the append's.
    pub fn raise_layer_attention(
        &self,
        owner: crate::Owner,
        actor: &crate::LayerActor,
        kind: &str,
        agent: &AgentId,
        summary: &str,
        asks: Vec<AskedQuestion>,
    ) -> Result<AttentionId, AppendError> {
        let spec = owner
            .attention
            .iter()
            .find(|spec| spec.name == kind)
            .ok_or_else(|| AppendError::Refused {
                event: "attention.opened",
                reason: "the layer doesn't raise that kind".to_owned(),
            })?;
        let attention = mint()?;
        let opened = AttentionOpened {
            asks,
            ..raised(
                agent,
                AttentionKind::Unknown(spec.name.to_owned()),
                summary,
                None,
            )
        };
        self.append(&NewEvent::Attention {
            attention: attention.clone(),
            actor: actor.as_str().to_owned(),
            change: AttentionChange::Opened(Box::new(opened)),
        })?;
        Ok(attention)
    }

    /// Closes the open item `id`, of a kind `owner` raises, from `actor`, as no longer needing the
    /// human; answers its event's id. A layer closes only its own kinds' items.
    ///
    /// # Errors
    ///
    /// [`AppendError::Refused`] for an item the store doesn't have or of a kind `owner` doesn't
    /// raise; the append's, refusing an item not open.
    pub fn close_layer_attention(
        &self,
        owner: crate::Owner,
        actor: &crate::LayerActor,
        id: &AttentionId,
    ) -> Result<u64, AppendError> {
        self.raised_by(owner, id)?;
        self.close_attention(id, AttentionClosedReason::Stale, actor.as_str())
    }

    /// Closes the open item `id`, of a kind `owner` raises, as answered by the human; answers its
    /// event's id. Only the human answers one, so `actor` is them or it is refused.
    ///
    /// # Errors
    ///
    /// [`AppendError::Refused`] for any other actor, an item the store doesn't have or of a kind
    /// `owner` doesn't raise; the append's, refusing an item not open.
    pub fn close_layer_attention_replied(
        &self,
        owner: crate::Owner,
        actor: &crate::LayerActor,
        id: &AttentionId,
    ) -> Result<u64, AppendError> {
        if *actor != crate::LayerActor::User {
            return Err(AppendError::Refused {
                event: "attention.closed",
                reason: "only the human answers an item".to_owned(),
            });
        }
        self.raised_by(owner, id)?;
        self.close_attention(id, AttentionClosedReason::Replied, actor.as_str())
    }

    /// Refuses an item that isn't of a kind `owner` raises.
    fn raised_by(&self, owner: crate::Owner, id: &AttentionId) -> Result<(), AppendError> {
        let item = self.reads().attention_item(id.as_str())?;
        if item.is_some_and(|item| owner.raises(&item.kind)) {
            return Ok(());
        }
        Err(AppendError::Refused {
            event: "attention.closed",
            reason: "the item isn't one of the layer's kinds".to_owned(),
        })
    }

    /// Closes the item `id` for `reason`, by `actor`: `user` for the human, else `system`.
    ///
    /// # Errors
    ///
    /// The append's: an item not open is refused.
    pub fn close_attention(
        &self,
        id: &AttentionId,
        reason: AttentionClosedReason,
        actor: &str,
    ) -> Result<u64, AppendError> {
        self.append(&NewEvent::Attention {
            attention: id.clone(),
            actor: actor.to_owned(),
            change: AttentionChange::Closed(AttentionClosed { reason }),
        })
    }

    /// Opens again the item `id` the human dismissed, by `actor`.
    ///
    /// # Errors
    ///
    /// The append's: an item open, or closed any way but dismissed, is refused.
    pub fn reopen_attention(&self, id: &AttentionId, actor: &str) -> Result<u64, AppendError> {
        self.append(&NewEvent::Attention {
            attention: id.clone(),
            actor: actor.to_owned(),
            change: AttentionChange::Reopened,
        })
    }

    /// Records the decision on the open item `id`, by `actor`, which closes it, and whether the
    /// agent was given the reason that came with it, if one did. `because` is the approver's.
    ///
    /// # Errors
    ///
    /// The append's: an item not open is refused.
    pub fn answer_attention(
        &self,
        id: &AttentionId,
        decision: ApprovalDecision,
        reason_given: Option<bool>,
        actor: &str,
        because: Option<&Because>,
    ) -> Result<u64, AppendError> {
        self.append(&NewEvent::Attention {
            attention: id.clone(),
            actor: actor.to_owned(),
            change: AttentionChange::Answered(AttentionAnswered {
                decision,
                reason_given,
                because: because.map(|by| by.words.clone()),
                rules: because.map(|by| by.rules.clone()),
            }),
        })
    }

    /// Closes the item `id` for `reason` while it is open, as every path that ends a harness's
    /// request does: one that comes after another has closed it finds nothing to do. Answers its
    /// event's id, none when the item isn't open.
    ///
    /// # Errors
    ///
    /// The read's and the append's.
    pub fn settle_attention(
        &self,
        id: &AttentionId,
        reason: AttentionClosedReason,
        actor: &str,
    ) -> Result<Option<u64>, AppendError> {
        let open = self
            .reads()
            .attention_item(id.as_str())?
            .is_some_and(|item| item.open);
        if !open {
            return Ok(None);
        }
        self.close_attention(id, reason, actor).map(Some)
    }

    /// The agent's own turn failed, as its harness reports it: one item while its turns keep
    /// failing, saying `error`. Answers its event's id, none when one is open already or the
    /// agent is closed or unknown, since a hook can come after the close and no turn would ever
    /// close the item.
    ///
    /// # Errors
    ///
    /// The read's and the append's.
    pub fn turn_failed(
        &self,
        agent: &AgentId,
        error: Option<&str>,
    ) -> Result<Option<u64>, AppendError> {
        let state: Option<String> = self
            .connection()
            .query_row(
                "SELECT state FROM agent_sessions WHERE id = ?",
                [agent.as_str()],
                |row| row.get(0),
            )
            .optional()?;
        if state.is_none_or(|state| state == "closed") {
            return Ok(None);
        }
        if self
            .open_of(agent, &AttentionKind::Failed)?
            .next()
            .is_some()
        {
            return Ok(None);
        }
        let summary = error
            .filter(|error| !error.is_empty())
            .unwrap_or(TURN_FAILED);
        let opened = self.open_attention(raised(agent, AttentionKind::Failed, summary, None))?;
        Ok(Some(opened.1))
    }

    /// Opens the item `agent`'s harness asks. None for an agent gone or going, which can't be
    /// answered.
    ///
    /// # Errors
    ///
    /// The read's and the append's.
    pub fn ask_attention(
        &self,
        agent: &AgentId,
        asked: Asked<'_>,
    ) -> Result<Option<AttentionId>, AppendError> {
        let id = mint()?;
        Ok(self.ask_attention_as(&id, agent, asked)?.then_some(id))
    }

    /// Opens the item `agent`'s harness asks as `id`; whether it did, which it doesn't for an agent
    /// gone or going.
    ///
    /// # Errors
    ///
    /// The read's and the append's.
    pub fn ask_attention_as(
        &self,
        id: &AttentionId,
        agent: &AgentId,
        asked: Asked<'_>,
    ) -> Result<bool, AppendError> {
        let Asked {
            kind,
            summary,
            detail,
            asks,
            tool_use_id,
            main_agent,
        } = asked;
        let state: Option<String> = self
            .connection()
            .query_row(
                "SELECT state FROM agent_sessions WHERE id = ?",
                [agent.as_str()],
                |row| row.get(0),
            )
            .optional()?;
        if state.is_none_or(|state| ["closing", "closed", "failed"].contains(&state.as_str())) {
            return Ok(false);
        }
        let opened = AttentionOpened {
            tool_use_id,
            main_agent,
            detail,
            asks,
            ..raised(agent, kind, summary, None)
        };
        self.open_as(id, opened)?;
        Ok(true)
    }

    /// The agent started a turn of its own, so the failure before it no longer holds it up.
    ///
    /// # Errors
    ///
    /// The read's and the appends'.
    pub fn turn_started(&self, agent: &AgentId) -> Result<(), AppendError> {
        let failed: Vec<AttentionId> = self.open_of(agent, &AttentionKind::Failed)?.collect();
        for id in failed {
            self.close_attention(&id, AttentionClosedReason::Superseded, "system")?;
        }
        Ok(())
    }

    /// Closes as stale every approval and question left open by a daemon that stopped: the
    /// connection each would be answered on went with it, and a request still waiting is asked
    /// again, opening another. So too what an older build opened of an agent gone quiet, a kind no
    /// longer raised. Answers how many.
    ///
    /// # Errors
    ///
    /// The read's and the appends'.
    pub fn close_abandoned(&self) -> Result<usize, AppendError> {
        let abandoned: Vec<String> = self
            .connection()
            .prepare(
                "SELECT id FROM attention_items WHERE state = 'open' AND kind IN (?, ?, ?)
                 ORDER BY created_event_id",
            )?
            .query_map(
                (
                    AttentionKind::Approval.as_str(),
                    AttentionKind::Question.as_str(),
                    RETIRED_QUIET,
                ),
                |row| row.get(0),
            )?
            .collect::<rusqlite::Result<_>>()?;
        let mut closed = 0;
        for id in abandoned.iter().filter_map(|id| AttentionId::parse(id)) {
            self.close_attention(&id, AttentionClosedReason::Stale, "system")?;
            closed += 1;
        }
        Ok(closed)
    }

    /// The ids of `agent`'s open items of `kind`.
    fn open_of(
        &self,
        agent: &AgentId,
        kind: &AttentionKind,
    ) -> Result<impl Iterator<Item = AttentionId>, AppendError> {
        let open = self.reads().open_attention(agent.as_str())?;
        let kind = kind.clone();
        Ok(open
            .into_iter()
            .filter(move |item| item.kind == kind)
            .map(|item| item.id))
    }
}

/// An item Bazhen opens for `agent` itself, about no tool call.
pub(crate) fn raised(
    agent: &AgentId,
    kind: AttentionKind,
    summary: &str,
    message: Option<MessageId>,
) -> AttentionOpened {
    AttentionOpened {
        agent_id: agent.clone(),
        summary: summary.to_owned(),
        kind: Some(kind),
        task_id: None,
        message_id: message,
        tool_use_id: None,
        main_agent: true,
        detail: None,
        asks: Vec::new(),
    }
}

/// How `change` ends the start an open stuck-starting item is about, if it does: the harness came
/// up, or the start is over, as its process went or another start replaced it.
fn start_ended(change: &AgentChange) -> Option<AttentionClosedReason> {
    match change {
        AgentChange::Ready(_) => Some(AttentionClosedReason::AnsweredInTui),
        AgentChange::Exited(_)
        | AgentChange::Lost
        | AgentChange::Closing
        | AgentChange::Failed(_)
        | AgentChange::RespawnRequested
        | AgentChange::RespawnRejected(_)
        | AgentChange::RelaunchRequested(_)
        | AgentChange::RelaunchRejected(_) => Some(AttentionClosedReason::Stale),
        _ => None,
    }
}

/// Opens or closes the items `event`, just recorded, causes: mail given up on opens one, the end
/// of a start closes the item saying it hasn't come up, and an agent closing closes those only it
/// could have answered.
pub(crate) fn react(w: &Writer<'_>, event: &NewEvent) -> Result<(), AppendError> {
    if let NewEvent::Agent { agent, change, .. } = event
        && let Some(reason) = start_ended(change)
    {
        let stuck: Vec<AttentionId> = w.open_of(agent, &AttentionKind::StuckStarting)?.collect();
        for id in stuck {
            w.close_attention(&id, reason, "system")?;
        }
    }
    match event {
        NewEvent::Mail {
            message,
            change:
                MailChange::Undeliverable(MailUndeliverable {
                    reason: UndeliverableReason::GaveUp,
                }),
            ..
        } => {
            // A message the store doesn't hold, or whose agent's id it can't read, opens nothing.
            let Some(agent) = w.reads().message(message.as_str())?.map(|m| m.agent) else {
                return Ok(());
            };
            let Some(agent) = AgentId::parse(&agent) else {
                return Ok(());
            };
            let opened = raised(
                &agent,
                AttentionKind::Undeliverable,
                UNDELIVERABLE,
                Some(message.clone()),
            );
            w.open_attention(opened)?;
        }
        NewEvent::Agent {
            agent,
            change: AgentChange::Closed,
            ..
        } => {
            let open = w.reads().open_attention(agent.as_str())?;
            for item in open {
                let layer_held = w
                    .kinds
                    .attention(item.kind.as_str())
                    .is_some_and(|k| k.held);
                if !HARNESS_HELD.contains(&item.kind)
                    && !HUMAN_HELD.contains(&item.kind)
                    && !layer_held
                {
                    w.close_attention(&item.id, AttentionClosedReason::AgentClosed, "system")?;
                }
            }
        }
        _ => {}
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use bazhen_protocol::agents::AgentState;
    use bazhen_protocol::ids::{AgentId, AttentionId};
    use bazhen_protocol::mail::{
        ApprovalDetail, ApprovalDetailField, AttentionAction, AttentionKind,
    };
    use bazhen_protocol::mail_events::{
        ApprovalDecision, AttentionClosedReason, MailUndeliverable, UndeliverableReason,
    };

    use serde_json::{Value, json};

    use super::{Asked, AttentionItem, raised};
    use crate::redaction::hides_the_secret;

    #[test]
    fn an_item_asked_shows_how_long_its_summary_is_but_never_the_summary() {
        let asked = Asked {
            kind: AttentionKind::Approval,
            summary: "export TOKEN=s3cret",
            detail: None,
            asks: Vec::new(),
            tool_use_id: Some("toolu_01".to_owned()),
            main_agent: true,
        };
        hides_the_secret(&asked, &["summary: 19", "\"toolu_01\"", "main_agent: true"]);
    }
    use crate::events::NewEvent;
    use crate::testing::TempDir;
    use crate::{AgentChange, MailChange, Store};
    use crate::{AttentionView, OpenAttention};

    const AGENT: &str = "agent_01900000000070008000000000000001";
    const ENV: &str = "env_01900000000070008000000000000009";

    fn agent() -> AgentId {
        AgentId::parse(AGENT).unwrap()
    }

    /// A store with one agent, in `state`.
    fn store(dir: &TempDir, state: &str) -> Store {
        layered(dir, state, &[])
    }

    /// A store opened with `layers`, with one agent, in `state`.
    fn layered(dir: &TempDir, state: &str, layers: &[crate::Segment]) -> Store {
        let store = Store::open_layered(&dir.db("attention.db"), layers).unwrap();
        store
            .db
            .execute_batch(&format!(
                "INSERT INTO events (host_id, ts, type, entity_type, entity_id, actor, payload)
                   SELECT id, '2026-11-20T00:00:00.000Z', 'x', 'x', 'x', 'system', '{{}}' FROM host;
                 INSERT INTO environments (id, kind, created_event_id) VALUES ('{ENV}', 'local', 1);
                 INSERT INTO agent_sessions (id, environment_id, harness, project, cwd, state,
                   created_event_id, updated_event_id)
                   VALUES ('{AGENT}', '{ENV}', 'claude-code', 'p', '/w', '{state}', 1, 1);"
            ))
            .unwrap();
        store
    }

    fn open(store: &mut Store, kind: AttentionKind) -> AttentionId {
        store
            .write(|w| w.open_attention(raised(&agent(), kind, "s", None)))
            .unwrap()
            .0
    }

    /// Every item, oldest first: its kind, state and close reason, and the message it is about.
    fn items(store: &Store) -> Vec<(String, String, Option<String>, Option<String>)> {
        let mut rows = store
            .db
            .prepare(
                "SELECT kind, state, close_reason, message_id FROM attention_items
                 ORDER BY created_event_id",
            )
            .unwrap();
        rows.query_map((), |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
    }

    fn row(
        kind: &str,
        state: &str,
        reason: Option<&str>,
    ) -> (String, String, Option<String>, Option<String>) {
        (
            kind.to_owned(),
            state.to_owned(),
            reason.map(str::to_owned),
            None,
        )
    }

    #[test]
    fn mail_given_up_on_opens_an_item_about_it_and_mail_gone_with_its_agent_none() {
        let dir = TempDir::new("undeliverable");
        let mut store = store(&dir, "running");
        let give_up = |store: &mut Store, reason: UndeliverableReason| {
            let message = store
                .write(|w| w.queue_mail(&agent(), crate::NewMail::human("hi")))
                .unwrap()
                .0;
            store
                .write(|w| {
                    w.mail_step(
                        &message,
                        MailChange::Undeliverable(MailUndeliverable { reason }),
                    )
                })
                .unwrap();
            message
        };
        let abandoned = give_up(&mut store, UndeliverableReason::GaveUp);
        give_up(&mut store, UndeliverableReason::AgentClosed);
        let open = store.reads().open_attention(AGENT).unwrap();
        assert_eq!(
            (
                items(&store),
                open.iter().map(|i| i.open).collect::<Vec<_>>()
            ),
            (
                vec![(
                    "undeliverable".to_owned(),
                    "open".to_owned(),
                    None,
                    Some(abandoned.as_str().to_owned())
                )],
                vec![true]
            )
        );
    }

    #[test]
    fn lists_what_is_unanswered_with_its_project_and_when_it_opened_and_nothing_closed() {
        let dir = TempDir::new("unanswered");
        let mut store = store(&dir, "running");
        let ask = |store: &mut Store, kind: AttentionKind| {
            let asked = Asked {
                kind,
                summary: "s3cret",
                detail: None,
                asks: Vec::new(),
                tool_use_id: None,
                main_agent: true,
            };
            store
                .write(|w| w.ask_attention(&agent(), asked))
                .unwrap()
                .unwrap()
        };
        let closed = ask(&mut store, AttentionKind::Approval);
        store
            .write(|w| w.close_attention(&closed, AttentionClosedReason::Stale, "system"))
            .unwrap();
        store
            .db
            .execute("UPDATE agent_sessions SET project = 'proj'", ())
            .unwrap();
        let open = ask(&mut store, AttentionKind::Question);
        let event = store.reads().latest_event_id().unwrap();
        store
            .db
            .execute(
                "UPDATE events SET ts = '1970-01-01T00:00:01.500Z' WHERE id = ?",
                [i64::try_from(event).unwrap()],
            )
            .unwrap();
        let listed = |project: Option<&str>| super::Unanswered {
            id: open.clone(),
            event,
            opened_ms: Some(1500),
            kind: AttentionKind::Question,
            project: project.map(str::to_owned),
        };
        assert_eq!(store.reads().unanswered().unwrap(), [listed(Some("proj"))]);
        store
            .db
            .execute("UPDATE agent_sessions SET project = ''", ())
            .unwrap();
        assert_eq!(store.reads().unanswered().unwrap(), [listed(None)]);
    }

    #[test]
    fn a_failed_turn_opens_one_item_while_turns_keep_failing_and_a_turn_of_its_own_closes_it() {
        let dir = TempDir::new("failed");
        let mut store = store(&dir, "running");
        let fail = |store: &mut Store, error: Option<&str>| {
            store
                .write(|w| w.turn_failed(&agent(), error))
                .unwrap()
                .is_some()
        };
        let first = fail(&mut store, Some("overloaded"));
        let again = fail(&mut store, None);
        store.write(|w| w.turn_started(&agent())).unwrap();
        let after = fail(&mut store, Some(""));
        let summaries: Vec<String> = store
            .db
            .prepare("SELECT summary FROM attention_items ORDER BY created_event_id")
            .unwrap()
            .query_map((), |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(
            ((first, again, after), items(&store), summaries),
            (
                (true, false, true),
                vec![
                    row("failed", "closed", Some("superseded")),
                    row("failed", "open", None)
                ],
                vec!["overloaded".to_owned(), "A turn failed".to_owned()]
            )
        );
    }

    #[test]
    fn a_failed_turn_opens_nothing_for_an_agent_closed_or_unknown() {
        let dir = TempDir::new("failed-closed");
        let mut store = store(&dir, "closed");
        let unknown = AgentId::parse("agent_01900000000070008000000000000002").unwrap();
        let opened = (
            store.write(|w| w.turn_failed(&agent(), Some("late"))),
            store.write(|w| w.turn_failed(&unknown, Some("late"))),
        );
        assert_eq!(
            (opened.0.ok(), opened.1.ok(), items(&store)),
            (Some(None), Some(None), vec![])
        );
    }

    fn detail() -> ApprovalDetail {
        ApprovalDetail {
            tool: "Bash".to_owned(),
            command: Some("ls -la".to_owned()),
            path: None,
            cwd: Some("/w".to_owned()),
            files: None,
            input: Vec::new(),
            says: None,
            titled: false,
            cut: vec![ApprovalDetailField::Command],
        }
    }

    struct NoActions;

    impl AttentionView for NoActions {
        fn attention_actions(&self, _: &OpenAttention<'_>) -> Vec<AttentionAction> {
            Vec::new()
        }
    }

    #[test]
    fn opens_what_a_harness_asks_by_its_call_and_asker_for_a_live_agent_only() {
        let dir = TempDir::new("asked");
        let mut store = store(&dir, "running");
        let agent = agent();
        let asked = store.write(|w| {
            let approval = w.ask_attention(
                &agent,
                Asked {
                    kind: AttentionKind::Approval,
                    summary: "Bash: ls",
                    detail: None,
                    asks: Vec::new(),
                    tool_use_id: Some("toolu_1".to_owned()),
                    main_agent: false,
                },
            )?;
            w.connection()
                .execute("UPDATE agent_sessions SET state = 'closing'", ())?;
            let question = Asked {
                kind: AttentionKind::Question,
                summary: "Which?",
                detail: None,
                asks: Vec::new(),
                tool_use_id: None,
                main_agent: true,
            };
            let closing = w.ask_attention(&agent, question)?;
            Ok::<_, crate::AppendError>((approval.is_some(), closing))
        });
        let opened: Value = serde_json::from_str(
            &store
                .db
                .query_row(
                    "SELECT payload FROM events WHERE type = 'attention.opened'",
                    (),
                    |row| row.get::<_, String>(0),
                )
                .unwrap(),
        )
        .unwrap();
        assert_eq!(
            (
                asked.ok(),
                &opened["toolUseId"],
                &opened["mainAgent"],
                &opened["summary"]
            ),
            (
                Some((true, None)),
                &json!("toolu_1"),
                &json!(false),
                &json!("Bash: ls")
            )
        );
    }

    #[test]
    fn keeps_what_an_approval_asks_to_do_and_reads_it_back_with_the_item() {
        let dir = TempDir::new("asked-detail");
        let mut store = store(&dir, "running");
        let agent = agent();
        let asked = Asked {
            kind: AttentionKind::Approval,
            summary: "Bash: ls -la",
            detail: Some(detail()),
            asks: Vec::new(),
            tool_use_id: None,
            main_agent: true,
        };
        store.write(|w| w.ask_attention(&agent, asked)).unwrap();
        open(&mut store, AttentionKind::Escalation);
        let payload: String = store
            .db
            .query_row(
                "SELECT payload FROM events WHERE type = 'attention.opened' ORDER BY id",
                (),
                |row| row.get(0),
            )
            .unwrap();
        let opened: Value = serde_json::from_str(&payload).unwrap();
        assert_eq!(
            opened["detail"],
            json!({ "tool": "Bash", "command": "ls -la", "path": null, "cwd": "/w",
                    "files": null, "input": [], "says": null, "titled": false,
                    "cut": ["command"] })
        );
        let items = crate::agent_snapshot::attention(&store.db, &NoActions).unwrap();
        let details: Vec<_> = items.into_iter().map(|item| item.detail).collect();
        assert_eq!(details, [Some(detail()), None]);
    }

    #[test]
    fn reads_an_item_whose_kept_detail_doesnt_parse_without_it() {
        let dir = TempDir::new("unparsable-detail");
        let mut store = store(&dir, "running");
        let asked = Asked {
            kind: AttentionKind::Approval,
            summary: "Bash: ls -la",
            detail: Some(detail()),
            asks: Vec::new(),
            tool_use_id: None,
            main_agent: true,
        };
        store.write(|w| w.ask_attention(&agent(), asked)).unwrap();
        store
            .db
            .execute("UPDATE attention_items SET detail = '{\"tool\": 7}'", ())
            .unwrap();
        let read = crate::agent_snapshot::attention(&store.db, &NoActions).map(|items| {
            let read: Vec<_> = items.into_iter().map(|i| (i.summary, i.detail)).collect();
            read
        });
        assert_eq!(read.ok(), Some(vec![("Bash: ls -la".to_owned(), None)]));
    }

    #[test]
    fn records_whether_a_denials_reason_was_given_and_nothing_for_an_answer_without_one() {
        let dir = TempDir::new("reason-given");
        let mut store = store(&dir, "running");
        for given in [None, Some(true), Some(false)] {
            let approval = open(&mut store, AttentionKind::Approval);
            store
                .write(|w| {
                    w.answer_attention(&approval, ApprovalDecision::Deny, given, "user", None)
                })
                .unwrap();
        }
        let mut events = store
            .db
            .prepare("SELECT payload FROM events WHERE type = 'attention.answered' ORDER BY id")
            .unwrap();
        let recorded: Vec<serde_json::Value> = events
            .query_map((), |row| row.get::<_, String>(0))
            .unwrap()
            .map(|payload| serde_json::from_str(&payload.unwrap()).unwrap())
            .collect();
        assert_eq!(
            recorded,
            [
                serde_json::json!({ "decision": "deny" }),
                serde_json::json!({ "decision": "deny", "reasonGiven": true }),
                serde_json::json!({ "decision": "deny", "reasonGiven": false }),
            ]
        );
    }

    #[test]
    fn answers_an_open_approval_once_by_its_actor_and_settles_only_an_open_item() {
        let dir = TempDir::new("answered");
        let mut store = store(&dir, "running");
        let approval = open(&mut store, AttentionKind::Approval);
        let question = open(&mut store, AttentionKind::Question);
        let answered = store
            .write(|w| w.answer_attention(&approval, ApprovalDecision::Deny, None, "user", None));
        let again = store
            .write(|w| w.answer_attention(&approval, ApprovalDecision::Allow, None, "user", None));
        let settled = store.write(|w| {
            let first =
                w.settle_attention(&question, AttentionClosedReason::AnsweredInTui, "system")?;
            let second =
                w.settle_attention(&question, AttentionClosedReason::TimedOut, "system")?;
            let answered =
                w.settle_attention(&approval, AttentionClosedReason::TimedOut, "system")?;
            Ok::<_, crate::AppendError>((first.is_some(), second, answered))
        });
        let actor: String = store
            .db
            .query_row(
                "SELECT actor FROM events WHERE type = 'attention.answered'",
                (),
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(
            (
                answered.is_ok(),
                again.is_err(),
                settled.ok(),
                actor,
                items(&store)
            ),
            (
                true,
                true,
                Some((true, None, None)),
                "user".to_owned(),
                vec![
                    row("approval", "closed", Some("answered")),
                    row("question", "closed", Some("answered_in_tui")),
                ]
            )
        );
    }

    #[test]
    fn an_agent_closing_closes_what_only_it_could_answer_and_leaves_the_rest() {
        let dir = TempDir::new("closed");
        let mut store = store(&dir, "closing");
        for kind in [
            AttentionKind::Failed,
            AttentionKind::Approval,
            AttentionKind::StuckStarting,
            AttentionKind::Escalation,
            AttentionKind::Question,
            AttentionKind::TaskDone,
        ] {
            open(&mut store, kind);
        }
        store
            .write(|w| {
                w.append(&NewEvent::Agent {
                    agent: agent(),
                    actor: "system".to_owned(),
                    change: AgentChange::Closed,
                })
            })
            .unwrap();
        assert_eq!(
            items(&store),
            vec![
                row("failed", "closed", Some("agent_closed")),
                row("approval", "open", None),
                row("stuck_starting", "closed", Some("agent_closed")),
                row("escalation", "open", None),
                row("question", "open", None),
                row("task_done", "open", None),
            ]
        );
    }

    const fn layer_kind(name: &'static str, held: bool) -> super::AttentionKindSpec {
        super::AttentionKindSpec {
            name,
            label: "Stale note",
            tone: bazhen_protocol::views::Tone::Caution,
            actions: &[AttentionAction::Reply, AttentionAction::Dismiss],
            held,
        }
    }

    const fn segment(
        name: &'static str,
        attention: &'static [super::AttentionKindSpec],
    ) -> crate::Segment {
        crate::Segment {
            name,
            owns: &[],
            adopts: &[],
            migrations: &[],
            events: &[],
            attention,
        }
    }

    const NOTES: crate::Segment = segment(
        "notes",
        &[
            layer_kind("note.stale", false),
            layer_kind("note.kept", true),
        ],
    );
    const OTHER: crate::Segment = segment("other", &[layer_kind("other.stale", false)]);

    /// Closes `id` for the layer `owner` as answered, by `actor`; whether that was done.
    fn answers(
        store: &mut Store,
        owner: crate::Owner,
        actor: &crate::LayerActor,
        id: &AttentionId,
    ) -> bool {
        store
            .write(|w| w.close_layer_attention_replied(owner, actor, id))
            .is_ok()
    }

    /// An open item of the layer `NOTES`, and the store it is in with that layer.
    fn asked_by_notes(dir: &TempDir) -> (Store, crate::Owner, AttentionId) {
        let mut store = layered(dir, "running", &[NOTES, OTHER]);
        let notes = store.owner("notes").unwrap();
        let by = crate::LayerActor::System;
        let id = store
            .write(|w| w.raise_layer_attention(notes, &by, "note.kept", &agent(), "Go?", vec![]))
            .unwrap();
        (store, notes, id)
    }

    #[test]
    fn a_layer_closes_an_item_as_answered_for_the_human() {
        let dir = TempDir::new("answered-human");
        let (mut store, notes, id) = asked_by_notes(&dir);
        assert!(answers(&mut store, notes, &crate::LayerActor::User, &id));
        assert_eq!(items(&store), [row("note.kept", "closed", Some("replied"))]);
    }

    #[test]
    fn a_layer_closes_no_item_as_answered_for_an_agent() {
        let dir = TempDir::new("answered-agent");
        let (mut store, notes, id) = asked_by_notes(&dir);
        let by = crate::LayerActor::Agent(agent());
        assert!(!answers(&mut store, notes, &by, &id));
        assert_eq!(items(&store), [row("note.kept", "open", None)]);
    }

    #[test]
    fn a_layer_closes_no_item_as_answered_for_the_system() {
        let dir = TempDir::new("answered-system");
        let (mut store, notes, id) = asked_by_notes(&dir);
        assert!(!answers(&mut store, notes, &crate::LayerActor::System, &id));
        assert_eq!(items(&store), [row("note.kept", "open", None)]);
    }

    #[test]
    fn a_layer_closes_no_core_item_and_no_other_layer_s_as_answered() {
        let dir = TempDir::new("answered-others");
        let (mut store, notes, id) = asked_by_notes(&dir);
        let core = open(&mut store, AttentionKind::Escalation);
        let other = store.owner("other").unwrap();
        let human = crate::LayerActor::User;
        assert_eq!(
            [
                answers(&mut store, notes, &human, &core),
                answers(&mut store, other, &human, &id),
            ],
            [false, false]
        );
        assert_eq!(
            items(&store),
            [
                row("note.kept", "open", None),
                row("escalation", "open", None)
            ]
        );
    }

    #[test]
    fn a_layer_raises_and_closes_only_its_own_kinds_of_item_saying_what_it_raised_it_with() {
        let dir = TempDir::new("layer-kinds");
        let mut store = layered(&dir, "running", &[NOTES, OTHER]);
        let (notes, other) = (store.owner("notes").unwrap(), store.owner("other").unwrap());
        let raise = |store: &mut Store, owner, kind| {
            store.write(|w| {
                w.raise_layer_attention(
                    owner,
                    &crate::LayerActor::System,
                    kind,
                    &agent(),
                    "Note 4 went stale",
                    Vec::new(),
                )
            })
        };
        let stale = raise(&mut store, notes, "note.stale").unwrap();
        let theirs = raise(&mut store, other, "other.stale").unwrap();
        let core = open(&mut store, AttentionKind::Escalation);
        for kind in ["other.stale", "escalation", "note.lost"] {
            let refused = raise(&mut store, notes, kind);
            assert!(
                matches!(refused, Err(crate::AppendError::Refused { .. })),
                "{kind}: {refused:?}"
            );
        }
        for id in [&theirs, &core] {
            let refused =
                store.write(|w| w.close_layer_attention(notes, &crate::LayerActor::System, id));
            assert!(
                matches!(refused, Err(crate::AppendError::Refused { .. })),
                "{refused:?}"
            );
        }
        store
            .write(|w| w.close_layer_attention(notes, &crate::LayerActor::System, &stale))
            .unwrap();
        assert_eq!(
            items(&store),
            vec![
                row("note.stale", "closed", Some("stale")),
                row("other.stale", "open", None),
                row("escalation", "open", None),
            ]
        );
        let summary: String = store
            .db
            .query_row(
                "SELECT summary FROM attention_items WHERE id = ?1",
                [stale.as_str()],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(summary, "Note 4 went stale");
    }

    #[test]
    fn an_agent_closing_leaves_open_a_layer_s_kind_held_past_it_and_closes_the_rest() {
        let dir = TempDir::new("layer-held");
        let mut store = layered(&dir, "closing", &[NOTES]);
        let notes = store.owner("notes").unwrap();
        for kind in ["note.stale", "note.kept"] {
            store
                .write(|w| {
                    w.raise_layer_attention(
                        notes,
                        &crate::LayerActor::System,
                        kind,
                        &agent(),
                        "s",
                        Vec::new(),
                    )
                })
                .unwrap();
        }
        store
            .write(|w| {
                w.append(&NewEvent::Agent {
                    agent: agent(),
                    actor: "system".to_owned(),
                    change: AgentChange::Closed,
                })
            })
            .unwrap();
        assert_eq!(
            items(&store),
            vec![
                row("note.stale", "closed", Some("agent_closed")),
                row("note.kept", "open", None),
            ]
        );
    }

    #[test]
    fn closes_as_stale_the_approvals_and_questions_a_stopped_daemon_left_open() {
        let dir = TempDir::new("abandoned");
        let mut store = store(&dir, "running");
        let approval = open(&mut store, AttentionKind::Approval);
        open(&mut store, AttentionKind::Question);
        open(&mut store, AttentionKind::Failed);
        let closed = store
            .write(|w| {
                let closed = w.close_abandoned()?;
                Ok::<_, crate::AppendError>(closed)
            })
            .unwrap();
        let read = store.reads().attention_item(approval.as_str()).unwrap();
        assert_eq!(
            (closed, items(&store), read),
            (
                2,
                vec![
                    row("approval", "closed", Some("stale")),
                    row("question", "closed", Some("stale")),
                    row("failed", "open", None),
                ],
                Some(AttentionItem {
                    id: approval.clone(),
                    agent: agent(),
                    kind: AttentionKind::Approval,
                    open: false,
                    message_id: None,
                    agent_state: Some(AgentState::Running),
                    task_id: None,
                })
            )
        );
    }

    /// An older build's daemon opened them, and nothing in this one closes them otherwise.
    #[test]
    fn closes_as_stale_the_items_an_older_build_left_open_of_an_agent_gone_quiet() {
        let dir = TempDir::new("abandoned-quiet");
        let mut store = store(&dir, "running");
        open(&mut store, AttentionKind::Unknown("quiet".to_owned()));
        open(&mut store, AttentionKind::Unknown("other".to_owned()));
        let closed = store
            .write(|w| {
                let closed = w.close_abandoned()?;
                Ok::<_, crate::AppendError>(closed)
            })
            .unwrap();
        assert_eq!(
            (closed, items(&store)),
            (
                1,
                vec![
                    row("quiet", "closed", Some("stale")),
                    row("other", "open", None),
                ]
            )
        );
    }

    #[test]
    fn counts_only_the_abandoned_items_it_closed() {
        let dir = TempDir::new("abandoned-unreadable");
        let mut store = store(&dir, "running");
        open(&mut store, AttentionKind::Approval);
        store
            .db
            .execute(
                "INSERT INTO attention_items (id, agent_session_id, state, summary, main_agent,
                   created_event_id, updated_event_id, kind)
                   VALUES ('not-an-id', ?, 'open', 's', 1, 1, 1, 'question')",
                [AGENT],
            )
            .unwrap();
        let closed = store
            .write(|w| {
                let closed = w.close_abandoned()?;
                Ok::<_, crate::AppendError>(closed)
            })
            .unwrap();
        assert_eq!(closed, 1);
    }

    #[test]
    fn reads_the_task_an_item_is_about_as_recorded_and_none_for_one_about_none() {
        let dir = TempDir::new("attention-task");
        let mut store = store(&dir, "running");
        let task = "task_0190a1b2c3d47abc8def0123456789b1";
        let about = |task: Option<&str>| {
            let mut opened = raised(&agent(), AttentionKind::Escalation, "s", None);
            opened.task_id = task.map(str::to_owned);
            opened
        };
        let first = store
            .write(|w| w.open_attention(about(Some(task))))
            .unwrap()
            .0;
        store
            .write(|w| w.open_attention(about(Some("not a task"))))
            .unwrap();
        store.write(|w| w.open_attention(about(None))).unwrap();
        let reads = store.reads();
        let open: Vec<Option<String>> = reads
            .open_attention(agent().as_str())
            .unwrap()
            .into_iter()
            .map(|item| item.task_id)
            .collect();
        let read = reads.attention_item(first.as_str()).unwrap().unwrap();
        assert_eq!(
            (open, read.task_id),
            (
                vec![Some(task.to_owned()), Some("not a task".to_owned()), None],
                Some(task.to_owned())
            )
        );
    }
}
