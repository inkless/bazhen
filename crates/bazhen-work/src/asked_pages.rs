//! What becomes of an agent's question about a page of the notebook as the human answers what the page
//! asks. An answer counts for each question open about the page, whoever asked it and whomever the
//! answer went to; once all of a question's decisions have one, it is closed as answered.

use bazhen_core::task::{Refusal, TaskRefused};
use bazhen_daemon::files::below;
use bazhen_daemon::layer::{AttentionId, Folders, LayerTx, ViewReads};
use bazhen_protocol::ids::AgentId;
use bazhen_protocol::text::{literal, quote_note};
use bazhen_store::Gated;

use crate::notebook_file::here;
use crate::page_decisions::{Asks, PageMistake};
use crate::store::asked_pages::{AskedDecision, AskedPage, forget, keep, open};
use crate::store::task_reads::TaskReadError;
use crate::task_mail::named;
use crate::task_verbs::{Granting, name_of};
use crate::telling::{Tell, tell};

/// Each question open about the page whose address is `address` now. It may read the disk, so never
/// call it on the async threads.
pub(crate) fn about(
    gated: &Gated<'_>,
    folders: &Folders,
    address: &str,
) -> Result<Vec<AskedPage>, TaskReadError> {
    let mut about = Vec::new();
    for asked in open(ViewReads::new(gated))? {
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

/// What `asks` asks now, each with whom its answer went to as `before` has it: only one that asks the
/// same, word for word, is the same decision.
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
    });
    let wrong = |it: &PageMistake| {
        Some(AskedDecision {
            number: it.number?,
            question: it.question.clone().unwrap_or_default(),
            shown: String::new(),
            to: None,
        })
    };
    let mut now: Vec<_> = right
        .chain(asks.mistakes.iter().filter_map(wrong))
        .collect();
    now.sort_by_key(|it| it.number);
    now
}

/// A question about a page, once the page was read again and maybe answered.
pub(crate) struct Counted {
    pub asked: AskedPage,
    /// Nothing the page asks now is open.
    pub is_answered: bool,
    /// How many decisions it had that the page has no more.
    gone: usize,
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
        let is_there = |was: &&AskedDecision| decisions.iter().any(|now| now.shown == was.shown);
        let gone = asked.decisions.iter().filter(|was| !is_there(was)).count();
        let is_answered = asks.mistakes.is_empty()
            && !decisions.is_empty()
            && decisions.iter().all(|it| it.to.is_some());
        Self {
            asked: AskedPage {
                address: address.to_owned(),
                decisions,
                ..asked
            },
            is_answered,
            gone,
        }
    }

    /// Keeps it while something is open, or else closes it as answered. Its agent is told of that
    /// unless each answer went to it, or `is_told` though: then no message of the human's says so.
    /// Answers whether it was closed.
    pub(crate) fn record(self, tx: &LayerTx<'_>, is_told: bool) -> Result<bool, Granting> {
        if !self.is_answered {
            keep(tx, &self.asked)?;
            return Ok(false);
        }
        let AskedPage { id, agent, .. } = &self.asked;
        let closed = tx.close_answered(id)?;
        forget(tx, id)?;
        let mut others = self.asked.decisions.iter().filter_map(|it| it.to.as_ref());
        if is_told || others.any(|to| to != agent) {
            let to = Tell {
                agent: agent.clone(),
                body: self.closed_mail(tx)?,
            };
            tell(tx, closed, vec![to], None)?;
        }
        Ok(true)
    }

    /// To the agent that asked, as all its page asks is answered: whom the answers went to, and not
    /// what they are, as the human sent them to whom they chose.
    fn closed_mail(&self, gated: &Gated<'_>) -> rusqlite::Result<String> {
        let AskedPage {
            id,
            agent,
            address,
            decisions,
        } = &self.asked;
        let whom = |to: &AgentId| {
            if to == agent {
                return Ok("you".to_owned());
            }
            Ok::<_, rusqlite::Error>(named(to.as_str(), &name_of(gated, Some(to))?))
        };
        let mut lines = Vec::with_capacity(decisions.len());
        for it in decisions {
            let to = it.to.as_ref().map(whom).transpose()?.unwrap_or_default();
            lines.push(format!("{}. {}: {to}", it.number, literal(&it.question)));
        }
        let gone = match self.gone {
            0 => String::new(),
            1 => " 1 decision it had is no longer on the page.".to_owned(),
            gone => format!(" {gone} decisions it had are no longer on the page."),
        };
        Ok(format!(
            "Your question {id} is closed: the human answered every decision on the page {}.{gone} \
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

/// To the agent that asked `asked`, when the human answers it in words of their own: which decisions
/// have no answer but that; none where each has one.
pub(crate) fn replied_mail(asked: &AskedPage) -> Option<String> {
    let open = asked.decisions.iter().filter(|it| it.to.is_none());
    let open: Vec<_> = open
        .map(|it| format!("{}. {}", it.number, literal(&it.question)))
        .collect();
    (!open.is_empty()).then(|| {
        format!(
            "The human answered your question {} in their own words, which closes it. They didn't \
             answer these decisions on the page {} one by one:\n{}",
            asked.id,
            page(&asked.address),
            quote_note(&open.join("\n"))
        )
    })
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

/// The question `id` as it is kept, if it is open and about a page.
pub(crate) fn question(gated: &Gated<'_>, id: &AttentionId) -> rusqlite::Result<Option<AskedPage>> {
    let mut open = open(ViewReads::new(gated))?.into_iter();
    Ok(open.find(|asked| asked.id == *id))
}
