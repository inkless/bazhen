//! A real daemon on a home of a test's own, and the clients that reach it: its socket, HTTP, its
//! event stream and the CLI.

mod daemon;
mod events;
mod http;

use std::thread;
use std::time::{Duration, Instant};

pub(crate) use daemon::Daemon;
pub(crate) use events::{Cursor, Refused, Upgrade};
pub(crate) use http::Reply;

pub(crate) type Res<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

/// Longer than any one request, read or exit takes, short of the test's own timeout.
pub(crate) const BOUND: Duration = Duration::from_secs(10);

/// Longer than the daemon takes to settle what a test waits on: a terminal starting, a stream
/// ending.
const SETTLE: Duration = Duration::from_secs(20);

/// Waits until `done` holds, failing with `what` once `SETTLE` has passed.
pub(crate) fn wait_until(what: &str, mut done: impl FnMut() -> Res<bool>) -> Res<()> {
    let started = Instant::now();
    while !done()? {
        if started.elapsed() > SETTLE {
            return Err(format!("timed out waiting for {what}").into());
        }
        thread::sleep(Duration::from_millis(100));
    }
    Ok(())
}
