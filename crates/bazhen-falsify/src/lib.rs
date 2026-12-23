//! falsify, which the rail's `main` and its tests call. Its Rust half reads nextest and
//! cargo-mutants, and where in the source a test's failure may point; its vitest half reads the
//! branch's changes, its new TypeScript tests and corpus cases, and vitest's reports.

pub mod binaries;
pub mod build_scope;
pub mod by_base;
pub mod calls;
pub mod changes;
pub mod controls;
pub mod guards;
pub mod holder_mutants;
pub mod ledger;
pub mod moved_rust;
pub mod moved_targets;
pub mod mutants;
pub mod new_tests;
pub mod nextest;
pub mod pinned;
pub mod port;
pub mod related;
pub mod renames;
pub mod report;
pub mod runner;
pub mod rust_half;
pub mod rust_source;
mod scratch_index;
pub mod served;
pub mod shard;
pub mod spread;
pub mod test_code;
pub mod text;
pub mod verdicts;
pub mod vitest_half;
pub mod worktrees;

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
    /// `scripts/falsify-serve.ts --serve` answered with a line that isn't JSON.
    #[error("an answer of scripts/falsify-serve.ts that isn't JSON")]
    AnswerNotJson(#[source] serde_json::Error),
    /// `scripts/falsify-serve.ts --serve` gave no answer, for the reason it holds.
    #[error("scripts/falsify-serve.ts --serve gave no answer: {0}")]
    NoAnswer(String),
    /// `scripts/falsify-serve.ts --serve` answered something that isn't an answer.
    #[error("not an answer of scripts/falsify-serve.ts: {0}")]
    NotTestCalls(String),
    /// A `cargo metadata` report without the members, packages or resolve graph it has.
    #[error("not a cargo metadata report: {0}")]
    NotMetadata(String),
}
