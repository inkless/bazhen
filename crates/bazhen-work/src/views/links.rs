//! A task's links as the views show them: the first few as chips on its row, and all of them whole
//! on its page.

use std::collections::HashMap;

use bazhen_daemon::layer::{ViewReads, row_text};
#[cfg(feature = "schema")]
use bazhen_protocol::ids::ID_BODY_PATTERN;
use bazhen_protocol::ids::{LinkId, TaskId};
use bazhen_protocol::tasks::{Link, LinkLabel};
#[cfg(feature = "schema")]
use bazhen_protocol::views::Tone;
use serde::{Deserialize, Serialize};

use super::tasks::unreadable;
use super::{fitting, id_at};
use crate::LINK_WORDS_MAX_CHARS;
use crate::store::task_reads::{LAST_CHANGED_FIRST, LINK};

/// The most of a task's links its row shows.
pub const LINKS_SHOWN: usize = 5;

/// The most of a link's labels its task's row shows.
pub const LINK_LABELS_SHOWN: usize = 3;

/// What the links on an open task's row may take together, as JSON writes them, so long ones leave
/// room for other tasks: `link_count` has those left out.
pub(super) const OPEN_CHIPS_MAX_BYTES: usize = 900;

/// The same on a finished task's row, whose list has the least room.
pub(super) const FINISHED_CHIPS_MAX_BYTES: usize = 700;

/// How long a chip's name and each of its labels may be, in bytes as JSON writes them: whole in a script of
/// up to two bytes a character, and cut in a longer one, so a list shows as many tasks as it can.
const CHIP_WORDS_MAX_BYTES: usize = 2 * LINK_WORDS_MAX_CHARS;

/// The most characters a chip shows of an address.
const SHORT_CHARS: usize = 40;

/// A link on a task's row.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct LinkChip {
    /// What it is called; without a name, its address less the scheme, its middle cut from a long
    /// one.
    pub name: String,
    /// The first of its labels.
    #[cfg_attr(feature = "schema", schemars(schema_with = "chip_labels_schema"))]
    pub labels: Vec<LinkLabel>,
    /// How many it has.
    pub label_count: u64,
}

/// The name is what an agent wrote, or part of an address: this shows only how long it is.
impl std::fmt::Debug for LinkChip {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LinkChip")
            .field("name", &self.name.len())
            .field("labels", &self.labels)
            .field("label_count", &self.label_count)
            .finish()
    }
}

/// A link on its task's page.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct TaskLinkRow {
    #[cfg_attr(feature = "schema", schemars(schema_with = "link_id_schema"))]
    pub id: LinkId,
    pub address: String,
    /// What it is called; null, and it is shown by its address.
    #[cfg_attr(feature = "schema", schemars(schema_with = "super::task::text_schema"))]
    pub name: Option<String>,
    #[cfg_attr(feature = "schema", schemars(schema_with = "labels_schema"))]
    pub labels: Vec<LinkLabel>,
    /// When the human's links script last answered for it, once that is too long ago to trust what
    /// it says; null otherwise.
    #[cfg_attr(
        feature = "schema",
        schemars(schema_with = "super::task::finished_at_schema")
    )]
    pub not_read_since: Option<String>,
}

/// As for a [`LinkChip`]: an address may hold a token.
impl std::fmt::Debug for TaskLinkRow {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TaskLinkRow")
            .field("id", &self.id)
            .field("address", &self.address.len())
            .field("name", &self.name.as_ref().map(String::len))
            .field("labels", &self.labels)
            .field("not_read_since", &self.not_read_since)
            .finish()
    }
}

/// A label, written out: the protocol publishes [`LinkLabel`] itself.
#[cfg(feature = "schema")]
fn label_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({
        "type": "object",
        "properties": {
            "text": { "type": "string" },
            "tone": { "type": "string", "enum": Tone::ALL },
        },
        "required": ["text", "tone"],
    })
}

#[cfg(feature = "schema")]
fn labels_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({ "type": "array", "items": label_schema(generator) })
}

#[cfg(feature = "schema")]
fn chip_labels_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({
        "type": "array",
        "items": label_schema(generator),
        "maxItems": LINK_LABELS_SHOWN,
    })
}

#[cfg(feature = "schema")]
fn link_id_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({ "type": "string", "pattern": format!("^link_{ID_BODY_PATTERN}$") })
}

/// The links of each task `picked`, a `SELECT` of tasks' ids bound to `with`, the last changed
/// first.
pub(super) fn links_of(
    gated: ViewReads<'_, '_>,
    picked: &str,
    with: impl rusqlite::Params,
) -> rusqlite::Result<HashMap<TaskId, Vec<Link>>> {
    let read = gated.query_map(
        &format!(
            "SELECT task_id, {LINK} FROM task_links WHERE task_id IN ({picked})
              ORDER BY {LAST_CHANGED_FIRST}"
        ),
        with,
        |row| {
            let link = serde_json::from_str::<Link>(&row.get::<_, String>(1)?);
            Ok((
                id_at(row, 0)?,
                link.map_err(|_| unreadable(1, "not a link"))?,
            ))
        },
    )?;
    let mut links: HashMap<TaskId, Vec<Link>> = HashMap::new();
    for (task, link) in read {
        links.entry(task).or_default().push(link);
    }
    Ok(links)
}

/// What a row shows of `links`: the first few, as many as `most` bytes hold, and how many there are.
pub(super) fn chips(
    links: Option<Vec<Link>>,
    most: usize,
) -> rusqlite::Result<(Vec<LinkChip>, u64)> {
    let links = links.unwrap_or_default();
    let many = |count: usize| u64::try_from(count).unwrap_or(u64::MAX);
    let count = many(links.len());
    let cut = |words: &str| row_text(words, CHIP_WORDS_MAX_BYTES);
    let chips = links
        .into_iter()
        .take(LINKS_SHOWN)
        .map(|link| LinkChip {
            name: cut(&link.name.unwrap_or_else(|| short(&link.address))),
            label_count: many(link.labels.len()),
            labels: link
                .labels
                .into_iter()
                .take(LINK_LABELS_SHOWN)
                .map(|LinkLabel { text, tone }| LinkLabel {
                    text: cut(&text),
                    tone,
                })
                .collect(),
        })
        .collect();
    let chips =
        fitting(chips, most).map_err(|err| rusqlite::Error::ToSqlConversionFailure(err.into()))?;
    Ok((chips, count))
}

/// `link` as its task's page shows it.
pub(super) fn link_row(link: Link) -> TaskLinkRow {
    let Link {
        id,
        address,
        name,
        labels,
        not_read_since,
    } = link;
    TaskLinkRow {
        id,
        address,
        name,
        labels,
        not_read_since,
    }
}

/// `address` without its scheme, and without its middle when it is long: its end is what tells one
/// from the next.
fn short(address: &str) -> String {
    let bare = address
        .split_once("://")
        .map_or(address, |(_, after)| after);
    let long = bare.chars().count();
    if long <= SHORT_CHARS {
        return bare.to_owned();
    }
    let half = SHORT_CHARS / 2;
    let start: String = bare.chars().take(half - 1).collect();
    let end: String = bare.chars().skip(long - half).collect();
    format!("{start}…{end}")
}
