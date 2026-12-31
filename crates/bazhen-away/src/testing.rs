//! Two computers with a line between them, the other end of one said by hand, and a program in the
//! place of `ssh`: for the tests of the messages between computers here, and of what the daemon
//! serves of them. Nothing here panics; the names that do are each crate's own.

mod computer;
mod ends;
#[cfg(test)]
mod own;
mod ssh;

pub use bazhen_agents::testing::Failed;
pub use computer::Computer;
pub use ends::{
    ByHand, Do, Pipe, dialling, read, try_begins, try_between, try_eventually, try_kept,
};
#[cfg(test)]
pub(crate) use own::*;
pub use ssh::{BOB, NOT_LET_IN, Ssh, UNREACHABLE, stands};
