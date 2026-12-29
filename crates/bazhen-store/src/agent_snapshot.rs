//! The agents and the items for the human of `/v1/state`, as the TypeScript store read them:
//! each agent with what its terminal, harness and latest note say of it, and each item with what
//! the human can do about it now.

use std::collections::{BTreeMap, HashMap};

use bazhen_core::agent::offered_commands;
use bazhen_core::server::ServerId;
use bazhen_protocol::agents::{
    Activity, ActivityValue, Agent, AgentState, Background, ExitStatus, ExternalRef, HarnessId,
    Headline, RemoteWork, StartDetail, Usage,
};
use bazhen_protocol::ids::{AgentId, AttentionId};
use bazhen_protocol::mail::{Attention, AttentionAction, AttentionKind, AttentionState};
use bazhen_protocol::names::{LabelWord, LauncherName};
use bazhen_protocol::shells::{TerminalState, TuiTheme};
use serde::de::DeserializeOwned;
use unicode_segmentation::UnicodeSegmentation as _;

use crate::SnapshotView;
use crate::agents::word;
use crate::snapshot::SnapshotError;
use crate::terminals::{attach_command, attachable, needs_restart, start_unsettled};

/// How many graphemes of a note's first line a headline keeps: one line of a list.
const HEADLINE_MAX: usize = 200;

/// What the snapshot of agents needs of the daemon, which the database doesn't hold: what each
/// harness can do, and whether mail reaches an agent now.
pub trait AgentView {
    /// Whether starting the agent again resumes its harness session.
    fn resumes(&self, evidence: &Evidence<'_>) -> bool;
    /// The themes `harness` can start its TUI in.
    fn themes(&self, harness: HarnessId) -> Vec<TuiTheme>;
    /// Whether mail sent to a running agent reaches it now with nothing else happening.
    fn listening(&self, agent: &Listener<'_>) -> bool;
    /// What a running agent has in the background, as its harness last said; none for nothing, or
    /// where that isn't known.
    fn background(&self, agent: &AgentId) -> Option<Background>;
    /// What a start on `server` not yet answered is doing now, if it has anything to say.
    fn starting(&self, server: &ServerId) -> Option<StartDetail>;
}

/// What the snapshot of the items for the human needs of the daemon: what the human can do about
/// each open one now, which rests on what the daemon holds of it, such as a harness waiting on an
/// approval.
pub trait AttentionView {
    /// What the human can do about an open item now.
    fn attention_actions(&self, item: &OpenAttention<'_>) -> Vec<AttentionAction>;
    /// When the answer to the open item `id` becomes no, if nobody gives one; none for an item
    /// that waits until it is answered.
    fn refuses_at(&self, _id: &AttentionId) -> Option<String> {
        None
    }
}

/// What says whether an agent's harness session can be resumed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Evidence<'a> {
    pub harness: HarnessId,
    pub external_ref: Option<&'a ExternalRef>,
    pub transcript: Option<&'a str>,
}

/// A running agent, as whether it is listening is judged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Listener<'a> {
    pub id: &'a AgentId,
    pub harness: HarnessId,
    pub activity: Option<ActivityValue>,
    /// Whether it is bound to a session its harness named, which its mail can go to: what that
    /// means for an agent is its harness's `listening` to say.
    pub bound: bool,
}

/// An open item for the human, as what they can do about it is judged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OpenAttention<'a> {
    pub id: &'a AttentionId,
    pub agent_id: &'a AgentId,
    pub kind: &'a AttentionKind,
    pub tool_use_id: Option<&'a str>,
    /// Asked by the agent itself rather than by a subagent.
    pub main_agent: bool,
    /// The message it is about, for mail that could not be delivered.
    pub message_id: Option<&'a str>,
    /// The task it is about, for an escalation or a task done.
    pub task_id: Option<&'a str>,
    /// Its agent's state; none for an agent the store no longer has.
    pub agent_state: Option<&'a str>,
}

/// An agent's row and its terminal's, as one query reads them.
struct AgentRow {
    id: String,
    name: String,
    environment: String,
    harness: String,
    project: String,
    cwd: String,
    state: String,
    launched_by: Option<String>,
    model: Option<String>,
    effort: Option<String>,
    compact_window: Option<u32>,
    permission_mode: Option<String>,
    launcher: Option<String>,
    remote: Option<String>,
    terminal_id: Option<String>,
    generation: Option<u64>,
    external_ref: Option<String>,
    exit: Option<String>,
    theme: String,
    activity: Option<String>,
    usage: Option<String>,
    terminal_state: Option<String>,
    runtime: Option<String>,
    transcript: Option<String>,
    restart_protocol: Option<String>,
    note: Option<(String, String, String)>,
    start_requested_at: Option<String>,
    last_started_at: Option<String>,
}

