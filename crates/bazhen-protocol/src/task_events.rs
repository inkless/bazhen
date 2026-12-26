//! The payloads of the `task.*` events after `task.created`, and of the `assignment.*` ones, in
//! the order the TypeScript daemon wrote them: a key zod's schema marks nullable is written null.

use serde::{Deserialize, Serialize};

use crate::ids::{AgentId, AssignmentId, LinkId, TaskId};
use crate::names::Role;
use crate::tasks::{AssignmentEndReason, TaskOutcome};

/// The payload of `task.finished`, which ends every active assignment on the task.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "TaskFinished")]
pub struct TaskFinished {
    pub outcome: TaskOutcome,
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<String>"))]
    pub note: Option<String>,
}

/// A note is text an agent wrote: it shows only how long it is.
impl std::fmt::Debug for TaskFinished {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TaskFinished")
            .field("outcome", &self.outcome)
            .field("note", &self.note.as_ref().map(String::len))
            .finish()
    }
}

/// The payload of `task.reopened`: a finished task open again, who gives it out from then on, and
/// what they said to change. The assignment that gives it back is an event of its own.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "OpenedAgain", rename_all = "camelCase")]
pub struct OpenedAgain {
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<AgentId>")
    )]
    pub owner_agent_id: Option<AgentId>,
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<AssignmentId>")
    )]
    pub delegated_from: Option<AssignmentId>,
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<String>"))]
    pub note: Option<String>,
}

/// A note is text an agent may have written: it shows only how long it is.
impl std::fmt::Debug for OpenedAgain {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OpenedAgain")
            .field("owner_agent_id", &self.owner_agent_id)
            .field("delegated_from", &self.delegated_from)
            .field("note", &self.note.as_ref().map(String::len))
            .finish()
    }
}

/// The payload of `task.owner_changed`, which only an earlier daemon wrote: the task moved up to its
/// parent's owner, since what made its owner the owner ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "TaskOwnerChanged", rename_all = "camelCase")]
pub struct TaskOwnerChanged {
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<AgentId>")
    )]
    pub owner_agent_id: Option<AgentId>,
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<AssignmentId>")
    )]
    pub delegated_from: Option<AssignmentId>,
}

/// The payload of `task.noted`: a note on the task from its actor, the human or an agent.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "TaskNoted")]
pub struct TaskNoted {
    pub text: String,
    /// The role its agent held on the task then; null for the human, and for an owner on none.
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<Role>"))]
    pub role: Option<Role>,
}

/// A note is text an agent wrote: it shows only how long it is.
impl std::fmt::Debug for TaskNoted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TaskNoted")
            .field("text", &self.text.len())
            .field("role", &self.role)
            .finish()
    }
}

/// The payload of `task.set`: what the task waits for and whether it is put off, both as they
/// stand from then on, whichever of them was set.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "WaitsSet", rename_all = "camelCase")]
pub struct WaitsSet {
    pub waits_on: Vec<TaskId>,
    pub put_off: bool,
}

/// The payload of `task.unlinked`: the link `id`, at `address`, taken off the task. `task.linked` carries
/// a whole [`crate::tasks::Link`], as it stands from then on.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "LinkRemoved")]
pub struct LinkRemoved {
    pub id: LinkId,
    pub address: String,
}

/// An address may hold a token: it shows only how long it is.
impl std::fmt::Debug for LinkRemoved {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LinkRemoved")
            .field("id", &self.id)
            .field("address", &self.address.len())
            .finish()
    }
}

/// The payload of `assignment.granted`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "AssignmentGranted", rename_all = "camelCase")]
pub struct AssignmentGranted {
    pub task_id: TaskId,
    pub agent_id: AgentId,
    pub role: Role,
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<AssignmentId>")
    )]
    pub parent_assignment_id: Option<AssignmentId>,
}

/// Why an assignment was ended by its own event: taken away, or its worker's part done. A task
/// finishing or an agent closing ends assignments through its own event.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum AssignmentEndedReason {
    Unassigned,
    Completed,
}

impl AssignmentEndedReason {
    /// The end reason it is, as the assignment machine and the row name it.
    pub fn reason(self) -> AssignmentEndReason {
        match self {
            Self::Unassigned => AssignmentEndReason::Unassigned,
            Self::Completed => AssignmentEndReason::Completed,
        }
    }
}

/// The payload of `assignment.ended`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "AssignmentEnded")]
pub struct AssignmentEnded {
    pub reason: AssignmentEndedReason,
}

crate::object::objects!(
    TaskFinished,
    OpenedAgain,
    TaskOwnerChanged,
    TaskNoted,
    WaitsSet,
    LinkRemoved,
    AssignmentGranted,
    AssignmentEnded,
);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::redaction::hides_the_secret;

    #[test]
    fn a_finished_task_shows_how_long_its_note_is_but_never_the_note() {
        let value: TaskFinished =
            serde_json::from_str(r#"{"outcome": "done", "note": "export TOKEN=s3cret"}"#).unwrap();
        hides_the_secret(&value, &["note: Some(19)", "Done"]);
    }

    #[test]
    fn a_reopened_task_shows_how_long_what_to_change_is_but_never_the_text() {
        let value: OpenedAgain = serde_json::from_str(
            r#"{"ownerAgentId": null, "delegatedFrom": null, "note": "export TOKEN=s3cret"}"#,
        )
        .unwrap();
        hides_the_secret(&value, &["note: Some(19)"]);
    }

    #[test]
    fn a_task_note_shows_how_long_it_is_but_never_the_text() {
        let value: TaskNoted =
            serde_json::from_str(r#"{"text": "export TOKEN=s3cret", "role": "reviewer"}"#).unwrap();
        hides_the_secret(&value, &["text: 19"]);
    }

    #[test]
    fn a_link_taken_off_shows_how_long_its_address_is_but_never_the_address() {
        let value: LinkRemoved = serde_json::from_str(
            r#"{"id": "link_0190a1b2c3d47abc8def0123456789a1",
                "address": "https://a.example/?t=s3cret"}"#,
        )
        .unwrap();
        hides_the_secret(&value, &["address: 27"]);
    }
}
