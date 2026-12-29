//! The daemon's terminals and shells: the holder that runs each, what the daemon knows of it after
//! a restart, its live views, and the budget they all share. The shells run on them: opened,
//! closed, restarted, and closed with the agent they stand beside.
//!
//! It takes no request and knows no agent's life: a route asks it, and what an agent is to a
//! terminal is an id. `CRATE_DEPS` in `standards/crates.toml` holds it to that.

pub mod budget;
pub mod doing;
pub mod exits;
pub mod failure;
pub mod holder;
pub mod joined;
pub mod kept_program;
pub mod nudge;
pub mod restarts;
pub mod shells;
pub mod stays;
pub mod stream;
pub mod terminals;
#[cfg(feature = "testing")]
pub mod testing;
pub mod turns;
pub mod unanswered;

pub(crate) use bazhen_config::{env, private_dir};
pub(crate) use bazhen_store::writer;
