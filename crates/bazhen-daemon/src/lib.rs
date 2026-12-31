//! The Rust daemon: it owns a home's terminals and serves the API on the home's Unix socket and on
//! loopback HTTP.

mod agent_cli;
mod agent_routes;
mod agents;
mod agents_shared;
#[cfg(feature = "testing")]
mod agents_testing;
mod approver;
mod approver_routes;
mod attention;
mod away;
mod callers;
mod change_routes;
mod channels;
mod computer;
mod deny_after;
mod descriptors;
mod detach;
mod doctor;
mod events;
pub mod files;
mod former_folder;
mod harnesses;
mod heartbeat;
mod hook_link;
mod hooks;
mod idle;
mod in_force_routes;
mod installed;
pub mod layer;
mod lock;
mod log;
mod mail;
mod mail_routes;
mod needs;
mod no_hook;
mod notifier;
mod notify;
mod paired;
mod plugin_routes;
mod presence;
mod probe;
mod promised;
mod readiness;
#[cfg(test)]
mod redaction;
mod reminders;
mod retention;
mod routes;
mod run;
mod runner;
mod serve;
#[cfg(test)]
mod served_shells;
mod session;
mod shell_routes;
mod started;
mod stop;
mod stopping;
mod stream_route;
mod terminal_routes;
#[cfg(feature = "testing")]
pub mod testing;
mod titles;
mod updates;
mod views;
mod waits;
mod watching;
mod web;
mod worktree_routes;
mod worktrees;

pub(crate) use bazhen_access::{
    accept, devices, guard, pairing, passes, peer, proof, socket, tokens,
};
pub(crate) use bazhen_channel as channel;
pub use bazhen_client::layout::version;
pub(crate) use bazhen_config::{
    commands, config, env, in_force, keep, keys, launchers, port, private_dir, search, starting,
};
pub(crate) use bazhen_plugins as plugins;
pub(crate) use bazhen_store::{nudge, writer};
pub(crate) use bazhen_terminals::{
    budget, doing, exits, failure, holder, joined, kept_program, shells, stays, stream, terminals,
    turns, unanswered,
};
pub use run::run;
pub use serve::{Locks, hold_as_a_start};
