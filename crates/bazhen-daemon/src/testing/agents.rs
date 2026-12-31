//! The agents that the tests of what is served over them launch, each failure a panic.

use bazhen_protocol::ids::AgentId;
use serde_json::Value;

pub(crate) use crate::agents::testing::{
    Fixture, Setup, gateway, launched_in_worktree, name_defaults, request,
};
use crate::agents::testing::{
    try_behind_gateway, try_exited, try_gateway_digest, try_lost, try_setup_with, try_stubbed,
};
use crate::testing::StubHarness;

pub(crate) fn setup_with(setup: Setup) -> Fixture {
    try_setup_with(setup).unwrap()
}

/// Agents on `stub`, with what it was asked.
pub(crate) fn stubbed(stub: &StubHarness) -> Fixture {
    try_stubbed(stub).unwrap()
}

/// The same, whose user has a launcher named `gateway`.
pub(crate) fn behind_gateway(stub: &StubHarness) -> Fixture {
    try_behind_gateway(stub).unwrap()
}

/// What a person is shown of `gateway` when it runs `command`.
pub(crate) fn gateway_digest(command: &[&str]) -> String {
    try_gateway_digest(command).unwrap()
}

/// An agent launched on `stub` whose process has since exited; and its generation.
pub(crate) fn exited(stub: &StubHarness) -> (Fixture, AgentId, u64) {
    try_exited(stub).unwrap()
}

/// The same, but its terminal has since been lost.
pub(crate) fn lost(stub: &StubHarness) -> (Fixture, AgentId, u64) {
    try_lost(stub).unwrap()
}

/// What a test asks of the agents it launched, or panics.
pub(crate) trait Asked {
    /// An agent `by` launched, or the human for none.
    fn launched_by(&self, by: Option<&AgentId>, key: &str) -> AgentId;
    /// The token of an agent started once.
    fn token_of(&self, agent: &AgentId) -> String;
    /// The agent's current terminal.
    fn terminal_of(&self, agent: &str) -> String;
    /// The prompt files the agents' starts left.
    fn prompt_files(&self) -> Vec<String>;
    /// The type of each event recorded, oldest first.
    fn types(&self) -> Vec<String>;
    /// The payload of the last event of `kind`, where one was recorded.
    fn last_of(&self, kind: &str) -> Option<Value>;
}

impl Asked for Fixture {
    fn launched_by(&self, by: Option<&AgentId>, key: &str) -> AgentId {
        self.try_launched_by(by, key).unwrap()
    }

    fn token_of(&self, agent: &AgentId) -> String {
        self.try_token_of(agent).unwrap()
    }

    fn terminal_of(&self, agent: &str) -> String {
        self.try_terminal_of(agent).unwrap()
    }

    fn prompt_files(&self) -> Vec<String> {
        self.try_files_in("prompts").unwrap()
    }

    fn types(&self) -> Vec<String> {
        let events = self.try_events().unwrap();
        events.into_iter().map(|(kind, _)| kind).collect()
    }

    fn last_of(&self, kind: &str) -> Option<Value> {
        let events = self.try_events().unwrap();
        let of_kind = events.into_iter().rev().find(|(k, _)| k == kind);
        of_kind.map(|(_, payload)| payload)
    }
}
