//! How a task that ended without an answer is told: by its kind, never by its message, which may hold
//! what the task held. `bazhen-terminals`' `joined`, which this crate may not name, says why.

use tokio::task::JoinError;

pub(crate) fn ended(err: &JoinError) -> &'static str {
    if err.is_panic() {
        "panicked"
    } else {
        "was cancelled"
    }
}

pub(crate) fn said(err: &JoinError) -> String {
    format!("a task {}", ended(err))
}
