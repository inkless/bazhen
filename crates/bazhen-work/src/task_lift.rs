//! Moves each subtask whose owner no longer holds it up to its parent's owner, in the write that
//! stranded it: a finish's, a reopening's, a close's, and once at start for what a store was left
//! holding.

use bazhen_daemon::layer::{AppendError, HookError, LayerTx, Undelivered};
use bazhen_protocol::agents::AgentState;
use bazhen_protocol::ids::AgentId;
use bazhen_protocol::tasks::AssignmentEndReason;

use crate::attention::ESCALATION;
use crate::store::task_events::{end_assignments, end_descendants};
use crate::store::task_reads::{Stranded, TaskReadError, TaskReads};
use crate::store::task_verbs::change_owner;
use crate::task_mail::{fell_to_the_human, line_ended_mail, owned_mail};
use crate::telling::{Tell, reachable, tell, tell_each};

/// Why a lift wrote nothing.
#[derive(Debug, thiserror::Error)]
pub(crate) enum LiftError {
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

/// What a lift did.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Lifted {
    /// The owner changes, and the mail that told the new owners.
    pub(crate) event_ids: Vec<u64>,
    /// It stopped at its bound with subtasks still stranded, which no tree of tasks can leave.
    pub(crate) outran: bool,
}

/// Moves every stranded subtask up a level, and again, until none is left, mailing each new
/// owner, as the doing of whoever `tx` writes for. A move can strand the level below, but each
/// pass lifts one level, so it ends within as many passes as there are open tasks, and one more
/// finds none left.
///
/// # Errors
///
/// [`LiftError`]: a read or an append that failed, or mail refused other than for an agent that
/// takes none now; the write is rolled back then.
pub(crate) fn lift_stranded(tx: &LayerTx<'_>) -> Result<Lifted, LiftError> {
    let bound = TaskReads(tx).open_task_count()?.saturating_add(1);
    let mut event_ids = Vec::new();
    let ended = passes(bound, || {
        let stranded = TaskReads(tx).stranded()?;
        for lifted in &stranded {
            event_ids.extend(lift(tx, lifted)?);
        }
        Ok::<_, LiftError>(!stranded.is_empty())
    })?;
    Ok(Lifted {
        event_ids,
        outran: !ended,
    })
}

