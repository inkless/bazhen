//! An agent's exit, recorded as the daemon hears of it.

use bazhen_holder_proto::body::{ExitStatus, Exited};
use bazhen_protocol::agent_events::AgentExited;
use bazhen_protocol::ids::TerminalId;
use bazhen_store::{Actor, AgentChange, AppendError, NewEvent, Writer as StoreWriter, takes_exit};

/// The agent's process exited, as its terminal's stream told before any view hears of it
/// (`told`): recorded then, ahead of the runtime's next report, so whoever acts on the exit finds
/// the agent exited. Only the exit of the generation recorded is taken, by a terminal whose
/// state takes one; any other is the runtime's report to read. A terminal no agent runs in now
/// is no agent's.
pub(crate) fn told(
    w: &StoreWriter<'_>,
    terminal: &TerminalId,
    exit: &Exited,
) -> Result<(), AppendError> {
    exited_at(w, terminal, exit.generation.get(), &exit.status)
}

/// `told`, of the process of `generation` that ended as `status` says, however the daemon heard.
///
/// # Errors
///
/// The store can't be read or written.
pub fn exited_at(
    w: &StoreWriter<'_>,
    terminal: &TerminalId,
    generation: u64,
    status: &ExitStatus,
) -> Result<(), AppendError> {
    let Some(found) = w.reads().agent_of_terminal(terminal.as_str())? else {
        return Ok(());
    };
    if found.generation != Some(generation) || !found.terminal_state.is_some_and(takes_exit) {
        return Ok(());
    }
    w.append(&NewEvent::Agent {
        agent: found.agent_id,
        actor: Actor::System.as_str().to_owned(),
        change: AgentChange::Exited(AgentExited {
            exit: crate::stream::hub::exit_status(status),
        }),
    })?;
    Ok(())
}
