//! `agent_names`: what each agent asked for is called and the state it is in, ended or not, for an
//! app to name one that another view's rows hold by its id alone.

use std::fmt;

use serde::{Deserialize, Deserializer, Serialize};

use crate::agents::AgentState;
use crate::ids::AgentId;

/// The view of agents' names.
pub const AGENT_NAMES: &str = "agent_names";

/// The most agents the `agent_names` view takes: more than any one screen names.
pub const AGENT_NAMES_MAX: usize = 64;

/// The `agent_names` view's args.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "AgentNamesArgs")]
pub struct AgentNamesArgs {
    /// The agents to name, [`AGENT_NAMES_MAX`] at most; read so or refused.
    #[serde(deserialize_with = "bounded")]
    #[cfg_attr(feature = "schema", schemars(length(max = AGENT_NAMES_MAX)))]
    pub ids: Vec<AgentId>,
}

/// The agents an app asks for: up to [`AGENT_NAMES_MAX`].
fn bounded<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<AgentId>, D::Error> {
    let ids = Vec::<AgentId>::deserialize(d)?;
    if ids.len() > AGENT_NAMES_MAX {
        return Err(serde::de::Error::custom(format!(
            "takes up to {AGENT_NAMES_MAX} agents"
        )));
    }
    Ok(ids)
}

/// The `agent_names` view.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "AgentNamesView")]
pub struct AgentNamesView {
    pub fields: AgentNamesFields,
    pub lists: AgentNamesLists,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "AgentNamesFields")]
pub struct AgentNamesFields {}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "AgentNamesLists")]
pub struct AgentNamesLists {
    /// The agents asked for, each once, by id. One the store never had is left out.
    pub agents: Vec<AgentNameRow>,
}

/// What an agent is called, and whether it has ended.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "AgentNameRow")]
pub struct AgentNameRow {
    pub id: AgentId,
    /// What the agent is called, as [`super::agent_label`] says of its name and its project, that
    /// cut as [`super::ROW_TEXT_MAX_BYTES`] says.
    pub label: String,
    pub state: AgentState,
}

/// A name is what a person or an agent wrote: this shows the id and the state.
impl fmt::Debug for AgentNameRow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AgentNameRow")
            .field("id", &self.id)
            .field("state", &self.state)
            .finish_non_exhaustive()
    }
}

crate::object::objects!(
    AgentNamesArgs,
    AgentNamesView,
    AgentNamesFields,
    AgentNamesLists,
    AgentNameRow,
);

#[cfg(test)]
mod tests;
