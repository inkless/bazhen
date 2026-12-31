//! The automatic approver's routes: its switch, on both listeners, and its Try, over HTTP alone.

use axum::body::Bytes;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use bazhen_protocol::approver::{SwitchApproverRequest, SwitchApproverResponse};
use bazhen_protocol::daemon::ErrorCode;
use bazhen_protocol::edge::{Refused, edge};
use bazhen_store::SwitchError;

use crate::callers::{Caller, caller_of};
use crate::paired::{NotPaired, PairedDevice};
use crate::routes::{Shared, fail, internal};

/// `POST /v1/approver/try`: a real call of the model.
pub(crate) async fn try_now(
    State(shared): State<Shared>,
    device: Result<PairedDevice, NotPaired>,
) -> Response {
    if let Err(err) = device {
        return err.into_response();
    }
    match &shared.own {
        Some(own) => Json(crate::approver::tried(own, &shared.store).await).into_response(),
        None => fail(
            StatusCode::SERVICE_UNAVAILABLE,
            ErrorCode::Unavailable,
            "this daemon has no approver",
        ),
    }
}

/// `POST /v1/approver`: on from a paired device alone, and never by an agent on the socket; off
/// from anyone.
pub(crate) async fn switch(
    State(shared): State<Shared>,
    device: Result<PairedDevice, NotPaired>,
    caller: Extension<Caller>,
    body: Bytes,
) -> Response {
    let on_from = match edge(&body) {
        Ok(SwitchApproverRequest { on: false }) => None,
        Ok(SwitchApproverRequest { on: true }) if caller_of(caller).is_some() => {
            let why = "an agent can't turn on the automatic approver";
            return fail(StatusCode::FORBIDDEN, ErrorCode::Forbidden, why);
        }
        Ok(SwitchApproverRequest { on: true }) => match device {
            Ok(PairedDevice(device)) => Some(device),
            Err(err) => return err.into_response(),
        },
        Err(Refused(rule)) => {
            return fail(StatusCode::BAD_REQUEST, ErrorCode::InvalidRequest, &rule);
        }
    };
    let switched = shared
        .store
        .run(move |store| store.switch_approver(on_from.as_ref()));
    match switched.await {
        Ok(Ok(())) => {
            // Off records no event for a view to follow.
            shared.hooks.approvals.nudge.nudge();
            Json(SwitchApproverResponse {}).into_response()
        }
        // Revoked since the gate let it through.
        Ok(Err(SwitchError::NotPaired(_))) => NotPaired.into_response(),
        Ok(Err(err)) => internal(&err),
        Err(err) => internal(&err),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::routes::Stop;
    use crate::testing::Made as _;
    use crate::testing::{TempDir, try_runtime};
    use bazhen_store::{NewDevice, Store};

    #[test]
    fn has_the_open_views_read_the_approver_s_switch_again_after_each_press() {
        let dir = TempDir::new("approver-views");
        let path = dir.path().join("bazhen.db");
        let mut store = Store::open(&path).unwrap();
        let phone = NewDevice {
            name: "Phone".to_owned(),
            public_key: crate::testing::a_key(),
            origin: "https://h".to_owned(),
        };
        let phone = store.pair_device(&phone).unwrap().device_id;
        let (store, thread) = crate::writer::start(store, &path).unwrap();
        let shared = Shared::new("f".repeat(64).as_str(), Stop::default(), store);
        let nudge = shared.hooks.approvals.nudge.clone();
        let press = async |on: bool| {
            let device = Ok(PairedDevice(phone.clone()));
            let body = Bytes::from(format!(r#"{{"on":{on}}}"#));
            let answer = switch(
                State(shared.clone()),
                device,
                axum::Extension(crate::testing::caller(None)),
                body,
            )
            .await;
            (answer.status(), nudge.was_nudged())
        };
        let pressed = try_runtime()
            .unwrap()
            .block_on(async { [press(true).await, press(false).await] });
        assert_eq!(pressed, [(StatusCode::OK, true); 2]);
        thread.finish();
    }
}
