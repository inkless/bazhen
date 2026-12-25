//! Tasks, who is assigned them, their notes, and the commands on them.

use serde::{Deserialize, Serialize};

use crate::agents::HarnessId;
use crate::edge::is_task_title_length;
use crate::ids::{AgentId, AssignmentId, AttentionId, MessageId, TaskId};
use crate::names::{AgentName, AgentRef, LauncherName, Role};
use crate::short_ids::ShortId;
use crate::text::trim;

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
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<AgentId>")
    )]
    pub owner_agent_id: Option<AgentId>,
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
    pub role: Role,
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<AssignmentId>")
    )]
    pub parent_assignment_id: Option<AssignmentId>,
    pub state: AssignmentState,
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<AssignmentEndReason>")
    )]
    pub end_reason: Option<AssignmentEndReason>,
}

/// A note on a task, from the agent working it or the human: progress, or a handoff.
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
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<Role>"))]
    pub role: Option<Role>,
    pub text: String,
    pub handoff: bool,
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
            .field("role", &self.role)
            .field("text", &self.text.len())
            .field("handoff", &self.handoff)
            .field("at", &self.at)
            .finish()
    }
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
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<AgentId>")
    )]
    pub owner_agent_id: Option<AgentId>,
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
    /// Every task it was said to wait for, finished ones too, in the order said.
    #[serde(default)]
    pub waits_on: Vec<Task>,
    /// Whether it is put off until someone takes it up again.
    #[serde(default)]
    pub put_off: bool,
}

/// A brief and a note are text agents are told and write: each shows only how long it is.
impl std::fmt::Debug for TaskDetail {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TaskDetail")
            .field("id", &self.id)
            .field("short_id", &self.short_id)
            .field("title", &self.title)
            .field("state", &self.state)
            .field("owner_agent_id", &self.owner_agent_id)
            .field("parent_task_id", &self.parent_task_id)
            .field("parent_short_id", &self.parent_short_id)
            .field("brief", &self.brief.len())
            .field("note", &self.note.as_ref().map(String::len))
            .field("assignments", &self.assignments)
            .field("subtasks", &self.subtasks)
            .field("notes", &self.notes)
            .field("project", &self.project)
            .field("waits_on", &self.waits_on)
            .field("put_off", &self.put_off)
            .finish()
    }
}

/// An agent given a role on a task.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "Grant", rename_all = "camelCase")]
pub struct Grant {
    pub agent_id: AgentRef,
    pub role: Role,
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
    #[cfg_attr(feature = "schema", schemars(with = "Grant"))]
    pub assign: Option<Grant>,
}

/// A brief is text an agent is told: it shows only how long it is.
impl std::fmt::Debug for CreateTaskRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CreateTaskRequest")
            .field("idempotency_key", &self.idempotency_key)
            .field("title", &self.title)
            .field("brief", &self.brief.len())
            .field("parent_task_id", &self.parent_task_id)
            .field("assign", &self.assign)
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
    /// Null when the request assigned no one.
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<AssignmentId>")
    )]
    pub assignment_id: Option<AssignmentId>,
    #[cfg_attr(feature = "schema", schemars(with = "Vec<crate::schema::EventId>"))]
    pub event_ids: Vec<u64>,
}

/// `POST /v1/tasks/:id/assign`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "AssignTaskRequest", rename_all = "camelCase")]
pub struct AssignTaskRequest {
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::IdempotencyKey"))]
    pub idempotency_key: String,
    pub agent_id: AgentRef,
    pub role: Role,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "AssignTaskResponse", rename_all = "camelCase")]
pub struct AssignTaskResponse {
    pub assignment_id: AssignmentId,
    #[cfg_attr(feature = "schema", schemars(with = "Vec<crate::schema::EventId>"))]
    pub event_ids: Vec<u64>,
}

