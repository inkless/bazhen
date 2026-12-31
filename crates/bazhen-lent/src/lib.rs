//! The tools the daemon lends to agents whose session is on an opencode server elsewhere, where no
//! `bazhen` command is: one WebSocket for each such server and folder, which this side opens, so
//! nothing is installed there and nothing leads in.
//!
//! opencode lends a socket's tools to every session in the folder, whoever began it. So each call is
//! told apart by the session that opencode says made it, and only one of an agent here, or one that
//! such a session started, is passed on, on whichever of its server's sockets it came. What a call
//! then does is the [`Lender`]'s to say: this crate knows no agent but by its id, and no route, task
//! or database. `CRATE_DEPS` in `standards/crates.toml` holds it to that.

mod frame;
mod lending;
pub mod limits;
mod socket;

pub use frame::{Call, Heard, Told, Tool, heard};
pub use lending::{Later, Lender, Lent, Place, follow};
