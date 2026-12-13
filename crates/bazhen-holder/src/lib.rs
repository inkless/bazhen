//! `bazhen-holder`: the process that holds one terminal. It owns the terminal's PTY and runs its
//! child as the leader of a session of its own, reaps that child and keeps its exact status, and
//! ends it on close. The daemon starts one per terminal, and each outlives the daemon.
//!
//! Synchronous and single-threaded: one `poll` loop, no async runtime.

pub mod child;
pub mod conn;
pub mod engine;
pub mod guard;
pub mod holder;
pub mod input;
#[cfg(target_os = "linux")]
mod linux;
pub mod log;
#[cfg(target_os = "macos")]
mod macos;
pub mod paste;
pub mod process;
mod ptmx;
pub mod pty;
mod read_buffer;
pub mod ring;
pub mod rss;
pub mod server;
pub mod session;
mod signals;
pub mod socket;
pub mod start;
pub mod start_time;
#[cfg(test)]
mod test_log;
