//! A task's and an assignment's lifecycles, and who may do what to a task: a task is open until
//! done or cancelled, and may be opened again; an assignment is active until it ends, for
//! whichever reason, and that end is final. The checks read a [`TaskView`] the store gives, and
//! either refuse the command or say what it acts from.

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
    /// Whether the owner still holds what made it the owner. A subtask an agent delegated is its
    /// owner's only while the assignment it was delegated under is active, or, delegated as the
    /// parent's owner, while it still owns the parent; until it moves up, it gives no authority.
    pub owner_holds: bool,
    pub active: Vec<ActiveAssignment>,
    /// Its subtasks still open, each as people call it, which keep it from finishing unless they are
    /// cancelled with it.
    pub open_subtasks: Vec<String>,
}

/// Why a command on a task is refused: the caller may not do it, or nobody may while the task is
/// as it is.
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

fn forbidden(message: impl Into<String>) -> TaskRefused {
    TaskRefused {
        refusal: Refusal::Forbidden,
        message: message.into(),
    }
}

fn conflict(message: impl Into<String>) -> TaskRefused {
    TaskRefused {
        refusal: Refusal::Conflict,
        message: message.into(),
    }
}

/// The role an agent that owns a task grants as, without holding it.
const OWNER_GRANTS_AS: &str = "lead";

/// Whether `caller` is the task's agent owner, with the authority owning it gives.
fn owns(view: &TaskView, caller: Caller<'_>) -> bool {
    caller.is_some() && view.owner_holds && view.owner_agent_id.as_ref() == caller
}

/// The assignment a caller grants from on a task, or `None` for the human. The agent that created
/// the task grants as its lead would, without holding the role.
///
/// # Errors
///
/// Forbidden when an agent caller neither holds a role on the task that grants anything nor owns
/// it.
pub fn granting_assignment<'v>(
    view: &'v TaskView,
    caller: Caller<'_>,
    roles: &RoleBook,
) -> Result<Option<&'v ActiveAssignment>, TaskRefused> {
    let Some(agent) = caller else {
        return Ok(None);
    };
    let held: Vec<&ActiveAssignment> = view
        .active
        .iter()
        .filter(|a| a.agent_id == *agent && !roles.rules(&a.role).grants.is_empty())
        .collect();
    let strongest = held
        .iter()
        .find(|a| a.role.as_str() == OWNER_GRANTS_AS)
        .or_else(|| held.first());
    if let Some(&strongest) = strongest {
        return Ok(Some(strongest));
    }
    if owns(view, caller) {
        return Ok(None);
    }
    Err(forbidden("only the task's lead or owner can do that"))
}

/// Checks that `caller` may hand the role on from the open task, and returns what it grants from.
fn check_hand_on<'v>(
    view: &'v TaskView,
    caller: Caller<'_>,
    role: &Role,
    roles: &RoleBook,
) -> Result<Option<&'v ActiveAssignment>, TaskRefused> {
    if view.state != TaskState::Open {
        return Err(conflict(format!("the task is {}", view.state.as_str())));
    }
    let from = granting_assignment(view, caller, roles)?;
    let grantable = match (caller, from) {
        (None, _) => roles.get(role).is_some(),
        (Some(_), Some(from)) => roles.rules(&from.role).grants.contains(role),
        (Some(_), None) => roles.rules_of(OWNER_GRANTS_AS).grants.contains(role),
    };
    if !grantable {
        return Err(forbidden(format!(
            "{} can't make an agent {}",
            caller_name(caller),
            role.as_str()
        )));
    }
    Ok(from)
}

/// Checks that the agent may delegate part of `parent` as a subtask, with the role, and returns
/// the assignment the subtask's assignee is delegated from. Its authority comes from the parent:
/// the subtask is new and the delegating agent owns it, which would otherwise let a worker hand
/// on what it was given.
///
/// # Errors
///
/// Conflict when the parent isn't open; forbidden when the agent may not hand the role on from it.
pub fn check_delegate(
    parent: &TaskView,
    caller: &AgentId,
    role: &Role,
    roles: &RoleBook,
) -> Result<Option<AssignmentId>, TaskRefused> {
    Ok(check_hand_on(parent, Some(caller), role, roles)?.map(|from| from.id.clone()))
}

/// How many tasks an agent already holds a role on, which the role may limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TasksHeld(pub u64);

