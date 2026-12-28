//! An agent's message to one on another computer. It is kept here before the sender is answered,
//! and goes there as soon as a line stands.

use bazhen_protocol::away::{AwayAgent, MAIL_AGENTS_MAX};
use bazhen_protocol::ids::AgentId;
use bazhen_protocol::mail::{SendMessageRequest, SendMessageResponse};
use bazhen_protocol::names::{AgentName, AgentRef, ComputerName};
use bazhen_store::{Named, NewAway, OnceError, Writer as StoreWriter};
use serde::Serialize;

use super::Lines;
use crate::mail::{CLOSED_CALLER, Sending};
use crate::routes::Shared;

/// The most agents a refusal names.
const NAMED_MAX: usize = 20;

/// The request an agent's send to another computer is kept for under its key.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct KeptAwaySend<'a> {
    caller: &'a str,
    on: &'a str,
    agent: &'a str,
    body: &'a str,
}

/// Keeps `request`, `caller`'s message to the agent `reference` names on the computer `on`, until
/// that computer has it.
///
/// # Errors
///
/// [`Sending`]: a caller that is no agent, as nothing on a line can say the human wrote; a computer
/// that isn't there; or an agent that isn't, where a line stands to ask. Nothing is kept then.
pub(crate) async fn send(
    shared: &Shared,
    caller: Option<AgentId>,
    reference: String,
    on: ComputerName,
    request: SendMessageRequest,
) -> Result<SendMessageResponse, Sending> {
    let caller = caller.ok_or(Sending::HumanAway)?;
    let Ok(to) = AgentRef::parse(&reference) else {
        return Err(Sending::Unnamed(reference));
    };
    let lines = shared.lines.clone();
    let here = super::called(shared);
    shared
        .store
        .run(move |store| {
            // Flushed as it commits: once the agent is told it is sent, a power cut can't lose it.
            store.write_durable(|w| sent(w, &lines, here, &caller, (&to, &on), &request))
        })
        .await
        .map_err(|err| Sending::Internal(err.to_string()))?
}

fn sent(
    w: &StoreWriter<'_>,
    lines: &Lines,
    here: Option<ComputerName>,
    caller: &AgentId,
    (to, on): (&AgentRef, &ComputerName),
    request: &SendMessageRequest,
) -> Result<SendMessageResponse, Sending> {
    let key = &request.idempotency_key;
    let kept = serde_json::to_string(&KeptAwaySend {
        caller: caller.as_str(),
        on: on.as_str(),
        agent: to.as_str(),
        body: &request.body,
    })
    .map_err(OnceError::from)?;
    if let Some(prior) = w.replay(key, &kept)? {
        return Ok(prior);
    }
    let open = w
        .reads()
        .agent_state(caller.as_str())?
        .is_some_and(|state| !CLOSED_CALLER.contains(&state.as_str()));
    if !open {
        return Err(Sending::NoAgent(format!("no agent {caller} that is open")));
    }
    let (computer, on) = match w.reads().computers_named(here)?.named(on) {
        Named::Computer(computer, on) => (computer, on),
        // Answering one that dialled in and goes by that name, while its line stands.
        Named::NeverReached {
            on,
            by_itself: Some(computer),
        } if lines.agents(&computer).is_some() => (computer, on),
        Named::NeverReached { on, .. } => {
            return Err(Sending::NotAway(format!(
                "{on} was connected, but no Bazhen has answered there yet, so it takes no messages"
            )));
        }
        Named::Nothing(names) if names.is_empty() => {
            return Err(Sending::NotAway(format!(
                "no computer {on}: no other computer is connected to this one"
            )));
        }
        Named::Nothing(names) => {
            let names: Vec<&str> = names.iter().map(ComputerName::as_str).collect();
            return Err(Sending::NotAway(format!(
                "no computer {on}. Known: {}",
                names.join(", ")
            )));
        }
    };
    // With no line up nobody can say who is open there, so the message is kept, for the agent that
    // had the name last where that is known, and its sender told later if it isn't taken.
    let agent = match lines.agents(&computer) {
        Some(agents) => known(&agents, to, &on)?,
        None => lines.last_said(&computer).and_then(|agents| {
            let mut agents = agents.iter();
            agents.find(|agent| super::is(agent, to)).cloned()
        }),
    };
    let (message_id, event) = w.send_away(&NewAway {
        from: caller,
        computer: &computer,
        on: &on,
        to,
        agent: agent.as_ref(),
        text: &request.body,
    })?;
    let response = SendMessageResponse {
        message_id,
        event_ids: vec![event],
    };
    w.answered(key, &kept, &response)?;
    // Before the sender is answered: what it asks next finds the computer being tried.
    lines.written_to(&computer);
    Ok(response)
}

/// The one of `agents`, those open on the computer `on`, that `to` names. None where there are more
/// than a line says, and `to` may be among the rest.
fn known(
    agents: &[AwayAgent],
    to: &AgentRef,
    on: &ComputerName,
) -> Result<Option<AwayAgent>, Sending> {
    if let Some(agent) = agents.iter().find(|agent| super::is(agent, to)) {
        return Ok(Some(agent.clone()));
    }
    if agents.len() >= MAIL_AGENTS_MAX {
        return Ok(None);
    }
    let mut open: Vec<&str> = agents
        .iter()
        .take(NAMED_MAX)
        .map(|agent| {
            let name = agent.name.as_ref().map(AgentName::as_str);
            name.unwrap_or(agent.id.as_str())
        })
        .collect();
    let more = agents.len().saturating_sub(NAMED_MAX);
    let more = match more {
        0 => String::new(),
        more => format!(" and {more} more"),
    };
    if open.is_empty() {
        open.push("none");
    }
    Err(Sending::NotAway(format!(
        "{on} has no open agent {to}. Open there: {}{more}",
        open.join(", ")
    )))
}
