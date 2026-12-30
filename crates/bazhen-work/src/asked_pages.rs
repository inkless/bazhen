//! What becomes of an agent's question about a page of the notebook as the human answers what the page
//! asks. An answer counts for each question open about the page, whoever asked it and whomever the
//! answer went to; once all of a question's decisions have one, it is closed as answered.

use bazhen_core::task::{Refusal, TaskRefused};
use bazhen_daemon::files::below;
use bazhen_daemon::layer::{Folders, LayerTx, ViewReads};
use bazhen_protocol::ids::AgentId;
use bazhen_protocol::text::{literal, quote_note};
use bazhen_store::Gated;

use crate::notebook_file::here;
use crate::page_decisions::{Asks, PageMistake};
use crate::store::asked_pages::{AskedDecision, AskedPage, forget, keep, kept};
use crate::store::task_reads::TaskReadError;
use crate::task_mail::named;
use crate::task_verbs::{Granting, name_of};
use crate::telling::{Tell, tell};

/// How many questions about pages are kept that are closed, but not by answers there: one that was
/// dismissed may be opened again, and then shows what it asks. Of an older one the card has its words
/// alone.
const CLOSED_KEPT: usize = 20;

/// Whether `asked` is open in the inbox. One whose agent is closed stays so until the human is done
/// with it.
fn is_open(gated: &Gated<'_>, asked: &AskedPage) -> rusqlite::Result<bool> {
    let open = gated.reads().open_attention(asked.agent.as_str())?;
    Ok(open.iter().any(|item| item.id == asked.id))
}

/// Keeps `asked`, a new question, and of those that are closed only the last.
pub(crate) fn keep_new(tx: &LayerTx<'_>, asked: &AskedPage) -> rusqlite::Result<()> {
    keep(tx, asked)?;
    let mut closed = 0;
    for old in kept(ViewReads::new(tx))?.iter().rev() {
        if is_open(tx, old)? {
            continue;
        }
        closed += 1;
        if closed > CLOSED_KEPT {
            forget(tx, &old.id)?;
        }
    }
    Ok(())
}

/// Each question open about the page whose address is `address` now. It may read the disk, so never
/// call it on the async threads.
pub(crate) fn about(
    gated: &Gated<'_>,
    folders: &Folders,
    address: &str,
) -> Result<Vec<AskedPage>, TaskReadError> {
    let mut about = Vec::new();
    for asked in kept(ViewReads::new(gated))? {
        if !is_open(gated, &asked)? {
            continue;
        }
        let is_it = asked.address == address
            || match below(&asked.address) {
                Some(path) => here(gated, folders, &path)?.is_some_and(|(_, now)| now == address),
                None => false,
            };
        if is_it {
            about.push(asked);
        }
    }
    Ok(about)
}

/// What `asks` asks now, each with whom its answer went to as `before` has it, and after them what was
/// answered and isn't there: only one that asks the same, word for word, is the same decision.
fn carried(asks: &Asks, before: &[AskedDecision]) -> Vec<AskedDecision> {
    let to = |shown: &str| {
        let was = before.iter().find(|was| was.shown == shown);
        was.and_then(|was| was.to.clone())
    };
    let right = asks.decisions.iter().map(|it| AskedDecision {
        number: it.number,
        question: it.question.clone(),
        shown: it.shown.clone(),
        to: to(&it.shown),
        is_gone: false,
    });
    let wrong = |it: &PageMistake| {
        Some(AskedDecision {
            number: it.number?,
            question: it.question.clone().unwrap_or_default(),
            shown: String::new(),
            to: None,
            is_gone: false,
        })
    };
    let mut now: Vec<_> = right
        .chain(asks.mistakes.iter().filter_map(wrong))
        .collect();
    now.sort_by_key(|it| it.number);
    let is_gone = |was: &&AskedDecision| {
        was.to.is_some() && !asks.decisions.iter().any(|it| it.shown == was.shown)
    };
    let gone = before.iter().filter(is_gone).cloned();
    now.extend(gone.map(|was| AskedDecision {
        is_gone: true,
        ..was
    }));
    now
}

/// A question about a page, once the page was read again and maybe answered.
pub(crate) struct Counted {
    pub asked: AskedPage,
    /// Nothing the page asks now is open.
    pub is_answered: bool,
}