/// `POST /v1/tasks/:id/unassign`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "UnassignTaskRequest", rename_all = "camelCase")]
pub struct UnassignTaskRequest {
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::IdempotencyKey"))]
    pub idempotency_key: String,
    #[cfg_attr(feature = "schema", schemars(with = "crate::ids::AssignmentId"))]
    pub assignment_id: String,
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
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "bool"))]
    pub handoff: Option<bool>,
}

/// A note is text an agent wrote: it shows only how long it is.
impl std::fmt::Debug for AddTaskNoteRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AddTaskNoteRequest")
            .field("idempotency_key", &self.idempotency_key)
            .field("text", &self.text.len())
            .field("handoff", &self.handoff)
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "TaskCommandResponse", rename_all = "camelCase")]
pub struct TaskCommandResponse {
    #[cfg_attr(feature = "schema", schemars(with = "Vec<crate::schema::EventId>"))]
    pub event_ids: Vec<u64>,
}

/// A new agent to launch for a delegated task.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "Launch")]
pub struct Launch {
    pub harness: HarnessId,
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    /// Where the agent starts: the delegating agent's own directory or one under it, judged by
    /// where it leads, and refused (403) anywhere else. Without it, that agent's own directory.
    #[cfg_attr(feature = "schema", schemars(with = "String", length(min = 1)))]
    pub cwd: Option<String>,
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "AgentName"))]
    pub name: Option<AgentName>,
    /// The launcher to start it through, as a launch's `launcher`. One that no person has started an
    /// agent through, or that changed since one last did, is refused (403).
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "LauncherName"))]
    pub launcher: Option<LauncherName>,
}

/// `POST /v1/tasks/delegate`: a subtask given to an agent named, or to one launched for it.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[cfg_attr(feature = "schema", schemars(extend("x-bazhen-check" = "agentOrLaunch")))]
#[serde(remote = "DelegateTaskRequest", rename_all = "camelCase")]
pub struct DelegateTaskRequest {
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::IdempotencyKey"))]
    pub idempotency_key: String,
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::short_ids::Named<crate::ids::kind::Task>")
    )]
    pub from_task_id: Option<String>,
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "AgentRef"))]
    pub agent_id: Option<AgentRef>,
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "Launch"))]
    pub launch: Option<Launch>,
    #[serde(default)]
    pub role: Role,
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::NewTaskTitle"))]
    pub title: String,
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::NewTaskBrief"))]
    pub brief: String,
}

/// A brief is text an agent is told: it shows only how long it is.
impl std::fmt::Debug for DelegateTaskRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DelegateTaskRequest")
            .field("idempotency_key", &self.idempotency_key)
            .field("from_task_id", &self.from_task_id)
            .field("agent_id", &self.agent_id)
            .field("launch", &self.launch)
            .field("role", &self.role)
            .field("title", &self.title)
            .field("brief", &self.brief.len())
            .finish()
    }
}

/// `POST /v1/escalations`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "EscalateRequest", rename_all = "camelCase")]
pub struct EscalateRequest {
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::IdempotencyKey"))]
    pub idempotency_key: String,
    #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 2000), extend("x-bazhen-transform" = "trim")))]
    pub summary: String,
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::short_ids::Named<crate::ids::kind::Task>")
    )]
    pub task_id: Option<String>,
    /// What kind of question it is, in a word its asker chose, as `plan`. The daemon compares it
    /// and never reads it.
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(
        feature = "schema",
        schemars(with = "String", regex(pattern = "^[a-z][a-z0-9-]{0,31}$"))
    )]
    pub name: Option<String>,
}

/// A summary is what an agent asks: it shows only how long it is.
impl std::fmt::Debug for EscalateRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EscalateRequest")
            .field("idempotency_key", &self.idempotency_key)
            .field("summary", &self.summary.len())
            .field("task_id", &self.task_id)
            .field("name", &self.name)
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "EscalateResponse", rename_all = "camelCase")]
pub struct EscalateResponse {
    /// The question, which its answer names.
    pub attention_id: AttentionId,
    /// The agent asked first; left out when the human was asked at once.
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "AgentId"))]
    pub asked_agent_id: Option<AgentId>,
    /// Why the human was asked at once, in words for the asker, where it could have asked otherwise.
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub why: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "SentTo", rename_all = "camelCase")]
pub struct SentTo {
    pub agent_id: AgentId,
    pub message_id: MessageId,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "Skipped", rename_all = "camelCase")]
