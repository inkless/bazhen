//! `POST /v1/notebook-answers`: what the human decided on an agent's page, sent to an agent in one
//! message of theirs.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use axum::Extension;
use axum::body::Bytes;
use axum::extract::State;
use axum::response::Response;
use bazhen_core::task::{Refusal, TaskRefused};
use bazhen_daemon::files::below;
use bazhen_daemon::layer::{AttentionId, Caller, Folders, LayerTx, Undelivered, length};
use bazhen_protocol::edge::{EdgeCheck, KEY_RULE, Refused, edge, is_key, message_body};
use bazhen_protocol::ids::{AgentId, MessageId};
use bazhen_protocol::text::{MESSAGE_BODY_MAX_CHARS, literal, quote_note};
use serde::{Deserialize, Serialize};

use crate::asked_pages::{Counted, about};
use crate::notebook_file::here;
use crate::notebook_opened::NOTEBOOK_ADDRESS_MAX_CHARS;
use crate::page_decisions::{Asking, Asks, DECISIONS_MAX, PageDecision};
use crate::task_verbs::{Granting, answer, once_in};

/// `POST /v1/notebook-answers`: the human's answers to decisions of a page, for an agent. All of them
/// are sent, or none.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct AnswerPageRequest {
    #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 200)))]
    pub idempotency_key: String,
    /// The page's [`bazhen_protocol::folders::FolderFile::address`].
    #[cfg_attr(
        feature = "schema",
        schemars(length(min = 1, max = NOTEBOOK_ADDRESS_MAX_CHARS))
    )]
    pub address: String,
    /// Who it goes to.
    #[cfg_attr(
        feature = "schema",
        schemars(schema_with = "crate::views::id_schema::<bazhen_protocol::ids::kind::Agent>")
    )]
    pub agent_id: AgentId,
    #[cfg_attr(feature = "schema", schemars(length(min = 1, max = DECISIONS_MAX)))]
    pub answers: Vec<PageAnswer>,
    /// The [`crate::PageDecision::shown`] of each decision that the human was shown as still open,
    /// which the agent is told.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "schema", schemars(length(max = DECISIONS_MAX)))]
    pub open: Vec<String>,
}

/// The human's answer to one decision: one it offers, words of their own, or both.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct PageAnswer {
    /// The [`crate::PageDecision::shown`] of the decision as the human saw it.
    pub shown: String,
    /// The label of the answer picked.
    #[serde(
        default,
        deserialize_with = "bazhen_protocol::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub pick: Option<String>,
    #[serde(
        default,
        deserialize_with = "bazhen_protocol::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub words: Option<String>,
}

/// What `POST /v1/notebook-answers` answers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct AnswerPageResponse {
    /// The message that carries the answers, whose delivery the mailbox reports.
    #[cfg_attr(
        feature = "schema",
        schemars(schema_with = "crate::views::id_schema::<bazhen_protocol::ids::kind::Message>")
    )]
    pub message_id: MessageId,
}

/// `POST /v1/notebook-answers/close`: the human closes each question about a page that asks nothing
/// any more that is open, though they sent nothing now: what was open was taken from the page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct ClosePageRequest {
    #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 200)))]
    pub idempotency_key: String,
    /// The page's [`bazhen_protocol::folders::FolderFile::address`].
    #[cfg_attr(
        feature = "schema",
        schemars(length(min = 1, max = NOTEBOOK_ADDRESS_MAX_CHARS))
    )]
    pub address: String,
}

/// What `POST /v1/notebook-answers/close` answers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct ClosePageResponse {
    /// How many questions were closed.
    pub closed: u32,
}

/// What the human wrote, by how much of it there is.
impl std::fmt::Debug for AnswerPageRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AnswerPageRequest")
            .field("agent_id", &self.agent_id)
            .field("answers", &self.answers)
            .field("open", &self.open.len())
            .finish_non_exhaustive()
    }
}

