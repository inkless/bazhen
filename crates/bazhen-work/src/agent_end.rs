//! Ends what an agent held when it ends, in the write that recorded the end, and once at start for
//! what a store was left holding, and tells whoever hears of each task that left with no one.

use bazhen_daemon::layer::{AppendError, HookError, LayerTx, Undelivered};
use bazhen_protocol::agents::AgentState;
use bazhen_protocol::ids::AgentId;
use bazhen_protocol::tasks::{Assignment, AssignmentEndReason};

use crate::store::task_events::end_assignments;
use crate::store::task_reads::{TaskReadError, TaskReads};
use crate::task_mail::{Agent, abandoned_mail};
use crate::task_verbs::{hearers, name_of};
use crate::telling::{Tell, tell_each};

/// Why an end wrote nothing.
#[derive(Debug, thiserror::Error)]
pub(crate) enum EndError {
    #[error(transparent)]
    Read(#[from] TaskReadError),
    #[error(transparent)]
    Append(#[from] AppendError),
    #[error(transparent)]
    Undelivered(#[from] Undelivered),
    #[error(transparent)]
    Sqlite(#[from] rusqlite::Error),
    #[error("no task {0}")]
    NoTask(String),
}

/// Ends what agent `agent` held when it ended, by event `ended`, closed or failed to start: its own
/// assignments and no one else's. Whoever hears of each task that leaves with no one on it is told,
/// in the write that recorded the end, so no restart between them leaves it untold.
///
/// # Errors
///
/// [`EndError`]; the core undoes what the hook wrote, logs it, and the end goes ahead.
pub(crate) fn on_close(
    tx: &LayerTx<'_>,
    agent: &AgentId,
    ended: u64,
) -> Result<Vec<u64>, HookError> {
    let held = TaskReads(tx).active_assignments_of(agent)?;
    let reason = AssignmentEndReason::AgentClosed.as_str();
    end_assignments(tx, ended, "agent_session_id", agent.as_str(), reason)?;
    Ok(tell_hearers(tx, &held)?)
}

/// Tells whoever hears of each task of `held`, assignments their agents' end ended, that no one is
/// on it, where no one is: they may be waiting for the task, and no one else would say. One that
/// closed the agent itself knows. Told once: what ended isn't held at the next start. The key is of
/// the agent, the task and who is told, as each hearer's mail needs one of its own. It is clear of
/// the event's keys `tell` uses, which the same write may have used for the same agent.
///
/// # Errors
///
/// [`EndError`].
fn tell_hearers(tx: &LayerTx<'_>, held: &[Assignment]) -> Result<Vec<u64>, EndError> {
    let mut to = Vec::new();
    for on in held {
        let agent = &on.agent_id;
        let task = TaskReads(tx)
            .task(&on.task_id)?
            .ok_or_else(|| EndError::NoTask(on.task_id.to_string()))?;
        if TaskReads(tx).anyone_on(&task.id)? {
            continue;
        }
        let state = tx.reads().agent_state(agent.as_str())?;
        let failed = state.as_deref() == Some(AgentState::Failed.as_str());
        let name = name_of(tx, Some(agent))?;
        let named = Agent {
            id: agent,
            name: &name,
        };
        for hearer in hearers(TaskReads(tx), &task)? {
            if tx.reads().closed_by(agent, &hearer)? {
                continue;
            }
            to.push((
                format!("abandoned:{agent}:{}:{hearer}", task.id),
                Tell {
                    body: abandoned_mail(&task, named, failed),
                    agent: hearer,
                },
            ));
        }
    }
    Ok(tell_each(tx, to)?)
}

/// Ends what agents that have ended still hold, as their end would have had its hook not failed, as
/// of the newest event. It finds nothing to end once it has run, so each start runs it again to no
/// effect. Answers what those agents held.
///
/// # Errors
///
/// [`EndError`].
fn end_held_by_the_ended(tx: &LayerTx<'_>) -> Result<Vec<Assignment>, EndError> {
    let holders: Vec<String> = tx.query_map(
        "SELECT DISTINCT agent_session_id FROM assignments WHERE state = 'active'",
        (),
        |row| row.get(0),
    )?;
    let gone = [AgentState::Closed, AgentState::Failed].map(AgentState::as_str);
    let mut ended = Vec::new();
    for holder in holders {
        let state = tx.reads().agent_state(&holder)?;
        if state.is_some_and(|state| gone.contains(&state.as_str()))
            && let Some(agent) = AgentId::parse(&holder)
        {
            ended.push(agent);
        }
    }
    if ended.is_empty() {
        return Ok(Vec::new());
    }
    let event = tx.reads().latest_event_id()?;
    let mut held = Vec::new();
    for agent in &ended {
        held.extend(TaskReads(tx).active_assignments_of(agent)?);
    }
    let reason = AssignmentEndReason::AgentClosed.as_str();
    for agent in &ended {
        end_assignments(tx, event, "agent_session_id", agent.as_str(), reason)?;
    }
    Ok(held)
}

/// Ends what agents that have ended still hold, before the daemon takes any command, and tells
/// whoever hears of those tasks. Its mail goes once the start's write commits.
///
/// # Errors
///
/// [`EndError`]; the daemon logs it, keeps nothing this wrote, and starts all the same.
pub(crate) fn at_start(tx: &LayerTx<'_>) -> Result<(), HookError> {
    let held = end_held_by_the_ended(tx)?;
    tell_hearers(tx, &held)?;
    Ok(())
}
