//! What the tests of the crates above reach the daemon with. Compiled only in tests: under the
//! `testing` feature, which a shipped build never turns on.

mod agents;
mod browser;
#[cfg(test)]
mod own;
mod peers;

pub use agents::{CLOSED, LIVE, TOKEN, UNKNOWN, try_store};
pub use browser::Browser;
#[cfg(test)]
pub(crate) use own::*;
pub use peers::{by_ancestry, peer_of, probes, reading_of, terminals};

/// Why a part couldn't be built.
pub type Failed = Box<dyn std::error::Error + Send + Sync>;
