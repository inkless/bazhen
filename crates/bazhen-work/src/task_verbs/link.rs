//! `POST /v1/tasks/:id/link`: an address on a task, and what is said about it. Bazhen reads nothing
//! at the address and gives no label a meaning: it only shows what was last said.

use axum::Extension;
use axum::body::Bytes;
use axum::extract::State;
use axum::response::Response;
use bazhen_core::task::{Refusal, TaskRefused, check_link};
use bazhen_daemon::layer::{Caller, LayerTx, PathId, RouteCore, Undelivered};
use bazhen_protocol::edge::{EdgeCheck, KEY_RULE, Refused, edge, is_key};
use bazhen_protocol::ids::{AgentId, TaskId};
use bazhen_protocol::tasks::{Link, LinkLabel, TaskCommandResponse};
use bazhen_protocol::text::{title_safe, trim};
use bazhen_protocol::views::Tone;
use serde::{Deserialize, Serialize};

use super::{Granting, answer, check_caller, given, no_such, once_in, task_of};
use crate::store::task_reads::TaskReads;
use crate::store::task_verbs::{link_task, unlink_task};

/// The most links a task holds.
pub const LINKS_MAX: usize = 10;

/// The most labels a link has.
pub const LINK_LABELS_MAX: usize = 5;

/// The most code points a link's address has, and its name or a label.
pub const LINK_ADDRESS_MAX_CHARS: usize = 1_000;
pub const LINK_WORDS_MAX_CHARS: usize = 40;

/// `POST /v1/tasks/{id}/link`: adds the link at `address` to the task, or says something else about
/// the one there. What isn't given stays as it was.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct LinkTaskRequest {
    #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 200)))]
    pub idempotency_key: String,
    /// An `http` or `https` address.
    #[cfg_attr(
        feature = "schema",
        schemars(length(min = 1, max = LINK_ADDRESS_MAX_CHARS))
    )]
    pub address: String,
    /// What it is called.
    #[serde(
        default,
        deserialize_with = "bazhen_protocol::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(
        feature = "schema",
        schemars(with = "String", length(min = 1, max = LINK_WORDS_MAX_CHARS))
    )]
    pub name: Option<String>,
    /// All its labels from now on; none takes them off.
    #[serde(
        default,
        deserialize_with = "bazhen_protocol::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(schema_with = "given_labels_schema"))]
    pub labels: Option<Vec<GivenLabel>>,
    /// Whether to take the link off the task instead.
    #[serde(
        default,
        deserialize_with = "bazhen_protocol::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "bool"))]
    pub remove: Option<bool>,
}

/// A label as a link is given it.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GivenLabel {
    pub text: String,
    /// The tone it is drawn in, neutral if not given.
    #[serde(
        default,
        deserialize_with = "bazhen_protocol::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    pub tone: Option<Tone>,
}

/// Labels as a link is given them, written out as the messages of the work layer have what they
/// hold.
#[cfg(feature = "schema")]
pub(crate) fn given_labels_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({
        "type": "array",
        "items": {
            "type": "object",
            "properties": {
                "text": { "type": "string", "minLength": 1, "maxLength": LINK_WORDS_MAX_CHARS },
                "tone": { "type": "string", "enum": Tone::ALL },
            },
            "required": ["text"],
        },
        "maxItems": LINK_LABELS_MAX,
    })
}

impl From<GivenLabel> for LinkLabel {
    fn from(GivenLabel { text, tone }: GivenLabel) -> Self {
        let tone = tone.unwrap_or(Tone::Neutral);
        Self { text, tone }
    }
}

/// The text is an agent's: this shows only how long it is.
impl std::fmt::Debug for GivenLabel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GivenLabel")
            .field("text", &self.text.len())
            .field("tone", &self.tone)
            .finish()
    }
}

/// An address may hold a token, and the rest is text an agent wrote: each shows only how long it
/// is.
impl std::fmt::Debug for LinkTaskRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LinkTaskRequest")
            .field("idempotency_key", &self.idempotency_key)
            .field("address", &self.address.len())
            .field("name", &self.name.as_ref().map(String::len))
            .field("labels", &self.labels)
            .field("remove", &self.remove)
            .finish()
    }
}

impl EdgeCheck for LinkTaskRequest {
    fn checked(mut self) -> Result<Self, Refused> {
        if !is_key(&self.idempotency_key) {
            return Err(Refused(KEY_RULE.to_owned()));
        }
        if !is_address(&self.address) {
            return Err(Refused(format!(
                "address is an http or https address of at most {LINK_ADDRESS_MAX_CHARS} \
                 characters, all of them ASCII, with no spaces or quotes"
            )));
        }
        (self.name, self.labels) = said(self.name.take(), self.labels.take())?;
        if self.remove == Some(true) && (self.name.is_some() || self.labels.is_some()) {
            return Err(Refused(
                "a link taken off takes no name or labels".to_owned(),
            ));
        }
        Ok(self)
    }
}

/// Whether `address` is one a link holds: `http` or `https`, a host, and only characters an address
/// is written in, so none can end or disguise its line, or take more room as JSON.
fn is_address(address: &str) -> bool {
    let after = address
        .strip_prefix("https://")
        .or_else(|| address.strip_prefix("http://"));
    after.is_some_and(|after| !after.is_empty() && !after.starts_with(['/', '?', '#']))
        && address
            .bytes()
            .all(|b| b.is_ascii_graphic() && !b"\"<>\\".contains(&b))
        && address.len() <= LINK_ADDRESS_MAX_CHARS
}

