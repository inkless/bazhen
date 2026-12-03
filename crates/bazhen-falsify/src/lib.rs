//! falsify's Rust half, which the rail's `main` and its tests call: what it reads from nextest
//! and cargo-mutants, and where in the source a test's failure may point.

pub mod mutants;
pub mod nextest;
pub mod rust_half;
pub mod rust_source;
pub mod test_code;

/// Output falsify can't read as what it should be. It fails on it rather than read it as no
/// tests or no mutants.
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct Unreadable(String);
