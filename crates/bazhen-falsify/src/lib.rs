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
pub enum Unreadable {
    /// cargo-mutants printed something that isn't JSON.
    #[error("not a cargo-mutants listing")]
    ListingNotJson(#[source] serde_json::Error),
    /// A listing that isn't an array of mutants, each with a name, a file and a diff.
    #[error("not a cargo-mutants listing: {0}")]
    NotMutants(String),
    /// A nextest list report without the suites, test cases or names it has.
    #[error("not a nextest list report: {0}")]
    NotListReport(String),
}