/// `name` and `labels`, trimmed, as a link holds them.
pub(crate) fn said(
    name: Option<String>,
    labels: Option<Vec<GivenLabel>>,
) -> Result<(Option<String>, Option<Vec<GivenLabel>>), Refused> {
    let name = name.map(|name| words("name", &name)).transpose()?;
    if labels
        .as_ref()
        .is_some_and(|all| all.len() > LINK_LABELS_MAX)
    {
        return Err(Refused(format!(
            "a link has {LINK_LABELS_MAX} labels at most"
        )));
    }
    let label = |GivenLabel { text, tone }| {
        let text = words("a label", &text)?;
        Ok(GivenLabel { text, tone })
    };
    let labels = labels.map(|all| all.into_iter().map(label).collect());
    Ok((name, labels.transpose()?))
}

fn words(field: &str, value: &str) -> Result<String, Refused> {
    let value = trim(value);
    if !(1..=LINK_WORDS_MAX_CHARS).contains(&value.chars().count()) || !title_safe(value) {
        return Err(Refused(format!(
            "{field} is 1 to {LINK_WORDS_MAX_CHARS} characters once trimmed, with no control \
             characters, line breaks or invisible characters"
        )));
    }
    Ok(value.to_owned())
}

/// What the verb's key is kept for.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct KeptLink<'a> {
    caller: Option<&'a str>,
    task_id: &'a str,
    address: &'a str,
    name: Option<&'a str>,
    labels: Option<&'a [GivenLabel]>,
    remove: bool,
}

/// `POST /v1/tasks/:id/link`: sets a link on the task or takes it off, for an agent on it, its
/// owner or the human.
pub(crate) async fn link(
    State(core): State<RouteCore>,
    Extension(caller): Extension<Caller>,
    PathId(id): PathId,
    body: Bytes,
) -> Response {
    answer(linked(&core, &caller, &id, &body).await)
}

async fn linked(
    core: &RouteCore,
    caller: &Caller,
    id: &str,
    body: &[u8],
) -> Result<TaskCommandResponse, Granting> {
    let req = edge::<LinkTaskRequest>(body).map_err(|refused| Undelivered::invalid(refused.0))?;
    let given = given(id)?;
    let by = caller.agent().cloned();
    core.acting_for(caller)
        .write(move |tx| {
            let task = task_of(tx, &given)?;
            let kept = serde_json::to_string(&KeptLink {
                caller: by.as_ref().map(AgentId::as_str),
                task_id: task.as_str(),
                address: &req.address,
                name: req.name.as_deref(),
                labels: req.labels.as_deref(),
                remove: req.remove == Some(true),
            })?;
            once_in(tx, &req.idempotency_key, &kept, || {
                let links = links_for(tx, by.as_ref(), &task)?;
                let full = links.len() >= LINKS_MAX;
                let was = links.into_iter().find(|was| was.address == req.address);
                let change = match was {
                    Some(was) if req.remove == Some(true) => Some(unlink_task(tx, &task, was)?),
                    Some(was) => {
                        let link = as_said(&was, req.name, req.labels);
                        let says_more = link != was;
                        says_more.then(|| link_task(tx, &task, link)).transpose()?
                    }
                    None if req.remove == Some(true) => {
                        return Err(conflict("the task has no link at that address".to_owned()));
                    }
                    None if full => {
                        return Err(conflict(format!("a task has {LINKS_MAX} links at most")));
                    }
                    None => {
                        let bare = Link {
                            id: tx.mint()?,
                            address: req.address,
                            name: None,
                            labels: Vec::new(),
                            not_read_since: None,
                        };
                        let link = as_said(&bare, req.name, req.labels);
                        Some(link_task(tx, &task, link)?)
                    }
                };
                let event_ids = change.into_iter().collect();
                Ok(TaskCommandResponse { event_ids })
            })
        })
        .await?
}

/// `link` once somebody says this of it: what they don't give stays as it was.
pub(crate) fn as_said(link: &Link, name: Option<String>, labels: Option<Vec<GivenLabel>>) -> Link {
    let says_nothing = name.is_none() && labels.is_none();
    Link {
        name: name.or_else(|| link.name.clone()),
        labels: labels.map_or_else(
            || link.labels.clone(),
            |all| all.into_iter().map(LinkLabel::from).collect(),
        ),
        not_read_since: link.not_read_since.clone().filter(|_| says_nothing),
        ..link.clone()
    }
}

/// The links on `task`, for `caller` to change: refused unless it may.
fn links_for(
    tx: &LayerTx<'_>,
    caller: Option<&AgentId>,
    task: &TaskId,
) -> Result<Vec<Link>, Granting> {
    check_caller(tx, caller)?;
    let reads = TaskReads(tx);
    let view = reads.task_view(task)?.ok_or_else(|| no_such(task))?;
    check_link(&view, caller)?;
    Ok(reads.links(task)?)
}

fn conflict(message: String) -> Granting {
    Granting::Refused(TaskRefused {
        refusal: Refusal::Conflict,
        message,
    })
}
