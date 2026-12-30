//! The folder whose files the daemon serves: what is in it, listed and read, and the part of it that
//! each project's agents may use.
//!
//! Agents write there, so nothing here follows a link below it, and only so much of it is looked at.
//! It never knows who asks, nor what a project or a file is for. `CRATE_DEPS` in
//! `standards/crates.toml` holds it to that.

mod address;
mod folders;
mod listing;
mod reading;
#[cfg(test)]
mod testing;

use bazhen_config::keep;

pub use address::{below, plain_name};
pub use folders::{FolderOf, Folders, KeptBy};
pub use listing::{Everything, Extent, Level, LevelKind, LevelRow, Most, Reach};
pub use reading::{FileReader, Stamp, Words};
