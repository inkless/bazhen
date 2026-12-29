//! Mail between the agents of two computers: the other computers, what was sent to them and what
//! was taken from them. A message is kept here until the computer it is for has it, and what that
//! computer took is known there by the sender's id for it, so it is sent until it is taken and taken
//! once.

use std::collections::HashMap;

use bazhen_protocol::away::{AwayAgent, HeldMessage, computer_name};
use bazhen_protocol::ids::{AgentId, HostId, MessageId};
use bazhen_protocol::mail::{AwayMessage, MailboxState};
use bazhen_protocol::mail_events::{AwayRefused, AwayState, MessageAwayMoved, MessageSentAway};
use bazhen_protocol::names::{AgentName, AgentRef, ComputerName};
use rusqlite::types::Type;
use rusqlite::{OptionalExtension, Row};

use crate::events::{AppendError, NewEvent, int};
use crate::{Reads, Writer};

/// A change to a message sent to another computer.
#[derive(Debug, Clone, PartialEq)]
pub enum AwayChange {
    Sent(MessageSentAway),
    Moved(MessageAwayMoved),
}

impl AwayChange {
    pub(crate) fn name(&self) -> &'static str {
        match self {
            Self::Sent(_) => "message.sent_away",
            Self::Moved(_) => "message.away_moved",
        }
    }

    pub(crate) fn payload(&self) -> serde_json::Result<String> {
        match self {
            Self::Sent(payload) => serde_json::to_string(payload),
            Self::Moved(payload) => serde_json::to_string(payload),
        }
    }
}

/// Another computer, by what its Bazhen said last.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OtherComputer {
    pub id: HostId,
    /// What the person calls it there, where they said.
    pub name: Option<String>,
    pub host: String,
}

/// A computer the human connected from here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComputerLink {
    pub name: ComputerName,
    pub destination: String,
    /// The computer that answered; none until one has.
    pub computer: Option<HostId>,
    /// The one that answered before `destination` was another; none once one has answered since.
    pub before: Option<HostId>,
    /// Another that answered there since and was refused, as its Bazhen may be a new one, or that is
    /// known here by another way: the human can accept it ([`Writer::connect_computer`]).
    pub instead: Option<OtherComputer>,
}

impl ComputerLink {
    /// The computer it leads to, or led to before its destination was another.
    #[must_use]
    pub fn led_to(&self) -> Option<&HostId> {
        self.computer.as_ref().or(self.before.as_ref())
    }
}

/// Why a computer that connected by itself has no name here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unnamed {
    /// It says none that a command could hold.
    Nameless,
    /// Another computer has the one it says.
    Taken,
}

/// What a name given for another computer names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Named {
    Computer(HostId, ComputerName),
    /// The human connected it as `on`, and nothing has answered there yet.
    NeverReached {
        on: ComputerName,
        /// A computer that connected by itself and goes by that name.
        by_itself: Option<HostId>,
    },
    /// Nothing; these are the names there are.
    Nothing(Vec<ComputerName>),
}

/// The other computers, and what the human connected.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Computers {
    /// What this computer goes by itself.
    pub here: Option<ComputerName>,
    pub known: Vec<OtherComputer>,
    pub links: Vec<ComputerLink>,
}

impl Computers {
    fn link_to(&self, id: &HostId) -> Option<&ComputerLink> {
        self.links
            .iter()
            .find(|link| link.computer.as_ref() == Some(id))
    }

    /// The computer that `link` led to and no other link does, where `id`, another, answers there now.
    #[must_use]
    pub fn left_by(&self, link: &ComputerLink, id: &HostId) -> Option<&HostId> {
        let old = link.led_to()?;
        let mut others = self.links.iter().filter(|other| !other.name.is(&link.name));
        let is_left = old != id && !others.any(|other| other.computer.as_ref() == Some(old));
        self.known
            .iter()
            .map(|known| &known.id)
            .find(|known| is_left && *known == old)
    }

    /// The name `computer` said it has, else what the human connected it as, else its host's.
    fn own_name(&self, computer: &OtherComputer) -> Option<ComputerName> {
        computer
            .name
            .as_deref()
            .and_then(computer_name)
            .or_else(|| self.link_to(&computer.id).map(|link| link.name.clone()))
            .or_else(|| computer_name(computer.host.split('.').next().unwrap_or_default()))
    }

    /// Whether the computer `id`, which answers at `link` for the first time, is known here already
    /// by another way: the human connected it as another, or it connects by itself. Not where only
    /// what `link` is reached by changed.
    #[must_use]
    pub fn is_known_elsewhere(&self, link: &ComputerLink, id: &HostId) -> bool {
        link.computer.is_none()
            && link.before.as_ref() != Some(id)
            && self.known.iter().any(|computer| computer.id == *id)
    }

