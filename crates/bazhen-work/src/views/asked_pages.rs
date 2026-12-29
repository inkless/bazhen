//! `work.asked_pages`: the open questions that are about a page of the notebook, for their cards in
//! the inbox.

use bazhen_daemon::layer::{JsonObject, LayerView, ViewError, ViewReads, view_args};
use bazhen_protocol::ids::AttentionId;
use serde::{Deserialize, Serialize};

use crate::store::asked_pages::{AskedPage, open};

/// The view of what the pages that agents ask about still ask.
pub const ASKED_PAGES: &str = "work.asked_pages";

/// The most pages the view shows, the ones asked about first.
pub const ASKED_PAGES_SHOWN: usize = 100;

/// The most decisions of one it shows.
pub const ASKED_DECISIONS_SHOWN: usize = 4;

pub(super) const VIEW: LayerView = LayerView {
    name: ASKED_PAGES,
    args: view_args::<AskedPagesArgs>,
    build: asked_pages,
};

/// It takes none.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct AskedPagesArgs {}

/// The `work.asked_pages` view.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct AskedPagesView {
    pub fields: AskedPagesFields,
    pub lists: AskedPagesLists,
}

/// It has none.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct AskedPagesFields {}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct AskedPagesLists {
    #[cfg_attr(feature = "schema", schemars(length(max = ASKED_PAGES_SHOWN)))]
    pub pages: Vec<AskedPageRow>,
}

/// A question about a page, as the page was when it was last read: at the question, or at an answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct AskedPageRow {
    /// The question's item in the inbox.
    #[cfg_attr(
        feature = "schema",
        schemars(schema_with = "crate::views::id_schema::<bazhen_protocol::ids::kind::Attention>")
    )]
    pub id: AttentionId,
    /// The page's [`bazhen_protocol::folders::FolderFile::address`] then.
    pub address: String,
    /// How many decisions the page has.
    pub decision_count: u64,
    /// How many of them were answered.
    pub answered_count: u64,
    /// All of them, where they are at most [`ASKED_DECISIONS_SHOWN`], or else the first that are open.
    #[cfg_attr(feature = "schema", schemars(length(max = ASKED_DECISIONS_SHOWN)))]
    pub decisions: Vec<AskedDecisionRow>,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct AskedDecisionRow {
    /// Its [`crate::PageDecision::number`].
    #[cfg_attr(feature = "schema", schemars(range(min = 1)))]
    pub number: u32,
    pub question: String,
    pub is_answered: bool,
}

/// The page's words are its agent's: only how long they are.
impl std::fmt::Debug for AskedDecisionRow {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AskedDecisionRow")
            .field("number", &self.number)
            .field("question", &self.question.len())
            .field("is_answered", &self.is_answered)
            .finish()
    }
}

fn row(asked: AskedPage) -> AskedPageRow {
    let count = |of: usize| u64::try_from(of).unwrap_or(u64::MAX);
    let all = asked.decisions.len();
    let answered = asked.decisions.iter().filter(|it| it.to.is_some()).count();
    let decisions = asked
        .decisions
        .into_iter()
        .filter(|it| all <= ASKED_DECISIONS_SHOWN || it.to.is_none())
        .take(ASKED_DECISIONS_SHOWN)
        .map(|it| AskedDecisionRow {
            number: it.number,
            question: it.question,
            is_answered: it.to.is_some(),
        })
        .collect();
    AskedPageRow {
        id: asked.id,
        address: asked.address,
        decision_count: count(all),
        answered_count: count(answered),
        decisions,
    }
}

fn asked_pages(
    gated: ViewReads<'_, '_>,
    _: &JsonObject,
) -> Result<Option<serde_json::Value>, ViewError> {
    let mut pages = open(gated)?;
    pages.truncate(ASKED_PAGES_SHOWN);
    let view = AskedPagesView {
        fields: AskedPagesFields {},
        lists: AskedPagesLists {
            pages: pages.into_iter().map(row).collect(),
        },
    };
    Ok(Some(serde_json::to_value(view)?))
}