impl std::fmt::Debug for PageAnswer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PageAnswer")
            .field("pick", &self.pick.as_ref().map(String::len))
            .field("words", &self.words.as_ref().map(String::len))
            .finish_non_exhaustive()
    }
}

const ADDRESS_RULE: &str = "address must be a file's in the notebook, of up to 12288 characters";
const ANSWERS_RULE: &str = "answers are 1 to 30, each with a pick, words or both";
const OPEN_RULE: &str = "open is at most 30 decisions, none of them answered here";
const ONCE_RULE: &str = "a decision is answered once";

impl EdgeCheck for AnswerPageRequest {
    fn checked(self) -> Result<Self, Refused> {
        let holds = |held: bool, rule: &str| held.then_some(()).ok_or(Refused(rule.to_owned()));
        holds(is_key(&self.idempotency_key), KEY_RULE)?;
        let length = self.address.chars().count();
        holds(
            (1..=NOTEBOOK_ADDRESS_MAX_CHARS).contains(&length),
            ADDRESS_RULE,
        )?;
        let says = |answer: &PageAnswer| match &answer.words {
            Some(words) => !words.trim().is_empty(),
            None => answer.pick.is_some(),
        };
        let few = (1..=DECISIONS_MAX).contains(&self.answers.len());
        holds(few && self.answers.iter().all(says), ANSWERS_RULE)?;
        for words in self.answers.iter().filter_map(|it| it.words.as_deref()) {
            message_body(words)?;
        }
        let mut answered = HashSet::new();
        let once = self.answers.iter().all(|it| answered.insert(&it.shown));
        holds(once, ONCE_RULE)?;
        let open = !self.open.iter().any(|it| answered.contains(it));
        holds(open && self.open.len() <= DECISIONS_MAX, OPEN_RULE)?;
        Ok(self)
    }
}

impl EdgeCheck for ClosePageRequest {
    fn checked(self) -> Result<Self, Refused> {
        let holds = |held: bool, rule: &str| held.then_some(()).ok_or(Refused(rule.to_owned()));
        holds(is_key(&self.idempotency_key), KEY_RULE)?;
        let length = self.address.chars().count();
        holds(
            (1..=NOTEBOOK_ADDRESS_MAX_CHARS).contains(&length),
            ADDRESS_RULE,
        )?;
        Ok(self)
    }
}

/// What the answers' key is kept for: all that is asked but the key.
#[derive(Serialize)]
struct Kept<'a> {
    address: &'a str,
    agent: &'a str,
    answers: &'a [PageAnswer],
    open: &'a [String],
}

/// `POST /v1/notebook-answers`: only from the human, as the message is theirs.
pub(crate) async fn send(
    State(asking): State<Asking>,
    Extension(caller): Extension<Caller>,
    body: Bytes,
) -> Response {
    answer(sent(asking, &caller, &body).await)
}

async fn sent(
    asking: Asking,
    caller: &Caller,
    body: &[u8],
) -> Result<AnswerPageResponse, Granting> {
    if caller.agent().is_some() {
        return Err(refused(
            Refusal::Forbidden,
            "only the human answers a page: an agent writes to another with bazhen agents send",
        ));
    }
    let req = edge::<AnswerPageRequest>(body).map_err(|refused| Undelivered::invalid(refused.0))?;
    let page = asks(&asking, &req.address).await?;
    let folders = asking.core.folders();
    asking
        .core
        .acting_for(caller)
        .write(move |tx| {
            let kept = serde_json::to_string(&Kept {
                address: &req.address,
                agent: req.agent_id.as_str(),
                answers: &req.answers,
                open: &req.open,
            })?;
            once_in(tx, &req.idempotency_key, &kept, || {
                record(tx, &folders, &req, page.as_ref())
            })
        })
        .await?
}

/// `POST /v1/notebook-answers/close`: only from the human, as the questions are theirs to answer.
pub(crate) async fn close(
    State(asking): State<Asking>,
    Extension(caller): Extension<Caller>,
    body: Bytes,
) -> Response {
    answer(closed(asking, &caller, &body).await)
}

