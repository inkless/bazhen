//! A real daemon on a home of a test's own, and the clients that reach it: its socket, HTTP, its
//! event stream, views of its terminals, their holders and the CLI.

mod agents;
#[cfg(target_os = "linux")]
mod attach;
mod codex;
mod daemon;
mod events;
mod holder;
mod http;
mod keys;
mod line_socket;
mod programs;
mod remote_app;
mod remote_mail;
mod screen;
#[cfg(target_os = "linux")]
mod shells;
mod told;
mod view;
mod views_socket;

use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

pub(crate) use agents::{BANNER, LAUNCHED, Started, UP, printed_after, terminal};
#[cfg(target_os = "linux")]
pub(crate) use attach::DETACH;
pub(crate) use codex::{
    CODEX, CODEX_BANNER, CODEX_READY, input_items, requests_on, requests_told, shell_prompt,
    shows_thread, tool_outputs,
};
pub(crate) use daemon::{Daemon, Ran, ran};
#[cfg(target_os = "linux")]
pub(crate) use daemon::{lay_flat, name_computer};
pub(crate) use events::{Cursor, EventStream, Outcome, Refused, Upgrade};
pub(crate) use http::{Reply, Via, request};
pub(crate) use keys::{KEY_PROBE, KeyLog, PROBE_READY, now_ms};
pub(crate) use line_socket::{LINE, LineSocket};
pub(crate) use remote_app::{RemoteApp, fresh_id};
pub(crate) use remote_mail::Mac;
pub(crate) use screen::{Shown, replay, replay_resized};
#[cfg(target_os = "linux")]
pub(crate) use shells::{Kind, RcShell};
pub(crate) use told::{fleet_line, folder_line, minimal_line, nearly_full, shortened};
pub(crate) use view::{Opening, Seen, Size, View};
pub(crate) use views_socket::ViewSocket;

pub(crate) type Res<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

/// Longer than any one request, read or exit takes, short of the test's own timeout.
pub(crate) const BOUND: Duration = Duration::from_secs(10);

/// Longer than the daemon takes to settle what a test waits on: a terminal starting, a stream
/// ending.
pub(crate) const SETTLE: Duration = Duration::from_secs(20);

/// Waits until `done` holds, failing with `what` once `SETTLE` has passed.
pub(crate) fn wait_until(what: &str, done: impl FnMut() -> Res<bool>) -> Res<()> {
    wait_within(what, SETTLE, done)
}

/// Waits until `done` holds, failing with `what` once `within` has passed.
pub(crate) fn wait_within(
    what: &str,
    within: Duration,
    mut done: impl FnMut() -> Res<bool>,
) -> Res<()> {
    let started = Instant::now();
    while !done()? {
        if started.elapsed() > within {
            return Err(format!("timed out waiting for {what}").into());
        }
        thread::sleep(Duration::from_millis(100));
    }
    Ok(())
}

/// `said` without the lines in which a start says that it takes long, as on a busy computer.
#[cfg(target_os = "linux")]
pub(crate) fn but_for_waits(said: &str) -> String {
    let waits = [
        "bazhen waits for your login shell, ",
        "bazhen is still starting after ",
    ];
    said.split_inclusive('\n')
        .filter(|line| !waits.iter().any(|wait| line.starts_with(wait)))
        .collect()
}

/// Every process's command line, as `ps` shows it on Linux and macOS.
pub(crate) fn command_lines() -> Res<Vec<String>> {
    let ps = Command::new("ps")
        .args(["-A", "-ww", "-o", "args="])
        .output()?;
    if !ps.status.success() {
        return Err(format!("ps ended with {}", ps.status).into());
    }
    let lines = String::from_utf8_lossy(&ps.stdout);
    Ok(lines.lines().map(str::to_owned).collect())
}
