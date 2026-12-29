//! The daemon's connection to a harness's own server, for a harness that runs one: JSON-RPC over
//! a WebSocket on the server's Unix socket. The adapter says what to send; the daemon owns the
//! socket.
//!
//! It never knows whose session a message is about, nor what one means: no agent, no task and no
//! terminal. `CRATE_DEPS` in `standards/crates.toml` holds it to that.

pub mod reconnect;
pub mod rpc;
#[cfg(feature = "testing")]
pub mod testing;
