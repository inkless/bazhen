//! What the human sets of the daily look in the page, and the restart they press there.

use axum::Json;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse as _, Response};
use bazhen_protocol::daemon::ErrorCode;
use bazhen_protocol::edge::{Refused, edge};
use bazhen_protocol::latest::Released;
use bazhen_protocol::updates::{
    CloseUpdateRequest, CloseUpdateResponse, RestartResponse, SwitchLookRequest, SwitchLookResponse,
};
use bazhen_store::{AppendError, Writer};
use serde::Serialize;

use crate::paired::{NotPaired, PairedDevice};
use crate::routes::{Shared, fail, internal};
use crate::updates::{Unbegun, begin};
use bazhen_install::runs::{Act, NotBegun};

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

/// `POST /v1/updates/restart`, from a paired device alone: `bazhen restart`, which looks before it stops
/// anything.
pub(crate) async fn restart(
    State(shared): State<Shared>,
    device: Result<PairedDevice, NotPaired>,
) -> Response {
    if let Err(refused) = device {
        return refused.into_response();
    }
    match tokio::task::spawn_blocking(move || begin(&shared, Act::Restart)).await {
        Ok(Ok(())) => Json(RestartResponse {}).into_response(),
        Ok(Err(why)) => {
            let (status, code) = match why {
                Unbegun::Nowhere => (StatusCode::UNPROCESSABLE_ENTITY, ErrorCode::Unsupported),
                Unbegun::NotBegun(NotBegun::Busy) => (StatusCode::CONFLICT, ErrorCode::Conflict),
                Unbegun::NotBegun(NotBegun::NotRun(_)) => {
                    (StatusCode::BAD_GATEWAY, ErrorCode::LaunchFailed)
                }
            };
            fail(status, code, &why.to_string())
        }
        Err(err) => internal(&err),
    }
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
    use crate::testing::Made as _;
    use bazhen_install::stand_in::StandIn;
    use bazhen_protocol::ids::DeviceId;
    use bazhen_protocol::latest::Latest;
    use bazhen_protocol::views::{UpdateFailure, UpdateGoing};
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

    /// What the daemon that was started from `install` knows of updates, its state in `dir`.
    fn of(install: &StandIn, dir: &std::path::Path) -> crate::updates::Updates {
        crate::updates::Updates::by(Some(install.this())).at(&dir.join("sock"), dir)
    }

    /// A daemon with what it knows of `updates`.
    fn daemon(updates: crate::updates::Updates) -> (Shared, crate::writer::Thread, TempDir) {
        let dir = TempDir::new("updates-restart");
        let path = dir.path().join("bazhen.db");
        let (store, thread) = crate::writer::start(Store::open(&path).unwrap(), &path).unwrap();
        let shared = Shared::new(&"f".repeat(64), Stop::default(), store).with_updates(updates);
        (shared, thread, dir)
    }

    /// What a press of Restart is answered, by its status.
    async fn restarted(shared: &Shared, is_paired: bool) -> u16 {
        let device = if is_paired {
            Ok(PairedDevice(DeviceId::mint(1, [1; 16])))
        } else {
            Err(NotPaired)
        };
        let answer = restart(State(shared.clone()), device).await;
        answer.status().as_u16()
    }

    /// Whether open pages are told within five seconds.
    async fn told(shared: &Shared) -> bool {
        let nudged = shared.hooks.approvals.nudge.nudged();
        let within = std::time::Duration::from_secs(5);
        tokio::time::timeout(within, nudged).await.is_ok()
    }

    #[test]
    fn restarts_by_the_installs_own_command_for_a_paired_device_alone_and_once_at_a_time() {
        let dir = TempDir::new("updates-pressed");
        let script = "echo \"$*\" >>ran; while [ -e ran ] && [ ! -e go ]; do sleep 0.02; done; echo full >&2; exit 1";
        let install = StandIn::that(script, dir.path()).unwrap();
        let (shared, thread, _dir) = daemon(of(&install, dir.path()));
        runtime().block_on(async {
            let refused = restarted(&shared, false).await;
            let (pressed, again) = (
                restarted(&shared, true).await,
                restarted(&shared, true).await,
            );
            assert_eq!([refused, pressed, again], [403, 200, 409]);
            assert!(told(&shared).await, "as it begins");
            assert_eq!(
                shared.updates.state_of_runs().0,
                Some(UpdateGoing { to: None })
            );
            std::fs::write(dir.path().join("go"), "").unwrap();
            assert!(told(&shared).await, "as it ends");
        });
        let failed = UpdateFailure {
            to: None,
            went_back: false,
            why: Some("full".to_owned()),
        };
        assert_eq!(shared.updates.state_of_runs(), (None, Some(failed)));
        let ran = std::fs::read_to_string(dir.path().join("ran"));
        assert_eq!(ran.unwrap(), "restart\n");
        thread.finish();
    }

    #[test]
    fn says_why_it_cant_restart_from_no_install_or_without_its_bazhen() {
        let dir = TempDir::new("updates-gone");
        let gone = StandIn::that("", dir.path()).unwrap();
        let updates = of(&gone, dir.path());
        std::fs::remove_file(gone.folder.join("bazhen")).unwrap();
        let answers = [crate::updates::Updates::default(), updates].map(|updates| {
            let (shared, thread, _dir) = daemon(updates);
            let status = runtime().block_on(restarted(&shared, true));
            let nudged = shared.hooks.approvals.nudge.was_nudged();
            thread.finish();
            (status, nudged)
        });
        assert_eq!(answers, [(422, false), (502, true)]);
    }
}
