//! Messages between the agents of two computers, each with a Bazhen of its own, over one line
//! between the two. Both ends of a line do the same: each keeps what its agents write until the
//! other has it, takes what the other sends once, and says where that stands. So a line cut
//! anywhere, or a daemon that ends, loses no message and doubles none.

mod dial;
mod dials;
// Public for the daemon's tests, which name its two types: what serves a line stays in here.
pub mod line;
mod list;
mod mail_route;
mod send;
mod shared;
mod ssh;
#[cfg(feature = "testing")]
pub mod testing;
#[cfg(test)]
mod tests;
mod told;
mod tries;

use std::collections::HashMap;
use std::future::Ready;
use std::pin::pin;
use std::sync::{Arc, Mutex as StdMutex, MutexGuard, OnceLock, PoisonError};
use std::time::Duration;

use axum::Extension;
use axum::extract::State;
use axum::extract::ws::rejection::WebSocketUpgradeRejection;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade, close_code};
use axum::http::StatusCode;
use axum::response::{IntoResponse as _, Response};
use bazhen_protocol::away::{AwayAgent, MAIL_AGENTS_MAX, MAIL_LINE_MAX_BYTES};
use bazhen_protocol::ids::{AgentId, HostId};
use bazhen_protocol::mail::AwayHeld;
use bazhen_protocol::names::AgentRef;
use bazhen_protocol::views::{TURNED_AWAY_SHOWN, TurnedAwayRow};
use futures_util::{SinkExt, StreamExt};
use tokio::sync::{Notify, watch};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

pub use self::dial::{EnvNow, LooksNow, follow};
pub use self::dials::Shown;
pub use self::list::list;
pub use self::mail_route::send_message;
pub use self::shared::AwayShared;
pub use self::ssh::Env;
pub use self::told::giving_up;
pub use self::tries::Ask;
use bazhen_access::accept::Held;
use bazhen_access::socket::{self, Ending, closing};
use bazhen_agents::mail::{Sending, refusal};
// The name the tests here know it by, as they moved unchanged.
#[cfg(test)]
use bazhen_agents::mail;

/// How long a line another computer dialled may say nothing before it is taken for dead: its dialler
/// says it is there three times in that.
const SILENT_FOR: Duration = Duration::from_secs(45);

/// `GET /v1/computers/line`, on the socket alone: the line another computer dialled, through a
/// command its person's own ssh runs here. An agent is refused it: whoever holds a line speaks for
/// every agent of the computer it says it is.
pub fn dialled(
    State(shared): State<AwayShared>,
    upgrade: Result<WebSocketUpgrade, WebSocketUpgradeRejection>,
    held: Option<Extension<Held>>,
) -> Ready<Response> {
    std::future::ready(line_of(shared, upgrade, held))
}