async fn closed(
    asking: Asking,
    caller: &Caller,
    body: &[u8],
) -> Result<ClosePageResponse, Granting> {
    if caller.agent().is_some() {
        return Err(refused(
            Refusal::Forbidden,
            "only the human closes a question about a page: take your own back with bazhen inbox \
             withdraw",
        ));
    }
    let req = edge::<ClosePageRequest>(body).map_err(|refused| Undelivered::invalid(refused.0))?;
    let page = asks(&asking, &req.address).await?;
    let folders = asking.core.folders();
    asking
        .core
        .acting_for(caller)
        .write(move |tx| {
            let kept = serde_json::to_string(&serde_json::json!({ "close": &req.address }))?;
            once_in(tx, &req.idempotency_key, &kept, || {
                let mut closed = 0;
                if let Some(page) = &page {
                    for asked in about(tx, &folders, &page.address)? {
                        let counted = Counted::of(asked, (&page.address, &page.asks), &[], None);
                        closed += u32::from(counted.record(tx, true)?);
                    }
                }
                Ok(ClosePageResponse { closed })
            })
        })
        .await?
}

/// A page as it is now.
struct Page {
    /// Where it is below the notebook.
    path: PathBuf,
    address: String,
    asks: Arc<Asks>,
}

/// The page at `address`, or where its task's folder is now; none where it is gone.
async fn asks(asking: &Asking, address: &str) -> Result<Option<Page>, Granting> {
    let Some(asked) = below(address) else {
        return Ok(None);
    };
    let Asking { core, pages } = asking.clone();
    let (folders, on) = (core.folders(), core.folders());
    let found = core.read(move |gated| Ok(here(gated, &on, &asked)));
    let Some((path, address)) = found.await??? else {
        return Ok(None);
    };
    let read = move || match pages.asks(&folders, &path) {
        Ok(asks) => Ok(Some(Page {
            path,
            address,
            asks,
        })),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(Granting::Internal(err.to_string())),
    };
    core.blocking(read).await?
}

/// Sends `req`'s answers to what `page` asks, if it asks what the human was shown, and counts them for
/// each question open about it. The one its receiver asked is what the message answers.
fn record(
    tx: &LayerTx<'_>,
    folders: &Folders,
    req: &AnswerPageRequest,
    page: Option<&Page>,
) -> Result<AnswerPageResponse, Granting> {
    let Some(Page {
        path,
        address,
        asks,
    }) = page
    else {
        return Err(refused(
            Refusal::Conflict,
            "the page isn't there any more, so nothing was sent",
        ));
    };
    let answered: Vec<_> = req.answers.iter().map(|it| it.shown.as_str()).collect();
    let counted: Vec<_> = (about(tx, folders, address)?.into_iter())
        .map(|asked| Counted::of(asked, (address, asks), &answered, Some(&req.agent_id)))
        .collect();
    let own = (counted.iter()).find(|it| it.asked.agent == req.agent_id);
    let its = own.map(|own| (&own.asked.id, own.is_answered));
    let Said { text, words } = worded(path, asks, req, its).map_err(|unsent| match unsent {
        Unsent::Changed => refused(Refusal::Conflict, CHANGED),
        Unsent::NoSuchPick => Undelivered::invalid(NO_PICK.to_owned()).into(),
        Unsent::TooLong => Undelivered::invalid(TOO_LONG.to_owned()).into(),
    })?;
    let (to, key) = (&req.agent_id, &req.idempotency_key);
    let sent = match its {
        Some((id, _)) => tx.send_answering(id, key, &words, &text)?,
        None => tx.send(to, key, &words, &text)?,
    };
    for one in counted {
        one.record(tx, false)?;
    }
    Ok(AnswerPageResponse {
        message_id: sent.message_id,
    })
}

const CHANGED: &str =
    "the page asks something else than you were shown, so nothing was sent: look at it again";
const NO_PICK: &str = "an answer picked isn't one the decision offers";
const TOO_LONG: &str = "the answers, with their questions, are over the 20000 characters one message \
                        may have: send some of them first";

