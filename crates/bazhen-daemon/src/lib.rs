//! The Rust daemon: it owns a home's terminals and serves the API on the home's Unix socket and on
//! loopback HTTP.

mod agent_cli;
mod agent_routes;
mod agents;
mod alert;
mod approver;
mod attention;
mod away;
mod budget;
mod callers;
mod change_routes;
mod channels;
mod computer;
mod deny_after;
mod descriptors;
mod detach;
mod doctor;
mod doing;
mod events;
mod exits;
pub mod failure;
pub mod files;
mod former_folder;
mod harnesses;
mod heartbeat;
mod holder;
mod hook_link;
mod hooks;
mod in_force_routes;
mod installed;
mod joined;
mod kept_program;
pub mod layer;
mod listing;
mod lock;
mod log;
mod mail;
mod needs;
mod notifier;
mod notify;
mod nudge;
mod own_copy;
mod paired;
mod plugin_routes;
pub mod plugins;
mod presence;
mod probe;
mod program_routes;
mod programs;
mod readiness;
mod reading;
#[cfg(test)]
mod redaction;
mod reminders;
mod restarts;
mod retention;
mod routes;
mod run;
mod runner;
mod serve;
#[cfg(test)]
mod served_shells;
mod session;
mod shell_routes;
mod shells;
mod stays;
mod stopping;
mod stream;
mod terminal_routes;
mod terminals;
#[cfg(feature = "testing")]
pub mod testing;
mod titles;
mod turns;
mod unanswered;
mod updates;
mod views;
mod waits;
mod web;
mod worktree_routes;
mod worktrees;

pub(crate) use bazhen_access::{
    accept, devices, guard, pairing, passes, peer, proof, socket, tokens,
};
pub(crate) use bazhen_channel as channel;
pub use bazhen_client::layout::version;
pub use bazhen_config::config;
pub(crate) use bazhen_config::{
    commands, env, in_force, keep, keys, launchers, port, private_dir, search, starting,
};
pub(crate) use bazhen_store::writer;
pub use run::run;
pub use stream::said;
