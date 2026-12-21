//! `POST /v1/needs/:id/reopen`: opens again a row of `needs_you` the human dismissed, an
//! attention item or a notice, as each was dismissed: an item by the owner or a paired device, a
//! notice by the owner alone.

use axum::body::Bytes;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use bazhen_protocol::daemon::ErrorCode;
use bazhen_protocol::edge::edge;
use bazhen_protocol::views::ReopenNeedRequest;
use bazhen_store::{OnceError, ReopenError, Reopening};

use crate::paired::Viewer;
use crate::routes::{PathId, Shared, fail, internal};

pub(crate) async fn reopen(
    State(shared): State<Shared>,
    PathId(need): PathId,
    viewer: Option<Extension<Viewer>>,
    body: Bytes,
) -> Response {
    let asked = match edge::<ReopenNeedRequest>(&body) {
        Ok(asked) => asked,
        Err(refused) => {
            return fail(
                StatusCode::BAD_REQUEST,
                ErrorCode::InvalidRequest,
                &refused.0,
            );
        }
    };
    let by = match viewer.map(|Extension(v)| v) {
        Some(Viewer::Device { id, .. }) => bazhen_store::Viewer::Device(id),
        Some(Viewer::OwnerLoopback) => bazhen_store::Viewer::OwnerLoopback,
        // No gate ran, so this came over the socket.
        None => bazhen_store::Viewer::OwnerSocket,
    };
    let reopening = Reopening {
        need,
        key: asked.idempotency_key,
        by,
    };
    let answer = shared
        .store
        .run(move |store| store.reopen_need(&reopening))
        .await;
    match answer {
        Ok(Ok(reopened)) => Json(reopened).into_response(),
        Ok(Err(err @ ReopenError::NotFound(_))) => {
            fail(StatusCode::NOT_FOUND, ErrorCode::NotFound, &err.to_string())
        }
        Ok(Err(err @ (ReopenError::NotDismissed(_) | ReopenError::ByDevice(_)))) => {
            fail(StatusCode::CONFLICT, ErrorCode::Conflict, &err.to_string())
        }
        Ok(Err(ReopenError::Once(OnceError::Conflict(key)))) => fail(
            StatusCode::CONFLICT,
            ErrorCode::Conflict,
            &format!("idempotency key {key} was first used for a different request"),
        ),
        Ok(Err(err)) => internal(&err),
        Err(err) => internal(&err),
    }
}

#[cfg(test)]
mod tests;
