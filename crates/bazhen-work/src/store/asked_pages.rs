//! The questions of agents about a page of the notebook, but those that were answered there or taken
//! back, and of others that are closed only the last. The core knows which are open. That one was
//! answered in part is no event of its own: the message that carries the answers is.

use bazhen_daemon::layer::{AttentionId, LayerTx, ViewReads};
use bazhen_protocol::ids::AgentId;
use serde::{Deserialize, Serialize};

use crate::views::id_at;

/// An agent's question about a page.
pub(crate) struct AskedPage {
    pub id: AttentionId,
    pub agent: AgentId,
    /// The page's address in the notebook when it was last read.
    pub address: String,
    /// Those the page has, in its order, and after them the answered ones it had.
    pub decisions: Vec<AskedDecision>,
}

impl AskedPage {
    /// The decisions the page has.
    pub(crate) fn on_page(&self) -> impl Iterator<Item = &AskedDecision> {
        self.decisions.iter().filter(|it| !it.is_gone)
    }
}

/// A decision of a page, as it was when the page was last read.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct AskedDecision {
    pub number: u32,
    pub question: String,
    /// Its [`crate::PageDecision::shown`]; empty for one with a mistake, which can't be answered.
    pub shown: String,
    /// Whom its answer went to; none while it is open.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<AgentId>,
    /// The page has it no more. Its agent may be in the middle of writing the file, so the answer
    /// counts again once it is back.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_gone: bool,
}

/// The page's words are its agent's: only how long they are.
impl std::fmt::Debug for AskedDecision {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AskedDecision")
            .field("number", &self.number)
            .field("question", &self.question.len())
            .field("to", &self.to)
            .field("is_gone", &self.is_gone)
            .finish_non_exhaustive()
    }
}

impl std::fmt::Debug for AskedPage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AskedPage")
            .field("id", &self.id)
            .field("agent", &self.agent)
            .field("decisions", &self.decisions)
            .finish_non_exhaustive()
    }
}

/// Each question, open or not, the oldest first.
pub(crate) fn kept(gated: ViewReads<'_, '_>) -> rusqlite::Result<Vec<AskedPage>> {
    let read = "SELECT attention_id, agent_id, address, decisions FROM asked_pages
                ORDER BY rowid";
    gated.query_map(read, (), |row| {
        Ok(AskedPage {
            id: id_at(row, 0)?,
            agent: id_at(row, 1)?,
            address: row.get(2)?,
            decisions: read_decisions(row, 3)?,
        })
    })
}

fn read_decisions(row: &rusqlite::Row<'_>, at: usize) -> rusqlite::Result<Vec<AskedDecision>> {
    let kept: String = row.get(at)?;
    serde_json::from_str(&kept).map_err(|err| {
        rusqlite::Error::FromSqlConversionFailure(at, rusqlite::types::Type::Text, Box::new(err))
    })
}

/// Keeps `asked`, in place of what was kept of the same question.
pub(crate) fn keep(tx: &LayerTx<'_>, asked: &AskedPage) -> rusqlite::Result<()> {
    let decisions = serde_json::to_string(&asked.decisions)
        .map_err(|err| rusqlite::Error::ToSqlConversionFailure(Box::new(err)))?;
    tx.execute(
        "INSERT INTO asked_pages (attention_id, agent_id, address, decisions) VALUES (?, ?, ?, ?)
         ON CONFLICT (attention_id) DO UPDATE SET address = excluded.address,
           decisions = excluded.decisions",
        (
            asked.id.as_str(),
            asked.agent.as_str(),
            &asked.address,
            &decisions,
        ),
    )?;
    Ok(())
}

/// Forgets the question `id`, if it is about a page: it was answered, or taken back.
pub(crate) fn forget(tx: &LayerTx<'_>, id: &AttentionId) -> rusqlite::Result<()> {
    tx.execute(
        "DELETE FROM asked_pages WHERE attention_id = ?",
        [id.as_str()],
    )?;
    Ok(())
}