    /// What `computer` goes by here. What the human connected it as is always its own, and it goes by
    /// what it says it is called where that is no other's: not this computer's own, the name of none
    /// the human connected, nor what any other known one says. A computer that connected by itself has only what it says, and
    /// that must be nobody's: neither this computer's, nor the name of one the human connected, which
    /// answered there, nor what any other known one says it is called. It keeps a name it had first: one the
    /// human connected that says it later goes by what they connected it as.
    ///
    /// # Errors
    ///
    /// [`Unnamed`], for one the human didn't connect: such a computer can't be told from the others.
    pub fn called(&self, computer: &OtherComputer) -> Result<ComputerName, Unnamed> {
        let link = self.link_to(&computer.id).map(|link| &link.name);
        let own = self.own_name(computer);
        let taken = |own: &ComputerName| {
            let connected = self.links.iter().any(|other| {
                other.computer.as_ref() != Some(&computer.id)
                    // One nothing answered at keeps out no computer that connected by itself.
                    && (link.is_some() || other.computer.is_some())
                    && other.name.is(own)
            });
            let says =
                |other: &OtherComputer| self.own_name(other).is_some_and(|name| name.is(own));
            // It is known by that name already: nobody had it as it was let in.
            let had_first = link.is_none()
                && self
                    .known
                    .iter()
                    .any(|known| known.id == computer.id && says(known));
            connected
                || self.here.as_ref().is_some_and(|here| here.is(own))
                || self.known.iter().any(|other| {
                    other.id != computer.id
                        && says(other)
                        && !(had_first && self.link_to(&other.id).is_some())
                })
        };
        match (own, link) {
            (Some(own), _) if !taken(&own) => Ok(own),
            (_, Some(link)) => Ok(link.clone()),
            (Some(_), None) => Err(Unnamed::Taken),
            (None, None) => Err(Unnamed::Nameless),
        }
    }

    /// What the computer `id` goes by here.
    ///
    /// # Errors
    ///
    /// [`Unnamed`], as [`Computers::called`]; one that isn't known has no name.
    pub fn called_by_id(&self, id: &HostId) -> Result<ComputerName, Unnamed> {
        let known = self.known.iter().find(|computer| computer.id == *id);
        self.called(known.ok_or(Unnamed::Nameless)?)
    }

    /// Every other computer there is a name to write to it by, each once, with its id where one has
    /// answered.
    #[must_use]
    pub fn all(&self) -> Vec<(ComputerName, Option<HostId>)> {
        let mut all: Vec<(ComputerName, Option<HostId>)> = self
            .known
            .iter()
            .filter_map(|computer| Some((self.called(computer).ok()?, Some(computer.id.clone()))))
            .collect();
        for link in self.links.iter().filter(|link| link.computer.is_none()) {
            if !all.iter().any(|(name, _)| name.is(&link.name)) {
                all.push((link.name.clone(), None));
            }
        }
        all
    }

    /// The computer `name` names: what the human connected counts first, as the rest is each
    /// computer's own claim.
    #[must_use]
    pub fn named(&self, name: &ComputerName) -> Named {
        if let Some(link) = self.links.iter().find(|link| link.name.is(name)) {
            let known = self
                .known
                .iter()
                .find(|c| Some(&c.id) == link.computer.as_ref());
            return match known {
                Some(computer) => {
                    let called = self.called(computer).unwrap_or_else(|_| link.name.clone());
                    Named::Computer(computer.id.clone(), called)
                }
                None => Named::NeverReached {
                    on: link.name.clone(),
                    by_itself: self
                        .known
                        .iter()
                        .find(|c| self.called(c).is_ok_and(|called| called.is(name)))
                        .map(|c| c.id.clone()),
                },
            };
        }
        let mut names = Vec::new();
        for computer in &self.known {
            let Ok(called) = self.called(computer) else {
                continue;
            };
            if called.is(name) {
                return Named::Computer(computer.id.clone(), called);
            }
            names.push(called);
        }
        let unreached = self.links.iter().filter(|link| link.computer.is_none());
        names.extend(unreached.map(|link| link.name.clone()));
        Named::Nothing(names)
    }
}

/// A message to an agent of another computer, to be kept until it is there.
#[derive(Clone, PartialEq, Eq)]
pub struct NewAway<'a> {
    pub from: &'a AgentId,
    pub computer: &'a HostId,
    pub on: &'a ComputerName,
    pub to: &'a AgentRef,
    /// The agent `to` names there, where that computer said so: the message goes to that one,
    /// whoever has its name by the time it arrives.
    pub agent: Option<&'a AwayAgent>,
    pub text: &'a str,
}

/// Its text is mail: it shows only how long it is.
impl std::fmt::Debug for NewAway<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NewAway")
            .field("from", &self.from)
            .field("computer", &self.computer)
            .field("on", &self.on)
            .field("to", &self.to)
            .field("agent", &self.agent)
            .field("text", &self.text.len())
            .finish()
    }
}

