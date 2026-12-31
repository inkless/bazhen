//! `POST /v1/agents/:id/messages`, which may send to another computer: what is sent here is mail's.

use axum::body::Bytes;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use bazhen_protocol::edge::edge;
use bazhen_protocol::mail::SendMessageRequest;

use super::AwayShared;
use bazhen_access::identity::{Caller, caller_of};
use bazhen_agents::mail::{Sending, refusal, send_here};
use bazhen_answers::PathId;

/// `POST /v1/agents/:id/messages`: the human sends as Bazhen, an agent as itself. The
/// path names the agent by its id or its live name, resolved before the key is replayed.
pub async fn send_message(
    State(shared): State<AwayShared>,
    PathId(reference): PathId,
    caller: axum::Extension<Caller>,
    body: Bytes,
) -> Response {
    let sent = async {
        let req =
            edge::<SendMessageRequest>(&body).map_err(|refused| Sending::Invalid(refused.0))?;
        let caller = caller_of(caller);
        if let Some(on) = req.on.clone() {
            return super::send::send(&shared, caller, reference, on, req).await;
        }
        let by_agent = caller.is_some();
        match send_here(&shared, caller, reference, req).await {
            // The human can't write to another computer, so isn't told of its agents.
            Err(Sending::Unnamed(reference)) if by_agent => {
                let found = super::list::elsewhere(&shared, &reference).await;
                Err(found.map_or(Sending::Unnamed(reference), Sending::Elsewhere))
            }
            sent => sent,
        }
    };
    match sent.await {
        Ok(response) => axum::Json(response).into_response(),
        Err(err) => refusal(&err),
    }
}
