//! Tasks, who is assigned them, their notes, and the commands on them.

use serde::{Deserialize, Serialize};

use crate::agents::HarnessId;
use crate::edge::is_task_title_length;
use crate::ids::{AgentId, AssignmentId, AttentionId, LinkId, TaskId, kind};
use crate::names::{Effort, LauncherName, ModelName, Preset};
use crate::short_ids::{Named, ShortId};
use crate::text::trim;
use crate::views::Tone;

/// Whether `title` is one a task is stored with: trimmed, and as long as the edge holds a title
/// to, in code points. A brief is held to [`crate::edge::is_task_brief`].
#[must_use]
pub fn is_task_title(title: &str) -> bool {
    trim(title) == title && is_task_title_length(title)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "lowercase")]
pub enum TaskState {
    Open,
    Done,
    Cancelled,
}

impl TaskState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Done => "done",
            Self::Cancelled => "cancelled",
        }
    }
}

/// How a task is finished.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "lowercase")]
pub enum TaskOutcome {
    Done,
    Cancelled,
}

impl TaskOutcome {
    pub const ALL: [Self; 2] = [Self::Done, Self::Cancelled];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Done => "done",
            Self::Cancelled => "cancelled",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "lowercase")]
pub enum AssignmentState {
    Active,
    Ended,
}

impl AssignmentState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Ended => "ended",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum AssignmentEndReason {
    Unassigned,
    Completed,
    TaskFinished,
    AgentClosed,
    ParentEnded,
}

impl AssignmentEndReason {
    pub const ALL: [Self; 5] = [
        Self::Unassigned,
        Self::Completed,
        Self::TaskFinished,
        Self::AgentClosed,
        Self::ParentEnded,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Unassigned => "unassigned",
            Self::Completed => "completed",
            Self::TaskFinished => "task_finished",
            Self::AgentClosed => "agent_closed",
            Self::ParentEnded => "parent_ended",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "Task", rename_all = "camelCase")]
pub struct Task {
    pub id: TaskId,
    /// Its short id, by which a request may name it too.
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "ShortId"))]
    pub short_id: Option<ShortId>,
    pub title: String,
    pub state: TaskState,
    /// The agent that made it; null when the human did.
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<AgentId>")
    )]
    pub created_by: Option<AgentId>,
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<TaskId>"))]
    pub parent_task_id: Option<TaskId>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "Assignment", rename_all = "camelCase")]
pub struct Assignment {
    pub id: AssignmentId,
    pub task_id: TaskId,
    pub agent_id: AgentId,
    /// The preset it holds the task under; null for none.
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<Preset>"))]
    pub preset: Option<Preset>,
    pub state: AssignmentState,
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<AssignmentEndReason>")
    )]
    pub end_reason: Option<AssignmentEndReason>,
}

/// A note on a task, from the agent working it or the human.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "TaskNote", rename_all = "camelCase")]
pub struct TaskNote {
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::EventId"))]
    pub event_id: u64,
    pub task_id: TaskId,
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<AgentId>")
    )]
    pub agent_id: Option<AgentId>,
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<Preset>"))]
    pub preset: Option<Preset>,
    pub text: String,
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Timestamp"))]
    pub at: String,
}

/// A note is text an agent wrote: it shows only how long it is.
impl std::fmt::Debug for TaskNote {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TaskNote")
            .field("event_id", &self.event_id)
            .field("task_id", &self.task_id)
            .field("agent_id", &self.agent_id)
            .field("preset", &self.preset)
            .field("text", &self.text.len())
            .field("at", &self.at)
            .finish()
    }
}

/// Who finished a task: an agent, or the human as null.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "Finisher", rename_all = "camelCase")]
pub struct Finisher {
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<AgentId>")
    )]
    pub agent_id: Option<AgentId>,
}

