//! `POST /v1/needs/:id/reopen`: opens again a row of `needs_you` the human dismissed, an
//! attention item or a notice, as each was dismissed: an item by the owner or a paired device, a
//! notice by the owner alone.

use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use bazhen_protocol::daemon::ErrorCode;
use bazhen_protocol::edge::edge;
use bazhen_protocol::ids::DeviceId;
use bazhen_protocol::views::ReopenNeedRequest;
use bazhen_store::{OnceError, ReopenError, Reopening};

use crate::layer::AttentionTurn;
use crate::paired::Viewer;
use crate::routes::{PathId, Shared, fail, header, internal};

pub(crate) async fn reopen(
    State(shared): State<Shared>,
    PathId(need): PathId,
    viewer: Option<Extension<Viewer>>,
    headers: HeaderMap,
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
    let (by, named) = match viewer.map(|Extension(v)| v) {
        Some(Viewer::Device { id, .. }) => (bazhen_store::Viewer::Device(id), None),
        Some(Viewer::OwnerLoopback) => (bazhen_store::Viewer::OwnerLoopback, None),
        // No gate ran, so this came over the socket.
        None => (
            bazhen_store::Viewer::OwnerSocket,
            header(&headers, "bazhen-device-id"),
        ),
    };
    let reopening = Reopening {
        need,
        key: asked.idempotency_key,
        by,
        // The store records it only for a notice, and only if that device was ever paired.
        from_device: named.as_deref().and_then(DeviceId::parse),
    };
    let (agents, on_items) = (shared.agents.clone(), shared.on_items.clone());
    let answer = shared
        .store
        .run(move |store| {
            let mut queued = Vec::new();
            let reopened = store.reopen_need(&reopening, |w, item, event| {
                let Some(agents) = &agents else {
                    return Ok(Vec::new());
                };
                let Some(item) = w.reads().attention_item(item.as_str())? else {
                    return Ok(Vec::new());
                };
                let turn = (AttentionTurn::Reopened, event);
                on_items.run(w, agents.harnesses(), &item, turn, &mut queued)
            })?;
            // Committed: handed over here, so a caller gone before the answer leaves none of its
            // mail behind.
            if let Some(agents) = agents {
                agents.hand(queued);
            }
            Ok::<_, ReopenError>(reopened)
        })
        .await;
    match answer {
        Ok(Ok(reopened)) => {
            // Its agent may have gone on since it was dismissed: its next step closes it.
            crate::hooks::quiet::take_over(&shared).await;
            Json(reopened).into_response()
        }
        Ok(Err(err @ ReopenError::NotFound(_))) => {
            fail(StatusCode::NOT_FOUND, ErrorCode::NotFound, &err.to_string())
        }
        Ok(Err(
            err @ (ReopenError::NotDismissed(_)
            | ReopenError::DeviceRevoked(_)
            | ReopenError::ByDevice(_)),
        )) => fail(StatusCode::CONFLICT, ErrorCode::Conflict, &err.to_string()),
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
