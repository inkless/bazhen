//! `work.task`: one task as its page shows it: its brief, the agents on it and those that were,
//! its subtasks and its notes.

use bazhen_daemon::layer::{
    JsonObject, LayerView, VIEW_BUDGET_BYTES, ViewError, ViewReads, cut_exact, row_text, view_args,
};
use bazhen_protocol::ids::{AgentId, AssignmentId, TaskId, kind};
use bazhen_protocol::short_ids::{Named, ShortId};
use bazhen_protocol::tasks::{AssignmentEndReason, Finisher, TaskState};
use rusqlite::OptionalExtension as _;
use serde::{Deserialize, Serialize};

use super::links::{TaskLinkRow, link_row, links_of};
use super::tasks::{
    HELD, TaskStands, TaskWait, limit, minted_at, project_at, unreadable, waits_of,
};
use super::{TITLE_MAX_BYTES, fitting, id_at, short_id_at};
use crate::store::short_ids::BY_SHORT_ID;
use crate::store::task_reads::LAST_ON;

/// The view of one task.
pub const TASK: &str = "work.task";

/// The most rows each of the view's lists but the subtasks and the links shows; its count has them
/// all.
pub const TASK_ROWS_SHOWN: usize = 20;

/// The most subtasks the view shows: those past [`TASK_ROWS_SHOWN`] only as far as all else on the
/// page leaves room for them.
pub const SUBTASKS_SHOWN: usize = 100;

/// How long the page's own title may be, in bytes as JSON writes it: whole, for any title the
/// protocol takes that has no control characters.
pub const TASK_TITLE_MAX_BYTES: usize = 800;

/// How long the brief may be, in bytes as JSON writes it. The protocol takes 20,000 characters:
/// all of them fit in ASCII, but a long brief in another script may be cut, and no view serves the
/// rest.
pub const BRIEF_MAX_BYTES: usize = 33 << 10;

/// How long the note a task finished with may be, in bytes as JSON writes it. The protocol takes
/// 20,000 characters, as for a brief, so a long one is cut, and no view serves the rest.
pub const FINISH_NOTE_MAX_BYTES: usize = 8 << 10;

/// How long a note in the list may be, in bytes as JSON writes it.
pub const NOTE_MAX_BYTES: usize = 2 << 10;

pub(super) const VIEW: LayerView = LayerView {
    name: TASK,
    args: view_args::<TaskArgs>,
    build: task,
};

/// The `work.task` view's args.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct TaskArgs {
    #[cfg_attr(
        feature = "schema",
        schemars(schema_with = "super::named_schema::<bazhen_protocol::ids::kind::Task>")
    )]
    pub id: Named<kind::Task>,
}

/// The `work.task` view: what an app's page of one task shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct TaskPage {
    pub fields: TaskPageFields,
    pub lists: TaskPageLists,
}

/// How many rows each list is of, shown or not.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct TaskPageFields {
    pub holder_count: u64,
    pub past_count: u64,
    pub subtask_count: u64,
    /// How many of its subtasks are done, and not cancelled.
    pub subtask_done_count: u64,
    pub open_below_count: u64,
    pub note_count: u64,
    /// How many open tasks it waits for.
    pub waits_on_count: u64,
    pub link_count: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct TaskPageLists {
    /// The task: one row, which stays once it has finished.
    #[cfg_attr(feature = "schema", schemars(length(max = 1)))]
    pub task: Vec<TaskCard>,
    /// Its links, the last added or changed first: all of them, or as many as the rest of the page
    /// leaves room for.
    #[cfg_attr(feature = "schema", schemars(length(max = crate::LINKS_MAX)))]
    pub links: Vec<TaskLinkRow>,
    /// Its assignments in force, as they were given.
    #[cfg_attr(feature = "schema", schemars(length(max = TASK_ROWS_SHOWN)))]
    pub holders: Vec<TaskHolderRow>,
    /// Its assignments that ended, the latest to end first.
    #[cfg_attr(feature = "schema", schemars(length(max = TASK_ROWS_SHOWN)))]
    pub past: Vec<TaskPastRow>,
    /// The tasks made under it, the open ones first, and of each kind the oldest first.
    #[cfg_attr(feature = "schema", schemars(length(max = SUBTASKS_SHOWN)))]
    pub subtasks: Vec<SubtaskRow>,
    /// The open tasks under it, however deep, which cancelling it cancels too: the oldest first.
    #[cfg_attr(feature = "schema", schemars(length(max = TASK_ROWS_SHOWN)))]
    pub open_below: Vec<OpenBelowRow>,
    /// Its notes, the newest first.
    #[cfg_attr(feature = "schema", schemars(length(max = TASK_ROWS_SHOWN)))]
    pub notes: Vec<TaskNoteRow>,
    /// The first of the open tasks it waits for, in the order said.
    #[cfg_attr(feature = "schema", schemars(length(max = super::WAITS_SHOWN)))]
    pub waits_on: Vec<TaskWait>,
}