/// Each agent as the protocol has it, `{}` choosing which and in what order.
pub(crate) const AGENT_ROWS: &str =
    "SELECT a.id, coalesce(a.name, ''), a.environment_id, a.harness, a.project, a.cwd, a.state,
           a.launched_by, a.terminal_id, t.generation, a.external_ref,
           t.exit, coalesce(t.theme, 'dark'), s.activity, a.usage, t.state, t.runtime,
           a.transcript, t.restart_protocol, n.text, n.about, n.at,
           CASE WHEN a.state = 'starting' THEN (SELECT ts FROM events WHERE id = (
              SELECT max(id) FROM events WHERE entity_type = 'agent' AND entity_id = a.id
                AND type IN ('agent.launched', 'agent.respawn_requested',
                             'agent.relaunch_requested'))) END,
           (SELECT ts FROM events WHERE id = a.last_started_event_id), a.model,
           a.permission_mode, a.launcher, a.compact_window, a.effort, a.remote
         FROM agent_sessions a LEFT JOIN terminals t ON t.id = a.terminal_id
         LEFT JOIN activity_latest s ON s.agent_session_id = a.id
         LEFT JOIN agent_notes n ON n.event_id = (
           SELECT max(event_id) FROM agent_notes WHERE agent_session_id = a.id)
         {}";

/// Every agent, oldest first.
pub(crate) fn agents(
    db: &rusqlite::Connection,
    view: &SnapshotView,
    agents: &dyn AgentView,
) -> Result<Vec<Agent>, SnapshotError> {
    let found = agents_where(db, view, agents, "ORDER BY a.created_event_id", (), None)?;
    Ok(found.into_iter().map(|(agent, _)| agent).collect())
}

/// The agent `id`, ended or not, and its terminal's state; none if the store has no such agent.
pub(crate) fn agent_of(
    db: &rusqlite::Connection,
    view: &SnapshotView,
    agents: &dyn AgentView,
    id: &str,
) -> Result<Option<(Agent, Option<TerminalState>)>, SnapshotError> {
    Ok(agents_where(db, view, agents, "WHERE a.id = ?1", [id], Some(id))?.pop())
}

