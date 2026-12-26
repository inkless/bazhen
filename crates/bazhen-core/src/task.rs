//! A task's and an assignment's lifecycles, and what may be done to a task as it stands: a task is
//! open until done or cancelled, and may be opened again; an assignment is active until it ends, for
//! whichever reason, and that end is final. The human and any agent may do any of it. The checks
//! read a [`TaskView`] the store gives, and refuse only what doesn't fit the state it is in.

use bazhen_protocol::ids::{AgentId, AssignmentId};
use bazhen_protocol::names::Role;
use bazhen_protocol::tasks::{AssignmentEndReason, AssignmentState, TaskOutcome, TaskState};

use crate::machine::InvalidTransition;
use crate::roles::RoleBook;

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

/// The state ending an assignment in `from` for `reason` leads to.
///
/// # Errors
///
/// [`InvalidTransition`] when the assignment has already ended.
pub fn next_assignment(
    from: AssignmentState,
    reason: AssignmentEndReason,
) -> Result<AssignmentState, InvalidTransition> {
    match from {
        AssignmentState::Active => Ok(AssignmentState::Ended),
        AssignmentState::Ended => Err(InvalidTransition {
            machine: "assignment",
            from: from.as_str(),
            event: reason.as_str(),
        }),
    }
}

/// Whether an assignment in `state` has ended.
pub fn assignment_is_final(state: AssignmentState) -> bool {
    state == AssignmentState::Ended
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

/// How many tasks an agent already holds a role on, which the role may limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TasksHeld(pub u64);

/// Checks that `agent` may be given the role on the task. `held` is how many tasks the agent already
/// holds that role on.
///
/// # Errors
///
/// Conflict when the task isn't open, the agent is already on it, the role is single and held, or
/// the agent holds the role on as many tasks as it may.
pub fn check_grant(
    view: &TaskView,
    agent: &AgentId,
    role: &Role,
    roles: &RoleBook,
    TasksHeld(held): TasksHeld,
) -> Result<(), TaskRefused> {
    check_open(view)?;
    if assignment_of(view, agent).is_some() {
        return Err(conflict(format!("{agent} is already assigned to the task")));
    }
    let limits = roles.rules(role);
    let key = role.as_str();
    if let Some(holder) = view
        .active
        .iter()
        .find(|a| limits.single_per_task && roles.holds(&a.role, role))
    {
        return Err(conflict(format!(
            "{} is already the task's {key}",
            holder.agent_id
        )));
    }
    if let Some(most) = limits.max_active_tasks
        && held >= most
    {
        let tasks = if held == 1 { "task" } else { "tasks" };
        return Err(conflict(format!(
            "{agent} already works on {held} {tasks} as a {key}, the most a {key} may at once: \
             finish one first"
        )));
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

/// Finishing ends the task, or, for a worker while others are on it, only the worker's own part.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Finish<'v> {
    Task,
    Assignment(&'v ActiveAssignment),
}

/// Whether everyone else still on the task was given their part under `own`, however far down, and
/// so leaves with it.
fn is_last(view: &TaskView, own: &ActiveAssignment) -> bool {
    let giver = |a: &&ActiveAssignment| {
        let parent = a.parent_assignment_id.as_ref()?;
        view.active.iter().find(|other| other.id == *parent)
    };
    view.active.iter().all(|a| {
        std::iter::successors(Some(a), giver)
            .take(view.active.len())
            .any(|above| above.id == own.id)
    })
}

/// What `caller` finishing the task does. Whoever asks finishes the task, except that a worker's
/// `done` completes only its own assignment while others are on the task. A task with open subtasks
/// finishes only when told to cancel them with it ([`Subtasks::CancelWithIt`]), so no subtask
/// outlives the work it was part of.
///
/// # Errors
///
/// Conflict when the task is finished, or has open subtasks it would refuse.
pub fn check_finish<'v>(
    view: &'v TaskView,
    caller: Caller<'_>,
    outcome: TaskOutcome,
    subtasks: Subtasks,
    roles: &RoleBook,
) -> Result<Finish<'v>, TaskRefused> {
    if view.state != TaskState::Open {
        return Err(conflict(format!(
            "the task is already {}",
            view.state.as_str()
        )));
    }
    let own = caller
        .filter(|agent| view.owner_agent_id.as_ref() != Some(*agent))
        .and_then(|agent| assignment_of(view, agent))
        .filter(|own| roles.rules(&own.role).grants.is_empty());
    if let Some(own) = own
        && outcome == TaskOutcome::Done
        && !is_last(view, own)
    {
        return Ok(Finish::Assignment(own));
    }
    if !view.open_subtasks.is_empty() && subtasks == Subtasks::Refuse {
        return Err(conflict(format!(
            "the task has open subtasks ({}): finish them first, or cancel them with it",
            view.open_subtasks.join(", ")
        )));
    }
    Ok(Finish::Task)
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
