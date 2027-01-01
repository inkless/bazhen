//! An agent's mail as the mailbox reads and writes it: a message queued for it, a step it takes
//! towards delivery, and who sent it.

use bazhen_protocol::agents::{Activity, ActivitySource};
use bazhen_protocol::ids::{AgentId, AttentionId, HostId, MessageId, ObservedId};
use bazhen_protocol::mail::{
    AgentMessage, AgentMessagesResponse, ListedMessage, MailboxState, MessageSender,
};
use bazhen_protocol::mail_events::{
    AwaySender, MailQueued, MailRequeued, MessageObserved, RequeueReason,
};
use bazhen_protocol::names::{AgentName, ComputerName};
use rusqlite::OptionalExtension;
use rusqlite::types::Type;

use crate::events::{AppendError, NewEvent, int, unsigned_or_null};
use crate::{MailChange, Reads, ViewError, Writer};

/// One message in an agent's mailbox, as its row records it. Its `Debug` shows the body and the
/// words by their length alone.
#[derive(Clone, PartialEq, Eq)]
pub struct Message {
    pub agent: String,
    pub body: String,
    pub state: MailboxState,
    pub sender: MessageSender,
    /// What the sender wrote, when the body frames it.
    pub words: Option<String>,
    /// The item the human answered with it.
    pub answers: Option<AttentionId>,
}

impl std::fmt::Debug for Message {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Message")
            .field("agent", &self.agent)
            .field("body", &self.body.len())
            .field("state", &self.state)
            .field("sender", &self.sender)
            .field("words", &self.words.as_ref().map(String::len))
            .field("answers", &self.answers)
            .finish()
    }
}

/// Mail to queue: its body as the agent is to read it, who it is from, and, when the body frames
/// what they wrote, their words. Its `Debug` shows each text by its length alone.
#[derive(Clone, PartialEq, Eq)]
pub struct NewMail<'a> {
    pub body: &'a str,
    pub sender: MessageSender,
    pub words: Option<&'a str>,
    /// The item the human answers with it.
    pub answers: Option<AttentionId>,
}

impl<'a> NewMail<'a> {
    /// The human's words, as they wrote them.
    #[must_use]
    pub fn human(body: &'a str) -> Self {
        Self {
            body,
            sender: MessageSender::Human,
            words: None,
            answers: None,
        }
    }
}

impl std::fmt::Debug for NewMail<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NewMail")
            .field("body", &self.body.len())
            .field("sender", &self.sender)
            .field("words", &self.words.map(str::len))
            .field("answers", &self.answers)
            .finish()
    }
}

/// The message in the first twelve columns of `row`, as the reads of an agent's mail select them.
fn mailed_as(row: &rusqlite::Row<'_>) -> rusqlite::Result<AgentMessage> {
    let id: String = row.get(0)?;
    let to: String = row.get(1)?;
    Ok(AgentMessage {
        id: MessageId::parse(&id).ok_or_else(|| unreadable_id(0))?,
        to: AgentId::parse(&to).ok_or_else(|| unreadable_id(1))?,
        sender: sender_of(row, 2)?,
        text: row.get(8)?,
        state: state_at(9, row.get(9)?)?,
        sent_at: row.get(10)?,
        settled_at: row.get(11)?,
        answers: answers_of(row.get(12)?, 12)?,
    })
}

/// Who sent a row, which `sender_of` reads from these columns.
const SENDER: &str = "m.from_agent_id, m.composed, m.away_computer, m.away_on, m.away_agent, \
                      m.away_name";

/// Whether anyone knows who sent a row.
const KNOWN_SENDER: &str =
    "(m.from_agent_id IS NOT NULL OR m.composed IS NOT NULL OR m.away_computer IS NOT NULL)";

/// Who sent a row whose [`SENDER`] starts at the column `at`: an agent of another computer, the
/// agent `from_agent_id` names, else Bazhen for composed mail and the human for the rest, or nobody
/// known for mail from before that was kept.
fn sender_of(row: &rusqlite::Row<'_>, at: usize) -> rusqlite::Result<MessageSender> {
    if let Some(computer) = row.get::<_, Option<String>>(at + 2)? {
        let away = away_of(row, &computer, at + 2)?;
        return Ok(MessageSender::Away {
            computer: away.computer,
            on: away.on,
            agent_id: away.agent_id,
            name: away.name,
        });
    }
    let from: Option<String> = row.get(at)?;
    let composed: Option<bool> = row.get(at + 1)?;
    match (from, composed) {
        (Some(from), _) => AgentId::parse(&from)
            .map(|agent_id| MessageSender::Agent { agent_id })
            .ok_or_else(|| unreadable_id(at)),
        (None, Some(true)) => Ok(MessageSender::Bazhen),
        (None, Some(false)) => Ok(MessageSender::Human),
        (None, None) => Ok(MessageSender::Unknown),
    }
}

/// The agent of another computer `computer` that the columns after `at` name.
fn away_of(row: &rusqlite::Row<'_>, computer: &str, at: usize) -> rusqlite::Result<AwaySender> {
    let on: String = row.get(at + 1)?;
    let agent: String = row.get(at + 2)?;
    let name: Option<String> = row.get(at + 3)?;
    Ok(AwaySender {
        computer: HostId::parse(computer).ok_or_else(|| unreadable_id(at))?,
        on: ComputerName::parse(&on).map_err(|_| unreadable_id(at + 1))?,
        agent_id: AgentId::parse(&agent).ok_or_else(|| unreadable_id(at + 2))?,
        name: name
            .map(|name| AgentName::parse(&name).map_err(|_| unreadable_id(at + 3)))
            .transpose()?,
    })
}

/// The item a row answers; none where it answers none.
fn answers_of(item: Option<String>, at: usize) -> rusqlite::Result<Option<AttentionId>> {
    item.map(|item| AttentionId::parse(&item).ok_or_else(|| unreadable_id(at)))
        .transpose()
}

fn unreadable_id(at: usize) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(at, Type::Text, "not an id".into())
}

/// Where one message stands, without its body: whose it is and its state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessageState {
    pub id: String,
    pub agent: String,
    pub state: MailboxState,
}

/// A message as a wait for its reply reads it: who sent it to whom, its state, and the first
/// message its recipient queued back to its sender once it had reached the recipient.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sent {
    /// The agent that sent it; none for one from the human or Bazhen.
    pub from: Option<String>,
    pub to: String,
    pub state: MailboxState,
    pub reply: Option<String>,
}

/// What a wait for an agent's turn after its mail reads of it: what it was last recorded doing,
/// and at which event; how many messages to it are still on their way; the last event that
/// settled one, other than as undeliverable; and, where the last recorded isn't its harness's
/// own word, the last that was, with its event.
#[derive(Debug, Clone, PartialEq)]
pub struct TurnAfterMail {
    pub activity: Option<Activity>,
    pub activity_at: Option<u64>,
    pub in_flight: u64,
    pub last_settled: Option<u64>,
    pub last_native: Option<(Activity, u64)>,
}

/// How many ids one statement reads, well under `SQLite`'s limit on a statement's parameters.
const IDS_A_READ: usize = 500;

/// A stored state, as the protocol names it; one it doesn't is a failure to read column `at`.
fn state_at(at: usize, state: String) -> rusqlite::Result<MailboxState> {
    serde_json::from_value(serde_json::Value::String(state))
        .map_err(|err| rusqlite::Error::FromSqlConversionFailure(at, Type::Text, Box::new(err)))
}

/// What an observed send records, as shown: its summary and text already cut and cleaned.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct ObservedSend<'a> {
    pub summary: &'a str,
    pub text: &'a str,
    /// Whether `text` is only the start of what was sent.
    pub cut: bool,
    /// Whether the harness said it was sent.
    pub accepted: bool,
    /// The tool call that sent it.
    pub tool_use_id: &'a str,
}

