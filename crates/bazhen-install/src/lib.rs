//! Bazhen's own install: where it is, how a `bazhen` puts itself there with the files beside it
//! (`put`), the command in the person's terminals (`command`), who installed the Bazhen that runs
//! (`who`), and the path that leads to a program past an update (`lasting`).
//!
//! An install is one folder for each version, under one root, and a link there that leads to the one
//! in use. Whoever brings the files, the desktop app, a script or a person, the result is the same.
//! Each step is whole or not at all, and one cut short leaves what the next try mends.

pub mod command;
mod files;
pub mod lasting;
pub mod places;
pub mod put;
#[cfg(test)]
mod testing;
pub mod who;
mod why;

pub use why::Failed;