/// `GET /v1/tasks/:id`: a task with its brief, assignments, subtasks and notes.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "TaskDetail", rename_all = "camelCase")]
pub struct TaskDetail {
    pub id: TaskId,
    /// Its short id, by which a request may name it too.
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "ShortId"))]
    pub short_id: Option<ShortId>,
    pub title: String,
    pub state: TaskState,
    /// The agent that made it; null when the human did.
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<AgentId>")
    )]
    pub created_by: Option<AgentId>,
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<TaskId>"))]
    pub parent_task_id: Option<TaskId>,
    /// That task's short id.
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "ShortId"))]
    pub parent_short_id: Option<ShortId>,
    pub brief: String,
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<String>"))]
    pub note: Option<String>,
    /// Who finished it; none while it is open, and for one finished before the daemon kept who.
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "Finisher"))]
    pub finished_by: Option<Finisher>,
    pub assignments: Vec<Assignment>,
    pub subtasks: Vec<Task>,
    #[serde(default)]
    pub notes: Vec<TaskNote>,
    /// The project it is part of, by the name its agents carry; none for one in no project.
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub project: Option<String>,
    /// The full path of its folder, for its plan, notes and handoff.md, once an agent was given
    /// the task and while the folder is there.
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub folder: Option<String>,
    /// Every task it was said to wait for, finished ones too, in the order said.
    #[serde(default)]
    pub waits_on: Vec<Task>,
    /// Whether it is put off until someone takes it up again.
    #[serde(default)]
    pub put_off: bool,
    /// Its links, in the order they were added.
    #[serde(default)]
    pub links: Vec<Link>,
}

/// A brief and a note are text agents are told and write: each shows only how long it is.
impl std::fmt::Debug for TaskDetail {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TaskDetail")
            .field("id", &self.id)
            .field("short_id", &self.short_id)
            .field("title", &self.title)
            .field("state", &self.state)
            .field("created_by", &self.created_by)
            .field("finished_by", &self.finished_by)
            .field("parent_task_id", &self.parent_task_id)
            .field("parent_short_id", &self.parent_short_id)
            .field("brief", &self.brief.len())
            .field("note", &self.note.as_ref().map(String::len))
            .field("assignments", &self.assignments)
            .field("subtasks", &self.subtasks)
            .field("notes", &self.notes)
            .field("project", &self.project)
            .field("folder", &self.folder)
            .field("waits_on", &self.waits_on)
            .field("put_off", &self.put_off)
            .field("links", &self.links)
            .finish()
    }
}

/// An address on a task, and what was last said about it. It is also the payload of
/// `task.linked`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "Link")]
pub struct Link {
    pub id: LinkId,
    /// An `http` or `https` address, which a task has once.
    pub address: String,
    /// What it is called; null, and it is shown by its address.
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<String>"))]
    pub name: Option<String>,
    /// What is said about it. Bazhen shows them, and gives none a meaning.
    pub labels: Vec<LinkLabel>,
    /// When the human's links script last answered for it, once that is too long ago to trust what
    /// it says; absent otherwise.
    #[serde(
        rename = "notReadSince",
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Timestamp"))]
    pub not_read_since: Option<String>,
}

/// A few words about a link, and the tone they are drawn in.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "LinkLabel")]
pub struct LinkLabel {
    pub text: String,
    pub tone: Tone,
}

/// An address may hold a token, and the rest is text an agent wrote: each shows only how long it
/// is.
impl std::fmt::Debug for Link {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Link")
            .field("id", &self.id)
            .field("address", &self.address.len())
            .field("name", &self.name.as_ref().map(String::len))
            .field("labels", &self.labels)
            .field("not_read_since", &self.not_read_since)
            .finish()
    }
}

/// As for a [`Link`].
impl std::fmt::Debug for LinkLabel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LinkLabel")
            .field("text", &self.text.len())
            .field("tone", &self.tone)
            .finish()
    }
}