/// A task as its page shows it.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct TaskCard {
    #[cfg_attr(
        feature = "schema",
        schemars(schema_with = "super::id_schema::<bazhen_protocol::ids::kind::Task>")
    )]
    pub id: TaskId,
    /// Its short id; null only where the daemon couldn't give it one as it started.
    #[cfg_attr(feature = "schema", schemars(schema_with = "super::short_id_schema"))]
    pub short_id: Option<ShortId>,
    /// Its title, cut to [`TASK_TITLE_MAX_BYTES`] as [`row_text`] cuts it.
    pub title: String,
    #[cfg_attr(feature = "schema", schemars(schema_with = "state_schema"))]
    pub state: TaskState,
    /// Where it stands while it is open; null once it has finished.
    #[cfg_attr(feature = "schema", schemars(schema_with = "stands_schema"))]
    pub stands: Option<TaskStands>,
    /// Its brief as it was written, line breaks kept, cut to [`BRIEF_MAX_BYTES`].
    pub brief: String,
    /// Whether `brief` was cut.
    pub brief_cut: bool,
    /// The note it finished with, cut to [`FINISH_NOTE_MAX_BYTES`]; null with none.
    #[cfg_attr(feature = "schema", schemars(schema_with = "text_schema"))]
    pub note: Option<String>,
    /// Whether `note` was cut.
    pub note_cut: bool,
    /// The agent that made it; null when the human did.
    #[cfg_attr(
        feature = "schema",
        schemars(schema_with = "super::tasks::maybe_agent_schema")
    )]
    pub created_by: Option<AgentId>,
    /// The task it was made under; null with none.
    #[cfg_attr(feature = "schema", schemars(schema_with = "parent_schema"))]
    pub parent_task_id: Option<TaskId>,
    /// That task's short id; null with none.
    #[cfg_attr(feature = "schema", schemars(schema_with = "super::short_id_schema"))]
    pub parent_short_id: Option<ShortId>,
    /// That task's title, cut to [`TITLE_MAX_BYTES`] as [`row_text`] cuts it; null with none.
    #[cfg_attr(feature = "schema", schemars(schema_with = "text_schema"))]
    pub parent_title: Option<String>,
    /// The project it is part of, its name cut as that title is; null for one in no project.
    #[cfg_attr(
        feature = "schema",
        schemars(schema_with = "super::tasks::project_schema")
    )]
    pub project: Option<String>,
    /// Whom reopening it gives it back to when no one is named; null when no agent was ever on it.
    #[cfg_attr(
        feature = "schema",
        schemars(schema_with = "super::tasks::maybe_agent_schema")
    )]
    pub last_agent_id: Option<AgentId>,
    /// When it was made.
    #[cfg_attr(
        feature = "schema",
        schemars(schema_with = "super::tasks::timestamp_schema")
    )]
    pub created_at: String,
    /// When it finished; null while it is open, and for one finished before the layer kept when.
    #[cfg_attr(feature = "schema", schemars(schema_with = "finished_at_schema"))]
    pub finished_at: Option<String>,
    /// Who finished it; null while it is open, and for one finished before the layer kept who.
    #[cfg_attr(feature = "schema", schemars(schema_with = "finished_by_schema"))]
    pub finished_by: Option<Finisher>,
}

