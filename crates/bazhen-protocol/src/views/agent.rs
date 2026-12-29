//! `agent`: one agent as its page shows it, with its shells, its open items and the messages it
//! sent or was sent, the newest first, as many as the app asks.

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};

use super::{NeedRow, stepped};
use crate::agents::{
    Activity, Agent, AgentCommand, AgentState, Background, ExitStatus, ExternalRef, HarnessId,
    Headline, PermissionMode, RemoteWork, StartDetail, Usage,
};
use crate::ids::{AgentId, EnvironmentId, ObservedId, TerminalId};
use crate::names::{Effort, LabelWord, LauncherName, ModelName};
use crate::shells::{NeedsRestart, Shell, TerminalState, TuiTheme};

/// The view of one agent.
pub const AGENT: &str = "agent";

/// How many observed messages the `agent` view shows when its args don't say.
pub const OBSERVED_SHOWN: u32 = 40;

/// How many of an agent's open items its page shows: the most urgent.
pub const ATTENTION_SHOWN: usize = 20;

/// How many of an agent's shells its page shows: the oldest.
pub const SHELLS_SHOWN: usize = 20;

/// How long an agent's project or its note's line may be on its page, in bytes as JSON writes
/// it: the text is cut there, at a grapheme's edge, with any control character made a space.
pub const CARD_TEXT_MAX_BYTES: usize = 1024;

fn observed_shown() -> u32 {
    OBSERVED_SHOWN
}

/// The `agent` view's args.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "AgentArgs")]
pub struct AgentArgs {
    pub id: AgentId,
    /// How many of its observed messages to show: 0 to 100, in steps of [`super::LIST_STEP`],
    /// [`OBSERVED_SHOWN`] when not given; read so or refused.
    #[serde(default = "observed_shown", deserialize_with = "stepped::<_, 100>")]
    #[cfg_attr(
        feature = "schema",
        schemars(range(max = 100), extend("x-bazhen-check" = "listStep"))
    )]
    pub observed: u32,
}

/// The `agent` view: what an app's page of one agent shows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "AgentPage")]
pub struct AgentPage {
    pub fields: AgentPageFields,
    pub lists: AgentPageLists,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "AgentPageFields", rename_all = "camelCase")]
pub struct AgentPageFields {
    /// How many messages it sent or was sent, all of them, of which `observed` shows the newest.
    pub observed_count: u64,
    /// How many items of it are open, all of them, of which `attention` shows the most urgent.
    pub attention_count: u64,
    /// How many shells are linked to it and not closed, of which `shells` shows the oldest.
    pub shell_count: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "AgentPageLists")]
pub struct AgentPageLists {
    /// The agent: one row, which stays once it has ended.
    pub agent: Vec<AgentCard>,
    /// What changes far more often than the rest of it: one row, apart so a change puts little.
    pub live: Vec<AgentLive>,
    /// The shells linked to it, not closed, oldest first, as many as [`SHELLS_SHOWN`].
    pub shells: Vec<ShellRow>,
    /// Its open items, the most urgent first, as `needs_you` lists them, as many as
    /// [`ATTENTION_SHOWN`], each without its detail, which its row in `needs_you` shows.
    pub attention: Vec<NeedRow>,
    /// The messages it sent or was sent, the newest first, as many as the view's `observed` args.
    pub observed: Vec<ObservedRow>,
}

