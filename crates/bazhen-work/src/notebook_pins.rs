//! The files of the notebook the human pinned, so that Details keep each at the top of its list. The
//! lists of a task's files and of an agent's own say which of theirs are.

use axum::Extension;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse as _, Response};
use bazhen_daemon::files::below;
use bazhen_daemon::layer::{Caller, Folders, RouteCore, fail, internal};
use bazhen_protocol::daemon::ErrorCode;
use bazhen_protocol::edge::{EdgeCheck, Refused, edge};
use bazhen_protocol::folders::FolderFiles;
use bazhen_store::Gated;
use serde::{Deserialize, Serialize};
use std::path::Path;

use crate::notebook_file::{here, missing};
use crate::notebook_opened::{NOTEBOOK_ADDRESS_MAX_CHARS, names_a_page};
use crate::store::pins;
use crate::store::task_reads::TaskReadError;

/// `POST /v1/notebook-pins`: the human pinned a file, or unpinned it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct PinNotebookRequest {
    #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 200)))]
    pub idempotency_key: String,
    /// Its [`bazhen_protocol::folders::FolderFile::address`].
    #[cfg_attr(
        feature = "schema",
        schemars(length(min = 1, max = NOTEBOOK_ADDRESS_MAX_CHARS))
    )]
    pub address: String,
    pub pinned: bool,
}

/// What `POST /v1/notebook-pins` answers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct PinNotebookResponse {
    /// Whether it is pinned now.
    pub pinned: bool,
}

impl EdgeCheck for PinNotebookRequest {
    fn checked(self) -> Result<Self, Refused> {
        names_a_page(&self.idempotency_key, &self.address)?;
        Ok(self)
    }
}

/// A pinned file that is there.
struct Pinned {
    /// The path it is kept by, which is not where it is once its task's folder moved.
    kept: String,
    address: String,
}

/// The pinned files that are there, in the order they were pinned.
fn pinned(gated: &Gated<'_>, folders: &Folders) -> Result<Vec<Pinned>, TaskReadError> {
    let mut found = Vec::new();
    for kept in pins::all(gated)? {
        if let Some((_, address)) = here(gated, folders, Path::new(&kept))? {
            found.push(Pinned { kept, address });
        }
    }
    Ok(found)
}

/// Answers `files`, a folder's, with which of them are pinned.
pub(crate) async fn listed(core: &RouteCore, mut files: FolderFiles) -> Response {
    let folders = core.folders();
    let read = core.read(move |gated| Ok(pinned(gated, &folders)));
    let pinned = match read.await {
        Ok(Ok(Ok(pinned))) => pinned,
        Ok(Ok(Err(err))) => return internal(&err),
        Ok(Err(err)) => return internal(&err),
        Err(err) => return internal(&err),
    };
    for Pinned { address, .. } in pinned {
        let is_listed = files.files.iter().any(|file| file.address == address);
        if is_listed && !files.pinned.contains(&address) {
            files.pinned.push(address);
        }
    }
    axum::Json(files).into_response()
}

/// `POST /v1/notebook-pins`: a file the human pinned, or unpinned, by their word.
pub(crate) async fn pin(
    State(core): State<RouteCore>,
    Extension(caller): Extension<Caller>,
    body: Bytes,
) -> Response {
    let asked = match edge::<PinNotebookRequest>(&body) {
        Ok(asked) => asked,
        Err(refused) => {
            return fail(
                StatusCode::BAD_REQUEST,
                ErrorCode::InvalidRequest,
                &refused.0,
            );
        }
    };
    let Some(path) = below(&asked.address) else {
        return missing();
    };
    let folders = core.folders();
    let named = path.clone();
    let read = core.read(move |gated| {
        let found = here(gated, &folders, &named).and_then(|found| {
            let Some((path, address)) = found else {
                return Ok(None);
            };
            let mut pinned = pinned(gated, &folders)?;
            pinned.retain(|it| it.address == address);
            let kept: Vec<String> = pinned.into_iter().map(|it| it.kept).collect();
            Ok(Some((path, kept)))
        });
        Ok(found)
    });
    let found = match read.await {
        Ok(Ok(Ok(found))) => found,
        Ok(Ok(Err(err))) => return internal(&err),
        Ok(Err(err)) => return internal(&err),
        Err(err) => return internal(&err),
    };
    let is_pinned = asked.pinned;
    // One that is gone is unpinned by the path it had.
    let (path, kept) = match found {
        Some(found) => found,
        None if is_pinned => return missing(),
        None => (path, Vec::new()),
    };
    let path = path.to_string_lossy().into_owned();
    let core = core.acting_for(&caller);
    let wrote = core.write(move |tx| {
        if !is_pinned {
            return kept
                .iter()
                .chain([&path])
                .try_for_each(|it| pins::unpin(tx, it));
        }
        if kept.is_empty() {
            pins::pin(tx, &path)?;
        }
        Ok(())
    });
    match wrote.await {
        Ok(Ok(())) => axum::Json(PinNotebookResponse { pinned: is_pinned }).into_response(),
        Ok(Err::<_, rusqlite::Error>(err)) => internal(&err),
        Err(err) => internal(&err),
    }
}