/// `POST /v1/tasks`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "CreateTaskRequest", rename_all = "camelCase")]
pub struct CreateTaskRequest {
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::IdempotencyKey"))]
    pub idempotency_key: String,
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::NewTaskTitle"))]
    pub title: String,
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::NewTaskBrief"))]
    pub brief: String,
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::short_ids::Named<crate::ids::kind::Task>")
    )]
    pub parent_task_id: Option<String>,
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "Launch"))]
    pub launch: Option<Launch>,
    /// The name, in any case, of the project the task is to be in. Left out, it is in its maker's,
    /// else in its parent's, else for a person in the one whose folder holds `cwd`, or where the
    /// agent `launch` starts does. An agent may name only the one its task would be in.
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "String", length(min = 1), extend("x-bazhen-check" = "wellFormed")))]
    pub project: Option<String>,
    /// The full path of the folder a person makes the task in. It counts only for one with no
    /// `project`, `parentTaskId` or `launch`.
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(
        feature = "schema",
        schemars(with = "String", regex(pattern = r"^\/.*"))
    )]
    pub cwd: Option<String>,
}

/// A brief is text an agent is told: it shows only how long it is.
impl std::fmt::Debug for CreateTaskRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CreateTaskRequest")
            .field("idempotency_key", &self.idempotency_key)
            .field("title", &self.title)
            .field("brief", &self.brief.len())
            .field("parent_task_id", &self.parent_task_id)
            .field("launch", &self.launch)
            .field("project", &self.project)
            .field("cwd", &self.cwd)
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "CreateTaskResponse", rename_all = "camelCase")]
pub struct CreateTaskResponse {
    pub task_id: TaskId,
    /// The task's short id; none in an answer first given before tasks had one.
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "ShortId"))]
    pub short_id: Option<ShortId>,
    /// The project of the task the request made, empty for none; left out where it made none, and
    /// in an answer first given before tasks were made in one by request.
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub project: Option<String>,
    /// Null when the request started no agent on it.
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<AssignmentId>")
    )]
    pub assignment_id: Option<AssignmentId>,
    /// The agent the request started on it, if it started one.
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "AgentId"))]
    pub agent_id: Option<AgentId>,
    #[cfg_attr(feature = "schema", schemars(with = "Vec<crate::schema::EventId>"))]
    pub event_ids: Vec<u64>,
    /// What there is to say of the folder that agent works in, where it isn't the one asked for. A
    /// repeat of the request leaves it out.
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub notice: Option<String>,
    /// The model that agent was started on, as a launch's answer says it. A repeat of the request
    /// leaves it out.
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "ModelName"))]
    pub model: Option<ModelName>,
    /// The effort it was started at, likewise.
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "Effort"))]
    pub effort: Option<Effort>,
}

/// `POST /v1/tasks/:id/finish`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "FinishTaskRequest", rename_all = "camelCase")]
pub struct FinishTaskRequest {
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::IdempotencyKey"))]
    pub idempotency_key: String,
    pub outcome: TaskOutcome,
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::FinishNoteText"))]
    pub note: Option<String>,
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "bool"))]
    pub cascade: Option<bool>,
}

/// A note is text an agent wrote: it shows only how long it is.
impl std::fmt::Debug for FinishTaskRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FinishTaskRequest")
            .field("idempotency_key", &self.idempotency_key)
            .field("outcome", &self.outcome)
            .field("note", &self.note.as_ref().map(String::len))
            .field("cascade", &self.cascade)
            .finish()
    }
}

/// `POST /v1/tasks/:id/notes`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "AddTaskNoteRequest", rename_all = "camelCase")]
pub struct AddTaskNoteRequest {
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::IdempotencyKey"))]
    pub idempotency_key: String,
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::TaskNoteText"))]
    pub text: String,
}

/// A note is text an agent wrote: it shows only how long it is.
impl std::fmt::Debug for AddTaskNoteRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AddTaskNoteRequest")
            .field("idempotency_key", &self.idempotency_key)
            .field("text", &self.text.len())
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "TaskCommandResponse", rename_all = "camelCase")]
pub struct TaskCommandResponse {
    #[cfg_attr(feature = "schema", schemars(with = "Vec<crate::schema::EventId>"))]
    pub event_ids: Vec<u64>,
    /// How many tasks under a finished one are open still; absent when none is.
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "u64"))]
    pub open_below_count: Option<u64>,
}

