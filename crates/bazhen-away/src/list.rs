//! `GET /v1/computers`, and where an agent nobody here goes by is open instead.

use std::sync::Arc;

use axum::extract::State;
use axum::response::{IntoResponse, Response};
use bazhen_protocol::away::AwayAgent;
use bazhen_protocol::computers::{Computer, ComputerAgent, ComputersResponse};
use bazhen_protocol::ids::HostId;
use bazhen_protocol::names::{AgentRef, ComputerName};

use super::AwayShared;
use super::Connected;
use bazhen_agents::mail::Elsewhere;
use bazhen_answers::internal;

/// `GET /v1/computers`: the other computers, by name, with the ids and names of the agents open on
/// those connected. An agent may read them, to write to those agents. How a computer is reached, and
/// what its host is called, it isn't told.
pub async fn list(State(shared): State<AwayShared>) -> Response {
    let connected = shared.lines.connected();
    let mut computers: Vec<Computer> = match all(&shared).await {
        Ok(all) => all
            .into_iter()
            .map(|(name, id)| computer(name, &id, &connected))
            .collect(),
        Err(err) => return internal(&err),
    };
    computers.sort_by(|a, b| a.name.as_str().cmp(b.name.as_str()));
    axum::Json(ComputersResponse { computers }).into_response()
}

fn computer(name: ComputerName, id: &HostId, connected: &Connected) -> Computer {
    let agents = connected.agents(id).map(|agents| {
        let agent = |AwayAgent { id, name }: &AwayAgent| ComputerAgent {
            id: id.clone(),
            name: name.clone(),
        };
        agents.iter().map(agent).collect()
    });
    Computer {
        name,
        connected: connected.has(id),
        agents,
    }
}

/// Every other computer by its name here, with its id.
async fn all(shared: &AwayShared) -> Result<Vec<(ComputerName, HostId)>, String> {
    let (store, host) = (shared.store.clone(), Arc::clone(&shared.host));
    let read = move || Ok(store.reader()?.reads().computers_named(&host)?.all());
    tokio::task::spawn_blocking(read)
        .await
        .map_err(|err| bazhen_agents::joined::said(&err))?
        .map_err(|err: rusqlite::Error| err.to_string())
}

/// Where `reference`, which names no agent here, names one that is open; none where it names none on
/// any computer connected now.
pub(crate) async fn elsewhere(shared: &AwayShared, reference: &str) -> Option<Elsewhere> {
    let to = AgentRef::parse(reference).ok()?;
    let connected = shared.lines.connected();
    let has = |id: &HostId| {
        let agents = connected.agents(id).unwrap_or_default();
        agents.iter().any(|agent| super::is(agent, &to))
    };
    // A store that can't be read leaves the refusal as it is without this.
    let mut on: Vec<ComputerName> = all(shared)
        .await
        .ok()?
        .into_iter()
        .filter(|(_, id)| has(id))
        .map(|(name, _)| name)
        .collect();
    on.sort_by(|a, b| a.as_str().cmp(b.as_str()));
    (!on.is_empty()).then_some(Elsewhere { to, on })
}