/// Checks that `caller` may give `agent` the role on the task, and returns the assignment the new
/// one is delegated from: `None` when the human or the task's owner grants it. `held` is how many
/// tasks the agent already holds that role on.
///
/// # Errors
///
/// Forbidden when the caller may not hand the role on; conflict when the task isn't open, the
/// agent is already on it, the role is single and held, or the agent holds the role on as many
/// tasks as it may.
pub fn check_grant(
    view: &TaskView,
    caller: Caller<'_>,
    agent: &AgentId,
    role: &Role,
    roles: &RoleBook,
    TasksHeld(held): TasksHeld,
) -> Result<Option<AssignmentId>, TaskRefused> {
    let from = check_hand_on(view, caller, role, roles)?;
    if view.active.iter().any(|a| a.agent_id == *agent) {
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
    Ok(from.map(|from| from.id.clone()))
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

/// What `caller` finishing the task does. The human, its owner or its lead
/// finishes the task, except that only the human cancels a task the human owns; a worker's
/// `done` finishes it too once no one else is on it, and until then completes only its own
/// assignment. A task with open subtasks finishes only when told to cancel them with it
/// ([`Subtasks::CancelWithIt`]), which a worker can't, so no subtask outlives the work it was
/// part of.
///
/// # Errors
///
/// Conflict when the task is finished, or has open subtasks it would refuse; forbidden when an
/// agent cancels the human's task, or the caller neither runs the task nor finishes its own part.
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
    if outcome == TaskOutcome::Cancelled && view.owner_agent_id.is_none() && caller.is_some() {
        return Err(forbidden("the human's task: only the human cancels it"));
    }
    let mine: Vec<&ActiveAssignment> = view
        .active
        .iter()
        .filter(|a| Some(&a.agent_id) == caller)
        .collect();
    let runs_it = caller.is_none()
        || owns(view, caller)
        || mine.iter().any(|a| !roles.rules(&a.role).grants.is_empty());
    let (cancels, way_out) = if runs_it {
        (
            subtasks == Subtasks::CancelWithIt,
            "finish them first, or cancel them with it",
        )
    } else {
        match mine.first() {
            Some(&own) if outcome == TaskOutcome::Done => {
                if !is_last(view, own) {
                    return Ok(Finish::Assignment(own));
                }
            }
            _ => {
                return Err(forbidden(format!(
                    "only its owner, lead or the human can mark the task {}",
                    outcome.as_str()
                )));
            }
        }
        (
            false,
            "wait until they are finished, or ask whoever owns them to finish or cancel them",
        )
    };
    if !view.open_subtasks.is_empty() && !cancels {
        return Err(conflict(format!(
            "the task has open subtasks ({}): {way_out}",
            view.open_subtasks.join(", ")
        )));
    }
    Ok(Finish::Task)
}

/// Checks that `caller` may start an agent in the task's worktree: the human, or its owner.
///
/// # Errors
///
/// Forbidden for anyone else.
pub fn check_start_in_worktree(view: &TaskView, caller: Caller<'_>) -> Result<(), TaskRefused> {
    if caller.is_some() && !owns(view, caller) {
        return Err(forbidden(
            "only its owner or the human can start another agent in the task's worktree",
        ));
    }
    Ok(())
}

/// Checks that `caller` may note the open task: the human, its owner, or an agent on it.
///
/// # Errors
///
/// Conflict when the task isn't open; forbidden when the caller is none of those.
pub fn check_note(view: &TaskView, caller: Caller<'_>) -> Result<(), TaskRefused> {
    if view.state != TaskState::Open {
        return Err(conflict(format!("the task is {}", view.state.as_str())));
    }
    if is_of(view, caller) {
        return Ok(());
    }
    Err(forbidden(
        "only an agent on the task, its owner or the human notes it",
    ))
}

/// Checks that `caller` may link the task, open or finished, as what it links to may outlast it:
/// the human, its owner, or an agent on it.
///
/// # Errors
///
/// Forbidden when the caller is none of those.
pub fn check_link(view: &TaskView, caller: Caller<'_>) -> Result<(), TaskRefused> {
    if is_of(view, caller) {
        return Ok(());
    }
    Err(forbidden(
        "only an agent on the task, its owner or the human links it",
    ))
}

/// Whether `caller` is the human, the task's owner, or an agent on it.
fn is_of(view: &TaskView, caller: Caller<'_>) -> bool {
    let on_it = |agent: &AgentId| view.active.iter().any(|a| a.agent_id == *agent);
    caller.is_none_or(|agent| owns(view, caller) || on_it(agent))
}

/// Checks that `caller` may open the task again: the human, or the agent that owns it. One that is
/// open already may be, while nobody is on it. `parent` is the task it is part of, as people call it,
/// which must be open to hold it.
///
/// # Errors
///
/// Conflict when an agent is on the task or its parent isn't open; forbidden when the caller is
/// neither.
pub fn check_reopen(
    view: &TaskView,
    caller: Caller<'_>,
    parent: Option<(&str, TaskState)>,
) -> Result<(), TaskRefused> {
    if let Some(on) = view.active.first() {
        return Err(conflict(format!(
            "the task is open, and {} is on it",
            on.agent_id
        )));
    }
    if caller.is_some() && !owns(view, caller) {
        return Err(forbidden(
            "only its owner or the human can open the task again",
        ));
    }
    match parent {
        Some((above, state)) if state != TaskState::Open => Err(conflict(format!(
            "it is part of task {above}, which is {}: open that one again first",
            state.as_str()
        ))),
        _ => Ok(()),
    }
}

fn caller_name(caller: Caller<'_>) -> String {
    caller.map_or_else(|| "the human".to_owned(), |agent| format!("agent {agent}"))
}

#[cfg(test)]
mod tests;
