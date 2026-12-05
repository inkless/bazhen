//! The `bazhen` CLI's verbs, what each sends the daemon, what it prints and how it exits, run as
//! a process against a fake daemon on the socket it looks for. The api suites, which run the CLI
//! against the real daemon, remain the end-to-end gate.

mod agents;
mod attach;
mod direct;
mod events;
mod lifecycle;
mod screen;
mod send;
mod shells;
mod support;
mod tasks;
mod waits;
