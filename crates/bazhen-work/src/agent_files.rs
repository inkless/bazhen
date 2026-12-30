//! What an agent keeps in a folder of its own, where it has one.

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse as _, Response};
use bazhen_daemon::layer::{PathId, Reach, RouteCore, fail, internal};
use bazhen_protocol::daemon::ErrorCode;
use bazhen_protocol::folders::FolderFiles;

use crate::notebook::TOLD;
use crate::notes_folder::at;
use crate::task_verbs::granting;

/// `GET /v1/agents/:id/files`: what the agent's own folder holds, to the human. It is the one set on
/// it, or else the folder its preset names now, for the name the agent was launched with: what it was
/// told keeps that name when the agent is renamed.
pub(crate) async fn files(State(core): State<RouteCore>, PathId(id): PathId) -> Response {
    let own = match at(&core, id.clone()).await {
        Ok(Some(Some(own))) => own,
        Ok(Some(None)) => return axum::Json(FolderFiles::default()).into_response(),
        Ok(None) => {
            return fail(
                StatusCode::NOT_FOUND,
                ErrorCode::NotFound,
                &format!("no agent {id}"),
            );
        }
        Err(err) => return granting(err),
    };
    let folders = core.folders();
    let listed = core.blocking(move || folders.files_at(&own, Reach::Whole, &TOLD));
    match listed.await {
        Ok(Ok(files)) => crate::notebook_pins::listed(&core, files).await,
        Ok(Err(err)) => internal(&err),
        Err(err) => internal(&err),
    }
}