/// An agent as its page shows it: the protocol's [`Agent`], but what [`AgentLive`] carries, its
/// project, its external id and its note's line cut as [`CARD_TEXT_MAX_BYTES`] says.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "AgentCard", rename_all = "camelCase")]
pub struct AgentCard {
    pub id: AgentId,
    pub name: String,
    pub environment_id: EnvironmentId,
    pub harness: HarnessId,
    pub project: String,
    pub cwd: String,
    pub state: AgentState,
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<TerminalId>")
    )]
    pub terminal_id: Option<TerminalId>,
    /// The state of the terminal `terminal_id` names; null when it has none.
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<TerminalState>")
    )]
    pub terminal_state: Option<TerminalState>,
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<u64>"))]
    pub generation: Option<u64>,
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<ExternalRef>")
    )]
    pub external_ref: Option<ExternalRef>,
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<ExitStatus>")
    )]
    pub exit: Option<ExitStatus>,
    pub theme: TuiTheme,
    pub themes: Vec<TuiTheme>,
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<String>"))]
    pub attach_command: Option<String>,
    pub commands: Vec<AgentCommand>,
    pub resumable: bool,
    pub can_open_shell: bool,
    /// The agent that launched it to delegate to it; null when the human did.
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<AgentId>")
    )]
    pub launched_by: Option<AgentId>,
    /// What to call the agent that launched it, as [`super::agent_label`] says, its project first
    /// cut to 200 bytes as JSON writes it. Null when the human launched it, and when the store has
    /// no agent of `launched_by`'s id.
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<String>"))]
    pub launched_by_label: Option<String>,
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<Headline>")
    )]
    pub headline: Option<Headline>,
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<NeedsRestart>")
    )]
    pub needs_restart: Option<NeedsRestart>,
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<ModelName>")
    )]
    pub model: Option<ModelName>,
    #[serde(default)]
    pub effort: Option<Effort>,
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<u32>"))]
    pub compact_window_tokens: Option<u32>,
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<PermissionMode>")
    )]
    pub permission_mode: Option<PermissionMode>,
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<LauncherName>")
    )]
    pub launcher: Option<LauncherName>,
    #[serde(default)]
    pub remote: Option<RemoteWork>,
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Labels"))]
    pub labels: BTreeMap<LabelWord, LabelWord>,
    pub prompt_changed: bool,
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<crate::schema::Timestamp>")
    )]
    pub start_requested_at: Option<String>,
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<StartDetail>")
    )]
    pub starting: Option<StartDetail>,
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<crate::schema::Timestamp>")
    )]
    pub last_started_at: Option<String>,
}

/// What an agent's name, folder and note say is the agent's: this shows its id and state.
impl fmt::Debug for AgentCard {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AgentCard")
            .field("id", &self.id)
            .field("state", &self.state)
            .field("terminal_id", &self.terminal_id)
            .finish_non_exhaustive()
    }
}

/// What of an agent changes as it works: what its harness says it is doing, what it has used,
/// and whether mail reaches it now.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "AgentLive")]
pub struct AgentLive {
    pub id: AgentId,
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<Activity>")
    )]
    pub activity: Option<Activity>,
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<Usage>"))]
    pub usage: Option<Usage>,
    pub listening: bool,
    /// What it has in the background, as its harness last said; null for nothing, or where that
    /// isn't known.
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<Background>")
    )]
    pub background: Option<Background>,
}

/// An activity's detail may name a file: this shows only its value.
impl fmt::Debug for AgentLive {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AgentLive")
            .field("id", &self.id)
            .field("activity", &self.activity.as_ref().map(|a| a.value))
            .field("listening", &self.listening)
            .field("background", &self.background)
            .finish_non_exhaustive()
    }
}

impl AgentCard {
    /// An agent, whose terminal is in `terminal_state` and whose launcher is called
    /// `launched_by_label`, split as its page shows it: the card, and what changes as it works, with
    /// the whole of its `background`.
    #[must_use]
    pub fn split(
        agent: Agent,
        terminal_state: Option<TerminalState>,
        launched_by_label: Option<String>,
        background: Option<Background>,
    ) -> (Self, AgentLive) {
        let Agent {
            id,
            name,
            environment_id,
            harness,
            project,
            cwd,
            state,
            terminal_id,
            generation,
            external_ref,
            exit,
            theme,
            themes,
            activity,
            usage,
            attach_command,
            commands,
            resumable,
            can_open_shell,
            launched_by,
            listening,
            background: _,
            headline,
            needs_restart,
            model,
            effort,
            compact_window_tokens,
            permission_mode,
            launcher,
            remote,
            labels,
            prompt_changed,
            start_requested_at,
            starting,
            last_started_at,
        } = agent;
        let live = AgentLive {
            id: id.clone(),
            activity,
            usage,
            listening,
            background,
        };
        let card = Self {
            id,
            name,
            environment_id,
            harness,
            project,
            cwd,
            state,
            terminal_id,
            terminal_state,
            generation,
            external_ref,
            exit,
            theme,
            themes,
            attach_command,
            commands,
            resumable,
            can_open_shell,
            launched_by,
            launched_by_label,
            headline,
            needs_restart,
            model,
            effort,
            compact_window_tokens,
            permission_mode,
            launcher,
            remote,
            labels,
            prompt_changed,
            start_requested_at,
            starting,
            last_started_at,
        };
        (card, live)
    }
}