/// A task's text is what a person or an agent wrote: this shows only how long each is.
impl std::fmt::Debug for TaskCard {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TaskCard")
            .field("id", &self.id)
            .field("short_id", &self.short_id)
            .field("title", &self.title.len())
            .field("state", &self.state)
            .field("stands", &self.stands)
            .field("brief", &self.brief.len())
            .field("brief_cut", &self.brief_cut)
            .field("note", &self.note.as_ref().map(String::len))
            .field("note_cut", &self.note_cut)
            .field("created_by", &self.created_by)
            .field("parent_task_id", &self.parent_task_id)
            .field("parent_short_id", &self.parent_short_id)
            .field("parent_title", &self.parent_title.as_ref().map(String::len))
            .field("project", &self.project)
            .field("last_agent_id", &self.last_agent_id)
            .field("created_at", &self.created_at)
            .field("finished_at", &self.finished_at)
            .field("finished_by", &self.finished_by)
            .finish()
    }
}

/// An agent holding the task, by its assignment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct TaskHolderRow {
    /// The assignment's id.
    #[cfg_attr(
        feature = "schema",
        schemars(schema_with = "super::id_schema::<bazhen_protocol::ids::kind::Assignment>")
    )]
    pub id: AssignmentId,
    #[cfg_attr(
        feature = "schema",
        schemars(schema_with = "super::id_schema::<bazhen_protocol::ids::kind::Agent>")
    )]
    pub agent_id: AgentId,
    #[cfg_attr(
        feature = "schema",
        schemars(schema_with = "super::nullable_string_schema")
    )]
    pub preset: Option<String>,
}

/// An agent that held the task, by its assignment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct TaskPastRow {
    /// The assignment's id.
    #[cfg_attr(
        feature = "schema",
        schemars(schema_with = "super::id_schema::<bazhen_protocol::ids::kind::Assignment>")
    )]
    pub id: AssignmentId,
    #[cfg_attr(
        feature = "schema",
        schemars(schema_with = "super::id_schema::<bazhen_protocol::ids::kind::Agent>")
    )]
    pub agent_id: AgentId,
    #[cfg_attr(
        feature = "schema",
        schemars(schema_with = "super::nullable_string_schema")
    )]
    pub preset: Option<String>,
    /// Why it ended; null when the store doesn't say.
    #[cfg_attr(feature = "schema", schemars(schema_with = "end_reason_schema"))]
    pub end_reason: Option<AssignmentEndReason>,
}

/// A task made under the page's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct SubtaskRow {
    #[cfg_attr(
        feature = "schema",
        schemars(schema_with = "super::id_schema::<bazhen_protocol::ids::kind::Task>")
    )]
    pub id: TaskId,
    /// Its short id; null only where the daemon couldn't give it one as it started.
    #[cfg_attr(feature = "schema", schemars(schema_with = "super::short_id_schema"))]
    pub short_id: Option<ShortId>,
    /// Its title, cut to [`TITLE_MAX_BYTES`] as [`row_text`] cuts it.
    pub title: String,
    #[cfg_attr(feature = "schema", schemars(schema_with = "state_schema"))]
    pub state: TaskState,
    /// Where it stands while it is open; null once it has finished.
    #[cfg_attr(feature = "schema", schemars(schema_with = "stands_schema"))]
    pub stands: Option<TaskStands>,
}

/// An open task somewhere under the page's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct OpenBelowRow {
    #[cfg_attr(
        feature = "schema",
        schemars(schema_with = "super::id_schema::<bazhen_protocol::ids::kind::Task>")
    )]
    pub id: TaskId,
    /// Its short id; null only where the daemon couldn't give it one as it started.
    #[cfg_attr(feature = "schema", schemars(schema_with = "super::short_id_schema"))]
    pub short_id: Option<ShortId>,
    /// Its title, cut to [`TITLE_MAX_BYTES`] as [`row_text`] cuts it.
    pub title: String,
}

