//! The daemon's black-box suite: the real daemon, with its holder, on a home of each test's own,
//! driven as its clients drive it. Every test starts a daemon, which signals the sessions it
//! closes, so each runs only in a sandbox.

mod attach;
mod budget;
mod daemon_process;
mod events;
mod external_origin;
mod lifecycle;
mod pairing;
mod runtimes;
mod shell_integration;
mod shells;
mod snapshot;
mod streams;
mod support;
mod teardown;
