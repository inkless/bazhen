//! The agents that the tests of what is served over them launch, each failure a panic.

use bazhen_protocol::ids::AgentId;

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
