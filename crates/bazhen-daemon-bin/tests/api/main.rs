//! The daemon's black-box suite: the real daemon, with its holder, on a home of each test's own,
//! driven as its clients drive it. Every test starts a daemon, which signals the sessions it
//! closes, so each runs only in a sandbox.

mod answers;
mod approver_rules;
mod attach;
mod budget;
mod callers;
mod cli;
mod codex_agent;
mod codex_approvals;
mod codex_env;
#[cfg(target_os = "linux")]
mod codex_helpers;
mod codex_holder;
#[cfg(target_os = "linux")]
mod codex_launch;
mod codex_launchers;
mod codex_modes;
mod codex_past;
mod codex_stops;
mod codex_threads;
mod computer_line;
mod computer_mail;
#[cfg(target_os = "linux")]
mod computers;
mod config_reload;
mod costs;
mod daemon_process;
#[cfg(target_os = "linux")]
mod environment;
mod events;
mod external_origin;
mod files;
mod fish_completions;
#[cfg(target_os = "linux")]
mod fleet;
#[cfg(target_os = "macos")]
mod forwarded;
mod holder_socket;
mod key_bindings;
mod keys;
mod launch;
mod launch_options;
mod launchers;
mod lifecycle;
#[cfg(target_os = "linux")]
mod login_env;
mod mail;
mod models;
mod notes;
mod one_answer;
mod one_answer_codex;
#[cfg(target_os = "linux")]
mod opencode;
#[cfg(target_os = "linux")]
mod page;
mod pairing;
mod plugins;
mod port;
mod prompt;
mod readiness;
mod readiness_codex;
mod reminders;
mod remote_app;
mod restart;
mod restart_codex;
mod resume;
mod roles;
mod roles_codex;
mod runtimes;
mod runtimes_agents;
mod send_message;
mod server_death;
mod shell_integration;
mod shells;
mod skills;
mod snapshot;
mod socket_stream_agents;
mod streams;
mod support;
mod tasks;
mod tasks_codex;
mod teardown;
mod upgrade;
mod views;
mod waits;
mod worktrees;
