//! `agent`: one agent as its page shows it, ended or not, with its shells, its open items and the
//! messages it sent or was sent, each list bounded so the page is too.

use bazhen_protocol::ids::AgentId;
use bazhen_protocol::shells::Shell;
use bazhen_protocol::views::{
    ATTENTION_SHOWN, AgentArgs, AgentCard, AgentPage, AgentPageFields, AgentPageLists,
    CARD_TEXT_MAX_BYTES, ObservedDirection, ObservedRow, SHELLS_SHOWN, ShellRow, agent_label,
    short_id,
};
use rusqlite::OptionalExtension;

use super::agent_list::row_text;
use super::{ViewError, cut, cut_exact};
use crate::agent_snapshot::{AgentView, AttentionView, agent_of, background_of};
use crate::agents::{ENDED, word};
use crate::events::{Kinds, Reads};
use crate::snapshot::SnapshotView;

/// The newest `?2` messages agent `?1` sent or was sent, newest first, each with the agent at its
/// other end as the store still has it. Each way is read newest first by its own index, so only
/// the rows shown are read; one an agent sent itself is one it sent.
pub(crate) const OBSERVED: &str = "SELECT m.id, m.from_agent_id, m.to_agent_id, m.summary,
       m.accepted, e.ts, o.name, o.project, o.state, m.created_event_id
     FROM (
       SELECT * FROM (
         SELECT id, from_agent_id, to_agent_id, summary, accepted, created_event_id,
           to_agent_id AS other
         FROM observed_messages WHERE from_agent_id = ?1
         ORDER BY created_event_id DESC LIMIT ?2)
       UNION ALL
       SELECT * FROM (
         SELECT id, from_agent_id, to_agent_id, summary, accepted, created_event_id,
           from_agent_id AS other
         FROM observed_messages WHERE to_agent_id = ?1 AND from_agent_id != ?1
         ORDER BY created_event_id DESC LIMIT ?2)) m
     JOIN events e ON e.id = m.created_event_id
     LEFT JOIN agent_sessions o ON o.id = m.other
     ORDER BY m.created_event_id DESC LIMIT ?2";

/// As `OBSERVED`, of the messages before the event `?3`.
pub(crate) const OBSERVED_BEFORE: &str = "SELECT m.id, m.from_agent_id, m.to_agent_id, m.summary,
       m.accepted, e.ts, o.name, o.project, o.state, m.created_event_id
     FROM (
       SELECT * FROM (
         SELECT id, from_agent_id, to_agent_id, summary, accepted, created_event_id,
           to_agent_id AS other
         FROM observed_messages WHERE from_agent_id = ?1 AND created_event_id < ?3
         ORDER BY created_event_id DESC LIMIT ?2)
       UNION ALL
       SELECT * FROM (
         SELECT id, from_agent_id, to_agent_id, summary, accepted, created_event_id,
           from_agent_id AS other
         FROM observed_messages
         WHERE to_agent_id = ?1 AND from_agent_id != ?1 AND created_event_id < ?3
         ORDER BY created_event_id DESC LIMIT ?2)) m
     JOIN events e ON e.id = m.created_event_id
     LEFT JOIN agent_sessions o ON o.id = m.other
     ORDER BY m.created_event_id DESC LIMIT ?2";

/// What the `agent` view needs of the daemon, which the database doesn't hold.
#[derive(Clone, Copy)]
pub struct AgentSources<'a> {
    pub snapshot: &'a SnapshotView,
    pub agents: &'a dyn AgentView,
    pub kinds: &'a Kinds,
    pub attention: &'a dyn AttentionView,
}

/// The daemon's sources hold no text of a person's: this shows the snapshot's.
impl std::fmt::Debug for AgentSources<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentSources")
            .field("snapshot", self.snapshot)
            .finish_non_exhaustive()
    }
}