/// A note on the task, from an agent or the human.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct TaskNoteRow {
    /// Its event's id.
    pub id: String,
    /// The agent that wrote it; null when the human did.
    #[cfg_attr(
        feature = "schema",
        schemars(schema_with = "super::tasks::maybe_agent_schema")
    )]
    pub agent_id: Option<AgentId>,
    /// The preset its agent held the task in; null when it held none, or the human wrote it.
    #[cfg_attr(feature = "schema", schemars(schema_with = "text_schema"))]
    pub preset: Option<String>,
    /// Its text as it was written, line breaks kept, cut to [`NOTE_MAX_BYTES`].
    pub text: String,
    /// Whether `text` was cut.
    pub text_cut: bool,
    #[cfg_attr(
        feature = "schema",
        schemars(schema_with = "super::tasks::timestamp_schema")
    )]
    pub at: String,
}

/// A note is what a person or an agent wrote: this shows only how long it is.
impl std::fmt::Debug for TaskNoteRow {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TaskNoteRow")
            .field("id", &self.id)
            .field("agent_id", &self.agent_id)
            .field("preset", &self.preset)
            .field("text", &self.text.len())
            .field("text_cut", &self.text_cut)
            .field("at", &self.at)
            .finish()
    }
}

const STATES: [TaskState; 3] = [TaskState::Open, TaskState::Done, TaskState::Cancelled];

#[cfg(feature = "schema")]
fn state_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({ "type": "string", "enum": STATES.map(TaskState::as_str) })
}

/// Where an open task stands, or null: required, as an `Option`'s own schema isn't.
#[cfg(feature = "schema")]
fn stands_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({
        "anyOf": [generator.subschema_for::<TaskStands>(), { "type": "null" }],
    })
}

/// Text, or null: required, as an `Option`'s own schema isn't.
#[cfg(feature = "schema")]
pub(super) fn text_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({ "anyOf": [{ "type": "string" }, { "type": "null" }] })
}

#[cfg(feature = "schema")]
fn parent_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({
        "anyOf": [
            super::id_schema::<bazhen_protocol::ids::kind::Task>(generator),
            { "type": "null" },
        ],
    })
}

#[cfg(feature = "schema")]
pub(super) fn finished_at_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({
        "anyOf": [super::tasks::timestamp_schema(generator), { "type": "null" }],
    })
}

#[cfg(feature = "schema")]
fn finished_by_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({
        "anyOf": [
            {
                "type": "object",
                "properties": { "agentId": super::tasks::maybe_agent_schema(generator) },
                "required": ["agentId"],
            },
            { "type": "null" },
        ],
    })
}

#[cfg(feature = "schema")]
fn end_reason_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({
        "anyOf": [
            {
                "type": "string",
                "enum": AssignmentEndReason::ALL.map(AssignmentEndReason::as_str),
            },
            { "type": "null" },
        ],
    })
}

/// The task state in column `at` of `row`.
fn state_at(row: &rusqlite::Row<'_>, at: usize) -> rusqlite::Result<TaskState> {
    let text: String = row.get(at)?;
    STATES
        .into_iter()
        .find(|state| state.as_str() == text)
        .ok_or_else(|| unreadable(at, "not a task's state"))
}

/// Where the task in `state` stands, by whether column `at` of `row` says it is held and the next
/// that it is put off; none for one that has finished.
fn stands_at(
    row: &rusqlite::Row<'_>,
    at: usize,
    state: TaskState,
) -> rusqlite::Result<Option<TaskStands>> {
    if state != TaskState::Open {
        return Ok(None);
    }
    Ok(Some(TaskStands::of(row.get(at)?, row.get(at + 1)?)))
}

/// The id in column `at` of `row`; none for a null.
fn maybe_id_at<K: bazhen_protocol::ids::Kind>(
    row: &rusqlite::Row<'_>,
    at: usize,
) -> rusqlite::Result<Option<bazhen_protocol::ids::Id<K>>> {
    let text: Option<String> = row.get(at)?;
    text.is_some().then(|| id_at(row, at)).transpose()
}

