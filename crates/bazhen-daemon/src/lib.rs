//! The Rust daemon: it owns a home's terminals and serves the API on the home's Unix socket and on
//! loopback HTTP.

mod agent_cli;
mod agent_routes;
mod approver_routes;
mod callers;
mod change_routes;
mod computer;
mod computer_settings;
mod descriptors;
mod detach;
mod doctor;
mod events;
pub mod files;
mod former_folder;
mod harnesses;
mod heartbeat;
mod hook_link;
mod in_force_routes;
mod installed;
pub mod layer;
mod lends;
mod lock;
mod log;
mod needs;
mod notifier;
mod notify;
mod paired;
mod plugin_routes;
mod presence;
mod probe;
#[cfg(test)]
mod redaction;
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
mod stopping;
mod stream_route;
mod terminal_routes;
#[cfg(feature = "testing")]
pub mod testing;
mod updates;
mod views;
mod waits;
mod web;
mod worktree_routes;

pub(crate) use bazhen_access::{
    accept, devices, guard, pairing, passes, peer, proof, socket, tokens,
};
pub(crate) use bazhen_agents::{
    agents, agents_shared, approver, attention, channels, hooks, idle, mail, no_hook, promised,
    readiness, reminders, stop, titles, watching, worktrees,
};
pub(crate) use bazhen_away as away;
pub use bazhen_client::layout::version;
pub(crate) use bazhen_config::{
    commands, config, env, in_force, keep, keys, launchers, port, private_dir, search, skills,
    starting,
};
pub(crate) use bazhen_plugins as plugins;
pub(crate) use bazhen_store::{nudge, writer};
pub(crate) use bazhen_terminals::{
    budget, failure, holder, joined, kept_program, shells, stays, stream, terminals, turns,
};
pub use run::run;
pub use serve::{Locks, hold_as_a_start};
