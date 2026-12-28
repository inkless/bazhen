//! Messages between the agents of two computers, each with a Bazhen of its own, over one line
//! between the two. Both ends of a line do the same: each keeps what its agents write until the
//! other has it, takes what the other sends once, and says where that stands. So a line cut
//! anywhere, or a daemon that ends, loses no message and doubles none.

mod line;
mod list;
mod send;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::pin::pin;
use std::sync::{Arc, Mutex as StdMutex, MutexGuard, PoisonError};
use std::time::Duration;

use axum::Extension;
use axum::extract::State;
use axum::extract::ws::rejection::WebSocketUpgradeRejection;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade, close_code};
use axum::response::Response;
use bazhen_protocol::away::{AwayAgent, MAIL_AGENTS_MAX, MAIL_LINE_MAX_BYTES};
use bazhen_protocol::ids::{AgentId, HostId};
use bazhen_protocol::names::AgentRef;
use futures_util::{SinkExt, StreamExt};
use tokio::sync::watch;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

pub(crate) use self::list::{Elsewhere, elsewhere, list};
pub(crate) use self::send::send;
use crate::accept::Held;
use crate::mail::{Sending, refusal};
use crate::routes::{Shared, not_found};
use crate::socket::{self, Ending, closing};

/// How long a line another computer dialled may say nothing before it is taken for dead: its dialler
/// says it is there three times in that.
const SILENT_FOR: Duration = Duration::from_secs(45);

/// `GET /v1/computers/line`, on the socket alone: the line another computer dialled, through a
/// command its person's own ssh runs here. An agent is refused it: whoever holds a line speaks for
/// every agent of the computer it says it is.
pub(crate) async fn dialled(
    State(shared): State<Shared>,
    upgrade: Result<WebSocketUpgrade, WebSocketUpgradeRejection>,
    held: Option<Extension<Held>>,
) -> Response {
    let Ok(upgrade) = upgrade else {
        return not_found();
    };
    if shared.agents.is_none() {
        return refusal(&Sending::Unavailable);
    }
    upgrade
        .max_message_size(MAIL_LINE_MAX_BYTES)
        .max_frame_size(MAIL_LINE_MAX_BYTES)
        .on_upgrade(move |socket| async move {
            let _held = held;
            over(socket, &shared).await;
        })
}

/// Serves the line on `socket`, a text frame each, then closes it.
async fn over(socket: WebSocket, shared: &Shared) {
    let (sink, heard) = socket.split();
    let (mut sink, mut heard) = (pin!(sink), pin!(heard));
    let ended = {
        let lines = heard.as_mut().filter_map(|message| {
            std::future::ready(match message {
                Ok(Message::Text(line)) => Some(Ok(line.as_str().to_owned())),
                Ok(Message::Ping(_) | Message::Pong(_)) => None,
                Ok(Message::Binary(_) | Message::Close(_)) | Err(_) => Some(Err(())),
            })
        });
        let says = sink
            .as_mut()
            .with(|line: String| std::future::ready(Ok::<_, axum::Error>(Message::text(line))));
        line::serve(shared, &line::Side::dialled(), says, lines).await
    };
    let (ending, last) = match ended {
        line::Ended::Gone => (Ending::Answering, None),
        line::Ended::Stopping => (Ending::Closing, Some(closing(close_code::AWAY, ""))),
        _ => (Ending::Closing, Some(closing(close_code::NORMAL, ""))),
    };
    let by = Instant::now() + shared.heartbeat.close_within();
    let writing = pin!(async {
        if let Some(last) = last {
            let _ = sink.send(last).await;
        }
        let _ = sink.flush().await;
    });
    socket::end(ending, heard, writing, by).await;
}

/// Whether `to` names `agent`, by its id or its name.
fn is(agent: &AwayAgent, to: &AgentRef) -> bool {
    let name = agent.name.as_ref();
    agent.id.as_str() == to.as_str()
        || name.is_some_and(|name| name.as_str().eq_ignore_ascii_case(to.as_str()))
}

/// The lines that stand, by the computer at the other end: one each.
#[derive(Debug, Clone, Default)]
pub(crate) struct Lines(Arc<Registry>);

#[derive(Debug, Default)]
struct Registry {
    standing: StdMutex<Standing>,
    changes: watch::Sender<u64>,
}

#[derive(Debug, Default)]
struct Standing {
    lines: HashMap<HostId, Up>,
    /// How many ever stood, which tells one from the next to the same computer.
    stood: u64,
}

