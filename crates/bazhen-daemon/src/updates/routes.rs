//! What the human sets of the daily look in the page.

use axum::Json;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse as _, Response};
use bazhen_protocol::daemon::ErrorCode;
use bazhen_protocol::edge::{Refused, edge};
use bazhen_protocol::latest::Released;
use bazhen_protocol::updates::{
    CloseUpdateRequest, CloseUpdateResponse, SwitchLookRequest, SwitchLookResponse,
};
use bazhen_store::{AppendError, Writer};
use serde::Serialize;

use crate::paired::{NotPaired, PairedDevice};
use crate::routes::{Shared, fail, internal};

/// `POST /v1/updates/look`, from a paired device alone: whether the daemon looks once a day.
pub(crate) async fn switch(
    State(shared): State<Shared>,
    device: Result<PairedDevice, NotPaired>,
    body: Bytes,
) -> Response {
    if let Err(refused) = device {
        return refused.into_response();
    }
    let on = match edge(&body) {
        Ok(SwitchLookRequest { on }) => on,
        Err(Refused(rule)) => return invalid(&rule),
    };
    let kept = keep(&shared, SwitchLookResponse {}, move |w| w.switch_look(on)).await;
    shared.updates.see();
    kept
}

/// `POST /v1/updates/close`, from a paired device alone: the line that says a newer Bazhen is here goes,
/// on every device, until there is one newer still.
pub(crate) async fn close(
    State(shared): State<Shared>,
    device: Result<PairedDevice, NotPaired>,
    body: Bytes,
) -> Response {
    if let Err(refused) = device {
        return refused.into_response();
    }
    let version = match edge(&body) {
        Ok(CloseUpdateRequest { version }) => Released::parse(&version),
        Err(Refused(rule)) => return invalid(&rule),
    };
    // The edge took it for a version.
    let Some(version) = version else {
        return invalid("version is a release's");
    };
    let write = move |w: &Writer<'_>| w.close_update(version);
    keep(&shared, CloseUpdateResponse {}, write).await
}

/// Has the store `write` and the open pages read again, and answers `done`, or why not.
async fn keep(
    shared: &Shared,
    done: impl Serialize,
    write: impl FnOnce(&Writer<'_>) -> rusqlite::Result<()> + Send + 'static,
) -> Response {
    let kept = shared
        .store
        .run(move |store| store.write(|w| Ok::<_, AppendError>(write(w)?)));
    match kept.await {
        Ok(Ok(())) => {
            // No event says it.
            shared.hooks.approvals.nudge.nudge();
            Json(done).into_response()
        }
        Ok(Err(err)) => internal(&err),
        Err(err) => internal(&err),
    }
}

fn invalid(rule: &str) -> Response {
    fail(StatusCode::BAD_REQUEST, ErrorCode::InvalidRequest, rule)
}

#[cfg(test)]
mod tests {
    use bazhen_protocol::ids::DeviceId;
    use bazhen_protocol::latest::Latest;
    use bazhen_store::{Store, Updates};

    use super::*;
    use crate::routes::Stop;
    use crate::testing::{TempDir, runtime};

    /// What `press` answers a paired device or another, over a store that heard of 0.3.0; whether the
    /// open pages are to read again; and what is kept.
    fn pressed<F: Future<Output = Response>>(
        press: impl FnOnce(Shared, Result<PairedDevice, NotPaired>) -> F,
        paired: bool,
    ) -> (u16, bool, Updates) {
        let dir = TempDir::new("updates-routes");
        let path = dir.path().join("bazhen.db");
        let mut store = Store::open(&path).unwrap();
        let file = crate::updates::testing::file("0.3.0");
        let latest = Latest::read(file.as_bytes()).unwrap();
        store
            .write(|w| Ok::<_, AppendError>(w.look_heard(&latest)?))
            .unwrap();
        let (store, thread) = crate::writer::start(store, &path).unwrap();
        let shared = Shared::new(&"f".repeat(64), Stop::default(), store);
        let device = if paired {
            Ok(PairedDevice(DeviceId::mint(1, [1; 16])))
        } else {
            Err(NotPaired)
        };
        let answer = runtime().block_on(press(shared.clone(), device));
        let kept = shared.store.reader().unwrap().reads().updates().unwrap();
        let nudged = shared.hooks.approvals.nudge.was_nudged();
        thread.finish();
        (answer.status().as_u16(), nudged, kept)
    }

    #[test]
    fn switches_the_look_for_a_paired_device_alone() {
        let off = |shared, device| switch(State(shared), device, Bytes::from(r#"{"on":false}"#));
        let [paired, other] = [true, false].map(|paired| {
            let (status, nudged, kept) = pressed(off, paired);
            (status, nudged, kept.look)
        });
        assert_eq!((paired, other), ((200, true, false), (403, false, true)));
    }

    #[test]
    fn closes_the_line_of_the_version_it_named_for_a_paired_device_alone() {
        let closed = |body: &'static str, paired| {
            let press = |shared, device| close(State(shared), device, Bytes::from(body));
            let (status, nudged, kept) = pressed(press, paired);
            (
                status,
                nudged,
                kept.closed.map(|version| version.to_string()),
            )
        };
        let shown = r#"{"version":"0.3.0"}"#;
        assert_eq!(
            [
                closed(shown, true),
                closed(shown, false),
                closed(r#"{"version":"0.2.0"}"#, true),
                closed(r#"{"version":"latest"}"#, true),
            ],
            [
                (200, true, Some("0.3.0".to_owned())),
                (403, false, None),
                (200, true, None),
                (400, false, None),
            ]
        );
    }
}
