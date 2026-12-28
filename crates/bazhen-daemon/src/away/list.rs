//! `GET /v1/computers`, and where an agent nobody here goes by is open instead.

use axum::extract::State;
use axum::response::{IntoResponse, Response};
use bazhen_protocol::away::AwayAgent;
use bazhen_protocol::computers::{Computer, ComputerAgent, ComputersResponse};
use bazhen_protocol::ids::HostId;
use bazhen_protocol::names::{AgentRef, ComputerName};

use super::Connected;
use crate::routes::{Shared, internal};

/// `GET /v1/computers`: the other computers, by name, with the ids and names of the agents open on
/// those connected. An agent may read them, to write to those agents. How a computer is reached, and
/// what its host is called, it isn't told.
pub(crate) async fn list(State(shared): State<Shared>) -> Response {
    let connected = shared.lines.connected();
    let mut computers: Vec<Computer> = match all(&shared).await {
        Ok(all) => all
            .into_iter()
            .map(|(name, id)| computer(name, id.as_ref(), &connected))
            .collect(),
        Err(err) => return internal(&err),
    };
    computers.sort_by(|a, b| a.name.as_str().cmp(b.name.as_str()));
    axum::Json(ComputersResponse { computers }).into_response()
}

fn computer(name: ComputerName, id: Option<&HostId>, connected: &Connected) -> Computer {
    let agents = id.and_then(|id| connected.agents(id)).map(|agents| {
        let agent = |AwayAgent { id, name }: &AwayAgent| ComputerAgent {
            id: id.clone(),
            name: name.clone(),
        };
        agents.iter().map(agent).collect()
    });
    Computer {
        name,
        connected: id.is_some_and(|id| connected.has(id)),
        agents,
    }
}

/// Every other computer by its name here, with its id where one has answered.
async fn all(shared: &Shared) -> Result<Vec<(ComputerName, Option<HostId>)>, String> {
    let (store, here) = (shared.store.clone(), super::called(shared));
    let read = move || Ok(store.reader()?.reads().computers_named(here)?.all());
    tokio::task::spawn_blocking(read)
        .await
        .map_err(|err| crate::joined::said(&err))?
        .map_err(|err: rusqlite::Error| err.to_string())
}

/// An agent nobody on this computer goes by, and the connected computers with one that does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Elsewhere {
    to: AgentRef,
    on: Vec<ComputerName>,
}

impl std::fmt::Display for Elsewhere {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let to = &self.to;
        let on: Vec<&str> = self.on.iter().map(ComputerName::as_str).collect();
        write!(
            f,
            "no agent {to} here. There is one on {}: add --on {}",
            on.join(" and "),
            on.join(" or --on ")
        )
    }
}

/// Where `reference`, which names no agent here, names one that is open; none where it names none on
/// any computer connected now.
pub(crate) async fn elsewhere(shared: &Shared, reference: &str) -> Option<Elsewhere> {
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
        .filter(|(_, id)| id.as_ref().is_some_and(has))
        .map(|(name, _)| name)
        .collect();
    on.sort_by(|a, b| a.as_str().cmp(b.as_str()));
    (!on.is_empty()).then_some(Elsewhere { to, on })
}
