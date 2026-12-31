//! Giving an agent its instructions again on a session its harness's server holds
//! ([`Harness::instruct`]): one just compacted, which dropped them, or one its TUI moved to that
//! never had them.
//!
//! [`Harness::instruct`]: bazhen_harness::Harness::instruct

use bazhen_harness::{ChannelErrorKind, ServerId};
use bazhen_protocol::ids::AgentId;

use crate::agents_shared::AgentsShared;
use crate::channel::rpc::Rpc;

/// Gives `agent` its instructions on `session`, over `on`. Where they can't be, it is logged and
/// the next compaction gives them.
pub(super) async fn give(
    shared: &AgentsShared,
    server: &ServerId,
    agent: &AgentId,
    session: &str,
    on: &Rpc,
) {
    if let Err(why) = given(shared, server, agent, session, on).await {
        tracing::warn!(
            "bazhen: agent {} wasn't given its instructions again: {why}",
            agent.as_str()
        );
    }
}

/// Why they weren't given is in fixed words: an error's own may quote the request, which holds the
/// prompt.
async fn given(
    shared: &AgentsShared,
    server: &ServerId,
    agent: &AgentId,
    session: &str,
    on: &Rpc,
) -> Result<(), &'static str> {
    let Some(agents) = &shared.agents else {
        return Ok(());
    };
    let Some(harness) = agents.harnesses().at(server) else {
        return Ok(());
    };
    let id = agent.as_str().to_owned();
    let read = shared
        .store
        .run(move |store| {
            let reads = store.reads();
            Ok::<_, rusqlite::Error>((super::bound_of(reads, &id)?, reads.agent_launch(&id)?))
        })
        .await
        .map_err(|_| "the store ran no read")?
        .map_err(|_| "its launch couldn't be read")?;
    let (Some(bound), Some(launch)) = read else {
        return Ok(());
    };
    // It moved on meanwhile, and this session is no longer its own.
    if bound.session.id != session {
        return Ok(());
    }
    let prompt = agents
        .prompt_of(agent, &launch)
        .await
        .map_err(|_| "its prompt couldn't be read")?;
    if prompt.prompt.text().is_empty() {
        return Ok(());
    }
    let mut request = bound.launch;
    request.instructions = Some(prompt.prompt.text().to_owned());
    harness
        .instruct(&request, session, on)
        .await
        .map_err(|err| match err.kind {
            ChannelErrorKind::Refused => "the server refused them",
            ChannelErrorKind::Failed => "the request failed",
        })
}
