//! What the messages between computers share: what the agents do, and what they need beside it.

use std::ops::{Deref, DerefMut};
use std::sync::Arc;
use std::time::Duration;

use super::Lines;
use bazhen_agents::agents_shared::AgentsShared;
use bazhen_protocol::daemon::HealthResponse;

/// What the routes and the lines to other computers read, and nothing of the daemon's above them.
#[derive(Debug, Clone)]
pub struct AwayShared {
    /// What the agents and all that serves them share, which is lent as if it were this one's own.
    pub for_agents: AgentsShared,
    /// The lines to other computers that stand.
    pub lines: Lines,
    /// This machine's name, as the state names its environment's host.
    pub host: Arc<str>,
    /// What the daemon says of itself, so that another computer is told the version health says.
    pub health: Arc<HealthResponse>,
    /// How long the close of a line another computer dialled may take to go out.
    pub closes_within: Duration,
}

impl Deref for AwayShared {
    type Target = AgentsShared;

    fn deref(&self) -> &AgentsShared {
        &self.for_agents
    }
}

impl DerefMut for AwayShared {
    fn deref_mut(&mut self) -> &mut AgentsShared {
        &mut self.for_agents
    }
}
