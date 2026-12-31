//! What the person has set, and what of it is in force: `config.toml`, the environment agents and
//! shells are given, the key bindings and the launchers.
//!
//! It never knows who asks for a setting, nor what is done with one: no caller, no database, no
//! HTTP, no terminal and no agent. `CRATE_DEPS` in `standards/crates.toml` holds it to that.

pub mod commands;
pub mod config;
pub mod env;
pub mod env_frame;
pub mod env_sources;
pub mod find;
pub mod in_force;
pub mod keep;
pub mod keys;
pub mod launchers;
pub mod port;
pub mod private_dir;
pub mod search;
pub mod skills;
pub mod starting;
#[cfg(feature = "testing")]
pub mod testing;
