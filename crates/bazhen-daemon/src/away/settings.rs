//! What the human does about other computers in Settings, over HTTP alone and from a paired device:
//! an agent can name one in `config.toml`, and nothing connects to it before the human said so.

use axum::body::Bytes;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use bazhen_protocol::computers::ConnectComputerRequest;
use bazhen_protocol::daemon::ErrorCode;
use bazhen_protocol::edge::{Refused, edge};
use bazhen_protocol::ids::HostId;
use bazhen_protocol::mail_events::AwayRefused;
use bazhen_protocol::names::ComputerName;

use super::tries::Ask;
use super::{Over, dial, told};
use crate::paired::{NotPaired, PairedDevice};
use crate::routes::{PathId, Shared, fail};

/// Why a press did nothing.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
enum NotDone {
    #[error(transparent)]
    NotPaired(#[from] NotPaired),
    #[error("{0}")]
    BadRequest(String),
    #[error("no computer is named so")]
    Unknown,
    #[error("its entry in config.toml changed since you looked: look at it again")]
    Changed,
    #[error("another Bazhen answers there now than the one you saw: look at it again")]
    AnotherSince,
    #[error("press Connect first")]
    NotConnected,
    #[error("it is connected: only one that isn't can be forgotten")]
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
            Self::Changed | Self::AnotherSince | Self::NotConnected | Self::Stands => {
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

fn named(name: &str) -> Result<ComputerName, NotDone> {
    ComputerName::parse(name).map_err(|_| NotDone::Unknown)
}

/// `POST /v1/computers/:name/connect`.
pub(crate) async fn connect(
    State(shared): State<Shared>,
    PathId(name): PathId,
    device: Result<PairedDevice, NotPaired>,
    body: Bytes,
) -> Response {
    let connected = async {
        device?;
        let asked: ConnectComputerRequest =
            edge(&body).map_err(|Refused(rule)| NotDone::BadRequest(rule))?;
        let now = shared.live.now();
        let entry = match now.computers.named.get(named(&name)?.as_str()) {
            None => return Err(NotDone::Unknown),
            Some(Ok(entry)) if entry.ssh == asked.ssh => entry.clone(),
            Some(_) => return Err(NotDone::Changed),
        };
        let name = entry.name.clone();
        let replaced = told::giving_up(&shared, AwayRefused::Replaced, move |w| {
            let accepts = asked.accepts.as_ref();
            let computers = w.reads().computers()?;
            let link = computers
                .links
                .iter()
                .find(|link| link.name.is(&entry.name));
            let left = link
                .zip(accepts)
                .and_then(|(link, id)| computers.left_by(link, id));
            Ok(
                match w.connect_computer(&entry.name, &entry.ssh, accepts)? {
                    bazhen_store::Connected::Yes { gave_up } => (Some(left.cloned()), gave_up),
                    bazhen_store::Connected::NotShown => (None, Vec::new()),
                },
            )
        })
        .await
        .map_err(NotDone::Internal)?
        .ok_or(NotDone::AnotherSince)?;
        if let Some(replaced) = replaced {
            shared.lines.end(&replaced, Over::Disconnected);
        }
        shared.lines.settle();
        shared.lines.ask(&name, Ask::Again);
        Ok(())
    };
    answer(connected.await)
}

/// `POST /v1/computers/:name/disconnect`.
pub(crate) async fn disconnect(
    State(shared): State<Shared>,
    PathId(name): PathId,
    device: Result<PairedDevice, NotPaired>,
) -> Response {
    let disconnected = async {
        device?;
        let was = dial::disconnect(&shared, &named(&name)?, AwayRefused::Disconnected).await;
        was.map_err(NotDone::Internal)?
            .then_some(())
            .ok_or(NotDone::Unknown)
    };
    answer(disconnected.await)
}

/// `POST /v1/computers/:name/retry`.
pub(crate) async fn retry(
    State(shared): State<Shared>,
    PathId(name): PathId,
    device: Result<PairedDevice, NotPaired>,
) -> Response {
    let asked = || {
        device?;
        let is_dialled = shared.lines.ask(&named(&name)?, Ask::Again);
        is_dialled.then_some(()).ok_or(NotDone::NotConnected)
    };
    answer(asked())
}

/// `POST /v1/computers/:id/forget`: one that connected by itself, and isn't connected now.
pub(crate) async fn forget(
    State(shared): State<Shared>,
    PathId(id): PathId,
    device: Result<PairedDevice, NotPaired>,
) -> Response {
    let forgotten = async {
        device?;
        let id = HostId::parse(&id).ok_or(NotDone::Unknown)?;
        if shared.lines.connected().has(&id) {
            return Err(NotDone::Stands);
        }
        let of = id.clone();
        let known = told::giving_up(&shared, AwayRefused::Disconnected, move |w| {
            let gave_up = w.forget_computer(&of)?;
            Ok((gave_up.is_some(), gave_up.unwrap_or_default()))
        });
        let known = known.await.map_err(NotDone::Internal)?;
        if known {
            shared.lines.end(&id, Over::Disconnected);
        }
        shared.lines.settle();
        known.then_some(()).ok_or(NotDone::Unknown)
    };
    answer(forgotten.await)
}
