//! What an agent keeps in a folder of its own, where its preset names one.

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse as _, Response};
use bazhen_daemon::layer::{PathId, RouteCore, fail, internal};
use bazhen_protocol::daemon::ErrorCode;
use bazhen_protocol::folders::FolderFiles;
use bazhen_protocol::names::AgentName;

use crate::notebook::TOLD;
use crate::presets::preset_of;

/// `GET /v1/agents/:id/files`: what the agent's own folder holds, to the human. It is the folder its
/// preset names now, for the name the agent was launched with: what it was told keeps that name when
/// the agent is renamed.
pub(crate) async fn files(State(core): State<RouteCore>, PathId(id): PathId) -> Response {
    let asked = id.clone();
    let read = core
        .read(move |gated| {
            let reads = gated.reads();
            let Some(agent) = reads.resolve_agent(&asked)? else {
                return Ok(None);
            };
            let name = reads.launched_name(&agent)?;
            Ok(reads.launched_with(&agent)?.map(|launch| (launch, name)))
        })
        .await;
    let (launch, name) = match read {
        Ok(Ok(Some(agent))) => agent,
        Ok(Ok(None)) => {
            return fail(
                StatusCode::NOT_FOUND,
                ErrorCode::NotFound,
                &format!("no agent {id}"),
            );
        }
        Ok(Err(err)) => return internal(&err),
        Err(err) => return internal(&err),
    };
    let name = name.and_then(|name| AgentName::parse(&name).ok());
    let (Some(name), Some(preset)) = (name, preset_of(&launch.labels)) else {
        return axum::Json(FolderFiles::default()).into_response();
    };
    let config = crate::config::at(core.config());
    let folders = core.folders();
    let listed = core
        .blocking(move || {
            let Some(below) = config.current().notes_folder(&preset, &name) else {
                return Ok(FolderFiles::default());
            };
            folders.files(&launch.project, below.as_ref(), &TOLD)
        })
        .await;
    match listed {
        Ok(Ok(files)) => axum::Json(files).into_response(),
        Ok(Err(err)) => internal(&err),
        Err(err) => internal(&err),
    }
}
