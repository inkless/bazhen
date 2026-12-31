//! The `bazhen` CLI's verbs, what each sends the daemon, what it prints and how it exits, run as
//! a process against a fake daemon on the socket it looks for. The api suites, which run the CLI
//! against the real daemon, remain the end-to-end gate.

mod agents;
mod answers;
mod attach;
mod caller;
mod computers;
mod devices;
mod direct;
mod doctor;
mod events;
mod github_links;
mod install;
mod instructions;
mod jira_links;
mod lifecycle;
mod mcp;
mod plugins;
mod projects;
mod reach;
mod remote;
mod remote_mail;
mod restart;
mod screen;
mod send;
// Linux alone has systemd: on a Mac each verb says so, which crates/bazhen/src/service.rs tests.
#[cfg(target_os = "linux")]
mod service;
mod shells;
mod skills;
mod spending;
mod status;
mod support;
mod tasks;
mod update;
mod usage;
mod waits;
mod worktrees;