/// The new agent a task is started on. The work layer names it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "Launch", rename_all = "camelCase")]
pub struct Launch {
    pub harness: HarnessId,
    /// Its preset on the task, and the one it is launched from; without it, it has none.
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "Preset"))]
    pub preset: Option<Preset>,
    /// Where the agent starts, whatever its task's project; without it, as `startedFrom` says.
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "String", length(min = 1)))]
    pub cwd: Option<String>,
    /// Where whoever starts it is, in place of `cwd`: the agent starts there if its task is in no
    /// project, or that folder is in the project's or in a worktree of its repository, and else in the
    /// project's folder. Without it, an agent's start is from that agent's own directory; a person's
    /// names it or `cwd`.
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "String", length(min = 1)))]
    pub started_from: Option<String>,
    /// The launcher to start it through, as a launch's `launcher`.
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "LauncherName"))]
    pub launcher: Option<LauncherName>,
    /// The launcher's digest as the person starting it was shown it, as a launch's
    /// `launcherDigest`; nothing is read from an agent's.
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(
        feature = "schema",
        schemars(with = "String", regex(pattern = "^[0-9a-f]{64}$"))
    )]
    pub launcher_digest: Option<String>,
    /// The model every start of the agent is given, as a launch's `model`.
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "ModelName"))]
    pub model: Option<ModelName>,
    /// The effort every start of the agent is given, as a launch's `effort`.
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "Effort"))]
    pub effort: Option<Effort>,
    /// Whether it starts in a git worktree of its task's own, made for it where there is none yet.
    /// Without this, as the task's project says.
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "bool"))]
    pub worktree: Option<bool>,
    /// The task whose worktree it starts in, in place of its own task's.
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "Named<kind::Task>"))]
    pub worktree_of: Option<Named<kind::Task>>,
    /// The task whose worktree has the commit its new worktree starts from, in place of the
    /// repository's main branch.
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "Named<kind::Task>"))]
    pub worktree_from: Option<Named<kind::Task>>,
}

/// `POST /v1/escalations`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "EscalateRequest", rename_all = "camelCase")]
pub struct EscalateRequest {
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::IdempotencyKey"))]
    pub idempotency_key: String,
    #[cfg_attr(feature = "schema", schemars(length(min = 1), extend("x-bazhen-transform" = "trim")))]
    pub summary: String,
    /// The answers the human may pick, each as the agent wrote it: a label, what it means after a
    /// colon, and `(recommended)` at the end of the one the agent recommends.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<String>,
    /// The whole path of a page of the notebook whose decisions the human is asked to answer, in
    /// place of `options`.
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "String", extend("x-bazhen-check" = "wellFormed")))]
    pub page: Option<String>,
}

/// A summary is what an agent asks: it shows only how long it is.
impl std::fmt::Debug for EscalateRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EscalateRequest")
            .field("idempotency_key", &self.idempotency_key)
            .field("summary", &self.summary.len())
            .field("options", &self.options.len())
            .field("page", &self.page.is_some())
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "EscalateResponse", rename_all = "camelCase")]
pub struct EscalateResponse {
    /// The item in the human's inbox.
    pub attention_id: AttentionId,
}

crate::object::objects!(
    Finisher,
    Task,
    Assignment,
    TaskNote,
    TaskDetail,
    Link,
    LinkLabel,
    CreateTaskRequest,
    CreateTaskResponse,
    FinishTaskRequest,
    AddTaskNoteRequest,
    TaskCommandResponse,
    Launch,
    EscalateRequest,
    EscalateResponse,
);

#[cfg(test)]
mod stored_text {
    use super::*;
    use crate::edge::is_task_brief;
    use crate::text::TASK_BRIEF_MAX_CHARS;

    #[test]
    fn takes_a_title_trimmed_and_up_to_200_code_points_as_zod_counts_them() {
        let astral = "\u{1f600}".repeat(200);
        let verdicts = [
            is_task_title("Ship"),
            is_task_title(&astral),
            is_task_title(&format!("{astral}a")),
            is_task_title(" Ship"),
            is_task_title("Ship\u{feff}"),
            is_task_title("Ship\u{85}"),
            is_task_title(""),
        ];
        assert_eq!(verdicts, [true, true, false, false, false, true, false]);
    }