/// Why answers aren't sent.
#[derive(Debug, PartialEq, Eq)]
enum Unsent {
    /// A decision the human saw isn't in the page as they saw it.
    Changed,
    NoSuchPick,
    TooLong,
}

/// The human's answers as they are sent.
#[derive(PartialEq, Eq)]
struct Said {
    /// The whole message.
    text: String,
    /// What of it the human picked or wrote.
    words: String,
}

impl std::fmt::Debug for Said {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Said")
            .field("text", &self.text.len())
            .field("words", &self.words.len())
            .finish()
    }
}

/// `req`'s answers to what the page at `path` asks, in the page's order: each under its question, and
/// what is still open apart from them. It says whose words are whose: the page's are in quotes, on one
/// line after a number or beside what was picked, and each line of the human's own but the first is
/// set in, so neither can pass for the other's. `its` is the receiver's own question about the page,
/// and whether that is closed by this.
fn worded(
    path: &Path,
    asks: &Asks,
    req: &AnswerPageRequest,
    its: Option<(&AttentionId, bool)>,
) -> Result<Said, Unsent> {
    let find = |shown: &String| {
        let mut decisions = asks.decisions.iter();
        decisions
            .find(|it| it.shown == *shown)
            .ok_or(Unsent::Changed)
    };
    let title = |it: &PageDecision| format!("{}. {}", it.number, literal(&it.question));
    let mut said = Vec::new();
    for answer in &req.answers {
        let decision = find(&answer.shown)?;
        let (mut lines, mut words) = (vec![title(decision)], Vec::new());
        if let Some(pick) = &answer.pick {
            let mut options = decision.options.iter();
            let option = options.find(|it| it.label == *pick);
            let why = &option.ok_or(Unsent::NoSuchPick)?.why;
            let means = why
                .as_ref()
                .map_or_else(String::new, |why| format!(" (the page: {})", literal(why)));
            lines.push(format!("Picked: {}{means}", literal(pick)));
            words.push(pick.as_str());
        }
        if let Some(wrote) = &answer.words {
            lines.push(format!("Wrote: {}", set_in(wrote)));
            words.push(wrote);
        }
        said.push((decision.number, lines.join("\n"), words.join("\n")));
    }
    said.sort_by_key(|(number, ..)| *number);
    let open: Result<Vec<_>, _> = req.open.iter().map(find).collect();
    let mut open = open?;
    open.sort_by_key(|decision| decision.number);
    let (answers, words): (Vec<_>, Vec<_>) = (said.into_iter())
        .map(|(_, lines, words)| (lines, words))
        .unzip();
    let its = its.map_or_else(String::new, |(id, is_closed)| {
        let stands = if is_closed {
            "is closed now"
        } else {
            "stays open for the rest"
        };
        format!(", for your question {id}, which {stands}")
    });
    let mut text = format!(
        "The human answered decisions on the page {}{its}. Each numbered line is the page's question; \
         below it is what the human picked or wrote, each further line of theirs set in:\n{}",
        literal(&path.to_string_lossy()),
        quote_note(&answers.join("\n\n"))
    );
    if !open.is_empty() {
        let open: Vec<String> = open.into_iter().map(title).collect();
        text = format!(
            "{text}\nStill open on the page, with nothing answered there:\n{}",
            quote_note(&open.join("\n"))
        );
    }
    if length(&text) > MESSAGE_BODY_MAX_CHARS {
        return Err(Unsent::TooLong);
    }
    let words = words.join("\n\n");
    Ok(Said { text, words })
}

/// `words` with each line but the first and the empty ones set in.
fn set_in(words: &str) -> String {
    let mut lines = words.split('\n');
    let first = lines.next().unwrap_or_default().to_owned();
    lines.fold(first, |said, line| match line {
        "" => format!("{said}\n"),
        line => format!("{said}\n  {line}"),
    })
}

fn refused(refusal: Refusal, message: &str) -> Granting {
    Granting::Refused(TaskRefused {
        refusal,
        message: message.to_owned(),
    })
}

#[cfg(test)]
mod tests;