/// The computers connected at one moment, each with the agents open there where it has said.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Connected(HashMap<HostId, Option<Arc<[AwayAgent]>>>);

impl Connected {
    /// The one computer `id`, with `agents` open there.
    #[cfg(test)]
    pub(crate) fn one(id: &HostId, agents: Option<&[AwayAgent]>) -> Self {
        Self([(id.clone(), agents.map(Arc::from))].into())
    }

    pub(crate) fn has(&self, computer: &HostId) -> bool {
        self.0.contains_key(computer)
    }

    /// The agents open on `computer`, as it said last; none with no line to it, or before it said.
    pub(crate) fn agents(&self, computer: &HostId) -> Option<&[AwayAgent]> {
        self.0.get(computer)?.as_deref()
    }

    /// Whether the agent `id` is known not to be open on `computer`: not while that hasn't said, or
    /// where it may have more agents than a line names.
    pub(crate) fn lacks(&self, computer: &HostId, id: &AgentId) -> bool {
        self.agents(computer).is_some_and(|agents| {
            agents.len() < MAIL_AGENTS_MAX && !agents.iter().any(|agent| agent.id == *id)
        })
    }
}

#[derive(Debug)]
struct Up {
    nth: u64,
    /// Whether this computer dialled it.
    ours: bool,
    /// Cancelled as another line takes its place.
    over: CancellationToken,
    /// The agents open there; none until it has said.
    agents: Option<Arc<[AwayAgent]>>,
}

/// A line's place among those that stand, which it leaves as it is dropped.
#[derive(Debug)]
struct Place {
    lines: Lines,
    computer: HostId,
    nth: u64,
    over: CancellationToken,
}

impl Lines {
    fn standing(&self) -> MutexGuard<'_, Standing> {
        let standing = self.0.standing.lock();
        standing.unwrap_or_else(PoisonError::into_inner)
    }

    /// Changes as a line comes to stand, ends, or says who is open there: none of these is a commit.
    pub(crate) fn changes(&self) -> watch::Receiver<u64> {
        self.0.changes.subscribe()
    }

    fn changed(&self) {
        self.0.changes.send_modify(|nth| *nth += 1);
    }

    /// The computers connected now. A wait takes this before it reads the store: what a computer
    /// said before it told who is open there, or before its line ended, is in what is read then.
    pub(crate) fn connected(&self) -> Connected {
        let standing = self.standing();
        let agents = |up: &Up| up.agents.clone();
        let lines = standing.lines.iter();
        Connected(lines.map(|(id, up)| (id.clone(), agents(up))).collect())
    }

    /// The place of a new line to `computer`, `ours` if this computer, `me`, dialled it; none where
    /// the one that stands stays. A second one of the same dialler takes the first's place, as the
    /// first has died and only this end doesn't know. Where both dialled, the one dialled by the
    /// lower id stays, so both ends keep the same one.
    fn stand(&self, me: &HostId, computer: &HostId, ours: bool) -> Option<Place> {
        let mut standing = self.standing();
        if let Some(up) = standing.lines.get(computer) {
            let lower_dialled = ours == (me.as_str() < computer.as_str());
            if up.ours != ours && !lower_dialled {
                return None;
            }
            up.over.cancel();
        }
        standing.stood += 1;
        let nth = standing.stood;
        let over = CancellationToken::new();
        let up = Up {
            nth,
            ours,
            over: over.clone(),
            agents: None,
        };
        standing.lines.insert(computer.clone(), up);
        drop(standing);
        self.changed();
        Some(Place {
            lines: self.clone(),
            computer: computer.clone(),
            nth,
            over,
        })
    }

    /// The agents open on `computer`, as it said last; none with no line to it, or before it said.
    fn agents(&self, computer: &HostId) -> Option<Arc<[AwayAgent]>> {
        self.standing().lines.get(computer)?.agents.clone()
    }
}

impl Place {
    /// The computer said `agents` are the ones open there.
    fn has(&self, agents: Vec<AwayAgent>) {
        let mut standing = self.lines.standing();
        if let Some(up) = standing.lines.get_mut(&self.computer)
            && up.nth == self.nth
        {
            up.agents = Some(agents.into());
        }
        drop(standing);
        self.lines.changed();
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let mut standing = self.lines.standing();
        if standing
            .lines
            .get(&self.computer)
            .is_some_and(|up| up.nth == self.nth)
        {
            standing.lines.remove(&self.computer);
        }
        drop(standing);
        self.lines.changed();
    }
}
