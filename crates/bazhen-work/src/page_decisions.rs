//! What an agent's page in the notebook asks the human to decide: the marks in it, held to the rules
//! a question in the inbox keeps. The one reader of them, for whoever asks.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime};

use axum::extract::State;
use axum::http::{StatusCode, Uri};
use axum::response::{IntoResponse as _, Response};
use bazhen_client::sha256;
use bazhen_daemon::files::below;
use bazhen_daemon::layer::{
    FileReader, Folders, RouteCore, Stamp, Words, fail, internal, length, printable, whole,
};
use bazhen_page_marks::{Marked, Marks, Most, Unread, marks};
use bazhen_protocol::daemon::ErrorCode;
use bazhen_protocol::ids::{AgentId, AttentionId};
use bazhen_protocol::mail::AnswerOption;
use serde::{Deserialize, Serialize};

use crate::asked_pages::about;
use crate::notebook_file::{here, missing};
use crate::store::asked_pages::AskedPage;
use crate::task_verbs::escalate::{TITLE_MAX, options_of};

/// How many decisions a page may ask for, and how many answers each may offer.
pub(crate) const DECISIONS_MAX: usize = 30;
const OPTIONS: std::ops::RangeInclusive<usize> = 2..=6;

/// How many of a page's marks are read with their words: the rest only have to be counted.
const MOST: Most = Most {
    decisions: DECISIONS_MAX,
    options: *OPTIONS.end(),
};

/// The largest page read for its marks.
const PAGE_MAX_BYTES: u64 = 10 << 20;

/// How long one page may take to be read.
const READ_WITHIN: Duration = Duration::from_secs(2);

/// How long a page that took longer isn't read again, however often it is asked for or written to.
pub(crate) const SLOW_FOR: Duration = Duration::from_secs(60);

/// How many pages are kept as they were read, for the ones that are open.
const KEPT: usize = 8;

/// `GET /v1/notebook-decisions/<path>`: what the page asks the human to decide; nothing at all for a
/// page without marks.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct PageDecisions {
    /// The page's [`bazhen_protocol::folders::FolderFile::address`] now.
    pub address: String,
    /// Those that can be answered, in the page's order.
    pub decisions: Vec<PageDecision>,
    /// What is wrong with the others, or with the page's marks as a whole.
    pub mistakes: Vec<PageMistake>,
    /// The questions of agents about the page that are open in the inbox, the oldest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub asked: Vec<PageQuestion>,
}

/// An agent's open question about a page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct PageQuestion {
    /// Its item in the inbox.
    #[cfg_attr(
        feature = "schema",
        schemars(schema_with = "crate::views::id_schema::<bazhen_protocol::ids::kind::Attention>")
    )]
    pub attention_id: AttentionId,
    /// Who asked it.
    #[cfg_attr(
        feature = "schema",
        schemars(schema_with = "crate::views::id_schema::<bazhen_protocol::ids::kind::Agent>")
    )]
    pub agent_id: AgentId,
    /// The [`PageDecision::shown`] of each decision answered since it was asked.
    pub answered: Vec<String>,
}

impl PageQuestion {
    fn of(asked: AskedPage) -> Self {
        let answered = asked.decisions.into_iter().filter(|it| it.to.is_some());
        Self {
            attention_id: asked.id,
            agent_id: asked.agent,
            answered: answered.map(|it| it.shown).collect(),
        }
    }
}

/// One decision of a page.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct PageDecision {
    /// Which of the page's elements with `data-decision` it is, the first being 1.
    #[cfg_attr(feature = "schema", schemars(range(min = 1)))]
    pub number: u32,
    pub question: String,
    pub options: Vec<PageOption>,
    /// Stands for the question and its answers as they are here: an answer names it, and is refused
    /// once the page says something else.
    #[cfg_attr(feature = "schema", schemars(regex(pattern = SHOWN_PATTERN)))]
    pub shown: String,
}

/// An answer a decision offers.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct PageOption {
    pub label: String,
    /// What it means, where the page says it.
    #[cfg_attr(feature = "schema", schemars(schema_with = "text_schema"))]
    pub why: Option<String>,
    pub recommended: bool,
}

/// Something wrong with a page's marks, in words for the agent that wrote it.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct PageMistake {
    /// The [`PageDecision::number`] of the decision it is about; null for the page as a whole.
    #[cfg_attr(feature = "schema", schemars(schema_with = "number_schema"))]
    pub number: Option<u32>,
    /// What that decision asks, cut short; null with no decision, or one without words.
    #[cfg_attr(feature = "schema", schemars(schema_with = "text_schema"))]
    pub question: Option<String>,
    pub says: String,
}

/// How [`PageDecision::shown`] is written.
#[cfg(feature = "schema")]
pub(crate) const SHOWN_PATTERN: &str = "^[0-9a-f]{64}$";