impl Counted {
    /// `asked` as the page at `address` stands by `asks`, with an answer to each of `answered`, by
    /// what it was shown as, gone to `to`.
    pub(crate) fn of(
        asked: AskedPage,
        (address, asks): (&str, &Asks),
        answered: &[&str],
        to: Option<&AgentId>,
    ) -> Self {
        let mut decisions = carried(asks, &asked.decisions);
        for one in &mut decisions {
            if answered.contains(&one.shown.as_str()) {
                one.to = to.cloned();
            }
        }
        let is_answered = asks.mistakes.is_empty() && decisions.iter().all(|it| it.to.is_some());
        Self {
            asked: AskedPage {
                address: address.to_owned(),
                decisions,
                ..asked
            },
            is_answered,
        }
    }

    /// Whether the decision that was shown as `shown` has an answer.
    pub(crate) fn has_answer(&self, shown: &str) -> bool {
        let mut decisions = self.asked.decisions.iter();
        decisions.any(|it| it.shown == shown && it.to.is_some())
    }

    /// Keeps it while something is open, or else closes it as answered. Its agent is told of that
    /// unless each answer went to it: then the human's message says so.
    pub(crate) fn record(self, tx: &LayerTx<'_>) -> Result<(), Granting> {
        if !self.is_answered {
            return Ok(keep(tx, &self.asked)?);
        }
        let AskedPage { id, agent, .. } = &self.asked;
        let closed = tx.close_answered(id)?;
        forget(tx, id)?;
        let mut others = self.asked.on_page().filter_map(|it| it.to.as_ref());
        if others.any(|to| to != agent) {
            let to = Tell {
                agent: agent.clone(),
                body: self.closed_mail(tx)?,
            };
            tell(tx, closed, vec![to], None)?;
        }
        Ok(())
    }

    /// To the agent that asked, as all its page asks is answered: whom the answers went to, and not
    /// what they are, as the human sent them to whom they chose.
    fn closed_mail(&self, gated: &Gated<'_>) -> rusqlite::Result<String> {
        let AskedPage {
            id, agent, address, ..
        } = &self.asked;
        let whom = |to: &AgentId| {
            if to == agent {
                return Ok("you".to_owned());
            }
            Ok::<_, rusqlite::Error>(named(to.as_str(), &name_of(gated, Some(to))?))
        };
        let mut lines = Vec::new();
        for it in self.asked.on_page() {
            let to = it.to.as_ref().map(whom).transpose()?.unwrap_or_default();
            lines.push(format!("{}. {}: {to}", it.number, literal(&it.question)));
        }
        Ok(format!(
            "Your question {id} is closed: the human answered every decision on the page {}. \
             The answers went to:\n{}\nAsk an agent named there for the answer it got.",
            page(address),
            quote_note(&lines.join("\n"))
        ))
    }
}

/// The page at `address` as mail names it: by its path in the notebook.
fn page(address: &str) -> String {
    let path = below(address);
    let path = path.as_deref().map(std::path::Path::to_string_lossy);
    literal(path.as_deref().unwrap_or(address))
}

/// What an agent's question about the page at `address`, which asks `asks`, is kept as: each decision
/// open.
///
/// # Errors
///
/// Every mistake in the page, each named with its decision, or that it asks nothing.
pub(crate) fn asked_of(asks: &Asks) -> Result<Vec<AskedDecision>, String> {
    if asks.mistakes.is_empty() {
        if asks.decisions.is_empty() {
            return Err(
                "the page asks nothing: mark each question with data-decision and each answer \
                 below it with data-option, as bazhen inbox escalate --help says"
                    .to_owned(),
            );
        }
        return Ok(carried(asks, &[]));
    }
    let says = |it: &PageMistake| match (it.number, &it.question) {
        (Some(number), Some(question)) => format!("- {number}. {}: {}", literal(question), it.says),
        (Some(number), None) => format!("- {number}.: {}", it.says),
        (None, _) => format!("- {}", it.says),
    };
    let mistakes: Vec<_> = asks.mistakes.iter().map(says).collect();
    Err(format!(
        "nothing was asked, as the page has mistakes:\n{}",
        mistakes.join("\n")
    ))
}

/// Refuses a second question of `agent`'s about the page at `address` while one is open.
pub(crate) fn only_once(
    gated: &Gated<'_>,
    folders: &Folders,
    (agent, address): (&AgentId, &str),
) -> Result<(), Granting> {
    let open = about(gated, folders, address)?;
    match open.iter().find(|asked| asked.agent == *agent) {
        None => Ok(()),
        Some(AskedPage { id, .. }) => Err(TaskRefused {
            refusal: Refusal::Conflict,
            message: format!(
                "you asked about this page already, as {id}, which is open: the human sees the page \
                 as it is now. To ask anew, take that back first: bazhen inbox withdraw {id}"
            ),
        }
        .into()),
    }
}
