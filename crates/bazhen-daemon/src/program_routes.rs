//! The programs' routes, over HTTP alone: what is confirmed is what a paired device read, so
//! confirming, stopping and trying one are a paired device's, and its text is only the human's.
//! `answers.toml` is confirmed and stopped by them too, under that name.

use axum::body::Bytes;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use bazhen_protocol::daemon::ErrorCode;
use bazhen_protocol::edge::{Refused, edge};
use bazhen_protocol::ids::DeviceId;
use bazhen_protocol::programs::ConfirmProgramRequest;

use crate::paired::Viewer;
use crate::programs::ProgramError;
use crate::routes::{PathId, Shared, fail, internal};

fn refusal(err: &ProgramError) -> Response {
    let (status, code) = match err {
        ProgramError::Unknown(_) | ProgramError::NoList => {
            (StatusCode::NOT_FOUND, ErrorCode::NotFound)
        }
        ProgramError::Unusable { .. }
        | ProgramError::Changed(_)
        | ProgramError::NotConfirmed(_)
        | ProgramError::Altered(_)
        | ProgramError::NotAProgram(_)
        | ProgramError::Running(_) => (StatusCode::CONFLICT, ErrorCode::Conflict),
        ProgramError::NotPaired => (StatusCode::FORBIDDEN, ErrorCode::Forbidden),
        ProgramError::Stopping => (StatusCode::SERVICE_UNAVAILABLE, ErrorCode::Unavailable),
        ProgramError::Internal(_) => return internal(err),
    };
    fail(status, code, &err.to_string())
}

/// The paired device that asks: a program is confirmed where its text was read, and the record says
/// on which device.
fn device_of(viewer: Option<Extension<Viewer>>) -> Result<DeviceId, ProgramError> {
    match viewer {
        Some(Extension(Viewer::Device { id, .. })) => Ok(id),
        _ => Err(ProgramError::NotPaired),
    }
}

fn done(done: Result<(), ProgramError>) -> Response {
    match done {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(err) => refusal(&err),
    }
}

/// `GET /v1/programs/:name/offer`.
pub(crate) async fn offer(State(shared): State<Shared>, PathId(name): PathId) -> Response {
    match shared.programs.offer(&shared.store, name).await {
        Ok(offer) => Json(offer).into_response(),
        Err(err) => refusal(&err),
    }
}

/// `POST /v1/programs/:name/confirm`.
pub(crate) async fn confirm(
    State(shared): State<Shared>,
    PathId(name): PathId,
    viewer: Option<Extension<Viewer>>,
    body: Bytes,
) -> Response {
    let ConfirmProgramRequest { digest } = match edge(&body) {
        Ok(asked) => asked,
        Err(Refused(rule)) => {
            return fail(StatusCode::BAD_REQUEST, ErrorCode::InvalidRequest, &rule);
        }
    };
    let confirmed = async {
        let device = device_of(viewer)?;
        shared
            .programs
            .confirm(&shared.store, name, digest, device)
            .await
    };
    done(confirmed.await)
}

/// `POST /v1/programs/:name/stop`.
pub(crate) async fn stop(
    State(shared): State<Shared>,
    PathId(name): PathId,
    viewer: Option<Extension<Viewer>>,
) -> Response {
    let stopped = async {
        let device = device_of(viewer)?;
        shared.programs.stop(&shared.store, name, device).await
    };
    done(stopped.await)
}

/// `POST /v1/programs/:name/try`.
pub(crate) async fn try_now(
    State(shared): State<Shared>,
    PathId(name): PathId,
    viewer: Option<Extension<Viewer>>,
) -> Response {
    let tried = async {
        device_of(viewer)?;
        shared.programs.try_now(&shared.store, name).await
    };
    match tried.await {
        Ok(ran) => Json(ran).into_response(),
        Err(err) => refusal(&err),
    }
}
