//! Tasks, who is assigned them, their notes, and the commands on them.

use serde::{Deserialize, Serialize};

use crate::agents::HarnessId;
use crate::edge::is_task_title_length;
use crate::ids::{AgentId, AssignmentId, AttentionId, MessageId, TaskId};
use crate::names::{AgentName, AgentRef, Role};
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
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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

/// `GET /v1/tasks/:id`: a task with its brief, assignments, subtasks and notes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "TaskDetail", rename_all = "camelCase")]
pub struct TaskDetail {
    pub id: TaskId,
    pub title: String,
    pub state: TaskState,
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<AgentId>")
    )]
    pub owner_agent_id: Option<AgentId>,
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<TaskId>"))]
    pub parent_task_id: Option<TaskId>,
    pub brief: String,
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<String>"))]
    pub note: Option<String>,
    pub assignments: Vec<Assignment>,
    pub subtasks: Vec<Task>,
    #[serde(default)]
    pub notes: Vec<TaskNote>,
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
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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
    #[cfg_attr(feature = "schema", schemars(with = "crate::ids::TaskId"))]
    pub parent_task_id: Option<String>,
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "Grant"))]
    pub assign: Option<Grant>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "CreateTaskResponse", rename_all = "camelCase")]
pub struct CreateTaskResponse {
    pub task_id: TaskId,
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
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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

/// `POST /v1/tasks/:id/notes`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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
}

/// `POST /v1/tasks/delegate`: a subtask given to an agent named, or to one launched for it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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
    #[cfg_attr(feature = "schema", schemars(with = "crate::ids::TaskId"))]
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

/// `POST /v1/escalations`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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
    #[cfg_attr(feature = "schema", schemars(with = "crate::ids::TaskId"))]
    pub task_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "EscalateResponse", rename_all = "camelCase")]
pub struct EscalateResponse {
    pub attention_id: AttentionId,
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
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "BroadcastMessageRequest", rename_all = "camelCase")]
pub struct BroadcastMessageRequest {
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::IdempotencyKey"))]
    pub idempotency_key: String,
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::MessageBody"))]
    pub body: String,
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