/// Who column `at` of `row` names, an agent or the human as `human`; none for a null.
fn finisher_at(row: &rusqlite::Row<'_>, at: usize) -> rusqlite::Result<Option<Finisher>> {
    let by: Option<String> = row.get(at)?;
    by.map(|by| {
        let agent_id = (by != "human").then(|| id_at(row, at)).transpose()?;
        Ok(Finisher { agent_id })
    })
    .transpose()
}

/// `text` as it is, cut to `max` bytes as JSON writes it, and whether it was.
fn shown(text: String, max: usize) -> (String, bool) {
    match cut_exact(&text, max) {
        Some(kept) => (kept.to_owned(), true),
        None => (text, false),
    }
}

/// The task `id`, which `last_agent_id` was on last; none when there is none.
fn card(
    gated: ViewReads<'_, '_>,
    id: &TaskId,
    last_agent_id: Option<&AgentId>,
) -> rusqlite::Result<Option<TaskCard>> {
    gated
        .query_row(
            &format!(
                "SELECT t.id, t.title, t.state, t.brief, t.note, nullif(t.created_by, 'human'),
                        t.parent_task_id, t.finished_at, t.short_prefix, t.short_number,
                        p.short_prefix, p.short_number, {HELD}, t.put_off, p.title,
                        t.project, t.finished_by
                   FROM tasks t LEFT JOIN tasks p ON p.id = t.parent_task_id WHERE t.id = ?"
            ),
            [id.as_str()],
            |row| {
                let id: TaskId = id_at(row, 0)?;
                let (brief, brief_cut) = shown(row.get(3)?, BRIEF_MAX_BYTES);
                let note = row
                    .get::<_, Option<String>>(4)?
                    .map(|note| shown(note, FINISH_NOTE_MAX_BYTES));
                let note_cut = note.as_ref().is_some_and(|(_, cut)| *cut);
                let state = state_at(row, 2)?;
                Ok(TaskCard {
                    created_at: minted_at(&id).ok_or_else(|| unreadable(0, "minted at no time"))?,
                    id,
                    short_id: short_id_at(row, 8)?,
                    title: row_text(&row.get::<_, String>(1)?, TASK_TITLE_MAX_BYTES),
                    state,
                    stands: stands_at(row, 12, state)?,
                    brief,
                    brief_cut,
                    note: note.map(|(text, _)| text),
                    note_cut,
                    created_by: maybe_id_at(row, 5)?,
                    parent_task_id: maybe_id_at(row, 6)?,
                    parent_short_id: short_id_at(row, 10)?,
                    parent_title: row
                        .get::<_, Option<String>>(14)?
                        .map(|title| row_text(&title, TITLE_MAX_BYTES)),
                    project: project_at(row, 15)?,
                    last_agent_id: last_agent_id.cloned(),
                    finished_at: row.get(7)?,
                    finished_by: finisher_at(row, 16)?,
                })
            },
        )
        .optional()
}

fn holders(gated: ViewReads<'_, '_>, id: &TaskId) -> rusqlite::Result<Vec<TaskHolderRow>> {
    gated.query_map(
        "SELECT id, agent_session_id, role FROM assignments
          WHERE task_id = ? AND state = 'active' ORDER BY created_event_id, id LIMIT ?",
        (id.as_str(), limit(TASK_ROWS_SHOWN)),
        |row| {
            Ok(TaskHolderRow {
                id: id_at(row, 0)?,
                agent_id: id_at(row, 1)?,
                preset: row.get(2)?,
            })
        },
    )
}

fn past(gated: ViewReads<'_, '_>, id: &TaskId) -> rusqlite::Result<Vec<TaskPastRow>> {
    gated.query_map(
        "SELECT id, agent_session_id, role, end_reason FROM assignments
          WHERE task_id = ? AND state = 'ended'
          ORDER BY updated_event_id DESC, created_event_id DESC, id LIMIT ?",
        (id.as_str(), limit(TASK_ROWS_SHOWN)),
        |row| {
            let reason: Option<String> = row.get(3)?;
            Ok(TaskPastRow {
                id: id_at(row, 0)?,
                agent_id: id_at(row, 1)?,
                preset: row.get(2)?,
                end_reason: AssignmentEndReason::ALL
                    .into_iter()
                    .find(|known| Some(known.as_str()) == reason.as_deref()),
            })
        },
    )
}

