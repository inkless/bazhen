//! Bazhen as a service of the person's account, under their systemd user manager: the unit's file
//! (`unit`), the path it names the program by (`place`), what systemd is asked and says
//! (`systemd`), and what the unit runs, which hands over to the daemon (`hand_over`).
//!
//! The daemon ends by `bazhen stop` alone. Nothing here has systemd end a process, and the unit
//! keeps systemd from ending any but the daemon itself: its terminals and a harness's server, which
//! it started, live on.

pub mod hand_over;
pub mod place;
pub mod systemd;
pub mod unit;

/// The unit's name.
pub const NAME: &str = "bazhen.service";
/// The words after the program's path that the unit runs. Never renamed: an older unit may start a
/// newer program.
pub const RUN: [&str; 2] = ["service", "run"];
