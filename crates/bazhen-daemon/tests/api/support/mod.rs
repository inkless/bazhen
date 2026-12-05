//! A real daemon on a home of a test's own, and the clients that reach it: its socket, HTTP, its
//! event stream and the CLI.

mod daemon;
mod events;
mod http;

use std::time::Duration;

pub(crate) use daemon::Daemon;
pub(crate) use events::{Cursor, Refused, Upgrade};

pub(crate) type Res<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

/// Longer than any one request, read or exit takes, short of the test's own timeout.
pub(crate) const BOUND: Duration = Duration::from_secs(10);