/// The tasks made under `id`, the open ones first, as only those may need someone.
fn subtasks(gated: ViewReads<'_, '_>, id: &TaskId) -> rusqlite::Result<Vec<SubtaskRow>> {
    gated.query_map(
        &format!(
            "SELECT t.id, t.title, t.state, t.short_prefix, t.short_number, {HELD}, t.put_off
               FROM tasks t WHERE t.parent_task_id = ?
              ORDER BY t.state <> 'open', t.created_event_id, t.id LIMIT ?"
        ),
        (id.as_str(), limit(SUBTASKS_SHOWN)),
        |row| {
            let state = state_at(row, 2)?;
            Ok(SubtaskRow {
                id: id_at(row, 0)?,
                short_id: short_id_at(row, 3)?,
                title: row_text(&row.get::<_, String>(1)?, TITLE_MAX_BYTES),
                state,
                stands: stands_at(row, 5, state)?,
            })
        },
    )
}

/// Every task under the one it is bound to, however deep. It ends, since a task's parent is made
/// before it and never changes.
const BELOW: &str = "WITH RECURSIVE work_down (id) AS (
      SELECT id FROM tasks WHERE parent_task_id = ?
      UNION ALL
      SELECT t.id FROM tasks t JOIN work_down ON t.parent_task_id = work_down.id
    )";

fn open_below(gated: ViewReads<'_, '_>, id: &TaskId) -> rusqlite::Result<Vec<OpenBelowRow>> {
    gated.query_map(
        &format!(
            "{BELOW} SELECT t.id, t.title, t.short_prefix, t.short_number FROM work_down d JOIN tasks t ON t.id = d.id
              WHERE t.state = 'open' ORDER BY t.created_event_id, t.id LIMIT ?"
        ),
        (id.as_str(), limit(TASK_ROWS_SHOWN)),
        |row| {
            Ok(OpenBelowRow {
                id: id_at(row, 0)?,
                short_id: short_id_at(row, 2)?,
                title: row_text(&row.get::<_, String>(1)?, TITLE_MAX_BYTES),
            })
        },
    )
}

fn notes(gated: ViewReads<'_, '_>, id: &TaskId) -> rusqlite::Result<Vec<TaskNoteRow>> {
    gated.query_map(
        "SELECT event_id, agent_session_id, author_role, text, at FROM task_notes
          WHERE task_id = ? ORDER BY event_id DESC LIMIT ?",
        (id.as_str(), limit(TASK_ROWS_SHOWN)),
        |row| {
            let (text, text_cut) = shown(row.get(3)?, NOTE_MAX_BYTES);
            Ok(TaskNoteRow {
                id: row.get::<_, i64>(0)?.to_string(),
                agent_id: maybe_id_at(row, 1)?,
                preset: row.get(2)?,
                text,
                text_cut,
                at: row.get(4)?,
            })
        },
    )
}

/// What `sql` counts for the task `id`.
fn count(gated: ViewReads<'_, '_>, sql: &str, id: &TaskId) -> rusqlite::Result<u64> {
    let count: i64 = gated.query_row(sql, [id.as_str()], |row| row.get(0))?;
    Ok(u64::try_from(count).unwrap_or(0))
}

/// How many bytes more `view` may have.
fn room_in(view: &TaskPage) -> serde_json::Result<usize> {
    Ok(VIEW_BUDGET_BYTES.saturating_sub(serde_json::to_string(view)?.len()))
}

