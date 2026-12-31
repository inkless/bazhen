//! What the human does about other computers in Settings, and what they call this one, over HTTP alone
//! and from a paired device: nothing connects to another, and no agent writes there, before they turned
//! that on.

use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use bazhen_protocol::away::computer_name;
use bazhen_protocol::computers::{
    ChangeComputerRequest, ConnectComputerRequest, NameComputerRequest,
};
use bazhen_protocol::daemon::ErrorCode;
use bazhen_protocol::edge::{Refused, edge};
use bazhen_protocol::ids::HostId;
use bazhen_protocol::names::ComputerName;
use bazhen_store::{ComputerLink, Connected};

use crate::away::tries::Ask;
use crate::away::{Over, told};
use crate::paired::{NotPaired, PairedDevice};
use crate::routes::{PathId, Shared, fail};

/// Why a press did nothing.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
enum NotDone {
    #[error(transparent)]
    NotPaired(#[from] NotPaired),
    #[error("{0}")]
    BadRequest(String),
    #[error("no computer has that id")]
    Unknown,
    #[error("that is this computer itself")]
    Itself,
    #[error("it connects to this computer by itself, so its agents can write here already")]
    ByItself,
    #[error("another computer goes by that name here: give this one another name")]
    NameTaken,
    #[error("this computer doesn't connect to it")]
    NotConnected,
    #[error("it was turned on there, and is connected: turn it off there")]
    Stands,
    #[error("{0}")]
    Internal(String),
}

impl IntoResponse for NotDone {
    fn into_response(self) -> Response {
        let (status, code) = match &self {
            Self::NotPaired(_) => (StatusCode::FORBIDDEN, ErrorCode::Forbidden),
            Self::BadRequest(_) => (StatusCode::BAD_REQUEST, ErrorCode::InvalidRequest),
            Self::Unknown => (StatusCode::NOT_FOUND, ErrorCode::NotFound),
            Self::Itself | Self::ByItself | Self::NameTaken | Self::NotConnected | Self::Stands => {
                (StatusCode::CONFLICT, ErrorCode::Conflict)
            }
            Self::Internal(why) => return crate::routes::internal(why),
        };
        fail(status, code, &self.to_string())
    }
}

fn answer(done: Result<(), NotDone>) -> Response {
    match done {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(why) => why.into_response(),
    }
}

fn of(id: &str) -> Result<HostId, NotDone> {
    HostId::parse(id).ok_or(NotDone::Unknown)
}

/// What the store made of a press.
fn came_to(connected: Connected) -> Result<(), NotDone> {
    match connected {
        Connected::Yes => Ok(()),
        Connected::Itself => Err(NotDone::Itself),
        Connected::ByItself => Err(NotDone::ByItself),
        Connected::NameTaken => Err(NotDone::NameTaken),
        Connected::Off => Err(NotDone::NotConnected),
    }
}

fn called(name: &str) -> Result<ComputerName, NotDone> {
    computer_name(name).ok_or_else(|| NotDone::BadRequest("name can't be used".to_owned()))
}

/// `POST /v1/computers/:id/connect`: has this computer connect to that one.
pub(crate) async fn connect(
    State(shared): State<Shared>,
    PathId(id): PathId,
    device: Result<PairedDevice, NotPaired>,
    body: Bytes,
) -> Response {
    let connected = async {
        device?;
        let id = of(&id)?;
        let asked: ConnectComputerRequest =
            edge(&body).map_err(|Refused(rule)| NotDone::BadRequest(rule))?;
        let link = ComputerLink {
            id,
            name: called(&asked.name)?,
            destination: asked.ssh,
        };
        let host = Arc::clone(&shared.host);
        let connected = shared
            .store
            .run(move |store| store.write_durable(|w| w.connect_computer(&link, &host)));
        let connected = connected
            .await
            .map_err(|err| NotDone::Internal(err.to_string()))?
            .map_err(|err: rusqlite::Error| NotDone::Internal(err.to_string()))?;
        came_to(connected)?;
        // Dials it at once where it is new or its `ssh` is, and leaves the line as it is otherwise.
        shared.lines.settle();
        Ok(())
    };
    answer(connected.await)
}

/// `POST /v1/computers/:id/change`: has this computer reach that one by another `ssh`, or call it
/// otherwise, from now on, which keeps what waits for it. One that messages aren't on with stays so.
pub(crate) async fn change(
    State(shared): State<Shared>,
    PathId(id): PathId,
    device: Result<PairedDevice, NotPaired>,
    body: Bytes,
) -> Response {
    let changed = async {
        device?;
        let id = of(&id)?;
        let asked: ChangeComputerRequest =
            edge(&body).map_err(|Refused(rule)| NotDone::BadRequest(rule))?;
        let name = asked.name.as_deref().map(called).transpose()?;
        let host = Arc::clone(&shared.host);
        let changed = shared.store.run(move |store| {
            store.write_durable(|w| {
                w.change_computer(&id, asked.ssh.as_deref(), name.as_ref(), &host)
            })
        });
        let changed = changed
            .await
            .map_err(|err| NotDone::Internal(err.to_string()))?
            .map_err(|err: rusqlite::Error| NotDone::Internal(err.to_string()))?;
        came_to(changed)?;
        shared.lines.settle();
        Ok(())
    };
    answer(changed.await)
}

/// `POST /v1/computer/name`: what the person calls this computer from now on. Each other computer is
/// told as a line begins, so those that stand begin again.
pub(crate) async fn name(
    State(shared): State<Shared>,
    device: Result<PairedDevice, NotPaired>,
    body: Bytes,
) -> Response {
    let named = async {
        device?;
        let NameComputerRequest { name } =
            edge(&body).map_err(|Refused(rule)| NotDone::BadRequest(rule))?;
        let is_new = shared
            .store
            .run(move |store| store.write_durable(|w| w.name_computer(name.as_deref())));
        let is_new = is_new
            .await
            .map_err(|err| NotDone::Internal(err.to_string()))?
            .map_err(|err: rusqlite::Error| NotDone::Internal(err.to_string()))?;
        if is_new {
            shared.lines.end_all(Over::Anew);
            // No event says it, and the open pages show it.
            shared.hooks.approvals.nudge.nudge();
        }
        Ok(())
    };
    answer(named.await)
}

/// `POST /v1/computers/:id/disconnect`: takes that back, and what waits for that computer is given
/// up. One that connects by itself is forgotten so where it isn't connected now: it would only
/// connect again.
pub(crate) async fn disconnect(
    State(shared): State<Shared>,
    PathId(id): PathId,
    device: Result<PairedDevice, NotPaired>,
) -> Response {
    let disconnected = async {
        device?;
        let id = of(&id)?;
        let (gone, lines) = (id.clone(), shared.lines.clone());
        let done = told::giving_up(&shared, move |w| {
            let mut turned_on = w.reads().computer_links()?.into_iter();
            if !turned_on.any(|link| link.id == gone) && lines.connected().has(&gone) {
                return Ok((Err(NotDone::Stands), Vec::new()));
            }
            Ok(match w.disconnect_computer(&gone)? {
                None => (Err(NotDone::Unknown), Vec::new()),
                Some(gave_up) => (Ok(()), gave_up),
            })
        });
        done.await.map_err(NotDone::Internal)??;
        shared.lines.end(&id, Over::Disconnected);
        shared.lines.settle();
        Ok(())
    };
    answer(disconnected.await)
}

/// `POST /v1/computers/:id/retry`.
pub(crate) async fn retry(
    State(shared): State<Shared>,
    PathId(id): PathId,
    device: Result<PairedDevice, NotPaired>,
) -> Response {
    let asked = || {
        device?;
        let is_dialled = shared.lines.ask(&of(&id)?, Ask::Again);
        is_dialled.then_some(()).ok_or(NotDone::NotConnected)
    };
    answer(asked())
}