    #[test]
    fn takes_a_brief_up_to_20000_code_points_untrimmed() {
        let verdicts = [
            is_task_brief(" "),
            is_task_brief(&"b".repeat(TASK_BRIEF_MAX_CHARS)),
            is_task_brief(&"\u{1f600}".repeat(TASK_BRIEF_MAX_CHARS)),
            is_task_brief(&"b".repeat(TASK_BRIEF_MAX_CHARS + 1)),
            is_task_brief(""),
        ];
        assert_eq!(verdicts, [true, true, true, false, false]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::redaction::hides_the_secret;

    #[test]
    fn a_note_shows_how_long_it_is_but_never_the_text() {
        let value: TaskNote = serde_json::from_str(
            r#"{
                "eventId": 1,
                "taskId": "task_0190c3b2a1d47a3b8c1d2e3f4a5b6c7d",
                "agentId": null,
                "preset": null,
                "text": "export TOKEN=s3cret",
                "at": "2026-11-16T12:00:00.000Z"
            }"#,
        )
        .unwrap();
        hides_the_secret(&value, &["text: 19", "event_id: 1"]);
    }

    #[test]
    fn a_task_shows_how_long_its_brief_and_note_are_but_never_their_text() {
        let value: TaskDetail = serde_json::from_str(
            r#"{
                "id": "task_0190c3b2a1d47a3b8c1d2e3f4a5b6c7d",
                "title": "Port events",
                "state": "open",
                "createdBy": null,
                "parentTaskId": null,
                "brief": "export TOKEN=s3cret",
                "note": "export TOKEN=s3cret",
                "assignments": [],
                "subtasks": [],
                "notes": []
            }"#,
        )
        .unwrap();
        hides_the_secret(&value, &["brief: 19", "note: Some(19)", "Port events"]);
    }

    #[test]
    fn a_new_task_shows_how_long_its_brief_is_but_never_the_brief() {
        let value: CreateTaskRequest = serde_json::from_str(
            r#"{"idempotencyKey": "k1", "title": "Port events", "brief": "export TOKEN=s3cret"}"#,
        )
        .unwrap();
        hides_the_secret(&value, &["brief: 19", "Port events"]);
    }

    #[test]
    fn finishing_shows_how_long_the_note_is_but_never_the_note() {
        let value: FinishTaskRequest = serde_json::from_str(
            r#"{"idempotencyKey": "k1", "outcome": "done", "note": "export TOKEN=s3cret"}"#,
        )
        .unwrap();
        hides_the_secret(&value, &["note: Some(19)", "Done"]);
    }

    #[test]
    fn a_link_shows_how_long_its_address_and_words_are_but_never_them() {
        let value: Link = serde_json::from_str(
            r#"{"id": "link_0190a1b2c3d47abc8def0123456789a1",
                "address": "https://a.example/?t=s3cret", "name": "s3cret",
                "labels": [{"text": "a s3cret", "tone": "danger"}]}"#,
        )
        .unwrap();
        hides_the_secret(
            &value,
            &["address: 27", "name: Some(6)", "text: 8", "Danger"],
        );
    }

    #[test]
    fn adding_a_note_shows_how_long_it_is_but_never_the_text() {
        let value: AddTaskNoteRequest =
            serde_json::from_str(r#"{"idempotencyKey": "k1", "text": "export TOKEN=s3cret"}"#)
                .unwrap();
        hides_the_secret(&value, &["text: 19", "idempotency_key"]);
    }

    #[test]
    fn an_escalation_shows_how_long_its_summary_is_but_never_the_summary() {
        let value: EscalateRequest =
            serde_json::from_str(r#"{"idempotencyKey": "k1", "summary": "export TOKEN=s3cret"}"#)
                .unwrap();
        hides_the_secret(&value, &["summary: 19", "idempotency_key"]);
    }
}
