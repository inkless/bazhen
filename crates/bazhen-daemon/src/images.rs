//! `POST /v1/terminals/:id/images`: an image a person pastes, kept for a while in a file only the
//! daemon's user can reach, whose path the page pastes for the program to read. Nothing here logs
//! an image or its path.

use std::collections::VecDeque;
use std::io::Write as _;
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime};

use axum::body::Bytes;
use axum::extract::rejection::QueryRejection;
use axum::extract::{FromRequest as _, Query, Request, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use bazhen_protocol::daemon::ErrorCode;
use bazhen_protocol::ids::{AttachmentId, TerminalId};
use bazhen_protocol::terminals::{TERMINAL_IMAGE_MAX_BYTES, TerminalImage};
use tokio_util::sync::CancellationToken;

use crate::pairing::random_bytes;
use crate::private_dir::ensure_private_dir;
use crate::routes::{PathId, Shared, fail, internal};

/// How long an image is kept: long enough to finish the prompt it was pasted into.
const KEPT_FOR: Duration = Duration::from_hours(1);
/// The most bytes kept at once; the oldest go to make room.
const KEPT_MAX_BYTES: usize = 128 << 20;
const SWEEP_EVERY: Duration = Duration::from_mins(1);

/// Why an image wasn't kept.
#[derive(Debug, thiserror::Error)]
pub(crate) enum ImageError {
    #[error("only a PNG, JPEG, GIF or WebP image can be pasted")]
    NotAnImage,
    #[error("bazhen is stopping")]
    Stopping,
    #[error("the image can't be kept: {0}")]
    Io(#[from] std::io::Error),
}

/// The extension of the image `bytes` start as, whatever they were called.
fn extension(bytes: &[u8]) -> Option<&'static str> {
    match bytes {
        [0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n', ..] => Some("png"),
        [0xff, 0xd8, 0xff, ..] => Some("jpg"),
        [b'G', b'I', b'F', b'8', b'7' | b'9', b'a', ..] => Some("gif"),
        [
            b'R',
            b'I',
            b'F',
            b'F',
            _,
            _,
            _,
            _,
            b'W',
            b'E',
            b'B',
            b'P',
            ..,
        ] => Some("webp"),
        _ => None,
    }
}

#[derive(Debug)]
struct Kept {
    path: PathBuf,
    bytes: usize,
    since: SystemTime,
}

#[derive(Debug, Default)]
struct Held {
    /// Oldest first.
    kept: VecDeque<Kept>,
    stopping: bool,
}

/// The images pasted lately, in a directory made private to `uid` before each write.
#[derive(Debug)]
pub(crate) struct Images {
    dir: PathBuf,
    uid: u32,
    held: Mutex<Held>,
}

impl Images {
    /// The daemon's images, in `run`'s `images`.
    pub(crate) fn new(run: &Path, uid: u32) -> Self {
        Self {
            dir: run.join("images"),
            uid,
            held: Mutex::default(),
        }
    }

    /// Writes the image `bytes`, mode 0600, and answers where.
    ///
    /// # Errors
    ///
    /// [`ImageError`]: the bytes aren't an image's, the daemon is stopping, or the file can't be
    /// written.
    fn keep(&self, bytes: &[u8], now: SystemTime) -> Result<PathBuf, ImageError> {
        let extension = extension(bytes).ok_or(ImageError::NotAnImage)?;
        let mut held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        if held.stopping {
            return Err(ImageError::Stopping);
        }
        ensure_private_dir(&self.dir, self.uid).map_err(std::io::Error::other)?;
        let mut room: usize = held.kept.iter().map(|kept| kept.bytes).sum();
        while room + bytes.len() > KEPT_MAX_BYTES
            && let Some(oldest) = held.kept.pop_front()
        {
            room -= oldest.bytes;
            remove(&oldest.path);
        }
        let name = u128::from_ne_bytes(random_bytes()?);
        let path = self.dir.join(format!("{name:032x}.{extension}"));
        let written = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)
            .and_then(|mut file| file.write_all(bytes));
        if let Err(err) = written {
            remove(&path);
            return Err(err.into());
        }
        held.kept.push_back(Kept {
            path: path.clone(),
            bytes: bytes.len(),
            since: now,
        });
        Ok(path)
    }

    /// Removes the images kept their time.
    fn expire(&self, now: SystemTime) {
        let mut held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        held.kept.retain(|kept| {
            let old = now
                .duration_since(kept.since)
                .is_ok_and(|age| age >= KEPT_FOR);
            if old {
                remove(&kept.path);
            }
            !old
        });
    }

    /// Removes every image, one a daemon before this left included.
    pub(crate) fn clear(&self) {
        let mut held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        held.kept.clear();
        let listed = ensure_private_dir(&self.dir, self.uid)
            .map_err(std::io::Error::other)
            .and_then(|()| std::fs::read_dir(&self.dir));
        match listed {
            Ok(files) => files.flatten().for_each(|file| remove(&file.path())),
            Err(err) => tracing::warn!("bazhen: can't clear the images pasted before: {err}"),
        }
    }

    /// Removes every image and keeps none from now on.
    fn stop(&self) {
        self.held
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .stopping = true;
        self.clear();
    }
}

/// Removes the file at `path`, taking one already gone; one that can't be removed is left for the
/// next start.
fn remove(path: &Path) {
    if let Err(err) = std::fs::remove_file(path)
        && err.kind() != std::io::ErrorKind::NotFound
    {
        tracing::warn!("bazhen: can't remove a pasted image: {err}");
    }
}

/// Removes each image once it has been kept its time, and all of them at `stop`.
pub(crate) async fn forget(images: Arc<Images>, stop: CancellationToken) {
    while stop
        .run_until_cancelled(tokio::time::sleep(SWEEP_EVERY))
        .await
        .is_some()
    {
        let images = Arc::clone(&images);
        let _ = tokio::task::spawn_blocking(move || images.expire(SystemTime::now())).await;
    }
    let _ = tokio::task::spawn_blocking(move || images.stop()).await;
}

/// `?view=`: the open view the person pastes in.
fn view(query: &[(String, String)]) -> Option<AttachmentId> {
    let (_, id) = query.iter().find(|(name, _)| name == "view")?;
    AttachmentId::parse(id)
}

/// Keeps the image a person pasted in a view of terminal `id`, and answers its path. The view is
/// weighed before any of the image is read.
pub(crate) async fn paste(
    State(shared): State<Shared>,
    PathId(id): PathId,
    query: Result<Query<Vec<(String, String)>>, QueryRejection>,
    request: Request,
) -> Response {
    let Some(view) = query.ok().and_then(|Query(query)| view(&query)) else {
        return fail(
            StatusCode::BAD_REQUEST,
            ErrorCode::InvalidRequest,
            "view names the open view the image is pasted in",
        );
    };
    let (Some(streams), Some(images)) = (&shared.streams, shared.images.clone()) else {
        return fail(
            StatusCode::SERVICE_UNAVAILABLE,
            ErrorCode::Unavailable,
            "this daemon runs no terminals",
        );
    };
    if !TerminalId::parse(&id).is_some_and(|terminal| streams.views.may_type(&terminal, &view)) {
        return fail(
            StatusCode::CONFLICT,
            ErrorCode::Conflict,
            "an image can be pasted only in an open view that can type in the terminal",
        );
    }
    let bytes = match Bytes::from_request(request, &()).await {
        Ok(bytes) => bytes,
        Err(err) if err.status() == StatusCode::PAYLOAD_TOO_LARGE => {
            let most = TERMINAL_IMAGE_MAX_BYTES >> 20;
            return fail(
                StatusCode::PAYLOAD_TOO_LARGE,
                ErrorCode::InvalidRequest,
                &format!("an image can be at most {most} MiB"),
            );
        }
        Err(err) => {
            return fail(err.status(), ErrorCode::InvalidRequest, &err.body_text());
        }
    };
    let kept = tokio::task::spawn_blocking(move || images.keep(&bytes, SystemTime::now())).await;
    match kept {
        Ok(Ok(path)) => axum::Json(TerminalImage {
            path: path.to_string_lossy().into_owned(),
        })
        .into_response(),
        Ok(Err(err @ ImageError::NotAnImage)) => fail(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            ErrorCode::Unsupported,
            &err.to_string(),
        ),
        Ok(Err(err @ ImageError::Stopping)) => fail(
            StatusCode::SERVICE_UNAVAILABLE,
            ErrorCode::Unavailable,
            &err.to_string(),
        ),
        Ok(Err(err @ ImageError::Io(_))) => internal(&err),
        Err(err) => internal(&crate::joined::said(&err)),
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt as _;

    use axum::body::Body;
    use bazhen_holder_proto::body::Size;
    use bazhen_protocol::stream::Resumes;
    use serde_json::{Value, json};
    use tokio_util::task::TaskTracker;
    use tower::ServiceExt as _;

    use super::*;
    use crate::routes::{Stop, socket_router};
    use crate::shells::tests::{Harness, setup};
    use crate::stream::closing::ClosingBudget;
    use crate::stream::hub::{Attachment, JoinError, LeaveReason, Viewer};
    use crate::stream::route::{Streams, Views};
    use crate::terminals::Answer;
    use crate::testing::{TempDir, runtime};

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\nthe rest";
    const START: SystemTime = SystemTime::UNIX_EPOCH;

    fn images(run: &TempDir) -> Images {
        Images::new(run.path(), rustix::process::getuid().as_raw())
    }

    fn listed(run: &TempDir) -> Vec<PathBuf> {
        let Ok(files) = std::fs::read_dir(run.path().join("images")) else {
            return Vec::new();
        };
        let mut paths: Vec<PathBuf> = files.map(|file| file.unwrap().path()).collect();
        paths.sort();
        paths
    }

    /// A PNG of `mib` MiB.
    fn png_of(mib: usize) -> Vec<u8> {
        let mut bytes = PNG.to_vec();
        bytes.resize(mib << 20, 0);
        bytes
    }

    #[test]
    fn knows_an_image_by_its_first_bytes_and_nothing_else_by_them() {
        let known = [
            PNG,
            b"\xff\xd8\xff\xe0",
            b"GIF87a",
            b"GIF89a",
            b"RIFF\x01\x02\x03\x04WEBPVP8 ",
        ];
        assert_eq!(
            known.map(extension),
            [
                Some("png"),
                Some("jpg"),
                Some("gif"),
                Some("gif"),
                Some("webp")
            ]
        );
        let others: [&[u8]; 6] = [
            b"",
            b"\x89PNG",
            b"GIF88a",
            b"RIFF\x01\x02\x03\x04WAVEfmt ",
            b"<svg xmlns='http://www.w3.org/2000/svg'/>",
            b"#!/bin/sh\n",
        ];
        assert_eq!(others.map(extension), [None; 6]);
    }

    #[test]
    fn keeps_an_image_whole_where_only_the_daemon_s_user_can_reach_it() {
        let run = TempDir::new("images");
        let images = images(&run);
        let [first, second] = [(); 2].map(|()| images.keep(PNG, START).unwrap());
        assert_ne!(first, second);
        assert_eq!(std::fs::read(&first).unwrap(), PNG);
        let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(
            (mode(&first), mode(&run.path().join("images"))),
            (0o600, 0o700)
        );
    }

    #[test]
    fn removes_an_image_once_it_has_been_kept_an_hour_and_not_before() {
        let run = TempDir::new("images");
        let images = images(&run);
        let old = images.keep(PNG, START).unwrap();
        let new = images.keep(PNG, START + Duration::from_secs(1)).unwrap();
        images.expire(START + Duration::from_secs(3599));
        let mut both = vec![old, new.clone()];
        both.sort();
        assert_eq!(listed(&run), both);
        images.expire(START + Duration::from_secs(3600));
        assert_eq!(listed(&run), [new]);
    }

    #[test]
    fn makes_room_for_an_image_by_removing_the_oldest_alone() {
        let run = TempDir::new("images");
        let images = images(&run);
        let full = png_of(32);
        let kept: Vec<_> = (0..4).map(|_| images.keep(&full, START).unwrap()).collect();
        assert_eq!(listed(&run).len(), 4);
        let last = images.keep(PNG, START).unwrap();
        let mut left = [&kept[1..], &[last]].concat();
        left.sort();
        assert_eq!(listed(&run), left);
    }

    #[test]
    fn removes_what_a_daemon_before_it_left_and_keeps_nothing_once_it_stops() {
        let run = TempDir::new("images");
        images(&run).keep(PNG, START).unwrap();
        let images = Arc::new(images(&run));
        images.clear();
        assert_eq!(listed(&run), Vec::<PathBuf>::new());
        images.keep(PNG, START).unwrap();
        let stop = CancellationToken::new();
        stop.cancel();
        runtime().block_on(forget(Arc::clone(&images), stop));
        assert_eq!(listed(&run), Vec::<PathBuf>::new());
        assert!(matches!(images.keep(PNG, START), Err(ImageError::Stopping)));
        assert_eq!(listed(&run), Vec::<PathBuf>::new());
    }

    fn terminal() -> TerminalId {
        TerminalId::mint(1, [1; 16])
    }

    fn typing() -> AttachmentId {
        AttachmentId::mint(1, [2; 16])
    }

    fn watching() -> AttachmentId {
        AttachmentId::mint(1, [3; 16])
    }

    /// Views of `terminal()`, of which `typing()` alone may type.
    struct OneTypes;

    impl Views for OneTypes {
        fn join(
            &self,
            _: TerminalId,
            _: Viewer,
            _: Size,
            _: Option<Resumes>,
        ) -> Answer<'static, Result<Attachment, JoinError>> {
            Box::pin(std::future::ready(Err(JoinError::Ended)))
        }
        fn write(&self, _: &TerminalId, _: &AttachmentId, _: &[u8]) {}
        fn may_type(&self, on: &TerminalId, view: &AttachmentId) -> bool {
            *on == terminal() && *view == typing()
        }
        fn engage(&self, _: &TerminalId, _: &AttachmentId) {}
        fn declare_epoch(&self, _: &TerminalId, _: &AttachmentId, _: u64) {}
        fn show(&self, _: &TerminalId, _: &AttachmentId, _: bool) {}
        fn resize(&self, _: &TerminalId, _: &AttachmentId, _: Size) {}
        fn leave(&self, _: &TerminalId, _: &AttachmentId, _: LeaveReason) {}
        fn close(&self) {}
    }

    fn shared(h: &Harness, run: &TempDir) -> Shared {
        Shared {
            images: Some(Arc::new(images(run))),
            streams: Some(Streams {
                views: Arc::new(OneTypes),
                running: Arc::new(|_| Box::pin(std::future::ready(Ok(true)))),
                protocol_id: Arc::from("build"),
                closing: ClosingBudget::new(1),
                tasks: TaskTracker::new(),
                hub: TaskTracker::new(),
            }),
            ..Shared::new("f".repeat(64).as_str(), Stop::default(), h.store.clone())
        }
    }

    async fn posted(shared: &Shared, path: &str, body: Body) -> (u16, Value) {
        let request = axum::http::Request::post(path).body(body).unwrap();
        let answer = socket_router(shared.clone())
            .oneshot(request)
            .await
            .unwrap();
        let status = answer.status().as_u16();
        let body = axum::body::to_bytes(answer.into_body(), 1 << 20)
            .await
            .unwrap();
        (status, serde_json::from_slice(&body).unwrap())
    }

    fn at(terminal: &str, view: &AttachmentId) -> String {
        format!("/v1/terminals/{terminal}/images?view={}", view.as_str())
    }

    #[test]
    fn answers_the_path_of_an_image_pasted_where_the_person_may_type() {
        let (runtime, h) = (runtime(), setup(8));
        let run = TempDir::new("images");
        let shared = shared(&h, &run);
        let to = at(terminal().as_str(), &typing());
        let (status, answer) = runtime.block_on(posted(&shared, &to, Body::from(png_of(32))));
        let path = listed(&run).pop().unwrap();
        assert_eq!((status, answer), (200, json!({ "path": path })));
    }

    #[test]
    fn refuses_a_view_that_may_not_type_before_it_reads_any_of_the_image() {
        let (runtime, h) = (runtime(), setup(8));
        let run = TempDir::new("images");
        let shared = shared(&h, &run);
        let elsewhere = TerminalId::mint(1, [9; 16]);
        for (to, status, error) in [
            (at(terminal().as_str(), &watching()), 409, "conflict"),
            (at(elsewhere.as_str(), &typing()), 409, "conflict"),
            (at("term_x", &typing()), 409, "conflict"),
            (
                format!("/v1/terminals/{}/images", terminal().as_str()),
                400,
                "invalid_request",
            ),
            (
                format!("/v1/terminals/{}/images?view=me", terminal().as_str()),
                400,
                "invalid_request",
            ),
        ] {
            let unread = Body::from_stream(futures_util::stream::poll_fn(
                |_| -> std::task::Poll<Option<Result<Bytes, std::io::Error>>> {
                    panic!("the image was read")
                },
            ));
            let (said, answer) = runtime.block_on(posted(&shared, &to, unread));
            assert_eq!((said, &answer["error"]), (status, &json!(error)), "{to}");
        }
        assert_eq!(listed(&run), Vec::<PathBuf>::new());
    }

    #[test]
    fn keeps_nothing_of_a_body_too_large_or_not_an_image() {
        let (runtime, h) = (runtime(), setup(8));
        let run = TempDir::new("images");
        let shared = shared(&h, &run);
        let to = at(terminal().as_str(), &typing());
        let mut over = png_of(32);
        over.push(0);
        for (body, status, error) in [
            (over, 413, "invalid_request"),
            (b"plain text".to_vec(), 415, "unsupported"),
            (Vec::new(), 415, "unsupported"),
        ] {
            let (said, answer) = runtime.block_on(posted(&shared, &to, Body::from(body)));
            assert_eq!((said, &answer["error"]), (status, &json!(error)));
        }
        assert_eq!(listed(&run), Vec::<PathBuf>::new());
    }
}
