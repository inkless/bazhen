//! Bazhen's own install: where it is, how a `bazhen` puts itself there with the files beside it
//! (`put`), the command in the person's terminals (`command`), who installed the Bazhen that runs
//! (`who`), whether another is installed by now (`there`), the path that leads to a program past an
//! update (`lasting`), and an update or a restart that the daemon begins (`runs`).
//!
//! An install is one folder for each version, under one root, and a link there that leads to the one
//! in use. Whoever brings the files, the desktop app, a script or a person, the result is the same.
//! Each step is whole or not at all, and one cut short leaves what the next try mends.
//!
//! A release comes from GitHub (`release`, `download`), and is checked before it is put there.

pub mod command;
pub mod download;
mod files;
pub mod lasting;
pub mod places;
pub mod put;
pub mod release;
pub mod runs;
#[cfg(any(test, feature = "testing"))]
pub mod stand_in;
pub mod sums;
#[cfg(test)]
mod testing;
pub mod there;
pub mod unpack;
pub mod who;
mod why;

pub use why::Failed;
