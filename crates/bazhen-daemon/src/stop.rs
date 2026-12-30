//! The daemon's stop, and who asked for it.

use std::sync::{Arc, OnceLock};

use tokio_util::sync::CancellationToken;

/// Why the daemon stopped, as its last line says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Reason {
    Sigterm,
    Sigint,
    Requested,
}

impl Reason {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Sigterm => "SIGTERM",
            Self::Sigint => "SIGINT",
            Self::Requested => "requested",
        }
    }
}

/// A stop, from whichever asks first: a signal or `POST /v1/daemon/stop`.
#[derive(Debug, Clone, Default)]
pub(crate) struct Stop {
    token: CancellationToken,
    reason: Arc<OnceLock<Reason>>,
}

impl Stop {
    pub(crate) fn now(&self, reason: Reason) {
        // A later stop keeps the first one's reason.
        let _ = self.reason.set(reason);
        self.token.cancel();
    }

    pub(crate) fn token(&self) -> &CancellationToken {
        &self.token
    }

    pub(crate) fn reason(&self) -> Option<Reason> {
        self.reason.get().copied()
    }
}