/// A message sent to another computer, but its text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AwaySent {
    pub computer: HostId,
    /// What that computer went by as it was written.
    pub on: ComputerName,
    pub from: AgentId,
    pub to: AgentRef,
    /// The agent that has it there, once known.
    pub agent: Option<AwayAgent>,
    pub state: AwayState,
    /// Why that computer didn't take it, where it said it won't.
    pub refused: Option<AwayRefused>,
}

impl AwaySent {
    /// What to call the agent it is for: its name there, or its id where it has none, or what the
    /// sender wrote until that computer has said who it is.
    #[must_use]
    pub fn called(&self) -> AgentRef {
        let known = self.agent.as_ref().map(|agent| {
            let name = agent.name.as_ref().map(AgentName::as_str);
            name.unwrap_or(agent.id.as_str())
        });
        known
            .and_then(|known| AgentRef::parse(known).ok())
            .unwrap_or_else(|| self.to.clone())
    }
}

/// What a message taken from another computer became.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Taken {
    Mail {
        agent: AwayAgent,
        state: MailboxState,
    },
    /// It was refused, for this code.
    Refused(String),
}

fn unreadable(at: usize, what: &'static str) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(at, Type::Text, what.into())
}

fn host(row: &Row<'_>, at: usize) -> rusqlite::Result<HostId> {
    HostId::parse(&row.get::<_, String>(at)?).ok_or_else(|| unreadable(at, "not a host's id"))
}

fn agent(row: &Row<'_>, at: usize) -> rusqlite::Result<AgentId> {
    AgentId::parse(&row.get::<_, String>(at)?).ok_or_else(|| unreadable(at, "not an agent's id"))
}

fn message(row: &Row<'_>, at: usize) -> rusqlite::Result<MessageId> {
    MessageId::parse(&row.get::<_, String>(at)?).ok_or_else(|| unreadable(at, "not a message's id"))
}

fn computer(row: &Row<'_>, at: usize) -> rusqlite::Result<ComputerName> {
    ComputerName::parse(&row.get::<_, String>(at)?)
        .map_err(|_| unreadable(at, "not a computer's name"))
}

fn to(row: &Row<'_>, at: usize) -> rusqlite::Result<AgentRef> {
    AgentRef::parse(&row.get::<_, String>(at)?).map_err(|_| unreadable(at, "names no agent"))
}

/// The agent whose id is in the column `at` and whose name, if it has one, is in the next. A name
/// from before names were held to their rule is left out.
fn named_agent(row: &Row<'_>, at: usize) -> rusqlite::Result<AwayAgent> {
    let name: Option<String> = row.get(at + 1)?;
    Ok(AwayAgent {
        id: agent(row, at)?,
        name: name.and_then(|name| AgentName::parse(&name).ok()),
    })
}

/// A state the protocol names by its word.
fn word<T: serde::de::DeserializeOwned>(row: &Row<'_>, at: usize) -> rusqlite::Result<T> {
    serde_json::from_value(serde_json::Value::String(row.get(at)?))
        .map_err(|err| rusqlite::Error::FromSqlConversionFailure(at, Type::Text, Box::new(err)))
}

/// What [`sent`] reads of a message this computer sent, `e` being its last event: one refused moves
/// no more, so that says why.
const SENT: &str = "s.computer_id, s.computer_name, s.from_agent_id, s.sent_to, s.state, \
                    s.to_agent_id, s.to_name, e.payload ->> 'refused'";

/// The message a row that starts with [`SENT`] is.
fn sent(row: &Row<'_>) -> rusqlite::Result<AwaySent> {
    let (known, refused): (Option<String>, Option<String>) = (row.get(5)?, row.get(7)?);
    Ok(AwaySent {
        computer: host(row, 0)?,
        on: computer(row, 1)?,
        from: agent(row, 2)?,
        to: to(row, 3)?,
        state: word(row, 4)?,
        agent: known.map(|_| named_agent(row, 5)).transpose()?,
        refused: refused.map(|_| word(row, 7)).transpose()?,
    })
}

/// The states of an agent another computer can't write to any more.
const CLOSED: &str = "('closing', 'closed', 'failed')";