#[cfg(feature = "schema")]
pub(crate) fn text_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({ "type": ["string", "null"] })
}

#[cfg(feature = "schema")]
fn number_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({ "type": ["integer", "null"], "minimum": 1 })
}

/// An agent's words, by how long they are.
impl std::fmt::Debug for PageDecision {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PageDecision")
            .field("number", &self.number)
            .field("question", &self.question.len())
            .field("options", &self.options)
            .field("shown", &self.shown)
            .finish()
    }
}

impl std::fmt::Debug for PageOption {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PageOption")
            .field("label", &self.label.len())
            .field("why", &self.why.as_ref().map(String::len))
            .field("recommended", &self.recommended)
            .finish()
    }
}

impl std::fmt::Debug for PageMistake {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PageMistake")
            .field("number", &self.number)
            .field("question", &self.question.as_ref().map(String::len))
            .field("says", &self.says.len())
            .finish()
    }
}

/// What a page's marks ask, and what is wrong with them.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Asks {
    pub decisions: Vec<PageDecision>,
    pub mistakes: Vec<PageMistake>,
}

impl Asks {
    fn wrong(says: String) -> Self {
        Self {
            decisions: Vec::new(),
            mistakes: vec![of_the_page(says)],
        }
    }

    /// What `marks` ask.
    fn of(marks: &Marks) -> Self {
        let mut asks = Self::default();
        let (strays, many) = (marks.strays, marks.many);
        if strays > 0 {
            let stand = if strays == 1 { "stands" } else { "stand" };
            asks.mistakes.push(of_the_page(format!(
                "{strays} data-option {stand} before the first data-decision: put each after the \
                 question it answers"
            )));
        }
        if many > DECISIONS_MAX {
            asks.mistakes.push(of_the_page(format!(
                "the page has {many} decisions, over the {DECISIONS_MAX} it may have"
            )));
        }
        let mut asked = HashSet::new();
        for (number, marked) in (1..).zip(&marks.decisions) {
            let question = printable(&marked.question);
            let again = !asked.insert(question.clone());
            match decision(number, &question, marked, again) {
                Ok(decision) => asks.decisions.push(decision),
                Err(says) => asks.mistakes.push(PageMistake {
                    number: Some(number),
                    question: Some(whole(&question, TITLE_MAX).to_owned())
                        .filter(|question| !question.is_empty()),
                    says,
                }),
            }
        }
        asks
    }
}

fn of_the_page(says: String) -> PageMistake {
    PageMistake {
        number: None,
        question: None,
        says,
    }
}

/// The decision `marked`, whose question is `question` once printable, asked `again` by its words.
fn decision(
    number: u32,
    question: &str,
    marked: &Marked,
    again: bool,
) -> Result<PageDecision, String> {
    if question.is_empty() {
        return Err("the decision has no words: write the question in data-decision".to_owned());
    }
    let long = length(question);
    if long > TITLE_MAX {
        return Err(format!(
            "the question is {long} characters, over the {TITLE_MAX} it may be: ask it short, and \
             say the rest in the page"
        ));
    }
    if again {
        return Err(
            "the page asks this question twice: an answer couldn't say which it is for".to_owned(),
        );
    }
    let offers = marked.offers;
    if !OPTIONS.contains(&offers) {
        return Err(format!(
            "a decision has from {} to {} data-option after it, not {offers}",
            OPTIONS.start(),
            OPTIONS.end(),
        ));
    }
    let option = |AnswerOption {
                      label,
                      why,
                      recommended,
                  }| PageOption {
        label,
        why,
        recommended,
    };
    let options: Vec<_> = options_of(&marked.options)?
        .into_iter()
        .map(option)
        .collect();
    let says = serde_json::to_vec(&(question, &options)).map_err(|err| err.to_string())?;
    Ok(PageDecision {
        number,
        question: question.to_owned(),
        options,
        shown: sha256::hex(&sha256::sha256(&says)),
    })
}

/// Whether the file at `path` is a web page, by its name: only one can have marks.
pub(crate) fn is_page(path: &Path) -> bool {
    let kind = path.extension().and_then(|kind| kind.to_str());
    kind.is_some_and(|kind| {
        ["html", "htm"]
            .iter()
            .any(|it| kind.eq_ignore_ascii_case(it))
    })
}

/// For how long what was read of a page holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Lasts {
    UntilItChanges,
    /// It took too long, which the computer may have been too busy for: for [`SLOW_FOR`].
    Shortly,
}

