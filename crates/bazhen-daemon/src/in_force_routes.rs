//! The routes that apply `config.toml` as it is now, and what of the daemon is told that it changed.

use axum::extract::State;
use axum::response::{IntoResponse as _, Response};
use bazhen_protocol::daemon::{ApplyConfigResponse, ReloadConfigResponse};

use crate::paired::{NotPaired, PairedDevice};
use crate::routes::{Shared, internal};

/// `POST /v1/config/apply`, on the socket alone: applies the config file as it is now.
pub(crate) async fn apply(State(shared): State<Shared>) -> Response {
    match applied(shared).await {
        Ok(answer) => axum::Json(answer).into_response(),
        Err(failed) => internal(&failed),
    }
}

/// `POST /v1/config/reload`, over HTTP alone: the same, for a paired device, which is told where a
/// mistake is by the `config` view and never what it says.
pub(crate) async fn reload(
    State(shared): State<Shared>,
    device: Result<PairedDevice, NotPaired>,
) -> Response {
    if let Err(refused) = device {
        return refused.into_response();
    }
    match applied(shared).await {
        Ok(answer) => axum::Json(ReloadConfigResponse {
            applied: answer.mistakes.is_empty(),
        })
        .into_response(),
        Err(failed) => internal(&failed),
    }
}

/// What became of applying the file, once the open pages are told to read again.
async fn applied(shared: Shared) -> Result<ApplyConfigResponse, String> {
    let applier = shared
        .applier
        .ok_or("the config applied to a daemon that runs no terminals")?;
    let answer = tokio::task::spawn_blocking(move || applier.apply())
        .await
        .map_err(|err| crate::joined::said(&err))?;
    // No event says it, and the open pages show the programs and what of the file doesn't count.
    shared.hooks.approvals.nudge.nudge();
    // Nor what reads the plugins' folders, which a refused file leaves as they were read.
    if answer.mistakes.is_empty() {
        shared.plugins.read_again();
    }
    // Nor what tells the other computers this one's name.
    shared.lines.settle();
    Ok(answer)
}

#[cfg(test)]
mod tests;
#[cfg(test)]
pub(crate) use tests::applier_on;
