//! What the tests here share, beyond what `testing` gives every crate's, each failing as a panic.

pub(crate) use bazhen_access::testing::caller;
pub(crate) use bazhen_agents::testing::{Runtime, Said, TempDir};
use bazhen_agents::testing::{try_paused, try_runtime};

/// Makes a directory of the test's own, or panics.
pub(crate) trait Made {
    fn new(name: &str) -> Self;
}

impl Made for TempDir {
    fn new(name: &str) -> Self {
        Self::try_new(name).unwrap()
    }
}

pub(crate) fn runtime() -> Runtime {
    try_runtime().unwrap()
}

pub(crate) fn paused() -> Runtime {
    try_paused().unwrap()
}
