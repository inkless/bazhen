//! `agents`: the live agents, grouped by environment and project, and the latest ended ones, as
//! many of each as the app asks.

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};

use super::stepped;
use crate::agents::{ActivityValue, AgentState, HarnessId, StartPhase};
use crate::ids::{AgentId, EnvironmentId};
use crate::names::LabelWord;

/// The view of the agents.
pub const AGENT_LIST: &str = "agents";

/// How long a project or a note's line may be in a list, in bytes as JSON writes it: the text is
/// cut there, at a character's edge, with any control character made a space.
pub const ROW_TEXT_MAX_BYTES: usize = 192;

/// How long a model's name may be in a list, in bytes as JSON writes it, cut as
/// [`ROW_TEXT_MAX_BYTES`] says.
pub const ROW_MODEL_MAX_BYTES: usize = 40;

/// How many live agents the `agents` view shows when its args don't say.
pub const LIVE_SHOWN: u32 = 100;

fn live_shown() -> u32 {
    LIVE_SHOWN
}

/// The `agents` view's args.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "AgentListArgs")]
pub struct AgentListArgs {
    /// How many ended agents to show: 0 to 200, in steps of [`super::LIST_STEP`]; read so or
    /// refused.
    #[serde(default, deserialize_with = "stepped::<_, 200>")]
    #[cfg_attr(
        feature = "schema",
        schemars(range(max = 200), extend("x-bazhen-check" = "listStep"))
    )]
    pub ended: u32,
    /// How many live agents to show: 0 to 200, in steps of [`super::LIST_STEP`], [`LIVE_SHOWN`]
    /// when not given; read so or refused.
    #[serde(default = "live_shown", deserialize_with = "stepped::<_, 200>")]
    #[cfg_attr(
        feature = "schema",
        schemars(range(max = 200), extend("x-bazhen-check" = "listStep"))
    )]
    pub live: u32,
}

impl Default for AgentListArgs {
    fn default() -> Self {
        Self {
            ended: 0,
            live: LIVE_SHOWN,
        }
    }
}

/// The `agents` view: what an app's list of agents shows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "AgentListView")]
pub struct AgentListView {
    pub fields: AgentListFields,
    pub lists: AgentListLists,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "AgentListFields", rename_all = "camelCase")]
pub struct AgentListFields {
    /// How many agents have ended, all of them, of which `ended` shows the newest.
    pub ended_count: u64,
    /// How many agents are live, all of them, of which `agents` shows as many as the view's
    /// `live` args.
    pub live_count: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "AgentListLists")]
pub struct AgentListLists {
    /// The shown live agents' groups: environments as registered; in each, the projects by name.
    pub groups: Vec<AgentListGroup>,
    /// The live agents, as many as the view's `live` args: those that need the human first,
    /// then the one whose lamp moved last first; in the order `groups` lists them.
    pub agents: Vec<AgentListRow>,
    /// The newest ended first, as many as the view's `ended` args.
    pub ended: Vec<AgentListRow>,
}

/// The live agents of one project in one environment.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "AgentListGroup", rename_all = "camelCase")]
pub struct AgentListGroup {
    /// Stable for the environment and project, and says neither: an id may be logged.
    pub id: String,
    pub environment_id: EnvironmentId,
    /// Cut as [`ROW_TEXT_MAX_BYTES`] says.
    pub project: String,
    /// Those that need the human first, then as launched.
    pub agent_ids: Vec<AgentId>,
}

/// A project may be a folder's name: this shows the environment and how many agents.
impl fmt::Debug for AgentListGroup {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AgentListGroup")
            .field("id", &self.id)
            .field("environment_id", &self.environment_id)
            .field("agents", &self.agent_ids.len())
            .finish_non_exhaustive()
    }
}

/// One agent, as a list of agents draws it.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "AgentListRow", rename_all = "camelCase")]
pub struct AgentListRow {
    pub id: AgentId,
    /// What the agent is called, as [`super::agent_label`] says of its name and its `project`.
    pub label: String,
    pub name: String,
    /// Its project, cut as [`ROW_TEXT_MAX_BYTES`] says.
    pub project: String,
    pub harness: HarnessId,
    pub state: AgentState,
    /// What it is doing, as its harness last said; none once its process is replaced or ends.
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<ActivityValue>")
    )]
    pub activity: Option<ActivityValue>,
    /// It has an open item for the human.
    pub needs_you: bool,
    /// Its linked shells that aren't closed.
    pub shells: ShellCount,
    /// When a start asked for and not yet answered is overdue; none with no such start.
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<crate::schema::Timestamp>")
    )]
    pub start_overdue_at: Option<String>,
    /// What such a start is doing, if it has anything to say.
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<StartPhase>")
    )]
    pub start_phase: Option<StartPhase>,
    /// The first line of its latest note.
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<AgentListHeadline>")
    )]
    pub headline: Option<AgentListHeadline>,
    /// When its state, what it is doing, or whether it needs the human last changed: what a
    /// list's lamp is drawn from. A change of what its harness says it is doing that keeps the
    /// same value doesn't move it.
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Timestamp"))]
    pub state_changed_at: String,
    /// How full its context is, as its harness last said.
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<f64>"))]
    pub context_used_percent: Option<f64>,
    /// The model it runs on, as its harness last said, or else as its launch asked for: without
    /// what follows its name in brackets, and cut as [`ROW_MODEL_MAX_BYTES`] says.
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<String>"))]
    pub model: Option<String>,
    /// What the layer that launched it labelled it with, each label's value by its key.
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Labels"))]
    pub labels: BTreeMap<LabelWord, LabelWord>,
}

/// A name, a project and a note are what people and agents wrote: this shows the id and
/// what the agent's state is.
impl fmt::Debug for AgentListRow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AgentListRow")
            .field("id", &self.id)
            .field("state", &self.state)
            .field("activity", &self.activity)
            .field("needs_you", &self.needs_you)
            .field("shells", &self.shells)
            .finish_non_exhaustive()
    }
}

/// How many shells an agent has, and how many of them are running a program.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "ShellCount")]
pub struct ShellCount {
    pub total: u32,
    pub busy: u32,
}

/// An agent's latest note, as a list shows it.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "AgentListHeadline")]
pub struct AgentListHeadline {
    /// Its first line, cut as [`ROW_TEXT_MAX_BYTES`] says.
    pub text: String,
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Timestamp"))]
    pub at: String,
}

/// A note is what an agent wrote: this shows how long it is.
impl fmt::Debug for AgentListHeadline {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AgentListHeadline")
            .field("text", &self.text.len())
            .field("at", &self.at)
            .finish()
    }
}

crate::object::objects!(
    AgentListArgs,
    AgentListView,
    AgentListFields,
    AgentListLists,
    AgentListGroup,
    AgentListRow,
    ShellCount,
    AgentListHeadline,
);

#[cfg(test)]
mod tests;
