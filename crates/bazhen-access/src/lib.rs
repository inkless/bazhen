//! The connections to the daemon, and whether they may be made: how many there are and how long one
//! may take, whose process or device is at the other end, and what lets it in, as a pairing code, a
//! device's proof, a pass or an agent's token; so also who a caller is, and how one is answered that is
//! refused.
//!
//! It never knows what a caller asks for, nor what a caller may do once let in: no route, no
//! terminal and no agent's life. `CRATE_DEPS` in `standards/crates.toml` holds it to that.

pub mod accept;
pub mod answers;
pub mod devices;
pub mod guard;
pub mod identity;
mod joined;
pub mod pairing;
pub mod passes;
pub mod peer;
pub mod proof;
pub mod socket;
#[cfg(feature = "testing")]
pub mod testing;
pub mod tokens;