/// The task the args name, read through the layer's gate; none when there is no such task.
fn task(
    gated: ViewReads<'_, '_>,
    args: &JsonObject,
) -> Result<Option<serde_json::Value>, ViewError> {
    let TaskArgs { id } = serde_json::from_value(serde_json::Value::Object(args.clone()))?;
    let id = match id {
        Named::Long(id) => id,
        Named::Short(short) => {
            let bound = (short.prefix(), short.number());
            let found = gated.query_row(BY_SHORT_ID, bound, |row| id_at(row, 0));
            let Some(id) = found.optional()? else {
                return Ok(None);
            };
            id
        }
    };
    let last = gated
        .query_row(LAST_ON, [id.as_str()], |row| id_at(row, 0))
        .optional()?;
    let Some(card) = card(gated, &id, last.as_ref())? else {
        return Ok(None);
    };
    let (waits_on, waits_on_count) = waits_of(gated, "?", [id.as_str()])?
        .remove(&id)
        .unwrap_or_default();
    let assigned = "SELECT count(*) FROM assignments WHERE task_id = ? AND state =";
    let links = links_of(gated, "?", [id.as_str()])?
        .remove(&id)
        .unwrap_or_default();
    let mut first = subtasks(gated, &id)?;
    let more = first.split_off(first.len().min(TASK_ROWS_SHOWN));
    let mut view = TaskPage {
        fields: TaskPageFields {
            holder_count: count(gated, &format!("{assigned} 'active'"), &id)?,
            past_count: count(gated, &format!("{assigned} 'ended'"), &id)?,
            subtask_count: count(
                gated,
                "SELECT count(*) FROM tasks WHERE parent_task_id = ?",
                &id,
            )?,
            subtask_done_count: count(
                gated,
                "SELECT count(*) FROM tasks WHERE parent_task_id = ? AND state = 'done'",
                &id,
            )?,
            open_below_count: count(
                gated,
                &format!(
                    "{BELOW} SELECT count(*) FROM work_down d JOIN tasks t ON t.id = d.id
                      WHERE t.state = 'open'"
                ),
                &id,
            )?,
            note_count: count(
                gated,
                "SELECT count(*) FROM task_notes WHERE task_id = ?",
                &id,
            )?,
            waits_on_count,
            link_count: u64::try_from(links.len()).unwrap_or(u64::MAX),
        },
        lists: TaskPageLists {
            task: vec![card],
            links: Vec::new(),
            holders: holders(gated, &id)?,
            past: past(gated, &id)?,
            subtasks: first,
            open_below: open_below(gated, &id)?,
            notes: notes(gated, &id)?,
            waits_on,
        },
    };
    view.lists.links = fitting(links.into_iter().map(link_row).collect(), room_in(&view)?)?;
    let more = fitting(more, room_in(&view)?)?;
    view.lists.subtasks.extend(more);
    Ok(Some(serde_json::to_value(view)?))
}

#[cfg(test)]
mod tests {
    use bazhen_protocol::ids::TaskId;
    use bazhen_protocol::tasks::TaskState;

    use super::{TaskCard, TaskNoteRow};

    #[test]
    fn debugs_a_task_and_its_note_by_how_long_their_texts_are() {
        let text = || "sk-live-0123456789".to_owned();
        let card = TaskCard {
            id: TaskId::parse("task_019b45d24da87000a000000000000001").unwrap(),
            short_id: None,
            title: text(),
            state: TaskState::Open,
            stands: None,
            brief: text(),
            brief_cut: false,
            note: Some(text()),
            note_cut: false,
            created_by: None,
            parent_task_id: None,
            parent_short_id: None,
            parent_title: Some(text()),
            project: None,
            last_agent_id: None,
            created_at: String::new(),
            finished_at: None,
            finished_by: None,
        };
        let note = TaskNoteRow {
            id: "1".to_owned(),
            agent_id: None,
            preset: None,
            text: text(),
            text_cut: false,
            at: String::new(),
        };
        assert_eq!(
            [format!("{card:?}"), format!("{note:?}")],
            [
                "TaskCard { id: task_019b45d24da87000a000000000000001, short_id: None, \
                 title: 18, state: Open, stands: None, brief: 18, brief_cut: false, note: Some(18), note_cut: false, \
                 created_by: None, parent_task_id: None, parent_short_id: None, \
                 parent_title: Some(18), project: None, \
                 last_agent_id: None, created_at: \"\", finished_at: None, finished_by: None }",
                "TaskNoteRow { id: \"1\", agent_id: None, preset: None, text: 18, \
                 text_cut: false, at: \"\" }",
            ]
        );
    }
}
