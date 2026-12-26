//! `agents`: the live agents, grouped by environment and project, and the latest ended ones, as
//! many of each as the app asks. It reads only what a list of agents draws: the daemon is asked only
//! what a start is doing, so no transcript is read, however many agents there are.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::time::Duration;

use bazhen_core::server::ServerId;
use bazhen_protocol::agents::{AgentState, HarnessId, START_OVERDUE_AFTER_MS};
use bazhen_protocol::ids::{AgentId, EnvironmentId};
use bazhen_protocol::shells::TerminalState;
use bazhen_protocol::views::{
    AgentListArgs, AgentListFields, AgentListGroup, AgentListHeadline, AgentListLists,
    AgentListRow, AgentListView, ROW_MODEL_MAX_BYTES, ROW_TEXT_MAX_BYTES, ShellCount, agent_label,
};
use sha2::{Digest as _, Sha256};

use super::ViewError;
use crate::agent_snapshot::{AgentView, headline};
use crate::agents::{ENDED, word};
use crate::events::Reads;
use crate::terminals::start_unsettled;

/// Each agent as a list draws it, `{}` choosing which: the lamp's inputs moved last at the later
/// of the event its state or activity's value last changed at, and its latest item opened or
/// closed.
const AGENTS: &str = "SELECT a.id, coalesce(a.name, ''), a.environment_id, a.harness, a.project,
       a.state, t.state, json_extract(s.activity, '$.value'),
       json_extract(a.usage, '$.contextUsedPercent'),
       (SELECT json_group_object(key, value) FROM agent_labels WHERE agent_id = a.id), n.text, n.at,
       (SELECT ts FROM events WHERE id = max(
          coalesce(a.state_changed_event_id, a.created_event_id),
          coalesce((SELECT max(updated_event_id) FROM attention_items
                    WHERE agent_session_id = a.id), 0))),
       EXISTS (SELECT 1 FROM attention_items WHERE agent_session_id = a.id AND state = 'open'),
       CASE WHEN a.state = 'starting' THEN (SELECT ts FROM events WHERE id = (
          SELECT max(id) FROM events WHERE entity_type = 'agent' AND entity_id = a.id
            AND type IN ('agent.launched', 'agent.respawn_requested',
                         'agent.relaunch_requested'))) END,
       a.launcher, coalesce(json_extract(a.usage, '$.model'), a.model)
     FROM agent_sessions a LEFT JOIN terminals t ON t.id = a.terminal_id
     LEFT JOIN activity_latest s ON s.agent_session_id = a.id
     LEFT JOIN agent_notes n ON n.event_id = (
       SELECT max(event_id) FROM agent_notes WHERE agent_session_id = a.id)
     {}";

/// As many live agents as asked, as launched: those with an item open first, then the one whose
/// lamp's inputs moved last first, as [`AGENTS`] dates that. The ids first, so only the rows
/// shown read their columns.
const LIVE: &str = "WHERE a.id IN (
       SELECT id FROM agent_sessions l WHERE state NOT IN ('closed', 'failed')
       ORDER BY EXISTS (SELECT 1 FROM attention_items
                        WHERE agent_session_id = l.id AND state = 'open') DESC,
         max(coalesce(state_changed_event_id, created_event_id),
             coalesce((SELECT max(updated_event_id) FROM attention_items
                       WHERE agent_session_id = l.id), 0)) DESC,
         created_event_id DESC
       LIMIT ?)
     ORDER BY a.created_event_id";

/// The latest ended, the newest ended first: by the event that ended them. The ids first, so
/// only the rows shown read their columns.
const LATEST_ENDED: &str = "WHERE a.id IN (
       SELECT id FROM agent_sessions WHERE state IN ('closed', 'failed')
       ORDER BY coalesce(state_changed_event_id, updated_event_id) DESC, created_event_id DESC
       LIMIT ?)
     ORDER BY coalesce(a.state_changed_event_id, a.updated_event_id) DESC, a.created_event_id DESC";

/// Each agent's shells not closed, and how many of them run a program.
const SHELL_COUNTS: &str = "SELECT linked_agent_id, count(*), count(foreground) FROM terminals
     WHERE kind = 'shell' AND state != 'closed' AND linked_agent_id IS NOT NULL
     GROUP BY linked_agent_id";

