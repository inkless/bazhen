//! A task's and an assignment's lifecycles, and what may be done to a task as it stands: a task is
//! open until done or cancelled, and may be opened again; an assignment is active until it ends, for
//! whichever reason, and that end is final. The human and any agent may do any of it. The checks
//! read a [`TaskView`] the store gives, and refuse only what doesn't fit the state it is in.

use bazhen_protocol::ids::{AgentId, AssignmentId};
use bazhen_protocol::names::Role;
use bazhen_protocol::tasks::{TaskOutcome, TaskState};

use crate::machine::InvalidTransition;

/// The state finishing a task in `from` with `outcome` leads to.
///
/// # Errors
///
/// [`InvalidTransition`] when the task is already finished.
pub fn next(from: TaskState, outcome: TaskOutcome) -> Result<TaskState, InvalidTransition> {
    match (from, outcome) {
        (TaskState::Open, TaskOutcome::Done) => Ok(TaskState::Done),
        (TaskState::Open, TaskOutcome::Cancelled) => Ok(TaskState::Cancelled),
        (TaskState::Done | TaskState::Cancelled, _) => Err(InvalidTransition {
            machine: "task",
            from: from.as_str(),
            event: outcome.as_str(),
        }),
    }
}

/// The state opening a task in `from` again leads to.
///
/// # Errors
///
/// [`InvalidTransition`] when the task is open.
pub fn reopen(from: TaskState) -> Result<TaskState, InvalidTransition> {
    match from {
        TaskState::Done | TaskState::Cancelled => Ok(TaskState::Open),
        TaskState::Open => Err(InvalidTransition {
            machine: "task",
            from: from.as_str(),
            event: "reopened",
        }),
    }
}

/// Whether a task in `state` is finished.
pub fn is_final(state: TaskState) -> bool {
    state != TaskState::Open
}

/// Who a command comes from: an agent, by its id, or the human, as `None`.
pub type Caller<'a> = Option<&'a AgentId>;

/// An assignment still active on a task.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveAssignment {
    pub id: AssignmentId,
    pub agent_id: AgentId,
    pub role: Role,
    pub parent_assignment_id: Option<AssignmentId>,
}

/// An open or finished task, with the assignments still active on it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskView {
    pub state: TaskState,
    pub owner_agent_id: Option<AgentId>,
    pub active: Vec<ActiveAssignment>,
    /// Its subtasks still open, each as people call it, which keep it from finishing unless they are
    /// cancelled with it.
    pub open_subtasks: Vec<String>,
}

/// Why a command is refused: the caller may not do it, or nobody may while things are as they are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    Forbidden,
    Conflict,
}

/// A command on a task refused, with what the caller is told.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct TaskRefused {
    pub refusal: Refusal,
    pub message: String,
}

fn conflict(message: impl Into<String>) -> TaskRefused {
    TaskRefused {
        refusal: Refusal::Conflict,
        message: message.into(),
    }
}

/// The assignment `agent` has on the task.
pub fn assignment_of<'v>(view: &'v TaskView, agent: &AgentId) -> Option<&'v ActiveAssignment> {
    view.active.iter().find(|a| a.agent_id == *agent)
}

/// Checks that `agent` may be given a part of the task.
///
/// # Errors
///
/// Conflict when the task isn't open or the agent is already on it.
pub fn check_grant(view: &TaskView, agent: &AgentId) -> Result<(), TaskRefused> {
    check_open(view)?;
    if assignment_of(view, agent).is_some() {
        return Err(conflict(format!("{agent} is already assigned to the task")));
    }
    Ok(())
}

/// Checks that the task is open.
///
/// # Errors
///
/// Conflict when it is finished.
pub fn check_open(view: &TaskView) -> Result<(), TaskRefused> {
    if view.state == TaskState::Open {
        return Ok(());
    }
    Err(conflict(format!("the task is {}", view.state.as_str())))
}

/// What finishing a task does to its open subtasks: refuses to finish over them, or cancels them
/// with it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Subtasks {
    Refuse,
    CancelWithIt,
}

/// Checks that the task may be finished. One with open subtasks finishes only when told to cancel
/// them with it ([`Subtasks::CancelWithIt`]), so no subtask outlives the work it was part of.
///
/// # Errors
///
/// Conflict when the task is finished, or has open subtasks it would refuse.
pub fn check_finish(view: &TaskView, subtasks: Subtasks) -> Result<(), TaskRefused> {
    if view.state != TaskState::Open {
        return Err(conflict(format!(
            "the task is already {}",
            view.state.as_str()
        )));
    }
    if !view.open_subtasks.is_empty() && subtasks == Subtasks::Refuse {
        return Err(conflict(format!(
            "the task has open subtasks ({}): finish them first, or cancel them with it",
            view.open_subtasks.join(", ")
        )));
    }
    Ok(())
}

/// Checks that the task may be opened again. One that is open already may be, while nobody is on it.
/// `parent` is the task it is part of, as people call it, which must be open to hold it.
///
/// # Errors
///
/// Conflict when an agent is on the task or its parent isn't open.
pub fn check_reopen(view: &TaskView, parent: Option<(&str, TaskState)>) -> Result<(), TaskRefused> {
    if let Some(on) = view.active.first() {
        return Err(conflict(format!(
            "the task is open, and {} is on it",
            on.agent_id
        )));
    }
    match parent {
        Some((above, state)) if state != TaskState::Open => Err(conflict(format!(
            "it is part of task {above}, which is {}: open that one again first",
            state.as_str()
        ))),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests;