pub struct Skipped {
    pub agent_id: AgentId,
    pub reason: String,
}

/// `POST /v1/tasks/:id/messages`: the body each of the task's assignees but the sender is sent,
/// under one key for them all. Its own type, though it reads as a message to one agent does, so
/// its schema, edge check and fixtures are its own.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "BroadcastMessageRequest", rename_all = "camelCase")]
pub struct BroadcastMessageRequest {
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::IdempotencyKey"))]
    pub idempotency_key: String,
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::MessageBody"))]
    pub body: String,
}

/// A message's body is mail: it shows only how long it is.
impl std::fmt::Debug for BroadcastMessageRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BroadcastMessageRequest")
            .field("idempotency_key", &self.idempotency_key)
            .field("body", &self.body.len())
            .finish()
    }
}

/// `POST /v1/tasks/:id/messages`: one message to each of the task's assignees but the sender.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "BroadcastMessageResponse", rename_all = "camelCase")]
pub struct BroadcastMessageResponse {
    pub sent: Vec<SentTo>,
    /// Assignees that take no mail now.
    pub skipped: Vec<Skipped>,
    #[cfg_attr(feature = "schema", schemars(with = "Vec<crate::schema::EventId>"))]
    pub event_ids: Vec<u64>,
}

crate::object::objects!(
    Task,
    Assignment,
    TaskNote,
    TaskDetail,
    Grant,
    CreateTaskRequest,
    CreateTaskResponse,
    AssignTaskRequest,
    AssignTaskResponse,
    UnassignTaskRequest,
    FinishTaskRequest,
    AddTaskNoteRequest,
    TaskCommandResponse,
    Launch,
    DelegateTaskRequest,
    EscalateRequest,
    EscalateResponse,
    SentTo,
    Skipped,
    BroadcastMessageRequest,
    BroadcastMessageResponse,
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
                "role": null,
                "text": "export TOKEN=s3cret",
                "handoff": false,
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
                "ownerAgentId": null,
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
    fn adding_a_note_shows_how_long_it_is_but_never_the_text() {
        let value: AddTaskNoteRequest =
            serde_json::from_str(r#"{"idempotencyKey": "k1", "text": "export TOKEN=s3cret"}"#)
                .unwrap();
        hides_the_secret(&value, &["text: 19", "idempotency_key"]);
    }

    #[test]
    fn a_delegation_shows_how_long_its_brief_is_but_never_the_brief() {
        let value: DelegateTaskRequest = serde_json::from_str(
            r#"{
                "idempotencyKey": "k1",
                "agentId": "agent_0190c3b2a1d47a3b8c1d2e3f4a5b6c7d",
                "title": "Port events",
                "brief": "export TOKEN=s3cret"
            }"#,
        )
        .unwrap();
        hides_the_secret(&value, &["brief: 19", "Port events"]);
    }

    #[test]
    fn an_escalation_shows_how_long_its_summary_is_but_never_the_summary() {
        let value: EscalateRequest =
            serde_json::from_str(r#"{"idempotencyKey": "k1", "summary": "export TOKEN=s3cret"}"#)
                .unwrap();
        hides_the_secret(&value, &["summary: 19", "idempotency_key"]);
    }

    #[test]
    fn a_broadcast_shows_how_long_its_body_is_but_never_the_body() {
        let value: BroadcastMessageRequest =
            serde_json::from_str(r#"{"idempotencyKey": "k1", "body": "export TOKEN=s3cret"}"#)
                .unwrap();
        hides_the_secret(&value, &["body: 19", "idempotency_key"]);
    }
}
