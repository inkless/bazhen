//! The daemon's API messages, as the Rust daemon and CLI send and read them: serde types, held to
//! the API fixtures `make schema` writes from them and the examples this crate keeps, and from
//! which `cargo xtask schema` publishes the protocol's JSON Schema and id; and the checks a client
//! makes before it asks the daemon. No I/O.

pub mod agent_events;
pub mod agents;
pub mod approver;
pub mod away;
pub mod changes;
pub mod computers;
pub mod daemon;
pub mod detach_keys;
pub mod edge;
pub mod events;
pub mod folders;
pub mod id;
pub mod ids;
pub mod input;
pub mod js_number;
pub mod keys;
pub mod latest;
pub mod mail;
pub mod mail_events;
pub mod names;
pub mod notices;
pub mod nullable;
mod object;
pub mod plugins;
pub mod presets;
pub mod programs;
pub mod record;
#[cfg(test)]
mod redaction;
pub mod remote;
#[cfg(feature = "schema")]
pub mod schema;
pub mod semantics;
pub mod shells;
pub mod short_ids;
pub mod stream;
pub mod task_events;
pub mod tasks;
pub mod terminals;
pub mod text;
pub mod theme;
pub mod time;
pub mod told;
pub mod tools;
pub mod updates;
pub mod views;
pub mod waits;
pub mod wire;
pub mod worktrees;
