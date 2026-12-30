//! The process work of the test suites that run a real daemon: start a program with exactly the
//! environment it is given, stop a daemon, and close the holders it left by their protocol, each
//! only on a disposable host. The `bazhen-testkit` binary runs each for the browser suite, which
//! starts no process but it; the Rust suites call the library.

pub mod daemon;
#[cfg(target_os = "linux")]
pub mod environ;
pub mod fake_anthropic;
pub mod fake_chat;
mod fake_http;
pub mod fake_responses;
pub mod far_server;
pub mod holders;
pub mod port;
#[cfg(target_os = "linux")]
pub mod processes;
pub mod run;
pub mod sandbox;
pub mod slots;

use std::io;
use std::path::Path;

/// Why a testkit step failed.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{what}: {source}")]
    Io {
        what: String,
        #[source]
        source: io::Error,
    },
    #[error("{0}")]
    Daemon(#[from] bazhen_client::Error),
    #[error("{0}")]
    Failed(String),
}

impl Error {
    /// An I/O error's maker, saying what it was doing.
    pub fn io(what: impl Into<String>) -> impl FnOnce(io::Error) -> Self {
        let what = what.into();
        move |source| Self::Io { what, source }
    }

    /// An I/O error's maker, naming the path it was at.
    pub fn at(path: &Path) -> impl FnOnce(io::Error) -> Self {
        Self::io(path.display().to_string())
    }
}

/// The socket a daemon on `home` serves its API on.
pub fn socket_of(home: &Path) -> std::path::PathBuf {
    home.join("run/bazhen.sock")
}
