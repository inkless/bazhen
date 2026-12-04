//! The falsify rail's cases: each runs `scripts/falsify.ts`, which hands a branch's Rust tests to
//! the rail's Rust half, on a branch of a throwaway repository, or runs that half alone; or runs
//! the vitest half both through node and through the rail, and asks the same of each. falsify
//! signals the runs it stops, and the rail judges only in a sandbox, so they run only there.

// Port-cover reads coverage only on Linux, as falsify judges there.
#[cfg(target_os = "linux")]
mod coverage;
mod fixture;
mod rust_half;
mod stubs;
// Falsify judges only on Linux, in CI and test-real: node and the rail are compared there alone.
#[cfg(target_os = "linux")]
mod vitest_binaries;
#[cfg(target_os = "linux")]
mod vitest_guards;
#[cfg(target_os = "linux")]
mod vitest_half;
