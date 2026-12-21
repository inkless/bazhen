//! Mail the task verbs and the lift send agents, in Bazhen's own words, in the write that did what
//! it tells.

use bazhen_daemon::layer::{GONE, LayerTx, Undelivered};
use bazhen_protocol::ids::AgentId;
use bazhen_store::Gated;

/// Mail a verb sends one agent.
pub(crate) struct Tell {
    pub(crate) agent: AgentId,
    pub(crate) body: String,
}

/// Mails each agent but the caller its body, in `tx`, about event `about`, the one it tells of: a
/// retry of the verb replays its answer and sends nothing again, and a later write that tells the
/// same agent the same thing tells it again, as its event is another; so does one write that tells
/// an agent twice. An agent that can't take
/// mail now, gone or never there, goes untold: what it is told of happened all the same, and the
/// dashboard shows it. Mail past the limit refuses the write, whoever it is for.
///
/// # Errors
///
/// [`Undelivered`] for any refusal but an agent that takes no mail now.
pub(crate) fn tell(
    tx: &LayerTx<'_>,
    about: u64,
    to: Vec<Tell>,
    caller: Option<&AgentId>,
) -> Result<Vec<u64>, Undelivered> {
    let keyed = to
        .into_iter()
        .enumerate()
        .filter(|(_, one)| caller != Some(&one.agent))
        // Its place among them too: a verb may tell one agent two things.
        .map(|(nth, one)| (format!("tell:{about}:{nth}:{}", one.agent), one))
        .collect();
    tell_each(tx, keyed)
}

/// Tells each agent its mail under the key given with it, passing over an agent gone by now;
/// answers the events that queued it. A key already used is answered as it was first, so a key
/// names one thing said to one agent, never two.
///
/// # Errors
///
/// [`Undelivered`], as [`tell`].
pub(crate) fn tell_each(
    tx: &LayerTx<'_>,
    to: Vec<(String, Tell)>,
) -> Result<Vec<u64>, Undelivered> {
    let mut event_ids = Vec::new();
    for (key, one) in to {
        match tx.deliver(&one.agent, &key, &one.body) {
            Ok(sent) => event_ids.extend(sent.event_ids),
            Err(refused) if refused.to_no_one() => {}
            Err(refused) => return Err(refused),
        }
    }
    Ok(event_ids)
}

/// Whether `agent` can still be given work: it is there, and not closing, closed or failed.
///
/// # Errors
///
/// `SQLite`'s.
pub(crate) fn reachable(gated: &Gated<'_>, agent: &AgentId) -> rusqlite::Result<bool> {
    Ok(gated
        .reads()
        .agent_state(agent.as_str())?
        .is_some_and(|state| !GONE.contains(&state.as_str())))
}