impl Reads<'_> {
    /// This computer's id, which its Bazhen greets others with.
    ///
    /// # Errors
    ///
    /// `SQLite`'s, or an id the protocol doesn't name.
    pub fn host_id(self) -> rusqlite::Result<HostId> {
        self.0
            .query_row("SELECT id FROM host", (), |row| host(row, 0))
    }

    /// Those of [`Self::computers`] by the names they go by here, on a computer that goes by `here`:
    /// what asks for a name asks for them so.
    ///
    /// # Errors
    ///
    /// `SQLite`'s, or a stored row that doesn't read as the protocol's.
    pub fn computers_named(self, here: Option<ComputerName>) -> rusqlite::Result<Computers> {
        let computers = self.computers()?;
        Ok(Computers { here, ..computers })
    }

    /// Every other computer that greeted this one and wasn't forgotten since, and all the human
    /// connected. Which name each goes by takes [`Self::computers_named`].
    ///
    /// # Errors
    ///
    /// `SQLite`'s, or a stored row that doesn't read as the protocol's.
    pub fn computers(self) -> rusqlite::Result<Computers> {
        let known = self
            .0
            .prepare("SELECT id, name, host FROM computers WHERE forgotten_at IS NULL ORDER BY id")?
            .query_map((), |row| {
                Ok(OtherComputer {
                    id: host(row, 0)?,
                    name: row.get(1)?,
                    host: row.get(2)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        let links = self.computer_links()?;
        Ok(Computers {
            here: None,
            known,
            links,
        })
    }

    /// All the human connected.
    ///
    /// # Errors
    ///
    /// `SQLite`'s, or a stored row that doesn't read as the protocol's.
    pub fn computer_links(self) -> rusqlite::Result<Vec<ComputerLink>> {
        self.0
            .prepare(
                "SELECT name, destination, computer_id, instead_id, instead_name, instead_host,
                   before_id
                 FROM computer_links ORDER BY name",
            )?
            .query_map((), |row| {
                let (answered, instead, before): (Option<String>, Option<String>, Option<String>) =
                    (row.get(2)?, row.get(3)?, row.get(6)?);
                Ok(ComputerLink {
                    name: computer(row, 0)?,
                    destination: row.get(1)?,
                    computer: answered.map(|_| host(row, 2)).transpose()?,
                    before: before.map(|_| host(row, 6)).transpose()?,
                    instead: instead
                        .map(|_| {
                            Ok::<_, rusqlite::Error>(OtherComputer {
                                id: host(row, 3)?,
                                name: row.get(4)?,
                                host: row.get(5)?,
                            })
                        })
                        .transpose()?,
                })
            })?
            .collect()
    }

    /// The agents of this computer that can be written to, the newest first, at most `limit`.
    ///
    /// # Errors
    ///
    /// `SQLite`'s, or an id the protocol doesn't name.
    pub fn open_agents(self, limit: usize) -> rusqlite::Result<Vec<AwayAgent>> {
        self.0
            .prepare(&format!(
                "SELECT id, name FROM agent_sessions WHERE state NOT IN {CLOSED}
                 ORDER BY created_event_id DESC LIMIT ?"
            ))?
            .query_map([i64::try_from(limit).unwrap_or(i64::MAX)], |row| {
                named_agent(row, 0)
            })?
            .collect()
    }

    /// The message `id` this computer sent to another; none for one it didn't.
    ///
    /// # Errors
    ///
    /// `SQLite`'s, or a stored row that doesn't read as the protocol's.
    pub fn away_sent(self, id: &MessageId) -> rusqlite::Result<Option<AwaySent>> {
        self.0
            .query_row(
                &format!(
                    "SELECT {SENT} FROM away_sent s JOIN events e ON e.id = s.updated_event_id
                     WHERE s.id = ?"
                ),
                [id.as_str()],
                sent,
            )
            .optional()
    }

    /// The newest `limit` messages `agent` sent to other computers before the event `before`, newest
    /// first, each with that event.
    ///
    /// # Errors
    ///
    /// `SQLite`'s, or a stored row that doesn't read as the protocol's.
    pub(crate) fn away_by(
        self,
        agent: &str,
        limit: u32,
        before: i64,
    ) -> rusqlite::Result<Vec<(i64, AwayMessage)>> {
        let mut statement = self.0.prepare(&format!(
            "SELECT {SENT}, s.id, s.text, c.ts, s.created_event_id
             FROM away_sent s JOIN events e ON e.id = s.updated_event_id
               JOIN events c ON c.id = s.created_event_id
             WHERE s.from_agent_id = ?1 AND s.created_event_id < ?3
             ORDER BY s.created_event_id DESC LIMIT ?2"
        ))?;
        let rows = statement.query_map((agent, limit, before), |row| {
            let sent = sent(row)?;
            let to = sent.called();
            Ok((
                row.get(11)?,
                AwayMessage {
                    id: message(row, 8)?,
                    on: sent.on,
                    to,
                    text: row.get(9)?,
                    state: sent.state,
                    refused: sent.refused,
                    sent_at: row.get(10)?,
                },
            ))
        })?;
        rows.collect()
    }

    /// The mail that answers the message `id` this computer sent to another: the first its agent there
    /// wrote its sender once it had this one, or a later one of the same sender's, by what that
    /// computer says had reached it. None while there is none.
    ///
    /// # Errors
    ///
    /// `SQLite`'s, or an id the protocol doesn't name.
    pub fn away_reply(self, id: &MessageId) -> rusqlite::Result<Option<MessageId>> {
        self.0
            .query_row(
                // Whoever had this very message is its agent, though its computer hasn't said so yet.
                "SELECT m.id FROM away_sent s
                   JOIN mailbox m ON m.agent_session_id = s.from_agent_id
                     AND m.away_computer = s.computer_id
                   JOIN away_taken t ON t.mailbox_id = m.id
                   JOIN away_sent h ON h.id = t.heard AND h.from_agent_id = s.from_agent_id
                     AND h.computer_id = s.computer_id AND h.created_event_id >= s.created_event_id
                 WHERE s.id = ? AND (h.id = s.id OR m.away_agent = s.to_agent_id)
                 ORDER BY m.created_event_id LIMIT 1",
                [id.as_str()],
                |row| message(row, 0),
            )
            .optional()
    }

    /// The oldest `limit` messages to `computer` it isn't known to have, in the order they were
    /// written, each from its sender by the name that has now.
    ///
    /// # Errors
    ///
    /// `SQLite`'s, or a stored row that doesn't read as the protocol's.
    pub fn away_waiting(
        self,
        computer: &HostId,
        limit: usize,
    ) -> rusqlite::Result<Vec<HeldMessage>> {
        self.0
            .prepare(
                "SELECT s.id, s.from_agent_id, a.name, coalesce(s.to_agent_id, s.sent_to), s.text,
                   s.heard
                 FROM away_sent s JOIN agent_sessions a ON a.id = s.from_agent_id
                 WHERE s.computer_id = ? AND s.state = 'waiting'
                 ORDER BY s.created_event_id LIMIT ?",
            )?
            .query_map(
                (computer.as_str(), i64::try_from(limit).unwrap_or(i64::MAX)),
                |row| {
                    let heard: Option<String> = row.get(5)?;
                    Ok(HeldMessage {
                        id: message(row, 0)?,
                        from: named_agent(row, 1)?,
                        to: to(row, 3)?,
                        text: row.get(4)?,
                        heard: heard.map(|_| message(row, 5)).transpose()?,
                    })
                },
            )?
            .collect()
    }

    /// The messages `computer` has that may still move there, the oldest first.
    ///
    /// # Errors
    ///
    /// `SQLite`'s, or an id the protocol doesn't name.
    pub fn away_moving(self, computer: &HostId) -> rusqlite::Result<Vec<MessageId>> {
        self.0
            .prepare(
                "SELECT id FROM away_sent WHERE computer_id = ? AND state IN ('arrived', 'read')
                 ORDER BY created_event_id",
            )?
            .query_map([computer.as_str()], |row| message(row, 0))?
            .collect()
    }

    /// Every message that waits for `computer`, the oldest first.
    fn away_unsaid(self, computer: &HostId) -> rusqlite::Result<Vec<MessageId>> {
        self.0
            .prepare(
                "SELECT id FROM away_sent WHERE computer_id = ? AND state = 'waiting'
                 ORDER BY created_event_id",
            )?
            .query_map([computer.as_str()], |row| message(row, 0))?
            .collect()
    }

    /// How many messages wait for each computer that any waits for.
    ///
    /// # Errors
    ///
    /// `SQLite`'s, or an id the protocol doesn't name.
    pub fn away_waits(self) -> rusqlite::Result<HashMap<HostId, u64>> {
        self.0
            .prepare(
                "SELECT computer_id, count(*) FROM away_sent WHERE state = 'waiting'
                 GROUP BY computer_id",
            )?
            .query_map((), |row| {
                let count: i64 = row.get(1)?;
                Ok((host(row, 0)?, u64::try_from(count).unwrap_or(0)))
            })?
            .collect()
    }

    /// What `computer`'s message `id` became here; none for one never taken.
    ///
    /// # Errors
    ///
    /// `SQLite`'s, or a stored row that doesn't read as the protocol's.
    pub fn away_taken(self, computer: &HostId, id: &MessageId) -> rusqlite::Result<Option<Taken>> {
        self.0
            .query_row(
                "SELECT t.refused, m.state, m.agent_session_id, a.name FROM away_taken t
                   LEFT JOIN mailbox m ON m.id = t.mailbox_id
                   LEFT JOIN agent_sessions a ON a.id = m.agent_session_id
                 WHERE t.computer_id = ? AND t.id = ?",
                (computer.as_str(), id.as_str()),
                |row| {
                    if let Some(code) = row.get(0)? {
                        return Ok(Taken::Refused(code));
                    }
                    Ok(Taken::Mail {
                        state: word(row, 1)?,
                        agent: named_agent(row, 2)?,
                    })
                },
            )
            .optional()
    }

    /// The messages of `computer` that moved here since the event `since`, by their ids there, each
    /// with where it stands now, in the order they moved. One only just taken hasn't moved.
    ///
    /// # Errors
    ///
    /// `SQLite`'s, or a stored row that doesn't read as the protocol's.
    pub fn away_moved_since(
        self,
        computer: &HostId,
        since: u64,
    ) -> rusqlite::Result<Vec<(MessageId, MailboxState)>> {
        self.0
            .prepare(
                "SELECT t.id, m.state FROM mailbox m JOIN away_taken t ON t.mailbox_id = m.id
                 WHERE m.away_computer = ?1 AND m.updated_event_id > ?2
                   AND m.updated_event_id > m.created_event_id
                 ORDER BY m.updated_event_id",
            )?
            .query_map(
                (computer.as_str(), i64::try_from(since).unwrap_or(i64::MAX)),
                |row| Ok((message(row, 0)?, word(row, 1)?)),
            )?
            .collect()
    }

    /// The last message of `to`, an agent of `computer`, that had reached `from` by now, by its id
    /// there: one offered to `from`, or taken in another way, as a reply is read
    /// ([`Reads::sent`]).
    fn away_heard(
        self,
        from: &AgentId,
        computer: &HostId,
        to: &str,
    ) -> rusqlite::Result<Option<String>> {
        self.0
            .query_row(
                "SELECT t.id FROM mailbox m JOIN away_taken t ON t.mailbox_id = m.id
                 WHERE m.agent_session_id = ?1 AND m.away_computer = ?2
                   AND (m.away_agent = ?3 OR m.away_name = ?3 COLLATE NOCASE)
                   AND EXISTS (SELECT 1 FROM events e
                     WHERE e.entity_type = 'message' AND e.entity_id = m.id
                       AND e.type IN ('mailbox.offered', 'mailbox.accepted', 'mailbox.seen',
                                      'mailbox.delivered'))
                 ORDER BY m.created_event_id DESC LIMIT 1",
                (from.as_str(), computer.as_str(), to),
                |row| row.get(0),
            )
            .optional()
    }
}

/// What the human's press of Connect came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Connected {
    /// It counts. `gave_up`: the messages that waited for the computer connected before, which
    /// another took the place of.
    Yes { gave_up: Vec<MessageId> },
    /// Another computer was refused there last than the one the human was shown, or none.
    NotShown,
}

impl Writer<'_> {
    /// Records that the human connected `destination` as `name`. One connected elsewhere before is
    /// another computer now, until something answers there. With `accepts`, the link is to that
    /// computer from now on, which was refused there and which the human was shown, and what waits
    /// for the one before is given up: that one's agents were others.
    ///
    /// # Errors
    ///
    /// The append's.
    pub fn connect_computer(
        &self,
        name: &ComputerName,
        destination: &str,
        accepts: Option<&HostId>,
    ) -> Result<Connected, AppendError> {
        let links = self.reads().computer_links()?;
        let before = links
            .into_iter()
            .find(|link| link.name.is(name) && link.destination == destination);
        let accepted = match accepts {
            None => None,
            Some(id) => {
                let refused = before.as_ref().and_then(|link| link.instead.clone());
                match refused.filter(|refused| refused.id == *id) {
                    None => return Ok(Connected::NotShown),
                    refused => refused,
                }
            }
        };
        self.connection().execute(
            "INSERT INTO computer_links (name, destination, connected_at) VALUES (?1, ?2, ?3)
             ON CONFLICT (name) DO UPDATE SET connected_at = excluded.connected_at,
               name = excluded.name,
               before_id = iif(destination = excluded.destination, before_id,
                 coalesce(computer_id, before_id)),
               computer_id = iif(destination = excluded.destination, computer_id, NULL),
               instead_id = iif(destination = excluded.destination, instead_id, NULL),
               instead_name = iif(destination = excluded.destination, instead_name, NULL),
               instead_host = iif(destination = excluded.destination, instead_host, NULL),
               destination = excluded.destination",
            (name.as_str(), destination, crate::now()),
        )?;
        let gave_up = match accepted {
            None => Vec::new(),
            Some(computer) => {
                self.computer_greeted(&computer)?;
                self.link_answered(name, &computer.id)?
            }
        };
        Ok(Connected::Yes { gave_up })
    }

    /// Takes back that the human connected `name`, and gives up what waits for the computer that
    /// answered there, or did before its destination was another, for `why`; answers those messages, or none where nothing was connected so.
    ///
    /// # Errors
    ///
    /// The append's.
    pub fn disconnect_computer(
        &self,
        name: &ComputerName,
        why: AwayRefused,
    ) -> Result<Option<Vec<MessageId>>, AppendError> {
        let links = self.reads().computer_links()?;
        let Some(link) = links.into_iter().find(|link| link.name.is(name)) else {
            return Ok(None);
        };
        self.connection().execute(
            "DELETE FROM computer_links WHERE name = ?",
            [link.name.as_str()],
        )?;
        let gave_up = link
            .led_to()
            .map_or_else(|| Ok(Vec::new()), |id| self.leave(id, why))?;
        Ok(Some(gave_up))
    }

    /// Forgets the computer `id`, which dialled in by itself, and gives up what waits for it;
    /// answers those messages, or none for one that isn't known, or that the human connected.
    ///
    /// # Errors
    ///
    /// The append's.
    pub fn forget_computer(&self, id: &HostId) -> Result<Option<Vec<MessageId>>, AppendError> {
        let computers = self.reads().computers()?;
        let is_known = computers.known.iter().any(|computer| computer.id == *id);
        if !is_known || computers.link_to(id).is_some() {
            return Ok(None);
        }
        self.leave(id, AwayRefused::Disconnected).map(Some)
    }

    /// Has the computer `id` go by no name here until it greets again, and gives up each message
    /// that waits for it, for `why`. One the human connected by another name too stays as it is.
    fn leave(&self, id: &HostId, why: AwayRefused) -> Result<Vec<MessageId>, AppendError> {
        if self.reads().computers()?.link_to(id).is_some() {
            return Ok(Vec::new());
        }
        self.connection().execute(
            "UPDATE computers SET forgotten_at = ? WHERE id = ?",
            (crate::now(), id.as_str()),
        )?;
        let waiting = self.reads().away_unsaid(id)?;
        for message in &waiting {
            self.away_untaken(id, message, why)?;
        }
        Ok(waiting)
    }

    /// The messages that wait for `computer`, were written before `before`, and whose senders
    /// weren't told of it yet, oldest first: each is named once, whoever asks.
    ///
    /// # Errors
    ///
    /// `SQLite`'s, or a stored id the protocol doesn't name.
    pub fn away_to_tell(
        &self,
        computer: &HostId,
        before: &str,
    ) -> rusqlite::Result<Vec<MessageId>> {
        let mut untold = self.connection().prepare(
            "UPDATE away_sent SET told = 1
             WHERE computer_id = ?1 AND state = 'waiting' AND told = 0
               AND (SELECT ts FROM events WHERE id = created_event_id) < ?2
             RETURNING id",
        )?;
        let mut told = untold
            .query_map((computer.as_str(), before), |row| message(row, 0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        // An id begins with the time it was made at.
        told.sort_by(|a, b| a.as_str().cmp(b.as_str()));
        Ok(told)
    }

    /// Records what another computer says it is.
    ///
    /// # Errors
    ///
    /// `SQLite`'s.
    pub fn computer_greeted(&self, computer: &OtherComputer) -> rusqlite::Result<()> {
        self.connection().execute(
            "INSERT INTO computers (id, name, host, greeted_at) VALUES (?, ?, ?, ?)
             ON CONFLICT (id) DO UPDATE SET name = excluded.name, host = excluded.host,
               greeted_at = excluded.greeted_at, forgotten_at = NULL",
            (
                computer.id.as_str(),
                &computer.name,
                &computer.host,
                crate::now(),
            ),
        )?;
        Ok(())
    }

    /// Records that `computer`, which greeted already, answered where the human connected `link`, and
    /// gives up what waits for another that link led to before, whose agents were others; answers
    /// those messages.
    ///
    /// # Errors
    ///
    /// The append's.
    pub fn link_answered(
        &self,
        link: &ComputerName,
        computer: &HostId,
    ) -> Result<Vec<MessageId>, AppendError> {
        let computers = self.reads().computers()?;
        let of = computers.links.iter().find(|of| of.name.is(link));
        let left = of.and_then(|of| computers.left_by(of, computer));
        self.connection().execute(
            "UPDATE computer_links SET computer_id = ?, before_id = NULL, instead_id = NULL,
               instead_name = NULL, instead_host = NULL WHERE name = ?",
            (computer.as_str(), link.as_str()),
        )?;
        left.map_or_else(
            || Ok(Vec::new()),
            |left| self.leave(left, AwayRefused::Replaced),
        )
    }

    /// Records that `computer` answered at `link` and was refused: the human connected another there,
    /// or this one is known here by another way.
    ///
    /// # Errors
    ///
    /// `SQLite`'s.
    pub fn link_answered_by_another(
        &self,
        link: &ComputerName,
        computer: &OtherComputer,
    ) -> rusqlite::Result<()> {
        self.connection().execute(
            "UPDATE computer_links SET instead_id = ?, instead_name = ?, instead_host = ?
             WHERE name = ?",
            (
                computer.id.as_str(),
                &computer.name,
                &computer.host,
                link.as_str(),
            ),
        )?;
        Ok(())
    }

    /// Keeps `new` until its computer has it; answers its id and its event's.
    ///
    /// # Errors
    ///
    /// The append's, or [`AppendError::NoId`] for no random bytes to mint the id with.
    pub fn send_away(&self, new: &NewAway<'_>) -> Result<(MessageId, u64), AppendError> {
        let to = new.agent.map_or(new.to.as_str(), |agent| agent.id.as_str());
        let heard = self.reads().away_heard(new.from, new.computer, to)?;
        let urandom = crate::urandom().map_err(AppendError::NoId)?;
        let id = MessageId::mint(crate::now_ms(), urandom);
        let event = self.append(&NewEvent::Away {
            message: id.clone(),
            actor: new.from.as_str().to_owned(),
            change: AwayChange::Sent(MessageSentAway {
                from: new.from.clone(),
                computer: new.computer.clone(),
                on: new.on.clone(),
                to: new.to.clone(),
            }),
        })?;
        self.connection().execute(
            "INSERT INTO away_sent (id, computer_id, computer_name, from_agent_id, sent_to,
               to_agent_id, to_name, text, heard, state, created_event_id, updated_event_id)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 'waiting', ?10, ?10)",
            (
                id.as_str(),
                new.computer.as_str(),
                new.on.as_str(),
                new.from.as_str(),
                new.to.as_str(),
                new.agent.map(|agent| agent.id.as_str()),
                new.agent
                    .and_then(|agent| agent.name.as_ref())
                    .map(AgentName::as_str),
                new.text,
                heard,
                int(event)?,
            ),
        )?;
        Ok((id, event))
    }

    /// Moves the message `id` this computer sent to `computer` to `state`, with the `agent` that
    /// has it where that is said; answers whether it moved. One that ended moves no more, whatever
    /// an older line still says, and a computer moves none sent to another.
    ///
    /// # Errors
    ///
    /// The append's.
    pub fn away_moved(
        &self,
        computer: &HostId,
        id: &MessageId,
        state: AwayState,
        agent: Option<&AwayAgent>,
    ) -> Result<bool, AppendError> {
        self.away_moves(computer, id, (state, None), agent)
    }

    /// Records that `computer` didn't take the message `id` this computer sent it, and won't, for
    /// `why`; answers as [`Writer::away_moved`].
    ///
    /// # Errors
    ///
    /// The append's.
    pub fn away_untaken(
        &self,
        computer: &HostId,
        id: &MessageId,
        why: AwayRefused,
    ) -> Result<bool, AppendError> {
        self.away_moves(computer, id, (AwayState::Refused, Some(why)), None)
    }

    fn away_moves(
        &self,
        computer: &HostId,
        id: &MessageId,
        (state, refused): (AwayState, Option<AwayRefused>),
        agent: Option<&AwayAgent>,
    ) -> Result<bool, AppendError> {
        let Some(sent) = self.reads().away_sent(id)? else {
            return Ok(false);
        };
        if sent.computer != *computer || sent.state.ended() {
            return Ok(false);
        }
        let moved = sent.state != state;
        if !moved && (agent.is_none() || agent == sent.agent.as_ref()) {
            return Ok(false);
        }
        let event = self.append(&NewEvent::Away {
            message: id.clone(),
            actor: "system".to_owned(),
            change: AwayChange::Moved(MessageAwayMoved { state, refused }),
        })?;
        self.connection().execute(
            "UPDATE away_sent SET state = ?, updated_event_id = ? WHERE id = ?",
            (state.as_str(), int(event)?, id.as_str()),
        )?;
        if let Some(agent) = agent {
            self.connection().execute(
                "UPDATE away_sent SET to_agent_id = ?, to_name = ? WHERE id = ?",
                (
                    agent.id.as_str(),
                    agent.name.as_ref().map(AgentName::as_str),
                    id.as_str(),
                ),
            )?;
        }
        Ok(moved)
    }

    /// Records that `computer`'s message `id` became the mail `mail`.
    ///
    /// # Errors
    ///
    /// `SQLite`'s, for one taken already too.
    pub fn away_took(
        &self,
        computer: &HostId,
        id: &MessageId,
        mail: &MessageId,
        heard: Option<&MessageId>,
    ) -> rusqlite::Result<()> {
        self.connection().execute(
            "INSERT INTO away_taken (computer_id, id, mailbox_id, heard) VALUES (?, ?, ?, ?)",
            (
                computer.as_str(),
                id.as_str(),
                mail.as_str(),
                heard.map(MessageId::as_str),
            ),
        )?;
        Ok(())
    }

    /// Records that `computer`'s message `id` was refused for `code`, and so always is.
    ///
    /// # Errors
    ///
    /// `SQLite`'s, for one taken already too.
    pub fn away_refused(
        &self,
        computer: &HostId,
        id: &MessageId,
        code: &str,
    ) -> rusqlite::Result<()> {
        self.connection().execute(
            "INSERT INTO away_taken (computer_id, id, refused) VALUES (?, ?, ?)",
            (computer.as_str(), id.as_str(), code),
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests;