/// What the page at `path` asks, read now.
fn read(reader: &FileReader, path: &Path) -> std::io::Result<(Asks, Lasts)> {
    let mut lasts = Lasts::UntilItChanges;
    let asks = match reader.words(path, PAGE_MAX_BYTES)? {
        Words::Text(html) => match marks(&html, READ_WITHIN, MOST) {
            Ok(marks) => Asks::of(&marks),
            Err(unread) => {
                if unread == Unread::TooSlow {
                    lasts = Lasts::Shortly;
                }
                Asks::wrong(format!("the page's marks can't be read: {unread}"))
            }
        },
        Words::Other => Asks::wrong("the file isn't a web page".to_owned()),
        Words::TooLarge => Asks::wrong(format!(
            "the page is over the {} MB one may be to have marks",
            PAGE_MAX_BYTES >> 20
        )),
    };
    Ok((asks, lasts))
}

/// The pages read last, each as it was, so that one that is looked at again and again is read again
/// only once it changed.
#[derive(Debug, Default)]
pub(crate) struct Pages(Mutex<Vec<Read>>);

#[derive(Debug)]
struct Read {
    path: PathBuf,
    stamp: Stamp,
    asks: Arc<Asks>,
    /// When it is read again, though it stayed the same or changed; none for once it changed.
    again: Option<SystemTime>,
}

impl Pages {
    /// What the page at `path`, a path below the notebook, asks now. One page is read at a time, so
    /// pages built to be slow take no more than one core. It reads the disk, so never call it on the
    /// async threads.
    ///
    /// # Errors
    ///
    /// The disk's own error, as for a page that is gone.
    pub(crate) fn asks(&self, folders: &Folders, path: &Path) -> std::io::Result<Arc<Asks>> {
        if !is_page(path) {
            return Ok(Arc::new(Asks::default()));
        }
        let gone = || std::io::Error::from(std::io::ErrorKind::NotFound);
        let reader = folders.reader()?.ok_or_else(gone)?;
        // Before the page is read: a change while it is leaves it with a stamp of before.
        let stamp = reader.stamp(path)?;
        self.kept(path, stamp, SystemTime::now(), || read(&reader, path))
    }

    /// What the page at `path`, whose stamp is `stamp`, was read to ask, or what `read` says it does.
    pub(crate) fn kept(
        &self,
        path: &Path,
        stamp: Stamp,
        now: SystemTime,
        read: impl FnOnce() -> std::io::Result<(Asks, Lasts)>,
    ) -> std::io::Result<Arc<Asks>> {
        let mut pages = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let at = pages.iter().position(|page| page.path == path);
        let page = at.map(|at| pages.remove(at));
        let page = match page {
            Some(page) if (page.again).map_or(page.stamp == stamp, |again| now < again) => page,
            _ => {
                let (asks, lasts) = read()?;
                Read {
                    path: path.to_owned(),
                    stamp,
                    asks: Arc::new(asks),
                    again: (lasts == Lasts::Shortly).then(|| now + SLOW_FOR),
                }
            }
        };
        let asks = Arc::clone(&page.asks);
        if stamp.settled(now) || page.again.is_some() {
            pages.insert(0, page);
            pages.truncate(KEPT);
        }
        Ok(asks)
    }
}

/// What the routes about a page's decisions are given.
#[derive(Debug, Clone)]
pub(crate) struct Asking {
    pub core: RouteCore,
    pub pages: Arc<Pages>,
}

/// `GET /v1/notebook-decisions/<path>`: what the page asks, to the human.
pub(crate) async fn show(State(asking): State<Asking>, uri: Uri) -> Response {
    let asked = uri.path().strip_prefix("/notebook-decisions/");
    let Some(asked) = asked.and_then(below) else {
        return missing();
    };
    if !is_page(&asked) {
        return fail(
            StatusCode::BAD_REQUEST,
            ErrorCode::InvalidRequest,
            "only a web page, an .html file, has decisions",
        );
    }
    let Asking { core, pages } = asking;
    let (folders, on) = (core.folders(), core.folders());
    let found = match core.read(move |gated| Ok(here(gated, &on, &asked))).await {
        Ok(Ok(Ok(found))) => found,
        Ok(Ok(Err(err))) => return internal(&err),
        Ok(Err(err)) => return internal(&err),
        Err(err) => return internal(&err),
    };
    let Some((path, address)) = found else {
        return missing();
    };
    let (on, at) = (core.folders(), address.clone());
    let asked = match core.read(move |gated| Ok(about(gated, &on, &at))).await {
        Ok(Ok(Ok(asked))) => asked.into_iter().map(PageQuestion::of).collect(),
        Ok(Ok(Err(err))) => return internal(&err),
        Ok(Err(err)) => return internal(&err),
        Err(err) => return internal(&err),
    };
    match core.blocking(move || pages.asks(&folders, &path)).await {
        Ok(Ok(asks)) => axum::Json(PageDecisions {
            asked,
            address,
            decisions: asks.decisions.clone(),
            mistakes: asks.mistakes.clone(),
        })
        .into_response(),
        Ok(Err(err)) if err.kind() == std::io::ErrorKind::NotFound => missing(),
        Ok(Err(err)) => internal(&err),
        Err(err) => internal(&err),
    }
}

#[cfg(test)]
mod tests;
