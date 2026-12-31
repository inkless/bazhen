//! What the messages between computers share: what the agents do, and what they need beside it.

use std::ops::{Deref, DerefMut};
use std::sync::Arc;
use std::time::Duration;

use super::Lines;
use crate::agents_shared::AgentsShared;

/// What the routes and the lines to other computers read, and nothing of the daemon's above them.
#[derive(Debug, Clone)]
pub(crate) struct AwayShared {
    /// What the agents and all that serves them share, which is lent as if it were this one's own.
    pub(crate) for_agents: AgentsShared,
    /// The lines to other computers that stand.
    pub(crate) lines: Lines,
    /// This machine's name, as the state names its environment's host.
    pub(crate) host: Arc<str>,
    /// Which Bazhen this is, as the other computer is told.
    pub(crate) version: Arc<str>,
    /// How long the close of a line another computer dialled may take to go out.
    pub(crate) closes_within: Duration,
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