impl Reads<'_> {
    /// The `agent` view of `args.id`; none if the store has no such agent. An ended agent is
    /// shown as it ended.
    ///
    /// # Errors
    ///
    /// A stored row that doesn't read as the protocol's.
    pub fn agent(
        self,
        args: &AgentArgs,
        sources: AgentSources<'_>,
    ) -> Result<Option<AgentPage>, ViewError> {
        let id = args.id.as_str();
        let Some((agent, terminal_state)) = agent_of(self.0, sources.snapshot, sources.agents, id)?
        else {
            return Ok(None);
        };
        let launcher = match &agent.launched_by {
            Some(by) => self.label_of(by)?,
            None => None,
        };
        let mut background = background_of(sources.agents, agent.state, &args.id);
        for item in background.iter_mut().flat_map(|all| &mut all.items) {
            for text in [&mut item.title, &mut item.command].into_iter().flatten() {
                if let Some(shown) = cut_exact(text, CARD_TEXT_MAX_BYTES) {
                    *text = shown.to_owned();
                }
            }
        }
        let (mut card, live) = AgentCard::split(agent, terminal_state, launcher, background);
        card.project = cut(&card.project, CARD_TEXT_MAX_BYTES);
        if let Some(external) = &mut card.external_ref {
            external.id = cut(&external.id, CARD_TEXT_MAX_BYTES);
        }
        if let Some(headline) = &mut card.headline {
            headline.text = cut(&headline.text, CARD_TEXT_MAX_BYTES);
        }
        let own_label = self.label_of(&args.id)?;
        let mut shells: Vec<ShellRow> = crate::terminals::shells(self.0, sources.snapshot)?
            .into_iter()
            .filter(|shell| shell.linked_agent_id.as_ref() == Some(&args.id))
            .map(|shell| shell_row(shell, own_label.clone()))
            .collect();
        let shell_count = shells.len();
        shells.truncate(SHELLS_SHOWN);
        let mut attention = self.agent_needs(id, sources.kinds, sources.attention)?;
        for need in &mut attention {
            need.detail = None;
        }
        let attention_count = attention.len();
        attention.truncate(ATTENTION_SHOWN);
        let observed = self.observed(id, args.observed, None)?;
        let observed = observed.into_iter().map(|(_, row)| row).collect();
        let observed_count: i64 = self.0.query_row(
            "SELECT (SELECT count(*) FROM observed_messages WHERE from_agent_id = ?1)
               + (SELECT count(*) FROM observed_messages
                  WHERE to_agent_id = ?1 AND from_agent_id != ?1)",
            [id],
            |row| row.get(0),
        )?;
        Ok(Some(AgentPage {
            fields: AgentPageFields {
                observed_count: u64::try_from(observed_count).unwrap_or(0),
                attention_count: u64::try_from(attention_count).unwrap_or(u64::MAX),
                shell_count: u64::try_from(shell_count).unwrap_or(u64::MAX),
            },
            lists: AgentPageLists {
                agent: vec![card],
                live: vec![live],
                shells,
                attention,
                observed,
            },
        }))
    }

    /// What a row calls the agent `id`; none if the store has no such agent.
    fn label_of(self, id: &AgentId) -> rusqlite::Result<Option<String>> {
        self.0
            .query_row(
                "SELECT coalesce(name, ''), project, state FROM agent_sessions WHERE id = ?1",
                [id.as_str()],
                |row| {
                    Ok(row_label(
                        id.as_str(),
                        &row.get::<_, String>(0)?,
                        &row.get::<_, String>(1)?,
                        &row.get::<_, String>(2)?,
                    ))
                },
            )
            .optional()
    }

    /// What a row calls the agent `shell` is linked to; none if it is standalone, or the store has
    /// no such agent.
    pub(super) fn linked_label(self, shell: &Shell) -> rusqlite::Result<Option<String>> {
        match &shell.linked_agent_id {
            Some(agent) => self.label_of(agent),
            None => Ok(None),
        }
    }

    /// The newest `shown` messages `id` sent or was sent through its harness's own channel, before
    /// the event `before` or of all of them, newest first, each with the event that recorded it.
    pub(crate) fn observed(
        self,
        id: &str,
        shown: u32,
        before: Option<i64>,
    ) -> Result<Vec<(i64, ObservedRow)>, ViewError> {
        let mut statement = self
            .0
            .prepare(before.map_or(OBSERVED, |_| OBSERVED_BEFORE))?;
        let found = match before {
            Some(before) => statement.query((id, shown, before))?,
            None => statement.query((id, shown))?,
        };
        let rows = found
            .mapped(|row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, bool>(4)?,
                    row.get::<_, String>(5)?,
                    (
                        row.get::<_, Option<String>>(6)?,
                        row.get::<_, Option<String>>(7)?,
                        row.get::<_, Option<String>>(8)?,
                    ),
                    row.get::<_, i64>(9)?,
                ))
            })
            .collect::<rusqlite::Result<Vec<_>>>()?;
        rows.into_iter()
            .map(|(message, from, to, summary, accepted, at, other, event)| {
                let sent = from == id;
                let other_id = if sent { to } else { from };
                let other_label = match other {
                    (name, Some(project), Some(state)) => {
                        row_label(&other_id, name.as_deref().unwrap_or(""), &project, &state)
                    }
                    _ => short_id(&other_id).to_owned(),
                };
                let row = ObservedRow {
                    id: word(message)?,
                    direction: if sent {
                        ObservedDirection::Sent
                    } else {
                        ObservedDirection::Received
                    },
                    other_id: word(other_id)?,
                    other_label,
                    summary,
                    accepted,
                    at,
                };
                Ok((event, row))
            })
            .collect()
    }
}

/// `shell` as a list shows it: what a person named or typed, and its folders, cut as
/// [`row_text`] cuts. A cut folder is one to show, not one to open a shell in.
fn shell_row(shell: Shell, linked_agent_label: Option<String>) -> ShellRow {
    let mut row = ShellRow::new(shell, linked_agent_label);
    row.label = row_text(&row.label);
    row.shell.name = row.shell.name.as_deref().map(row_text);
    row.shell.last_command = row.shell.last_command.as_deref().map(row_text);
    row.shell.cwd = row_text(&row.shell.cwd);
    row.shell.current_cwd = row.shell.current_cwd.as_deref().map(row_text);
    row
}

/// What a row calls the agent `id`: its project is cut as [`row_text`] cuts, and its short id kept.
fn row_label(id: &str, name: &str, project: &str, state: &str) -> String {
    agent_label(id, name, &row_text(project), ENDED.contains(&state))
}

#[cfg(test)]
mod tests;
