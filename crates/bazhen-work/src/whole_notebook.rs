//! Every folder of the notebook that holds a file.

use axum::extract::State;
use axum::response::{IntoResponse as _, Response};
use bazhen_daemon::layer::{RouteCore, internal};
use serde::{Deserialize, Serialize};

use crate::notebook::{TOLD, whole};
use crate::notebook_file::{NotebookFolder, projects, shown};
use crate::store::notes_folders;

/// `GET /v1/notebook`: every folder of the notebook that holds a file, as it is now.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Notebook {
    /// In no order to show them in.
    pub folders: Vec<NotebookFolder>,
    /// Whether there may be folders beyond those here. One that is here says itself whether it may
    /// hold more files.
    pub more: bool,
}

/// `GET /v1/notebook`: all of it, to the human.
pub(crate) async fn all(State(core): State<RouteCore>) -> Response {
    let (config, folders) = (crate::config::at(core.config()), core.folders());
    let read = core.read(|gated| Ok((notes_folders::all(gated)?, projects(gated)?)));
    let (set, projects) = match read.await {
        Ok(Ok(known)) => known,
        Ok(Err(err)) => return internal(&err),
        Err(err) => return internal(&err),
    };
    let listed = core
        .blocking(move || {
            let now = config.current();
            folders.everything(|dir| whole(&now, &set, dir), &TOLD)
        })
        .await;
    let listed = match listed {
        Ok(Ok(listed)) => listed,
        Ok(Err(err)) => return internal(&err),
        Err(err) => return internal(&err),
    };
    let more = listed.more;
    let read = core
        .read(move |gated| {
            let folders = listed.folders.into_iter();
            Ok(folders
                .map(|(dir, files)| shown(gated, &projects, &dir, files))
                .collect::<Result<Vec<_>, _>>())
        })
        .await;
    match read {
        Ok(Ok(Ok(folders))) => axum::Json(Notebook { folders, more }).into_response(),
        Ok(Ok(Err(err))) => internal(&err),
        Ok(Err(err)) => internal(&err),
        Err(err) => internal(&err),
    }
}