/// Answers with the line's upgrade, or with why there is none.
fn line_of(
    shared: AwayShared,
    upgrade: Result<WebSocketUpgrade, WebSocketUpgradeRejection>,
    held: Option<Extension<Held>>,
) -> Response {
    let Ok(upgrade) = upgrade else {
        return (StatusCode::NOT_FOUND, "404 Not Found").into_response();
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
async fn over(socket: WebSocket, shared: &AwayShared) {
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
    let by = Instant::now() + shared.closes_within;
    let writing = pin!(async {
        if let Some(last) = last {
            let _ = sink.send(last).await;
        }
        let _ = sink.flush().await;
    });
    socket::end(ending, heard, writing, by).await;
}

/// `at` as every time is written that is stored or shown.
fn written(at: jiff::Timestamp) -> String {
    format!("{at:.3}")
}

/// Whether `to` names `agent`, by its id or its name.
fn is(agent: &AwayAgent, to: &AgentRef) -> bool {
    let name = agent.name.as_ref();
    agent.id.as_str() == to.as_str()
        || name.is_some_and(|name| name.as_str().eq_ignore_ascii_case(to.as_str()))
}

/// The lines that stand, by the computer at the other end: one each.
#[derive(Debug, Clone, Default)]
pub struct Lines(Arc<Registry>);

#[derive(Debug, Default)]
struct Registry {
    standing: StdMutex<Standing>,
    /// The computers this one connects to. Never held together with `standing`.
    dials: StdMutex<Vec<dials::Dial>>,
    /// Those that dialled this one and weren't let in, the newest first.
    turned: StdMutex<Vec<TurnedAwayRow>>,
    changes: watch::Sender<u64>,
    /// Told as what the human connected, or the config file, may have changed.
    settles: Notify,
}

#[derive(Debug, Default)]
struct Standing {
    lines: HashMap<HostId, Up>,
    /// The agents each computer said last are open there, kept once its line ended until it says
    /// anew: a message written meanwhile is for the one that had the name.
    last: HashMap<HostId, Arc<[AwayAgent]>>,
    /// How many ever stood, which tells one from the next to the same computer.
    stood: u64,
}

/// The computers connected at one moment, each with the agents open there where it has said; and why
/// each other one isn't that this computer connects to.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Connected {
    up: HashMap<HostId, Option<Arc<[AwayAgent]>>>,
    held: HashMap<HostId, AwayHeld>,
}

impl Connected {
    /// The one computer `id`, with `agents` open there.
    #[cfg(feature = "testing")]
    pub fn one(id: &HostId, agents: Option<&[AwayAgent]>) -> Self {
        Self {
            up: [(id.clone(), agents.map(Arc::from))].into(),
            held: HashMap::new(),
        }
    }

    pub fn has(&self, computer: &HostId) -> bool {
        self.up.contains_key(computer)
    }

    /// Why this computer isn't connected to `computer`; none where it is, or where only that one
    /// connects to this.
    pub fn held(&self, computer: &HostId) -> Option<AwayHeld> {
        let held = self.held.get(computer).copied();
        held.filter(|_| !self.has(computer))
    }

    /// The agents open on `computer`, as it said last; none with no line to it, or before it said.
    pub fn agents(&self, computer: &HostId) -> Option<&[AwayAgent]> {
        self.up.get(computer)?.as_deref()
    }

    /// Whether the agent `id` is known not to be open on `computer`: not while that hasn't said, or
    /// where it may have more agents than a line names.
    pub fn lacks(&self, computer: &HostId, id: &AgentId) -> bool {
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
    /// Told as this line is to end.
    over: Ends,
    /// The agents open there; none until it has said.
    agents: Option<Arc<[AwayAgent]>>,
}

/// Why a line that stands is to end here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Over {
    /// Another between the two took its place.
    Replaced,
    /// The human turned messages with that computer off.
    Disconnected,
    /// It is to begin again, as what is said when one does has changed.
    Anew,
}

/// Tells a line once that it is to end, and why.
#[derive(Debug, Clone, Default)]
struct Ends {
    token: CancellationToken,
    why: Arc<OnceLock<Over>>,
}

impl Ends {
    fn tell(&self, why: Over) {
        // The first reason stays.
        let _ = self.why.set(why);
        self.token.cancel();
    }

    #[cfg(test)]
    fn is_told(&self) -> bool {
        self.token.is_cancelled()
    }

    async fn told(&self) -> Over {
        self.token.cancelled().await;
        self.why.get().copied().unwrap_or(Over::Replaced)
    }
}

/// A line's place among those that stand, which it leaves as it is dropped.
#[derive(Debug)]
struct Place {
    lines: Lines,
    computer: HostId,
    nth: u64,
    over: Ends,
}

impl Lines {
    fn standing(&self) -> MutexGuard<'_, Standing> {
        let standing = self.0.standing.lock();
        standing.unwrap_or_else(PoisonError::into_inner)
    }

    /// Changes as a line comes to stand, ends, or says who is open there: none of these is a commit.
    pub fn changes(&self) -> watch::Receiver<u64> {
        self.0.changes.subscribe()
    }

    fn changed(&self) {
        self.0.changes.send_modify(|nth| *nth += 1);
    }

    /// The computers connected now. A wait takes this before it reads the store: what a computer
    /// said before it told who is open there, or before its line ended, is in what is read then.
    pub fn connected(&self) -> Connected {
        // Read first: a try that comes to a line in between has both, and the line counts.
        let held = self.held();
        let standing = self.standing();
        let agents = |up: &Up| up.agents.clone();
        let lines = standing.lines.iter();
        Connected {
            up: lines.map(|(id, up)| (id.clone(), agents(up))).collect(),
            held,
        }
    }

    /// What the human connected may have changed: whoever dials looks again.
    pub fn settle(&self) {
        self.0.settles.notify_one();
    }

    async fn to_settle(&self) {
        self.0.settles.notified().await;
    }

    fn turned(&self) -> MutexGuard<'_, Vec<TurnedAwayRow>> {
        let turned = self.0.turned.lock();
        turned.unwrap_or_else(PoisonError::into_inner)
    }

    /// Those that dialled this computer and weren't let in, the newest first.
    pub fn turned_away(&self) -> Vec<TurnedAwayRow> {
        self.turned().clone()
    }

    /// Keeps that the computer `row` tells of wasn't let in, each once.
    fn turn_away(&self, row: TurnedAwayRow) {
        {
            let mut turned = self.turned();
            turned.retain(|other| other.id != row.id);
            turned.insert(0, row);
            turned.truncate(TURNED_AWAY_SHOWN);
        }
        self.changed();
    }

    /// Ends the line to `computer`, if one stands, for `why`; who was open on one that is let go is
    /// kept no more.
    pub fn end(&self, computer: &HostId, why: Over) {
        let mut standing = self.standing();
        if why == Over::Disconnected {
            standing.last.remove(computer);
        }
        if let Some(up) = standing.lines.get(computer) {
            up.over.tell(why);
        }
    }

    /// Ends every line that stands, for `why`.
    pub fn end_all(&self, why: Over) {
        for up in self.standing().lines.values() {
            up.over.tell(why);
        }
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
            let is_let_go = up.over.why.get() == Some(&Over::Disconnected);
            up.over.tell(Over::Replaced);
            if let Some(agents) = up.agents.clone().filter(|_| !is_let_go) {
                standing.last.insert(computer.clone(), agents);
            }
        }
        standing.stood += 1;
        let nth = standing.stood;
        let over = Ends::default();
        let up = Up {
            nth,
            ours,
            over: over.clone(),
            agents: None,
        };
        standing.lines.insert(computer.clone(), up);
        drop(standing);
        self.turned().retain(|other| other.id != *computer);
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

    /// The agents `computer` said last were open there, where it hasn't said on a line that stands:
    /// others may be by now.
    fn last_said(&self, computer: &HostId) -> Option<Arc<[AwayAgent]>> {
        self.standing().last.get(computer).cloned()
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
            standing.last.remove(&self.computer);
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
            let agents = standing
                .lines
                .remove(&self.computer)
                .and_then(|up| up.agents);
            let is_let_go = self.over.why.get() == Some(&Over::Disconnected);
            if let Some(agents) = agents.filter(|_| !is_let_go) {
                standing.last.insert(self.computer.clone(), agents);
            }
        }
        drop(standing);
        self.lines.changed();
    }
}