/// What an agent sent, and its summary, are mail: each shows only how long it is.
impl std::fmt::Debug for ObservedSend<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ObservedSend")
            .field("summary", &self.summary.len())
            .field("text", &self.text.len())
            .field("cut", &self.cut)
            .field("accepted", &self.accepted)
            .field("tool_use_id", &self.tool_use_id)
            .finish()
    }
}

/// The text of an observed send, as the event log keeps it.
#[derive(Clone, PartialEq, Eq)]
pub struct ObservedText {
    pub text: String,
    /// Whether it is only the start of what was sent; `None` for one recorded before that was.
    pub cut: Option<bool>,
}

/// What an agent sent is mail: it shows only how long it is.
impl std::fmt::Debug for ObservedText {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ObservedText")
            .field("text", &self.text.len())
            .field("cut", &self.cut)
            .finish()
    }
}

/// One of an agent's messages as the mailbox hands it over and settles it.
#[derive(Clone, PartialEq, Eq)]
pub struct Mail {
    pub id: String,
    pub body: String,
    /// The turn it was seen in, or folded into.
    pub prompt_id: Option<String>,
    /// When it was first offered, for one offered before.
    pub first_offered: Option<String>,
    /// How often the agent's side has failed it.
    pub failures: u32,
}

/// A message's body is mail: it shows only how long it is.
impl std::fmt::Debug for Mail {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Mail")
            .field("id", &self.id)
            .field("body", &self.body.len())
            .field("prompt_id", &self.prompt_id)
            .field("first_offered", &self.first_offered)
            .field("failures", &self.failures)
            .finish()
    }
}

/// What an agent's message to another names it by: the reader is told which peer wrote it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sender {
    /// Its name; empty for an agent from before agents had names.
    pub name: String,
    pub harness: String,
    /// Where it works: its session's folder there where that is on another computer, else
    /// where it was launched.
    pub folder: String,
}

