//! The agents and all that serves them: how one is launched, watched, started again and closed, what
//! its hooks tell and ask, its mail, its harness's channel, what waits for the human, and the
//! worktrees it works in. It serves the daemon's routes for these, and decides for none of them who
//! may call it: it is told who called.

pub mod agents;
pub mod agents_shared;
pub mod approver;
pub mod attention;
pub mod channels;
mod deny_after;
pub mod hooks;
pub mod idle;
pub mod mail;
pub mod no_hook;
pub mod promised;
pub mod readiness;
#[cfg(test)]
mod redaction;
pub mod reminders;
pub mod stop;
#[cfg(feature = "testing")]
pub mod testing;
pub mod titles;
pub mod watching;
pub mod worktrees;

// The name the tests here know it by, as they moved unchanged.
#[cfg(test)]
use crate::testing as agents_testing;

pub(crate) use bazhen_access::{accept, peer, tokens};
pub(crate) use bazhen_channel as channel;
pub(crate) use bazhen_config::{commands, config, env, in_force, launchers, private_dir, skills};
pub(crate) use bazhen_store::{nudge, writer};
// How a task that ended without an answer is told, for the crate of the messages above too.
pub use bazhen_terminals::joined;
pub(crate) use bazhen_terminals::{
    budget, doing, exits, failure, kept_program, shells, stays, stream, terminals, turns,
    unanswered,
};