/// Runs `pass` until a pass does nothing, at most `bound` times; answers whether one did nothing.
fn passes<E>(bound: u64, mut pass: impl FnMut() -> Result<bool, E>) -> Result<bool, E> {
    for _ in 0..bound {
        if !pass()? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Moves one subtask up. An owner that is gone can't take it, so it falls to the human rather
/// than up a tree whose other owners' standing nothing has checked, and the agent that delegated
/// it is escalated to the human.
fn lift(tx: &LayerTx<'_>, lifted: &Stranded) -> Result<Vec<u64>, LiftError> {
    let task = TaskReads(tx)
        .task(&lifted.task_id)?
        .ok_or_else(|| LiftError::NoTask(lifted.task_id.to_string()))?;
    let owner = match &lifted.owner_agent_id {
        Some(owner) if reachable(tx, owner)? => Some(owner.clone()),
        _ => None,
    };
    let delegated_from = owner.as_ref().and(lifted.delegated_from.clone());
    let moved = change_owner(tx, &lifted.task_id, owner.clone(), delegated_from)?;
    let mut event_ids = vec![moved];
    match owner {
        Some(owner) => {
            let to = vec![Tell {
                body: owned_mail(&task),
                agent: owner,
            }];
            event_ids.extend(tell(tx, moved, to, None)?);
        }
        None => {
            if let Some(previous) = &task.owner_agent_id {
                let raised = tx.raise(ESCALATION, previous, &fell_to_the_human(&task, previous))?;
                tx.execute(
                    "INSERT INTO escalations (attention_id, task_id, fell) VALUES (?, ?, 1)",
                    (raised.as_str(), task.id.as_str()),
                )?;
            }
        }
    }
    Ok(event_ids)
}

/// Ends what agent `agent` held when it ended, by event `ended`, closed or failed to start: its
/// assignments, and those granted under them, however deep. Each agent whose line that ends is
/// told so, then what the end stranded is lifted, all in the write that recorded the end, so no
/// restart between them leaves a subtask stranded or an agent untold. A lift that outruns its
/// bound keeps what it lifted.
///
/// # Errors
///
/// [`LiftError`]; the core undoes what the hook wrote, logs it, and the end goes ahead.
pub(crate) fn on_close(
    tx: &LayerTx<'_>,
    agent: &AgentId,
    ended: u64,
) -> Result<Vec<u64>, HookError> {
    let reason = AssignmentEndReason::AgentClosed.as_str();
    end_assignments(tx, ended, "agent_session_id", agent.as_str(), reason)?;
    end_descendants(tx, ended)?;
    let mut to = Vec::new();
    for under in TaskReads(tx).ended_under(ended)? {
        let task = TaskReads(tx)
            .task(&under.task_id)?
            .ok_or_else(|| LiftError::NoTask(under.task_id.to_string()))?;
        to.push(Tell {
            body: line_ended_mail(&task),
            agent: under.agent_id,
        });
    }
    let mut event_ids = tell(tx, ended, to, None).map_err(LiftError::from)?;
    let lifted = lift_stranded(tx)?;
    if lifted.outran {
        tracing::warn!("bazhen: subtasks are still stranded after an end lifted every level");
    }
    event_ids.extend(lifted.event_ids);
    Ok(event_ids)
}

/// Ends what agents that have ended still hold, as their end would have had its hook not failed:
/// their assignments, and those granted under them, as of the newest event, telling each agent
/// whose line that ends. What it strands, the start's lift lifts. It finds nothing to end once it
/// has run, so each start runs it again to no effect.
///
/// # Errors
///
/// [`LiftError`].
fn end_held_by_the_ended(tx: &LayerTx<'_>) -> Result<(), LiftError> {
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
        return Ok(());
    }
    let event = tx.reads().latest_event_id()?;
    let mut held = Vec::new();
    for agent in &ended {
        held.extend(
            TaskReads(tx)
                .active_assignments_of(agent)?
                .into_iter()
                .map(|a| a.id),
        );
    }
    let under = TaskReads(tx).active_under(&held)?;
    let reason = AssignmentEndReason::AgentClosed.as_str();
    for agent in &ended {
        end_assignments(tx, event, "agent_session_id", agent.as_str(), reason)?;
    }
    end_descendants(tx, event)?;
    // Keyed by the assignment that ends, which ends once: the newest event may be one an
    // earlier write told an agent about, under a key of its own `tell` would use again.
    let mut to = Vec::new();
    for under in under {
        let task = TaskReads(tx)
            .task(&under.task_id)?
            .ok_or_else(|| LiftError::NoTask(under.task_id.to_string()))?;
        to.push((
            format!("sweep:{}:{}", under.agent_id, under.id),
            Tell {
                body: line_ended_mail(&task),
                agent: under.agent_id,
            },
        ));
    }
    tell_each(tx, to)?;
    Ok(())
}

/// Lifts what the store was left holding stranded, before the daemon takes any command: by a
/// daemon that stopped between writes of its own, or one that didn't lift in each. Its mail goes
/// once the start's write commits. A lift that outruns its bound is logged, and what it lifted is
/// kept.
///
/// # Errors
///
/// [`LiftError`]; the daemon logs it, keeps nothing the lift wrote, and starts all the same.
pub(crate) fn at_start(tx: &LayerTx<'_>) -> Result<(), HookError> {
    end_held_by_the_ended(tx)?;
    if lift_stranded(tx)?.outran {
        tracing::warn!("bazhen: subtasks are still stranded after lifting every level");
    }
    Ok(())
}

#[cfg(test)]
mod tests;
