//! The falsify rail's cases: each runs the rail on a branch of a throwaway repository, or its Rust
//! half alone in-process. The rail reverts and mutates code that may signal processes, so it
//! judges only in a sandbox, and the cases run only there.

// Falsify judges, and the holder's mutants are swept, only on Linux, in CI and test-real. The cases
// that wait for a stopped run read /proc to see it gone, so on a Mac they would pass unchecked.
#[cfg(target_os = "linux")]
mod by_base;
#[cfg(target_os = "linux")]
mod fixture;
#[cfg(target_os = "linux")]
mod holder_mutants;
#[cfg(target_os = "linux")]
mod rust_controls;
#[cfg(target_os = "linux")]
mod rust_half;
#[cfg(target_os = "linux")]
mod rust_shadow;
#[cfg(target_os = "linux")]
mod stubs;
#[cfg(target_os = "linux")]
mod vitest_binaries;
#[cfg(target_os = "linux")]
mod vitest_controls;
#[cfg(target_os = "linux")]
mod vitest_guards;
#[cfg(target_os = "linux")]
mod vitest_half;
#[cfg(target_os = "linux")]
mod vitest_shadow;
#[cfg(target_os = "linux")]
mod vitest_web;