impl Reads<'_> {
    /// The message `id`; `None` for one the store doesn't know.
    ///
    /// # Errors
    ///
    /// `SQLite`'s, or a stored state the protocol doesn't name, as a failure to read its column.
    pub fn message(self, id: &str) -> rusqlite::Result<Option<Message>> {
        self.0
            .query_row(
                &format!(
                    "SELECT m.agent_session_id, m.body, m.state, m.words, m.answers, {SENDER}
                     FROM mailbox m WHERE m.id = ?"
                ),
                [id],
                |row| {
                    Ok(Message {
                        agent: row.get(0)?,
                        body: row.get(1)?,
                        state: state_at(2, row.get(2)?)?,
                        words: row.get(3)?,
                        answers: answers_of(row.get(4)?, 4)?,
                        sender: sender_of(row, 5)?,
                    })
                },
            )
            .optional()
    }

    /// The newest `limit` messages to or from `agent`, oldest first, each with what its sender
    /// wrote, when it was queued, and when it was first seen, delivered or given up, unless it
    /// went back to the queue since.
    ///
    /// # Errors
    ///
    /// `SQLite`'s, or a stored id or state the protocol doesn't name, as a failure to read its
    /// column.
    pub fn agent_messages(self, agent: &str, limit: u32) -> rusqlite::Result<Vec<AgentMessage>> {
        let mut statement = self.0.prepare(&format!(
            "SELECT * FROM (
               SELECT m.id, m.agent_session_id, {SENDER},
                      coalesce(m.words, m.body), m.state, c.ts,
                      CASE WHEN m.state IN ('seen', 'delivered', 'undeliverable') THEN s.ts END,
                      m.answers, m.created_event_id
               FROM mailbox m JOIN events c ON c.id = m.created_event_id
               LEFT JOIN events s ON s.id = m.settled_event_id
               WHERE m.agent_session_id = ?1 OR m.from_agent_id = ?1
               ORDER BY m.created_event_id DESC LIMIT ?2
             ) ORDER BY created_event_id"
        ))?;
        let rows = statement.query_map((agent, limit), mailed_as)?;
        rows.collect()
    }

    /// The newest `limit` messages `agent` sent or was sent before the event `before`, or of all of
    /// them, whichever way and to whichever computer each went, newest first, with how many there are
    /// and what `before` takes for those after them. Mail nobody knows the sender of is neither listed
    /// nor counted, nor is a message whose event the log no longer has.
    ///
    /// # Errors
    ///
    /// `SQLite`'s, or a stored row that doesn't read as the protocol's.
    pub fn message_page(
        self,
        agent: &str,
        before: Option<u64>,
        limit: u32,
    ) -> Result<AgentMessagesResponse, ViewError> {
        let before = before.map(|event| i64::try_from(event).unwrap_or(i64::MAX));
        // One more than is shown says whether there is a page after it.
        let read = limit.saturating_add(1);
        let mailed = self
            .mailed(agent, read, before.unwrap_or(i64::MAX))?
            .into_iter();
        let observed = self.observed(agent, read, before)?.into_iter();
        let away = self
            .away_by(agent, read, before.unwrap_or(i64::MAX))?
            .into_iter();
        let mut listed: Vec<(i64, ListedMessage)> = mailed
            .map(|(event, message)| (event, ListedMessage::Mailed(message)))
            .chain(observed.map(|(event, row)| (event, ListedMessage::Observed(row))))
            .chain(away.map(|(event, sent)| (event, ListedMessage::Away(sent))))
            .collect();
        listed.sort_unstable_by_key(|(event, _)| std::cmp::Reverse(*event));
        let shown = usize::try_from(limit).unwrap_or(usize::MAX);
        let is_more = listed.len() > shown;
        listed.truncate(shown);
        let last = listed
            .last()
            .and_then(|(event, _)| u64::try_from(*event).ok());
        let count: i64 = self.0.query_row(
            &format!(
                "SELECT (SELECT count(*) FROM mailbox m JOIN events e ON e.id = m.created_event_id
                     WHERE (m.agent_session_id = ?1 OR m.from_agent_id = ?1)
                       AND {KNOWN_SENDER})
                  + (SELECT count(*) FROM observed_messages o JOIN events e
                       ON e.id = o.created_event_id
                     WHERE o.from_agent_id = ?1 OR o.to_agent_id = ?1)
                  + (SELECT count(*) FROM away_sent s JOIN events e ON e.id = s.created_event_id
                     WHERE s.from_agent_id = ?1)"
            ),
            [agent],
            |row| row.get(0),
        )?;
        Ok(AgentMessagesResponse {
            messages: listed.into_iter().map(|(_, message)| message).collect(),
            count: u64::try_from(count).unwrap_or(0),
            next: last.filter(|_| is_more),
        })
    }

    /// The newest `limit` messages of the mailbox to or from `agent`, queued before the event
    /// `before`, newest first, each with that event, what its sender wrote, when it was queued, and
    /// when it was first seen, delivered or given up, unless it went back to the queue since.
    fn mailed(
        self,
        agent: &str,
        limit: u32,
        before: i64,
    ) -> rusqlite::Result<Vec<(i64, AgentMessage)>> {
        let mut statement = self.0.prepare(&format!(
            "SELECT m.id, m.agent_session_id, {SENDER},
                    coalesce(m.words, m.body), m.state, c.ts,
                    CASE WHEN m.state IN ('seen', 'delivered', 'undeliverable') THEN s.ts END,
                    m.answers, m.created_event_id
             FROM mailbox m JOIN events c ON c.id = m.created_event_id
             LEFT JOIN events s ON s.id = m.settled_event_id
             WHERE (m.agent_session_id = ?1 OR m.from_agent_id = ?1) AND m.created_event_id < ?3
               AND {KNOWN_SENDER}
             ORDER BY m.created_event_id DESC LIMIT ?2"
        ))?;
        let rows = statement.query_map((agent, limit, before), |row| {
            Ok((row.get(13)?, mailed_as(row)?))
        })?;
        rows.collect()
    }

    /// What the observed message `id` said; `None` for one the store doesn't know.
    ///
    /// # Errors
    ///
    /// `SQLite`'s.
    pub fn observed_text(self, id: &str) -> rusqlite::Result<Option<ObservedText>> {
        self.0
            .query_row(
                "SELECT e.payload ->> 'text', e.payload ->> 'cut'
                 FROM observed_messages o JOIN events e ON e.id = o.created_event_id
                 WHERE o.id = ?",
                [id],
                |row| {
                    Ok(ObservedText {
                        text: row.get(0)?,
                        cut: row.get(1)?,
                    })
                },
            )
            .optional()
    }

    /// Where each of the messages `ids` the store knows stands, in no order, its body unread:
    /// one the store doesn't know is left out.
    ///
    /// # Errors
    ///
    /// `SQLite`'s, or a stored state the protocol doesn't name, as a failure to read its column.
    pub fn message_states(self, ids: &[&str]) -> rusqlite::Result<Vec<MessageState>> {
        let mut found = Vec::new();
        for some in ids.chunks(IDS_A_READ) {
            let marks = vec!["?"; some.len()].join(", ");
            let mut rows = self.0.prepare(&format!(
                "SELECT id, agent_session_id, state FROM mailbox WHERE id IN ({marks})"
            ))?;
            let read = rows.query_map(rusqlite::params_from_iter(some), |row| {
                Ok(MessageState {
                    id: row.get(0)?,
                    agent: row.get(1)?,
                    state: state_at(2, row.get(2)?)?,
                })
            })?;
            for state in read {
                found.push(state?);
            }
        }
        Ok(found)
    }

    /// The agents with at least one queued message. A recipient whose id isn't an agent's is
    /// passed over, so it keeps no other agent from its mail.
    ///
    /// # Errors
    ///
    /// `SQLite`'s.
    pub fn agents_with_queued_mail(self) -> rusqlite::Result<Vec<AgentId>> {
        let mut rows = self
            .0
            .prepare("SELECT DISTINCT agent_session_id FROM mailbox WHERE state = 'queued'")?;
        let mut agents = Vec::new();
        for agent in rows.query_map([], |row| row.get::<_, String>(0))? {
            if let Some(agent) = AgentId::parse(&agent?) {
                agents.push(agent);
            }
        }
        Ok(agents)
    }

    /// The message `id` as a wait for its reply reads it, none for one the store doesn't know.
    /// Mail its recipient queued before the message reached it crossed it, and answers something
    /// else; a message reaches its recipient once offered to it, or taken in another way.
    ///
    /// # Errors
    ///
    /// `SQLite`'s, or a stored state the protocol doesn't name.
    pub fn sent(self, id: &str) -> rusqlite::Result<Option<Sent>> {
        let found = self
            .0
            .query_row(
                "SELECT m.agent_session_id, m.from_agent_id, m.state,
                   (SELECT min(e.id) FROM events e
                     WHERE e.entity_type = 'message' AND e.entity_id = m.id
                       AND e.type IN ('mailbox.offered', 'mailbox.accepted', 'mailbox.seen',
                                      'mailbox.delivered'))
                 FROM mailbox m WHERE m.id = ?",
                [id],
                |row| {
                    let to: String = row.get(0)?;
                    let from: Option<String> = row.get(1)?;
                    Ok((
                        to,
                        from,
                        state_at(2, row.get(2)?)?,
                        unsigned_or_null(row, 3)?,
                    ))
                },
            )
            .optional()?;
        let Some((to, from, state, reached)) = found else {
            return Ok(None);
        };
        let reply = match (&from, reached) {
            (Some(sender), Some(reached)) => self
                .0
                .query_row(
                    "SELECT id FROM mailbox
                      WHERE from_agent_id = ? AND agent_session_id = ? AND created_event_id > ?
                      ORDER BY created_event_id LIMIT 1",
                    (to.as_str(), sender.as_str(), int(reached)?),
                    |row| row.get(0),
                )
                .optional()?,
            _ => None,
        };
        Ok(Some(Sent {
            from,
            to,
            state,
            reply,
        }))
    }

    /// `agent_id`'s turn as it stands against its mail.
    ///
    /// # Errors
    ///
    /// `SQLite`'s.
    pub fn turn_after_mail(self, agent_id: &str) -> rusqlite::Result<TurnAfterMail> {
        let latest = self
            .0
            .query_row(
                "SELECT activity, updated_event_id FROM activity_latest
                  WHERE agent_session_id = ?",
                [agent_id],
                |row| Ok((row.get::<_, String>(0)?, unsigned_or_null(row, 1)?)),
            )
            .optional()?;
        let (in_flight, last_settled) = self.0.query_row(
            "SELECT count(*) FILTER (WHERE state NOT IN ('seen', 'delivered', 'undeliverable')),
               max(settled_event_id) FILTER (WHERE state <> 'undeliverable')
             FROM mailbox WHERE agent_session_id = ?",
            [agent_id],
            |row| Ok((crate::events::unsigned(row, 0)?, unsigned_or_null(row, 1)?)),
        )?;
        let (activity, activity_at) = match latest {
            Some((text, at)) => (serde_json::from_str::<Activity>(&text).ok(), at),
            None => (None, None),
        };
        let guessed = activity
            .as_ref()
            .is_some_and(|a| a.source != ActivitySource::Native);
        let last_native = if guessed {
            self.0
                .query_row(
                    "SELECT id, payload FROM events WHERE entity_type = 'agent' AND entity_id = ?
                       AND type = 'agent.activity' AND json_extract(payload, '$.source') = 'native'
                     ORDER BY id DESC LIMIT 1",
                    [agent_id],
                    |row| Ok((crate::events::unsigned(row, 0)?, row.get::<_, String>(1)?)),
                )
                .optional()?
                .and_then(|(at, text)| Some((serde_json::from_str(&text).ok()?, at)))
        } else {
            None
        };
        Ok(TurnAfterMail {
            activity,
            activity_at,
            in_flight,
            last_settled,
            last_native,
        })
    }

    /// `agent_id`'s messages in any of `states`, oldest first.
    ///
    /// # Errors
    ///
    /// `SQLite`'s.
    pub fn mail(self, agent_id: &str, states: &[MailboxState]) -> rusqlite::Result<Vec<Mail>> {
        let marks = vec!["?"; states.len()].join(", ");
        let mut rows = self.0.prepare(&format!(
            "SELECT m.id, m.body, m.prompt_id, e.ts, m.failures FROM mailbox m
               LEFT JOIN events e ON e.id = m.first_offered_event_id
             WHERE m.agent_session_id = ? AND m.state IN ({marks})
             ORDER BY m.created_event_id"
        ))?;
        let params = std::iter::once(agent_id).chain(states.iter().map(|s| s.as_str()));
        rows.query_map(rusqlite::params_from_iter(params), |row| {
            Ok(Mail {
                id: row.get(0)?,
                body: row.get(1)?,
                prompt_id: row.get(2)?,
                first_offered: row.get(3)?,
                failures: row.get(4)?,
            })
        })?
        .collect()
    }

    /// The ids of `agent_id`'s messages in `state`, the oldest first, each with when it last came to
    /// wait in Bazhen: as it was queued, or went back.
    ///
    /// # Errors
    ///
    /// `SQLite`'s.
    pub fn mail_since(
        self,
        agent_id: &str,
        state: MailboxState,
    ) -> rusqlite::Result<Vec<(String, String)>> {
        let mut rows = self.0.prepare(
            "SELECT m.id, (SELECT e.ts FROM events e
                            WHERE e.entity_type = 'message' AND e.entity_id = m.id
                              AND e.type IN ('mailbox.queued', 'mailbox.requeued')
                            ORDER BY e.id DESC LIMIT 1)
             FROM mailbox m
             WHERE m.agent_session_id = ? AND m.state = ?
             ORDER BY m.created_event_id",
        )?;
        rows.query_map([agent_id, state.as_str()], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })?
        .collect()
    }

    /// What `agent_id`'s message to another names it by; `None` for an agent the store doesn't
    /// know.
    ///
    /// # Errors
    ///
    /// `SQLite`'s, or a row no launch could have written.
    pub fn sender(self, agent_id: &str) -> rusqlite::Result<Option<Sender>> {
        let Some(launch) = self.agent_launch(agent_id)? else {
            return Ok(None);
        };
        Ok(Some(Sender {
            name: launch.name.unwrap_or_default(),
            harness: launch.harness.as_str().to_owned(),
            folder: launch.remote.map_or(launch.cwd, |work| work.folder),
        }))
    }
}