/// A shell as a list draws it: the protocol's [`Shell`], with what to call it and whether it
/// runs a program. Its label is cut as the `agents` view's [`super::ROW_TEXT_MAX_BYTES`] says. On an
/// agent's page so are its name, its last command and both its folders, each then one to show, not
/// one to rename from or open a shell in; the `shell` view has them whole.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "ShellRow")]
pub struct ShellRow {
    #[serde(flatten)]
    pub shell: Shell,
    /// What to call the agent it is linked to, as [`super::agent_label`] says, its project first
    /// cut to 200 bytes as JSON writes it. Null when it is standalone, and when the store has no
    /// agent of `linkedAgentId`'s id. The `shell` view and an agent's page serve it; the `shells`
    /// view's rows have no such key.
    #[serde(rename = "linkedAgentLabel")]
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<String>"))]
    pub linked_agent_label: Option<String>,
    /// Its name, else its folder's last part; then ` · ` and the program it runs, while it runs
    /// one.
    pub label: String,
    /// Whether a program runs in its foreground.
    pub busy: bool,
}

/// A label holds a folder's name and a command, and a shell its name and folder: this shows
/// neither.
impl fmt::Debug for ShellRow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ShellRow")
            .field("id", &self.shell.id)
            .field("state", &self.shell.state)
            .field("generation", &self.shell.generation)
            .field("busy", &self.busy)
            .finish_non_exhaustive()
    }
}

impl ShellRow {
    /// A shell, whose linked agent is called `linked_agent_label`, as a list draws it.
    #[must_use]
    pub fn new(shell: Shell, linked_agent_label: Option<String>) -> Self {
        let named = match shell.name.as_deref() {
            Some(name) if !name.is_empty() => name,
            _ => shell
                .cwd
                .trim_end_matches('/')
                .rsplit('/')
                .next()
                .filter(|part| !part.is_empty())
                .unwrap_or(&shell.cwd),
        };
        let (label, busy) = match &shell.foreground {
            Some(foreground) => (format!("{named} · {}", foreground.command), true),
            None => (named.to_owned(), false),
        };
        Self {
            shell,
            linked_agent_label,
            label,
            busy,
        }
    }
}

/// Which way an observed message went, from the agent the view is of.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum ObservedDirection {
    Sent,
    Received,
}

/// A message the agent sent another, or was sent, through its harness's own channel.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "ObservedRow", rename_all = "camelCase")]
pub struct ObservedRow {
    pub id: ObservedId,
    pub direction: ObservedDirection,
    /// The agent at its other end.
    pub other_id: AgentId,
    /// What to call that agent: its label, or its short id once the store no longer has it.
    pub other_label: String,
    pub summary: String,
    pub accepted: bool,
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Timestamp"))]
    pub at: String,
}

/// A summary quotes the message: this shows how long it is.
impl fmt::Debug for ObservedRow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ObservedRow")
            .field("id", &self.id)
            .field("direction", &self.direction)
            .field("other_id", &self.other_id)
            .field("summary", &self.summary.len())
            .field("accepted", &self.accepted)
            .field("at", &self.at)
            .finish_non_exhaustive()
    }
}

crate::object::objects!(
    AgentArgs,
    AgentPage,
    AgentPageFields,
    AgentPageLists,
    AgentCard,
    AgentLive,
    ShellRow,
    ObservedRow,
);

#[cfg(test)]
mod tests;
