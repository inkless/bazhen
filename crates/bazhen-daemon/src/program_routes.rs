//! The programs' routes, over HTTP alone: what is confirmed is what a paired device read, so
//! confirming, stopping and trying one are a paired device's, and its text is only the human's.
//! `answers.toml` is confirmed and stopped by them too, under that name. The approver's switch is
//! here too, on both listeners.

use axum::body::Bytes;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use bazhen_protocol::daemon::ErrorCode;
use bazhen_protocol::edge::{Refused, edge};
use bazhen_protocol::programs::{
    ConfirmProgramRequest, SwitchApproverRequest, SwitchApproverResponse,
};

use crate::callers::{Caller, caller_of};
use crate::paired::{NotPaired, PairedDevice};
use crate::programs::{ProgramError, of_the_store};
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
        ProgramError::NotPaired(_) => (StatusCode::FORBIDDEN, ErrorCode::Forbidden),
        ProgramError::Stopping => (StatusCode::SERVICE_UNAVAILABLE, ErrorCode::Unavailable),
        ProgramError::Internal(_) => return internal(err),
    };
    fail(status, code, &err.to_string())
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
    device: Result<PairedDevice, NotPaired>,
    body: Bytes,
) -> Response {
    let ConfirmProgramRequest { digest } = match edge(&body) {
        Ok(asked) => asked,
        Err(Refused(rule)) => {
            return fail(StatusCode::BAD_REQUEST, ErrorCode::InvalidRequest, &rule);
        }
    };
    let confirmed = async {
        let PairedDevice(device) = device?;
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
    device: Result<PairedDevice, NotPaired>,
) -> Response {
    let stopped = async {
        let PairedDevice(device) = device?;
        shared.programs.stop(&shared.store, name, device).await
    };
    done(stopped.await)
}

/// `POST /v1/programs/:name/try`.
pub(crate) async fn try_now(
    State(shared): State<Shared>,
    PathId(name): PathId,
    device: Result<PairedDevice, NotPaired>,
) -> Response {
    let tried = async {
        device?;
        shared.programs.try_now(&shared.store, name).await
    };
    match tried.await {
        Ok(ran) => Json(ran).into_response(),
        Err(err) => refusal(&err),
    }
}

/// `POST /v1/approver/try`: a real call of the model.
pub(crate) async fn try_approver(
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

/// `POST /v1/approver`: on from a paired device alone, and never by an agent, whatever cookie it
/// holds; off from anyone.
pub(crate) async fn switch_approver(
    State(shared): State<Shared>,
    device: Result<PairedDevice, NotPaired>,
    caller: Option<Extension<Caller>>,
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
        Ok(Err(err)) => refusal(&of_the_store(err)),
        Err(err) => internal(&err),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::routes::Stop;
    use crate::testing::{TempDir, try_runtime};
    use bazhen_store::{NewDevice, Store};

    #[test]
    fn has_the_open_views_read_the_approver_s_switch_again_after_each_press() {
        let dir = TempDir::new("approver-views");
        let path = dir.path().join("bazhen.db");
        let mut store = Store::open(&path).unwrap();
        let phone = NewDevice {
            name: "Phone".to_owned(),
            token_hash: "h".to_owned(),
            secure: true,
            origin: "https://h".to_owned(),
            address: None,
            forwarded: false,
        };
        let phone = store.pair_device(&phone).unwrap().device_id;
        let (store, thread) = crate::writer::start(store, &path).unwrap();
        let shared = Shared::new("f".repeat(64).as_str(), Stop::default(), store);
        let nudge = shared.hooks.approvals.nudge.clone();
        let press = async |on: bool| {
            let device = Ok(PairedDevice(phone.clone()));
            let body = Bytes::from(format!(r#"{{"on":{on}}}"#));
            let answer = switch_approver(State(shared.clone()), device, None, body).await;
            (answer.status(), nudge.was_nudged())
        };
        let pressed = try_runtime()
            .unwrap()
            .block_on(async { [press(true).await, press(false).await] });
        assert_eq!(pressed, [(StatusCode::OK, true); 2]);
        thread.finish();
    }
}