impl Writer<'_> {
    /// Queues `mail` for `agent`; answers the new message's id and its event's.
    ///
    /// # Errors
    ///
    /// The append's, or [`AppendError::NoId`] for no random bytes to mint the id with.
    pub fn queue_mail(
        &self,
        agent: &AgentId,
        mail: NewMail<'_>,
    ) -> Result<(MessageId, u64), AppendError> {
        let urandom = crate::urandom().map_err(AppendError::NoId)?;
        let message = MessageId::mint(crate::now_ms(), urandom);
        let (from, composed, away) = match mail.sender {
            MessageSender::Agent { agent_id } => (Some(agent_id), None, None),
            MessageSender::Human => (None, Some(false), None),
            MessageSender::Bazhen => (None, Some(true), None),
            MessageSender::Away {
                computer,
                on,
                agent_id,
                name,
            } => {
                let away = AwaySender {
                    computer,
                    on,
                    agent_id,
                    name,
                };
                (None, None, Some(away))
            }
            MessageSender::Unknown => (None, None, None),
        };
        let id = self.append(&NewEvent::Mail {
            message: message.clone(),
            actor: from
                .as_ref()
                .map_or_else(|| "system".to_owned(), |from| from.as_str().to_owned()),
            change: MailChange::Queued(MailQueued {
                agent_id: agent.clone(),
                body: mail.body.to_owned(),
                from,
                words: mail.words.map(str::to_owned),
                composed,
                answers: mail.answers,
                away,
            }),
        })?;
        Ok((message, id))
    }

    /// Records the message `from` sent through its harness's own channel by the tool call
    /// `tool_use_id`, to the session named `to`: a session answers to the name it was last started
    /// with, whatever its agent is called since. Recorded only when exactly one other live agent of
    /// `from`'s harness answers to `to`, ignoring case, for the channel reaches no other, and only
    /// once per tool call. Answers the event's id; `None` when it isn't recorded.
    ///
    /// # Errors
    ///
    /// The reads' and the append's, or no random bytes for the id.
    pub fn observe_send(
        &self,
        from: &AgentId,
        to: &str,
        sent: ObservedSend<'_>,
    ) -> Result<Option<u64>, AppendError> {
        let reads = self.reads();
        let Some(sender) = reads.sender(from.as_str())? else {
            return Ok(None);
        };
        let answering: Vec<String> = self
            .connection()
            .prepare(
                "SELECT id FROM agent_sessions
                 WHERE harness_name = ? COLLATE NOCASE AND harness = ? AND id != ?
                   AND state NOT IN ('closed', 'failed')
                 ORDER BY created_event_id LIMIT 2",
            )?
            .query_map((to, &sender.harness, from.as_str()), |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        let [recipient] = answering.as_slice() else {
            return Ok(None);
        };
        let Some(recipient) = AgentId::parse(recipient) else {
            return Ok(None);
        };
        let recorded = self
            .connection()
            .query_row(
                "SELECT 1 FROM observed_messages WHERE from_agent_id = ? AND tool_use_id = ?",
                (from.as_str(), sent.tool_use_id),
                |_| Ok(()),
            )
            .optional()?;
        if recorded.is_some() {
            return Ok(None);
        }
        let observed = ObservedId::mint(
            crate::now_ms(),
            crate::urandom().map_err(AppendError::NoId)?,
        );
        let id = self.append(&NewEvent::MessageObserved {
            observed,
            actor: from.as_str().to_owned(),
            payload: MessageObserved {
                from: from.clone(),
                to: recipient,
                summary: sent.summary.to_owned(),
                text: sent.text.to_owned(),
                cut: Some(sent.cut),
                accepted: sent.accepted,
                tool_use_id: sent.tool_use_id.to_owned(),
            },
        })?;
        Ok(Some(id))
    }

    /// Requeues every message a hook held, as a daemon that stopped leaves them: the hooks went
    /// with its socket. Answers how many.
    ///
    /// # Errors
    ///
    /// The appends'.
    pub fn requeue_in_flight(&self) -> Result<usize, AppendError> {
        let held: Vec<String> = self
            .connection()
            .prepare(
                "SELECT id FROM mailbox WHERE state IN ('offered', 'emitted', 'seen')
                 ORDER BY created_event_id",
            )?
            .query_map((), |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        let held: Vec<MessageId> = held.iter().filter_map(|id| MessageId::parse(id)).collect();
        for message in &held {
            self.mail_step(
                message,
                MailChange::Requeued(MailRequeued {
                    reason: RequeueReason::DaemonRestart,
                }),
            )?;
        }
        Ok(held.len())
    }

    /// Records Bazhen's step of `message` towards delivery.
    ///
    /// # Errors
    ///
    /// The append's: a step the message's state doesn't take is refused.
    pub fn mail_step(&self, message: &MessageId, change: MailChange) -> Result<u64, AppendError> {
        self.append(&NewEvent::Mail {
            message: message.clone(),
            actor: "system".to_owned(),
            change,
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::redaction::hides_the_secret;
    use bazhen_protocol::ids::{AgentId, AttentionId, MessageId};
    use bazhen_protocol::mail::{ListedMessage, MailboxState, MessageSender};
    use bazhen_protocol::mail_events::{
        MailAccepted, MailOffered, MailRequeued, MailSeen, MailUndeliverable, RequeueReason,
        UndeliverableReason,
    };
    use rusqlite::OptionalExtension as _;
    use rusqlite::types::Type;

    use bazhen_protocol::agents::{Activity, ActivitySource, ActivityValue};

    use super::{
        IDS_A_READ, Mail, Message, MessageState, ObservedSend, ObservedText, Sender, Sent,
        TurnAfterMail,
    };
    use crate::testing::TempDir;
    use crate::{MailChange, Store};

    const AGENT: &str = "agent_01900000000070008000000000000001";
    const PEER: &str = "agent_01900000000070008000000000000002";
    const ENV: &str = "env_01900000000070008000000000000009";

    fn id(text: &str) -> AgentId {
        AgentId::parse(text).unwrap()
    }

    /// A store with two agents, the first unnamed and the second named `peer`.
    fn store(dir: &TempDir) -> Store {
        let store = Store::open(&dir.db("mail.db")).unwrap();
        store
            .db
            .execute_batch(&format!(
                "INSERT INTO events (host_id, ts, type, entity_type, entity_id, actor, payload)
                   SELECT id, '2026-11-20T00:00:00.000Z', 'x', 'x', 'x', 'system', '{{}}' FROM host;
                 INSERT INTO environments (id, kind, created_event_id) VALUES ('{ENV}', 'local', 1);
                 INSERT INTO agent_sessions (id, environment_id, harness, project, cwd, state,
                   created_event_id, updated_event_id)
                   VALUES ('{AGENT}', '{ENV}', 'claude-code', 'p', '/w', 'running', 1, 1);
                 INSERT INTO agent_sessions (id, environment_id, harness, project, cwd, state, name,
                   created_event_id, updated_event_id)
                   VALUES ('{PEER}', '{ENV}', 'codex', 'p', '/v', 'running', 'peer', 1, 1);"
            ))
            .unwrap();
        store
    }

    /// `body` from the agent `from`, or from the human.
    fn mail_from<'a>(body: &'a str, from: Option<&AgentId>) -> crate::NewMail<'a> {
        crate::NewMail {
            body,
            sender: from.map_or(MessageSender::Human, |agent_id| MessageSender::Agent {
                agent_id: agent_id.clone(),
            }),
            words: None,
            answers: None,
        }
    }

    fn queued(store: &mut Store, from: Option<&AgentId>) -> MessageId {
        store
            .write(|w| w.queue_mail(&id(AGENT), mail_from("hi", from)))
            .unwrap()
            .0
    }

    fn queued_events(store: &Store) -> Vec<(String, String)> {
        let mut rows = store
            .db
            .prepare("SELECT actor, payload FROM events WHERE type = 'mailbox.queued' ORDER BY id")
            .unwrap();
        rows.query_map((), |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    }

    #[test]
    fn queues_a_message_from_bazhen_or_from_the_agent_whose_words_it_is() {
        let dir = TempDir::new("queue");
        let mut store = store(&dir);
        let human = queued(&mut store, None);
        queued(&mut store, Some(&id(PEER)));
        assert_eq!(
            (
                store.reads().message(human.as_str()).unwrap(),
                queued_events(&store)
            ),
            (
                Some(Message {
                    agent: AGENT.to_owned(),
                    body: "hi".to_owned(),
                    state: MailboxState::Queued,
                    sender: MessageSender::Human,
                    words: None,
                    answers: None,
                }),
                vec![
                    (
                        "system".to_owned(),
                        format!(r#"{{"agentId":"{AGENT}","body":"hi","composed":false}}"#)
                    ),
                    (
                        PEER.to_owned(),
                        format!(r#"{{"agentId":"{AGENT}","body":"hi","from":"{PEER}"}}"#)
                    ),
                ]
            )
        );
    }

    #[test]
    fn gives_mail_in_a_state_the_oldest_first_since_it_last_came_to_wait() {
        let dir = TempDir::new("mail-handed");
        let mut store = store(&dir);
        let [again, once, waits] = [(); 3].map(|()| queued(&mut store, None));
        let accepted = || MailChange::Accepted(MailAccepted { offline: false });
        let reason = RequeueReason::Interrupted;
        step(&mut store, &again, accepted());
        step(
            &mut store,
            &again,
            MailChange::Requeued(MailRequeued { reason }),
        );
        step(&mut store, &again, accepted());
        step(&mut store, &once, accepted());
        // Each event a minute after the one before it.
        let dated = "UPDATE events SET ts = printf('2026-11-20T00:%02d:00.000Z', id)";
        store.db.execute_batch(dated).unwrap();
        let handed = store
            .reads()
            .mail_since(AGENT, MailboxState::QueuedInCodex)
            .unwrap();
        let ids: Vec<_> = handed.iter().map(|(id, _)| id.as_str()).collect();
        assert_eq!(ids, [again.as_str(), once.as_str()], "but {waits}");
        assert!(handed[0].1 > handed[1].1, "{handed:?}");
    }

    #[test]
    fn reads_each_agent_with_queued_mail_once_passing_over_a_recipient_that_isnt_an_agent() {
        let dir = TempDir::new("queued-agents");
        let mut store = store(&dir);
        queued(&mut store, None);
        queued(&mut store, None);
        let sent = store
            .write(|w| w.queue_mail(&id(PEER), crate::NewMail::human("hi")))
            .unwrap()
            .0;
        store
            .write(|w| w.mail_step(&sent, MailChange::Accepted(MailAccepted { offline: false })))
            .unwrap();
        store
            .db
            .execute_batch(&format!(
                "INSERT INTO agent_sessions (id, environment_id, harness, project, cwd, state,
                   created_event_id, updated_event_id)
                   VALUES ('not-an-agent', '{ENV}', 'claude-code', 'p', '/w', 'running', 1, 1);
                 INSERT INTO mailbox (id, agent_session_id, body, state, created_event_id,
                   updated_event_id)
                   VALUES ('msg_01900000000070008000000000000009', 'not-an-agent', 'hi', 'queued',
                   1, 1);"
            ))
            .unwrap();
        assert_eq!(
            store.reads().agents_with_queued_mail().unwrap(),
            [id(AGENT)]
        );
    }

    #[test]
    fn reads_the_state_of_each_message_it_knows_however_many_are_asked() {
        let dir = TempDir::new("states");
        let mut store = store(&dir);
        let (first, last) = (queued(&mut store, None), queued(&mut store, None));
        store
            .write(|w| {
                w.mail_step(
                    &last,
                    MailChange::Undeliverable(MailUndeliverable {
                        reason: UndeliverableReason::AgentClosed,
                    }),
                )
            })
            .unwrap();
        let never = |n: usize| format!("msg_0190000000007000800000000000{n:04}");
        let mut asked: Vec<String> = (0..IDS_A_READ * 2).map(never).collect();
        asked.insert(1, first.as_str().to_owned());
        asked.push(last.as_str().to_owned());
        let asked: Vec<&str> = asked.iter().map(String::as_str).collect();
        let mut read = store.reads().message_states(&asked).unwrap();
        read.sort_by(|a, b| a.id.cmp(&b.id));
        let state = |id: &MessageId, state| MessageState {
            id: id.as_str().to_owned(),
            agent: AGENT.to_owned(),
            state,
        };
        let mut want = vec![
            state(&first, MailboxState::Queued),
            state(&last, MailboxState::Undeliverable),
        ];
        want.sort_by(|a, b| a.id.cmp(&b.id));
        assert_eq!(read, want);
    }

    fn sent_to(store: &mut Store, to: &str, from: Option<&str>) -> MessageId {
        let from = from.map(id);
        store
            .write(|w| w.queue_mail(&id(to), mail_from("hi", from.as_ref())))
            .unwrap()
            .0
    }

    #[test]
    fn reads_as_a_messages_reply_the_first_its_recipient_queued_its_sender_once_it_reached_it() {
        let dir = TempDir::new("reply");
        let mut store = store(&dir);
        let asked = sent_to(&mut store, AGENT, Some(PEER));
        let from_human = sent_to(&mut store, AGENT, None);
        // Queued before the message reached its recipient: it crossed the message.
        sent_to(&mut store, PEER, Some(AGENT));
        let before = store.reads().sent(asked.as_str()).unwrap();
        step(&mut store, &asked, offered(None));
        step(&mut store, &from_human, offered(None));
        sent_to(&mut store, PEER, None);
        let reply = sent_to(&mut store, PEER, Some(AGENT));
        sent_to(&mut store, PEER, Some(AGENT));
        let reads = store.reads();
        let sent = |from: Option<&str>, state, reply: Option<&MessageId>| {
            Some(Sent {
                from: from.map(str::to_owned),
                to: AGENT.to_owned(),
                state,
                reply: reply.map(|id| id.as_str().to_owned()),
            })
        };
        assert_eq!(
            [
                before,
                reads.sent(asked.as_str()).unwrap(),
                reads.sent(from_human.as_str()).unwrap(),
                reads.sent("msg_01900000000070008000000000000099").unwrap(),
            ],
            [
                sent(Some(PEER), MailboxState::Queued, None),
                sent(Some(PEER), MailboxState::Offered, Some(&reply)),
                sent(None, MailboxState::Offered, None),
                None,
            ]
        );
    }

    #[test]
    fn reads_a_reply_to_a_message_that_reached_its_recipient_without_an_offer() {
        let dir = TempDir::new("unoffered");
        let mut store = store(&dir);
        let seen = sent_to(&mut store, AGENT, Some(PEER));
        let accepted = sent_to(&mut store, AGENT, Some(PEER));
        step(
            &mut store,
            &seen,
            MailChange::Seen(MailSeen {
                prompt_id: "p-1".to_owned(),
            }),
        );
        step(
            &mut store,
            &accepted,
            MailChange::Accepted(MailAccepted { offline: false }),
        );
        let reply = sent_to(&mut store, PEER, Some(AGENT));
        let reads = store.reads();
        let replied = |id: &MessageId| reads.sent(id.as_str()).unwrap().and_then(|sent| sent.reply);
        let reply = Some(reply.as_str().to_owned());
        assert_eq!([replied(&seen), replied(&accepted)], [reply.clone(), reply]);
    }

    #[test]
    fn reads_an_agents_turn_against_the_mail_still_on_its_way_and_the_last_that_reached_it() {
        let dir = TempDir::new("turn");
        let mut store = store(&dir);
        let none = store.reads().turn_after_mail(AGENT).unwrap();
        let idle = Activity {
            value: ActivityValue::Idle,
            source: ActivitySource::Native,
            confidence: 1.0,
            observed_at: "2026-11-20T00:00:01.000Z".to_owned(),
            detail: None,
            resets_at: None,
        };
        let recorded = store
            .write(|w| w.record_activity(&id(AGENT), &idle))
            .unwrap();
        let (delivered, lost) = (queued(&mut store, None), queued(&mut store, None));
        let (offered_one, _queued) = (queued(&mut store, None), queued(&mut store, None));
        sent_to(&mut store, PEER, None);
        step(&mut store, &delivered, offered(None));
        step(&mut store, &delivered, MailChange::Emitted);
        let settled = store
            .write(|w| w.mail_step(&delivered, MailChange::Delivered))
            .unwrap();
        step(&mut store, &offered_one, offered(None));
        step(
            &mut store,
            &lost,
            MailChange::Undeliverable(MailUndeliverable {
                reason: UndeliverableReason::AgentClosed,
            }),
        );
        assert_eq!(
            (none, store.reads().turn_after_mail(AGENT).unwrap()),
            (
                TurnAfterMail {
                    activity: None,
                    activity_at: None,
                    in_flight: 0,
                    last_settled: None,
                    last_native: None,
                },
                TurnAfterMail {
                    activity: Some(idle),
                    activity_at: recorded,
                    in_flight: 2,
                    last_settled: Some(settled),
                    last_native: None,
                }
            )
        );
    }

    #[test]
    fn reads_the_last_activity_an_agents_harness_said_beneath_a_guess_and_none_without_one() {
        let dir = TempDir::new("turn-native");
        let mut store = store(&dir);
        let at = |value, source, second: u8| Activity {
            value,
            source,
            confidence: 1.0,
            observed_at: format!("2026-11-20T00:00:0{second}.000Z"),
            detail: None,
            resets_at: None,
        };
        let record = |store: &mut Store, activity: &Activity| {
            store
                .write(|w| w.record_activity(&id(AGENT), activity))
                .unwrap()
                .unwrap()
        };
        record(
            &mut store,
            &at(ActivityValue::Working, ActivitySource::Native, 1),
        );
        let idle = at(ActivityValue::Idle, ActivitySource::Native, 2);
        let said = record(&mut store, &idle);
        let native_last = store.reads().turn_after_mail(AGENT).unwrap().last_native;
        let guess = at(ActivityValue::Unknown, ActivitySource::Heuristic, 3);
        record(&mut store, &guess);
        let beneath = store.reads().turn_after_mail(AGENT).unwrap().last_native;
        assert_eq!((native_last, beneath), (None, Some((idle, said))));
    }

    #[test]
    fn steps_a_message_only_as_its_state_takes_the_step() {
        let dir = TempDir::new("step");
        let mut store = store(&dir);
        let message = queued(&mut store, None);
        let step = |store: &mut Store, change: MailChange| {
            store.write(|w| w.mail_step(&message, change)).is_ok()
        };
        let accepted = step(
            &mut store,
            MailChange::Accepted(MailAccepted { offline: true }),
        );
        let given_up = step(
            &mut store,
            MailChange::Undeliverable(MailUndeliverable {
                reason: UndeliverableReason::GaveUp,
            }),
        );
        let state = store
            .reads()
            .message(message.as_str())
            .unwrap()
            .map(|m| m.state);
        assert_eq!(
            (accepted, given_up, state),
            (true, false, Some(MailboxState::QueuedInCodex))
        );
    }

    fn step(store: &mut Store, message: &MessageId, change: MailChange) {
        store.write(|w| w.mail_step(message, change)).unwrap();
    }

    fn offered(prompt: Option<&str>) -> MailChange {
        MailChange::Offered(MailOffered {
            prompt_id: prompt.map(str::to_owned),
        })
    }

    #[test]
    fn reads_an_agents_mail_in_the_states_asked_oldest_first_with_its_first_offer() {
        let dir = TempDir::new("mail");
        let mut store = store(&dir);
        let (first, second) = (queued(&mut store, None), queued(&mut store, None));
        step(&mut store, &first, offered(Some("p-1")));
        step(&mut store, &first, MailChange::Emitted);
        step(&mut store, &second, offered(None));
        step(
            &mut store,
            &second,
            MailChange::Requeued(MailRequeued {
                reason: RequeueReason::NotSeen,
            }),
        );
        let offered_at: String = store
            .db
            .query_row(
                "SELECT ts FROM events WHERE type = 'mailbox.offered' AND entity_id = ?",
                [second.as_str()],
                |row| row.get(0),
            )
            .unwrap();
        let reads = store.reads();
        let ids = |states: &[MailboxState]| {
            let mail = reads.mail(AGENT, states).unwrap();
            mail.into_iter().map(|m| m.id).collect::<Vec<_>>()
        };
        assert_eq!(
            (
                ids(&[MailboxState::Queued, MailboxState::Emitted]),
                ids(&[MailboxState::Queued]),
                reads.mail(PEER, &[MailboxState::Queued]).unwrap(),
                reads.mail(AGENT, &[MailboxState::Queued]).unwrap(),
            ),
            (
                vec![first.as_str().to_owned(), second.as_str().to_owned()],
                vec![second.as_str().to_owned()],
                vec![],
                vec![Mail {
                    id: second.as_str().to_owned(),
                    body: "hi".to_owned(),
                    prompt_id: None,
                    first_offered: Some(offered_at),
                    failures: 1,
                }],
            )
        );
    }

    #[test]
    fn requeues_what_a_hook_held_when_the_daemon_stopped_and_nothing_else() {
        let dir = TempDir::new("restart");
        let mut store = store(&dir);
        let [waiting, handed, written, seen, done] =
            std::array::from_fn(|_| queued(&mut store, None));
        for message in [&handed, &written, &seen, &done] {
            step(&mut store, message, offered(None));
        }
        step(&mut store, &written, MailChange::Emitted);
        let seen_in = || {
            MailChange::Seen(MailSeen {
                prompt_id: "p-1".to_owned(),
            })
        };
        step(&mut store, &seen, seen_in());
        step(&mut store, &done, seen_in());
        step(&mut store, &done, MailChange::Delivered);
        let requeued = store
            .write(|w| {
                let requeued = w.requeue_in_flight()?;
                Ok::<_, crate::AppendError>(requeued)
            })
            .unwrap();
        let reads = store.reads();
        let state = |m: &MessageId| reads.message(m.as_str()).unwrap().unwrap().state;
        let failures = reads.mail(AGENT, &[MailboxState::Queued]).unwrap();
        assert_eq!(
            (
                requeued,
                [&waiting, &handed, &written, &seen, &done].map(state),
                failures.iter().map(|m| m.failures).sum::<u32>(),
            ),
            (
                3,
                [
                    MailboxState::Queued,
                    MailboxState::Queued,
                    MailboxState::Queued,
                    MailboxState::Queued,
                    MailboxState::Delivered,
                ],
                0,
            )
        );
    }

    #[test]
    fn reads_a_stored_state_the_protocol_doesnt_name_as_a_column_it_cant_read() {
        let dir = TempDir::new("state");
        let mut store = store(&dir);
        let message = queued(&mut store, None);
        store
            .db
            .execute(
                "UPDATE mailbox SET state = 'lost' WHERE id = ?",
                [message.as_str()],
            )
            .unwrap();
        let read = store.reads().message(message.as_str());
        assert!(
            matches!(
                read,
                Err(rusqlite::Error::FromSqlConversionFailure(2, Type::Text, _))
            ),
            "{read:?}"
        );
    }

    #[test]
    fn names_a_sender_by_its_name_harness_and_directory_and_knows_no_other() {
        let dir = TempDir::new("sender");
        let store = store(&dir);
        let reads = store.reads();
        assert_eq!(
            (
                reads.sender(AGENT).unwrap(),
                reads.sender(PEER).unwrap(),
                reads
                    .sender("agent_01900000000070008000000000000003")
                    .unwrap(),
                reads
                    .message("msg_01900000000070008000000000000001")
                    .unwrap(),
            ),
            (
                Some(Sender {
                    name: String::new(),
                    harness: "claude-code".to_owned(),
                    folder: "/w".to_owned(),
                }),
                Some(Sender {
                    name: "peer".to_owned(),
                    harness: "codex".to_owned(),
                    folder: "/v".to_owned(),
                }),
                None,
                None,
            )
        );
    }

    #[test]
    fn names_a_sender_by_the_folder_its_session_works_in_there_when_it_is_on_another_computer() {
        let dir = TempDir::new("sender-remote");
        let store = store(&dir);
        store
            .db
            .execute(
                r#"UPDATE agent_sessions SET remote = '{"folder":"/work/app"}' WHERE id = ?"#,
                [PEER],
            )
            .unwrap();
        let both = {
            let reads = store.reads();
            let folder = |id: &str| reads.sender(id).unwrap().unwrap().folder;
            (folder(AGENT), folder(PEER))
        };
        store
            .db
            .execute(
                r#"UPDATE agent_sessions SET remote = '{}' WHERE id = ?"#,
                [PEER],
            )
            .unwrap();
        assert_eq!(
            (both, store.reads().sender(PEER).is_err()),
            (("/w".to_owned(), "/work/app".to_owned()), true)
        );
    }

    /// Adds an agent of `harness`, last started as `started_as`, in `state`.
    fn agent(store: &Store, agent: &str, harness: &str, started_as: &str, state: &str) {
        store
            .db
            .execute(
                "INSERT INTO agent_sessions (id, environment_id, harness, project, cwd, state,
                   harness_name, created_event_id, updated_event_id)
                   VALUES (?, ?, ?, 'p', '/w', ?, ?, 1, 1)",
                (agent, ENV, harness, state, started_as),
            )
            .unwrap();
    }

    /// Whether `from`'s send to `to` by the tool call `use_id` was recorded; `None` on an error.
    fn observed(store: &mut Store, from: &str, to: &str, use_id: &str) -> Option<bool> {
        let sent = ObservedSend {
            summary: "lunch?",
            text: "lunch?\nat noon",
            cut: false,
            accepted: true,
            tool_use_id: use_id,
        };
        let from = id(from);
        store
            .write(|w| w.observe_send(&from, to, sent))
            .ok()
            .map(|id| id.is_some())
    }

    /// Each observed message, by who sent it to whom with what, and the tool call.
    fn observations(store: &Store) -> Vec<(String, String, String, String)> {
        let mut rows = store
            .db
            .prepare(
                "SELECT from_agent_id, to_agent_id, summary, tool_use_id FROM observed_messages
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

    const BOB: &str = "agent_01900000000070008000000000000003";
    const BOB_CLOSED: &str = "agent_01900000000070008000000000000004";
    const BOB_TWO: &str = "agent_01900000000070008000000000000005";

    #[test]
    fn records_a_send_once_to_the_one_other_live_agent_of_the_senders_harness_started_as_its_name()
    {
        let dir = TempDir::new("observe");
        let mut store = store(&dir);
        store
            .db
            .execute(
                "UPDATE agent_sessions SET harness_name = 'bob' WHERE id = ?",
                [AGENT],
            )
            .unwrap();
        agent(&store, BOB, "claude-code", "Bob", "running");
        agent(&store, BOB_CLOSED, "claude-code", "bob", "closed");
        store
            .db
            .execute(
                "UPDATE agent_sessions SET harness_name = 'bob' WHERE id = ?",
                [PEER],
            )
            .unwrap();
        let first = observed(&mut store, AGENT, "BOB", "toolu_1");
        let again = observed(&mut store, AGENT, "BOB", "toolu_1");
        let payload: Option<String> = store
            .db
            .query_row(
                "SELECT payload FROM events WHERE type = 'message.observed'",
                (),
                |row| row.get(0),
            )
            .optional()
            .unwrap();
        assert_eq!(
            (first, again, observations(&store), payload),
            (
                Some(true),
                Some(false),
                vec![(
                    AGENT.to_owned(),
                    BOB.to_owned(),
                    "lunch?".to_owned(),
                    "toolu_1".to_owned()
                )],
                Some(format!(
                    r#"{{"from":"{AGENT}","to":"{BOB}","summary":"lunch?","text":"lunch?\nat noon","cut":false,"accepted":true,"toolUseId":"toolu_1"}}"#
                )),
            )
        );
    }

    #[test]
    fn reads_an_observed_messages_text_by_its_id_and_whether_it_was_cut_where_that_was_kept() {
        let dir = TempDir::new("observed-text");
        let mut store = store(&dir);
        agent(&store, BOB, "claude-code", "bob", "running");
        observed(&mut store, AGENT, "bob", "toolu_1");
        let id: String = store
            .db
            .query_row("SELECT id FROM observed_messages", (), |row| row.get(0))
            .unwrap();
        let read = |id: &str| store.reads().observed_text(id).unwrap();
        let kept = read(&id);
        // As one recorded before a cut was.
        store
            .db
            .execute(
                "UPDATE events SET payload = json_remove(payload, '$.cut')
                 WHERE type = 'message.observed'",
                (),
            )
            .unwrap();
        let said = |cut| {
            Some(ObservedText {
                text: "lunch?\nat noon".to_owned(),
                cut,
            })
        };
        assert_eq!(
            [
                kept,
                read(&id),
                read("obs_01900000000070008000000000000099")
            ],
            [said(Some(false)), said(None), None]
        );
    }

    #[test]
    fn records_no_send_to_a_name_no_other_agent_or_two_answer_to_nor_from_an_agent_unknown() {
        let dir = TempDir::new("observe-none");
        let mut store = store(&dir);
        let nobody = observed(&mut store, AGENT, "bob", "toolu_1");
        agent(&store, BOB, "claude-code", "bob", "running");
        agent(&store, BOB_TWO, "claude-code", "bob", "starting");
        let two = observed(&mut store, AGENT, "bob", "toolu_2");
        let unknown = observed(
            &mut store,
            "agent_01900000000070008000000000000099",
            "bob",
            "toolu_3",
        );
        assert_eq!(
            (nobody, two, unknown, observations(&store)),
            (Some(false), Some(false), Some(false), vec![])
        );
    }

    /// Queues `body` for `to` from `sender`, with `words` when the body frames them.
    fn sent_as(
        store: &mut Store,
        to: &str,
        body: &str,
        sender: MessageSender,
        words: Option<&str>,
    ) -> MessageId {
        let mail = crate::NewMail {
            body,
            sender,
            words,
            answers: None,
        };
        store.write(|w| w.queue_mail(&id(to), mail)).unwrap().0
    }

    #[test]
    fn reads_each_message_with_who_wrote_it_and_their_words_not_the_frame_and_when() {
        let dir = TempDir::new("agent-messages");
        let mut store = store(&dir);
        let peer = MessageSender::Agent { agent_id: id(PEER) };
        let human = sent_as(&mut store, AGENT, "hi", MessageSender::Human, None);
        sent_as(
            &mut store,
            AGENT,
            "From peer: > look",
            peer.clone(),
            Some("look"),
        );
        sent_as(
            &mut store,
            AGENT,
            "You were assigned",
            MessageSender::Bazhen,
            None,
        );
        step(&mut store, &human, offered(None));
        step(
            &mut store,
            &human,
            MailChange::Seen(MailSeen {
                prompt_id: "p-1".to_owned(),
            }),
        );
        let read: Vec<_> = store
            .reads()
            .agent_messages(AGENT, 10)
            .unwrap()
            .into_iter()
            .map(|m| (m.sender, m.text, m.state, m.settled_at.is_some()))
            .collect();
        assert_eq!(
            read,
            [
                (
                    MessageSender::Human,
                    "hi".to_owned(),
                    MailboxState::Seen,
                    true
                ),
                (peer, "look".to_owned(), MailboxState::Queued, false),
                (
                    MessageSender::Bazhen,
                    "You were assigned".to_owned(),
                    MailboxState::Queued,
                    false
                ),
            ]
        );
        let payloads: Vec<String> = queued_events(&store).into_iter().map(|(_, p)| p).collect();
        assert_eq!(
            payloads,
            [
                format!(r#"{{"agentId":"{AGENT}","body":"hi","composed":false}}"#),
                format!(
                    r#"{{"agentId":"{AGENT}","body":"From peer: > look","from":"{PEER}","words":"look"}}"#
                ),
                format!(r#"{{"agentId":"{AGENT}","body":"You were assigned","composed":true}}"#),
            ],
            "the words and Bazhen's mark kept in each event, and neither when they say nothing"
        );
    }

    #[test]
    fn reads_which_item_the_human_answered_with_a_message_and_none_for_other_mail() {
        let dir = TempDir::new("answers");
        let mut store = store(&dir);
        let item = AttentionId::parse("attn_01900000000070008000000000000001").unwrap();
        let answer = crate::NewMail {
            words: Some("ok"),
            answers: Some(item.clone()),
            ..crate::NewMail::human("The human answered: ok")
        };
        let (message, _) = store.write(|w| w.queue_mail(&id(AGENT), answer)).unwrap();
        queued(&mut store, None);
        let listed: Vec<_> = store
            .reads()
            .agent_messages(AGENT, 10)
            .unwrap()
            .into_iter()
            .map(|m| m.answers)
            .collect();
        let read = store.reads().message(message.as_str()).unwrap().unwrap();
        assert_eq!(
            (listed, read.answers),
            (vec![Some(item.clone()), None], Some(item))
        );
    }

    #[test]
    fn reads_no_time_a_message_settled_once_it_goes_back_to_the_queue_after_it_was_seen() {
        let dir = TempDir::new("requeued-seen");
        let mut store = store(&dir);
        let seen = sent_as(&mut store, AGENT, "hi", MessageSender::Human, None);
        step(&mut store, &seen, offered(None));
        step(
            &mut store,
            &seen,
            MailChange::Seen(MailSeen {
                prompt_id: "p-1".to_owned(),
            }),
        );
        let settled = |store: &Store| {
            let [message] = store
                .reads()
                .agent_messages(AGENT, 10)
                .unwrap()
                .try_into()
                .unwrap();
            (message.state, message.settled_at.is_some())
        };
        let before = settled(&store);
        step(
            &mut store,
            &seen,
            MailChange::Requeued(MailRequeued {
                reason: RequeueReason::StopFailed,
            }),
        );
        assert_eq!(
            (before, settled(&store)),
            ((MailboxState::Seen, true), (MailboxState::Queued, false))
        );
    }

    #[test]
    fn reads_the_newest_messages_to_and_from_an_agent_oldest_first() {
        let dir = TempDir::new("agent-messages-limit");
        let mut store = store(&dir);
        let from_peer = MessageSender::Agent { agent_id: id(PEER) };
        let from_agent = MessageSender::Agent {
            agent_id: id(AGENT),
        };
        let oldest = sent_as(&mut store, AGENT, "1", MessageSender::Human, None);
        let sent = sent_as(&mut store, PEER, "2", from_agent, None);
        let got = sent_as(&mut store, AGENT, "3", from_peer, None);
        let elsewhere = sent_as(&mut store, PEER, "4", MessageSender::Human, None);
        let ids = |limit| -> Vec<MessageId> {
            store
                .reads()
                .agent_messages(AGENT, limit)
                .unwrap()
                .into_iter()
                .map(|m| m.id)
                .collect()
        };
        assert_eq!(
            (ids(10), ids(2)),
            (vec![oldest, sent.clone(), got.clone()], vec![sent, got]),
            "mail to it and mail it sent, not {elsewhere}, and only the newest past the limit"
        );
    }

    /// The page of `AGENT`'s messages before `before`, two of them: what each says, how many there
    /// are, and what the page after it starts before.
    fn page(store: &Store, before: Option<u64>) -> (Vec<String>, u64, Option<u64>) {
        let page = store.reads().message_page(AGENT, before, 2).unwrap();
        let said = page.messages.into_iter().map(|listed| match listed {
            ListedMessage::Mailed(message) => message.text,
            ListedMessage::Observed(row) => row.summary,
            ListedMessage::Away(sent) => sent.text,
        });
        (said.collect(), page.count, page.next)
    }

    #[test]
    fn lists_an_agents_messages_a_page_at_a_time_newest_first_whichever_way_each_went() {
        let dir = TempDir::new("agent-messages-pages");
        let mut store = store(&dir);
        agent(&store, BOB, "claude-code", "bob", "running");
        let from_peer = MessageSender::Agent { agent_id: id(PEER) };
        let from_agent = MessageSender::Agent {
            agent_id: id(AGENT),
        };
        sent_as(&mut store, AGENT, "1", MessageSender::Human, None);
        sent_as(&mut store, PEER, "2", from_agent, None);
        observed(&mut store, AGENT, "bob", "toolu_1");
        sent_as(&mut store, PEER, "not its", MessageSender::Human, None);
        sent_as(&mut store, AGENT, "3", from_peer, None);
        let first = page(&store, None);
        let second = page(&store, first.2);
        sent_as(&mut store, AGENT, "4", MessageSender::Bazhen, None);
        assert_eq!(
            [(first.0, first.1), (second.0.clone(), second.1)],
            [
                (vec!["3".to_owned(), "lunch?".to_owned()], 4),
                (vec!["2".to_owned(), "1".to_owned()], 4),
            ]
        );
        assert_eq!(
            (first.2.is_some(), second.2, page(&store, first.2).0),
            (true, None, second.0),
            "a page after this one, none past the last, and the same one once more came on top"
        );
    }

    #[test]
    fn neither_lists_nor_counts_mail_nobody_knows_the_sender_of() {
        let dir = TempDir::new("agent-messages-unknown");
        let mut store = store(&dir);
        sent_as(&mut store, AGENT, "known", MessageSender::Human, None);
        let old = sent_as(&mut store, AGENT, "from before", MessageSender::Human, None);
        store
            .db
            .execute(
                "UPDATE mailbox SET composed = NULL WHERE id = ?",
                [old.as_str()],
            )
            .unwrap();
        assert_eq!(page(&store, None), (vec!["known".to_owned()], 1, None));
    }

    #[test]
    fn mail_shows_how_long_its_body_is_but_never_the_body() {
        let message = Message {
            agent: "agent_0190c3b2a1d47a3b8c1d2e3f4a5b6c7d".to_owned(),
            body: "From peer: export TOKEN=s3cret".to_owned(),
            state: MailboxState::Queued,
            sender: MessageSender::Human,
            words: Some("export TOKEN=s3cret".to_owned()),
            answers: None,
        };
        hides_the_secret(&message, &["body: 30", "Queued", "Some(19)"]);
        let new = crate::NewMail {
            body: "export TOKEN=s3cret",
            sender: MessageSender::Human,
            words: Some("export TOKEN=s3cret"),
            answers: None,
        };
        hides_the_secret(&new, &["body: 19", "Some(19)", "Human"]);
        let mail = Mail {
            id: "msg_0190c3b2a1d47a3b8c1d2e3f4a5b6c7d".to_owned(),
            body: "export TOKEN=s3cret".to_owned(),
            prompt_id: None,
            first_offered: None,
            failures: 2,
        };
        hides_the_secret(&mail, &["body: 19", "failures: 2"]);
    }

    #[test]
    fn an_observed_send_shows_how_long_it_is_but_never_the_text() {
        let sent = ObservedSend {
            summary: "export TOKEN=s3cret",
            text: "export TOKEN=s3cret",
            cut: false,
            accepted: true,
            tool_use_id: "toolu_01",
        };
        hides_the_secret(&sent, &["summary: 19", "text: 19", "\"toolu_01\""]);
    }

    #[test]
    fn an_observed_text_shows_how_long_it_is_but_never_the_text() {
        let read = ObservedText {
            text: "export TOKEN=s3cret".to_owned(),
            cut: Some(false),
        };
        hides_the_secret(&read, &["text: 19", "Some(false)"]);
    }
}