fn agents_where(
    db: &rusqlite::Connection,
    view: &SnapshotView,
    agents: &dyn AgentView,
    which: &str,
    params: impl rusqlite::Params,
    only: Option<&str>,
) -> Result<Vec<(Agent, Option<TerminalState>)>, SnapshotError> {
    let mut statement = db.prepare(&AGENT_ROWS.replace("{}", which))?;
    let rows = statement
        .query_map(params, |row| {
            let note = match row.get::<_, Option<String>>(19)? {
                Some(text) => Some((text, row.get(20)?, row.get(21)?)),
                None => None,
            };
            Ok(AgentRow {
                id: row.get(0)?,
                name: row.get(1)?,
                environment: row.get(2)?,
                harness: row.get(3)?,
                project: row.get(4)?,
                cwd: row.get(5)?,
                state: row.get(6)?,
                launched_by: row.get(7)?,
                terminal_id: row.get(8)?,
                generation: row
                    .get::<_, Option<i64>>(9)?
                    .map(|n| {
                        u64::try_from(n).map_err(|e| {
                            rusqlite::Error::FromSqlConversionFailure(
                                9,
                                rusqlite::types::Type::Integer,
                                Box::new(e),
                            )
                        })
                    })
                    .transpose()?,
                external_ref: row.get(10)?,
                exit: row.get(11)?,
                theme: row.get(12)?,
                activity: row.get(13)?,
                usage: row.get(14)?,
                terminal_state: row.get(15)?,
                runtime: row.get(16)?,
                transcript: row.get(17)?,
                restart_protocol: row.get(18)?,
                note,
                start_requested_at: row.get(22)?,
                last_started_at: row.get(23)?,
                model: row.get(24)?,
                permission_mode: row.get(25)?,
                launcher: row.get(26)?,
                compact_window: row.get(27)?,
                effort: row.get(28)?,
                remote: row.get(29)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut labels = labels(db, only)?;
    rows.into_iter()
        .map(|row| {
            let labelled = labels.remove(&row.id).unwrap_or_default();
            agent(row, labelled, view, agents)
        })
        .collect()
}

/// Each labelled agent's labels, by its id: every agent's, or `only`'s.
fn labels(
    db: &rusqlite::Connection,
    only: Option<&str>,
) -> Result<HashMap<String, BTreeMap<LabelWord, LabelWord>>, SnapshotError> {
    let mut statement = db.prepare(
        "SELECT agent_id, key, value FROM agent_labels WHERE ?1 IS NULL OR agent_id = ?1",
    )?;
    let rows = statement
        .query_map([only], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect::<rusqlite::Result<Vec<(String, String, String)>>>()?;
    let mut labels: HashMap<String, BTreeMap<LabelWord, LabelWord>> = HashMap::new();
    for (agent, key, value) in rows {
        labels
            .entry(agent)
            .or_default()
            .insert(word(key)?, word(value)?);
    }
    Ok(labels)
}

fn agent(
    row: AgentRow,
    labels: BTreeMap<LabelWord, LabelWord>,
    view: &SnapshotView,
    agents: &dyn AgentView,
) -> Result<(Agent, Option<TerminalState>), SnapshotError> {
    let state: AgentState = word(row.state)?;
    let harness: HarnessId = word(row.harness)?;
    let launcher: Option<LauncherName> = row.launcher.map(word).transpose()?;
    let terminal_state: Option<TerminalState> = row.terminal_state.map(word).transpose()?;
    let generation = row.generation;
    let external_ref: Option<ExternalRef> = json(row.external_ref.as_deref())?;
    let activity: Option<Activity> = json(row.activity.as_deref())?;
    let usage: Option<Usage> = json(row.usage.as_deref())?;
    let exit: Option<ExitStatus> = json(row.exit.as_deref())?;
    let evidence = Evidence {
        harness,
        external_ref: external_ref.as_ref(),
        transcript: row.transcript.as_deref(),
    };
    let restart = match (terminal_state, row.terminal_id.as_deref()) {
        (Some(terminal), Some(terminal_id)) => needs_restart(
            row.restart_protocol.as_deref(),
            terminal,
            view.restart_holders.get(terminal_id).copied(),
        ),
        _ => None,
    };
    let attach =
        terminal_state.is_some_and(attachable) && restart.as_ref().is_none_or(|r| r.served);
    let attach_command = match row.terminal_id.as_deref() {
        Some(terminal_id) if attach => attach_command(row.runtime.as_deref(), terminal_id),
        _ => None,
    };
    let id: AgentId = word(row.id)?;
    let listening = state == AgentState::Running
        && row.remote.is_none()
        && agents.listening(&Listener {
            id: &id,
            harness,
            activity: activity.as_ref().map(|a| a.value),
            bound: external_ref.is_some(),
        });
    let background = background_of(agents, state, &id).and_then(|all| all.count());
    let remote: Option<RemoteWork> = json(row.remote.as_deref())?;
    let elsewhere = remote.is_some();
    // One elsewhere that has made no session starts again as it first did.
    let resumes = || (elsewhere && external_ref.is_none()) || agents.resumes(&evidence);
    let headline = row
        .note
        .map(|(text, task, at)| {
            Ok::<_, SnapshotError>(Headline {
                text: headline(&text),
                task_id: word(task)?,
                at,
            })
        })
        .transpose()?;
    // A start not yet answered: the request is the last thing its terminal saw.
    let start_requested_at = row
        .start_requested_at
        .filter(|_| start_unsettled(state, terminal_state));
    let agent = Agent {
        name: row.name,
        environment_id: word(row.environment)?,
        harness,
        project: row.project,
        cwd: row.cwd,
        state,
        terminal_id: row.terminal_id.map(word).transpose()?,
        generation,
        exit,
        theme: word(row.theme)?,
        themes: agents.themes(harness),
        activity,
        usage,
        attach_command,
        commands: offered_commands(state, terminal_state, generation, resumes),
        resumable: resumes(),
        can_open_shell: !elsewhere
            && matches!(
                state,
                AgentState::Starting | AgentState::Running | AgentState::Exited
            ),
        launched_by: row.launched_by.map(word).transpose()?,
        listening,
        background,
        headline,
        needs_restart: restart,
        model: row.model.map(word).transpose()?,
        effort: row.effort.map(word).transpose()?,
        compact_window_tokens: row.compact_window,
        permission_mode: row.permission_mode.map(word).transpose()?,
        launcher: launcher.clone(),
        remote,
        labels,
        // A restart files again the prompt the agent was launched with, so none differs.
        prompt_changed: false,
        starting: start_unsettled(state, terminal_state)
            .then(|| agents.starting(&ServerId::of(harness, launcher)))
            .flatten(),
        start_requested_at,
        last_started_at: row.last_started_at,
        external_ref,
        id,
    };
    Ok((agent, terminal_state))
}

/// What agent `id` in `state` has in the background: none for one that doesn't run.
pub(crate) fn background_of(
    agents: &dyn AgentView,
    state: AgentState,
    id: &AgentId,
) -> Option<Background> {
    (state == AgentState::Running)
        .then(|| agents.background(id))
        .flatten()
}

/// A note as a headline: its first line, cut to one line of a list between two graphemes.
pub(crate) fn headline(text: &str) -> String {
    text.split('\n')
        .next()
        .unwrap_or_default()
        .graphemes(true)
        .take(HEADLINE_MAX)
        .collect()
}

/// An item's row, as one query reads it.
struct AttentionRow {
    id: String,
    agent_id: String,
    state: String,
    close_reason: Option<String>,
    summary: String,
    kind: String,
    task_id: Option<String>,
    message_id: Option<String>,
    tool_use_id: Option<String>,
    main_agent: bool,
    opened_at: String,
    agent_state: Option<String>,
    detail: Option<String>,
}

/// Every item for the human, oldest first, each open one with what the human can do about it.
pub(crate) fn attention(
    db: &rusqlite::Connection,
    view: &dyn AttentionView,
) -> Result<Vec<Attention>, SnapshotError> {
    let mut statement = db.prepare(
        "SELECT i.id, i.agent_session_id, i.state, i.close_reason, i.summary, i.kind, i.task_id,
           i.message_id, i.tool_use_id, i.main_agent = 1, e.ts, a.state, i.detail
         FROM attention_items i JOIN events e ON e.id = i.created_event_id
           LEFT JOIN agent_sessions a ON a.id = i.agent_session_id
         ORDER BY i.created_event_id",
    )?;
    let rows = statement
        .query_map((), |row| {
            Ok(AttentionRow {
                id: row.get(0)?,
                agent_id: row.get(1)?,
                state: row.get(2)?,
                close_reason: row.get(3)?,
                summary: row.get(4)?,
                kind: row.get(5)?,
                task_id: row.get(6)?,
                message_id: row.get(7)?,
                tool_use_id: row.get(8)?,
                main_agent: row.get(9)?,
                opened_at: row.get(10)?,
                agent_state: row.get(11)?,
                detail: row.get(12)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    rows.into_iter().map(|row| item(row, view)).collect()
}

fn item(row: AttentionRow, view: &dyn AttentionView) -> Result<Attention, SnapshotError> {
    let id: AttentionId = word(row.id)?;
    let agent_id: AgentId = word(row.agent_id)?;
    let state: AttentionState = word(row.state)?;
    let kind: AttentionKind = word(row.kind)?;
    let actions = if state == AttentionState::Open {
        view.attention_actions(&OpenAttention {
            id: &id,
            agent_id: &agent_id,
            kind: &kind,
            tool_use_id: row.tool_use_id.as_deref(),
            main_agent: row.main_agent,
            message_id: row.message_id.as_deref(),
            task_id: row.task_id.as_deref(),
            agent_state: row.agent_state.as_deref(),
        })
    } else {
        Vec::new()
    };
    Ok(Attention {
        close_reason: row.close_reason.map(word).transpose()?,
        message_id: row.message_id.map(word).transpose()?,
        id,
        agent_id,
        state,
        summary: row.summary,
        kind,
        task_id: row.task_id,
        opened_at: row.opened_at,
        actions,
        detail: kept_detail(row.detail.as_deref()),
    })
}

/// What an approval asked to do, as stored; none where it doesn't parse, so one bad row costs its
/// card the detail and not the whole snapshot its item.
pub(crate) fn kept_detail(text: Option<&str>) -> Option<bazhen_protocol::mail::ApprovalDetail> {
    serde_json::from_str(text?).ok()
}

/// What an item offers to pick from, as its event has it; nothing where it doesn't parse, so one bad
/// row costs its card the answers and not the whole view.
pub(crate) fn kept_asks(text: Option<&str>) -> Vec<bazhen_protocol::mail::AskedQuestion> {
    text.and_then(|text| serde_json::from_str(text).ok())
        .unwrap_or_default()
}

/// A stored JSON column, or none where it is null.
fn json<T: DeserializeOwned>(text: Option<&str>) -> Result<Option<T>, SnapshotError> {
    Ok(text.map(serde_json::from_str).transpose()?)
}

#[cfg(test)]
mod tests {
    use super::headline;

    #[test]
    fn makes_a_note_a_headline_of_its_first_line_cut_at_200_graphemes() {
        let accented = "e\u{301}".repeat(205);
        assert_eq!(
            headline(&format!("{accented}\nmore")),
            "e\u{301}".repeat(200)
        );
        assert_eq!(headline("one\r\ntwo"), "one\r");
        assert_eq!(headline(""), "");
        assert_eq!(headline("\nsecond"), "");
    }
}
