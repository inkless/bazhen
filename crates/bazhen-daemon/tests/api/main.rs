//! The daemon's black-box suite: the real daemon, with its holder, on a home of each test's own,
//! driven as its clients drive it. Every test starts a daemon, which signals the sessions it
//! closes, so each runs only in a sandbox.

mod attach;
mod budget;
mod cli;
mod daemon_process;
mod events;
mod external_origin;
mod holder_socket;
mod launch;
mod lifecycle;
mod mail;
mod pairing;
mod readiness;
mod restart;
mod resume;
mod roles;
mod runtimes;
mod runtimes_agents;
mod send_message;
mod server_death;
mod shell_integration;
mod shells;
mod snapshot;
mod socket_stream_agents;
mod streams;
mod support;
mod tasks;
mod teardown;
mod waits;
