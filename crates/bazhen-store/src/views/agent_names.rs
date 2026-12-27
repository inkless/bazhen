//! `agent_names`: what each agent asked for is called and the state it is in, ended or not.

use bazhen_protocol::views::{
    AgentNameRow, AgentNamesArgs, AgentNamesFields, AgentNamesLists, AgentNamesView, agent_label,
};

use super::ViewError;
use super::agent_list::row_text;
use crate::agents::{ENDED, word};
use crate::events::Reads;

const NAMED: &str = "SELECT id, coalesce(name, ''), project, state FROM agent_sessions
     WHERE id IN (SELECT value FROM json_each(?)) ORDER BY id";

impl Reads<'_> {
    /// The `agent_names` view.
    ///
    /// # Errors
    ///
    /// A stored row that doesn't read as the protocol's.
    pub fn agent_names(self, args: &AgentNamesArgs) -> Result<AgentNamesView, ViewError> {
        let mut statement = self.0.prepare(NAMED)?;
        let mut rows = statement.query([serde_json::to_string(&args.ids)?])?;
        let mut agents = Vec::new();
        while let Some(row) = rows.next()? {
            let (id, name, project, state): (String, String, String, String) =
                (row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?);
            let ended = ENDED.contains(&state.as_str());
            agents.push(AgentNameRow {
                label: agent_label(&id, &name, &row_text(&project), ended),
                id: word(id)?,
                state: word(state)?,
            });
        }
        Ok(AgentNamesView {
            fields: AgentNamesFields {},
            lists: AgentNamesLists { agents },
        })
    }
}

#[cfg(test)]
mod tests;