/// An agent's row, and its environment and whole project, as [`AGENTS`] reads them.
struct Listed {
    row: AgentListRow,
    environment: EnvironmentId,
    project: String,
}

impl Reads<'_> {
    /// The `agents` view: the `live` live agents that need the human or moved last, and the
    /// latest `ended` ended ones. `agents` says what a start is doing, which none leaves unsaid.
    ///
    /// # Errors
    ///
    /// A stored row that doesn't read as the protocol's.
    pub fn agent_list(
        self,
        args: AgentListArgs,
        agents: Option<&dyn AgentView>,
    ) -> Result<AgentListView, ViewError> {
        let shells = self.shell_counts()?;
        let live = self.list_rows(LIVE, [args.live], &shells, agents)?;
        let ended = self.list_rows(LATEST_ENDED, [args.ended], &shells, agents)?;
        let (ended_count, live_count): (i64, i64) = self.0.query_row(
            "SELECT count(*) FILTER (WHERE state IN ('closed', 'failed')),
                    count(*) FILTER (WHERE state NOT IN ('closed', 'failed'))
             FROM agent_sessions",
            (),
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        let (groups, agents) = self.grouped(live)?;
        Ok(AgentListView {
            fields: AgentListFields {
                ended_count: u64::try_from(ended_count).unwrap_or(0),
                live_count: u64::try_from(live_count).unwrap_or(0),
            },
            lists: AgentListLists {
                groups,
                agents,
                ended: ended.into_iter().map(|listed| listed.row).collect(),
            },
        })
    }

    /// `live` by environment, as registered, then by project, by name; in each, those that need the
    /// human first, then as launched. The groups, and the agents in the order they list them.
    fn grouped(
        self,
        live: Vec<Listed>,
    ) -> Result<(Vec<AgentListGroup>, Vec<AgentListRow>), ViewError> {
        let mut statement = self
            .0
            .prepare("SELECT id FROM environments ORDER BY created_event_id")?;
        let environments = statement
            .query_map((), |row| row.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut by_environment: HashMap<EnvironmentId, Vec<(String, AgentListRow)>> =
            HashMap::new();
        for listed in live {
            by_environment
                .entry(listed.environment)
                .or_default()
                .push((listed.project, listed.row));
        }
        let (mut groups, mut agents) = (Vec::new(), Vec::new());
        for environment in environments {
            let environment: EnvironmentId = word(environment)?;
            let Some(rows) = by_environment.remove(&environment) else {
                continue;
            };
            let mut projects: Vec<(String, Vec<AgentListRow>)> = Vec::new();
            for (project, row) in rows {
                match projects.iter_mut().find(|(name, _)| *name == project) {
                    Some((_, rows)) => rows.push(row),
                    None => projects.push((project, vec![row])),
                }
            }
            for (_, rows) in &mut projects {
                rows.sort_by_key(|row| !row.needs_you);
            }
            projects.sort_by(|(a, _), (b, _)| a.cmp(b));
            for (project, rows) in projects {
                groups.push(AgentListGroup {
                    id: group_id(&environment, &project),
                    environment_id: environment.clone(),
                    project: row_text(&project),
                    agent_ids: rows.iter().map(|row| row.id.clone()).collect(),
                });
                agents.extend(rows);
            }
        }
        Ok((groups, agents))
    }

    fn list_rows(
        self,
        which: &str,
        params: impl rusqlite::Params,
        shells: &HashMap<String, ShellCount>,
        agents: Option<&dyn AgentView>,
    ) -> Result<Vec<Listed>, ViewError> {
        let mut statement = self.0.prepare(&AGENTS.replace("{}", which))?;
        let rows = statement
            .query_map(params, |row| {
                Ok(Columns {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    environment: row.get(2)?,
                    harness: row.get(3)?,
                    project: row.get(4)?,
                    state: row.get(5)?,
                    terminal_state: row.get(6)?,
                    activity: row.get(7)?,
                    context_used_percent: row.get(8)?,
                    labels: row.get(9)?,
                    note: row.get(10)?,
                    noted_at: row.get(11)?,
                    state_changed_at: row.get(12)?,
                    needs_you: row.get(13)?,
                    start_requested_at: row.get(14)?,
                    launcher: row.get(15)?,
                    model: row.get(16)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        rows.into_iter()
            .map(|row| row.listed(shells, agents))
            .collect()
    }

    fn shell_counts(self) -> Result<HashMap<String, ShellCount>, ViewError> {
        let mut statement = self.0.prepare(SHELL_COUNTS)?;
        let counts = statement
            .query_map((), |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    ShellCount {
                        total: row.get(1)?,
                        busy: row.get(2)?,
                    },
                ))
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(counts)
    }
}

/// An agent's columns, as [`AGENTS`] reads them.
struct Columns {
    id: String,
    name: String,
    environment: String,
    harness: String,
    project: String,
    state: String,
    terminal_state: Option<String>,
    activity: Option<String>,
    context_used_percent: Option<f64>,
    labels: String,
    note: Option<String>,
    noted_at: Option<String>,
    state_changed_at: String,
    needs_you: bool,
    start_requested_at: Option<String>,
    launcher: Option<String>,
    model: Option<String>,
}

impl Columns {
    fn listed(
        self,
        shells: &HashMap<String, ShellCount>,
        agents: Option<&dyn AgentView>,
    ) -> Result<Listed, ViewError> {
        let state: AgentState = word(self.state)?;
        let terminal_state: Option<TerminalState> = self.terminal_state.map(word).transpose()?;
        let harness: HarnessId = word(self.harness)?;
        let server = ServerId::named(harness, self.launcher.as_deref());
        let start_phase = agents
            .filter(|_| start_unsettled(state, terminal_state))
            .and_then(|agents| agents.starting(server.as_ref()?))
            .map(|starting| starting.phase);
        let start_overdue_at = self
            .start_requested_at
            .filter(|_| start_unsettled(state, terminal_state))
            .and_then(|asked| asked.parse::<jiff::Timestamp>().ok())
            .and_then(|asked| {
                asked
                    .checked_add(Duration::from_millis(START_OVERDUE_AFTER_MS))
                    .ok()
            })
            .map(crate::iso);
        let headline = match (self.note, self.noted_at) {
            (Some(text), Some(at)) => Some(AgentListHeadline {
                text: row_text(&headline(&text)),
                at,
            }),
            _ => None,
        };
        let id: AgentId = word(self.id)?;
        let ended = ENDED.contains(&state.as_str());
        let project = row_text(&self.project);
        Ok(Listed {
            environment: word(self.environment)?,
            row: AgentListRow {
                label: agent_label(id.as_str(), &self.name, &project, ended),
                shells: shells.get(id.as_str()).copied().unwrap_or_default(),
                id,
                name: self.name,
                project,
                harness,
                state,
                activity: self.activity.map(word).transpose()?,
                needs_you: self.needs_you,
                start_overdue_at,
                start_phase,
                headline,
                state_changed_at: self.state_changed_at,
                context_used_percent: self.context_used_percent,
                model: self.model.as_deref().and_then(row_model),
                labels: serde_json::from_str(&self.labels)?,
            },
            project: self.project,
        })
    }
}

/// `text` cut to [`ROW_TEXT_MAX_BYTES`], as [`super::cut`] cuts.
pub(crate) fn row_text(text: &str) -> String {
    super::cut(text, ROW_TEXT_MAX_BYTES)
}

/// The model `said`, as a list names it: without the brackets its name ends in, as in
/// `Opus 5.6 (1M context)`, and cut to [`ROW_MODEL_MAX_BYTES`]. None where that leaves nothing.
fn row_model(said: &str) -> Option<String> {
    let name = said
        .strip_suffix(')')
        .and_then(|said| said.rsplit_once('('))
        .map_or(said, |(name, _)| name);
    let name = super::cut(name.trim(), ROW_MODEL_MAX_BYTES);
    (!name.is_empty()).then_some(name)
}

/// A group's id: stable for its environment and project, and saying neither, since ids may be
/// logged and a project may be a folder's name.
pub(crate) fn group_id(environment: &EnvironmentId, project: &str) -> String {
    let digest = Sha256::new()
        .chain_update(environment.as_str())
        .chain_update([0])
        .chain_update(project)
        .finalize();
    digest
        .iter()
        .take(8)
        .fold(String::from("grp_"), |mut id, byte| {
            let _ = write!(id, "{byte:02x}");
            id
        })
}

#[cfg(test)]
mod tests;
