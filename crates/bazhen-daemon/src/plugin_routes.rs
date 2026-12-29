//! The plugins' routes, over HTTP alone: what is confirmed is what a paired device read, so
//! confirming and stopping one are a paired device's, and its texts are only the human's.

use axum::Json;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use bazhen_protocol::daemon::ErrorCode;
use bazhen_protocol::edge::{Refused, edge};
use bazhen_protocol::plugins::ConfirmPluginRequest;

use crate::paired::{NotPaired, PairedDevice};
use crate::plugins::PluginError;
use crate::routes::{PathId, Shared, fail, internal};

fn refusal(err: &PluginError) -> Response {
    let (status, code) = match err {
        PluginError::Unknown(_) | PluginError::NoPart { .. } => {
            (StatusCode::NOT_FOUND, ErrorCode::NotFound)
        }
        PluginError::Unusable { .. }
        | PluginError::Changed(_)
        | PluginError::NotConfirmed(_)
        | PluginError::WontRun { .. } => (StatusCode::CONFLICT, ErrorCode::Conflict),
        PluginError::NotPaired(_) => (StatusCode::FORBIDDEN, ErrorCode::Forbidden),
        PluginError::Internal(_) => return internal(err),
    };
    fail(status, code, &err.to_string())
}

fn done(done: Result<(), PluginError>) -> Response {
    match done {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(err) => refusal(&err),
    }
}

/// `GET /v1/plugins/:name/offer`.
pub(crate) async fn offer(State(shared): State<Shared>, PathId(name): PathId) -> Response {
    match shared.plugins.offer(&shared.store, name).await {
        Ok(offer) => Json(offer).into_response(),
        Err(err) => refusal(&err),
    }
}

/// `POST /v1/plugins/:name/confirm`.
pub(crate) async fn confirm(
    State(shared): State<Shared>,
    PathId(name): PathId,
    device: Result<PairedDevice, NotPaired>,
    body: Bytes,
) -> Response {
    let ConfirmPluginRequest { fingerprint } = match edge(&body) {
        Ok(asked) => asked,
        Err(Refused(rule)) => {
            return fail(StatusCode::BAD_REQUEST, ErrorCode::InvalidRequest, &rule);
        }
    };
    let confirmed = async {
        let PairedDevice(device) = device?;
        shared
            .plugins
            .confirm(&shared.store, name, fingerprint, device)
            .await
    };
    done(confirmed.await)
}

/// `POST /v1/plugins/:name/stop`.
pub(crate) async fn stop(
    State(shared): State<Shared>,
    PathId(name): PathId,
    device: Result<PairedDevice, NotPaired>,
) -> Response {
    let stopped = async {
        let PairedDevice(device) = device?;
        shared.plugins.stop(&shared.store, name, device).await
    };
    done(stopped.await)
}
