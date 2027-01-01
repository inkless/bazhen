//! The hooks' routes, `POST /v1/hooks` and `POST /v1/hooks/ack`: each identifies its agent itself,
//! hands the hook to the agent's harness, and applies the facts it reads, each under its gate, one
//! hook of an agent at a time.
//!
//! A hook fails open: whatever goes wrong, its harness goes on as it would, so every hook is
//! answered quiet but one whose caller wasn't read in time, which is told to try again, and the
//! agent's waiter, which is told so too while the agent's start isn't recorded, and is otherwise
//! held until a newer one replaces it.

mod activity;
pub(crate) mod approvals;
pub(crate) mod binding;
pub(crate) mod channel;
pub(crate) mod limits;
mod lines;
pub mod mailbox;
pub mod observed;
mod waiters;

use std::collections::HashMap;
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, Instant};

use axum::Extension;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, header};
use axum::response::{IntoResponse, Response};
use bazhen_core::cost::Spent;
use bazhen_harness::{
    Gate, HarnessId, Harnesses, Held, IngestContext, Key, Observed, Origin, Reply, Report,
    ServerId, SessionRef, Settled, ThroughLauncher, ToolInput, ToolKey,
};
use bazhen_peer::Peer;
use bazhen_protocol::agent_events::{CompactedHook, CompactedSign, ReadySign};
use bazhen_protocol::agents::{
    Activity, ActivitySource, ActivityValue, AgentState, Background, Usage,
};
use bazhen_protocol::edge::{edge, hook_refusal_logged};
use bazhen_protocol::ids::{AgentId, AttentionId};
use bazhen_protocol::mail::{
    ApprovalDetail, AskedQuestion, AttentionKind, HOOK_PROTOCOL_VERSION, HOOK_REPLY_TYPE, HookAck,
    HookReply, HookRequest, OfferToken,
};
use bazhen_protocol::mail_events::AttentionClosedReason;
use bazhen_store::{AgentBinding, Store};
use tokio_util::sync::CancellationToken;

pub use self::activity::RESTARTED;
use self::activity::{Change, Doing, Tracker};
use self::approvals::{Approvals, Entry, Hold, Holding};
use self::limits::Limits;
use self::lines::Lines;
use self::mailbox::{Deadlines, Mailbox};
use self::waiters::{Waiters, Waiting};
use crate::accept::{Arrived, Held as Place, Holdable};
use crate::agents_shared::AgentsShared;
use crate::approver::Card;
use crate::channels::follow::shows_untracked;
use crate::deny_after::Clock;
use crate::idle::was_idle;
use crate::peer::{PeerRead, PeerSocket, root_of};
use crate::promised::MemoryMoment;
use crate::readiness::{Reports, Sign, Signs, StatusLine};
use crate::reminders::{self, Filled, Over};
use crate::writer::Writer;
use bazhen_access::identity::{Identity, Presented, identified, identified_for_hook, presented_by};
use bazhen_answers::retry_soon;

/// How long a hook that asks for the agent's owner, from a session the agent isn't on, waits for
/// the agent's start to be recorded: the TUI can start its session, and take a prompt in it,
/// before its terminal says it runs, and a launch binds the agent to its session only then. A
/// hook whose client gives up sooner waits less, as its harness says
/// ([`bazhen_harness::Harness::hook_start_wait`]).
const START_WAIT: Duration = Duration::from_secs(30);

/// How long a waiter told to ask again keeps its place in the order: past the longest pause its
/// client takes before it does.
const ASKS_AGAIN_WITHIN: Duration = Duration::from_secs(60);

/// The longest text from a hook a log line quotes, in characters.
const CLIP_CHARS: usize = 80;

const NO_SUCH_AGENT: &str = "the daemon runs no such agent";
const NO_AGENTS: &str = "this daemon runs no agents";
/// The hook a status line's report comes as.
const STATUS_LINE: &str = "statusline";
/// Why a hook from the agent's own TUI can't speak for it: its start, which binds its session,
/// wasn't recorded within the start wait.
const UNBOUND: &str = "the agent is on no session: its start wasn't recorded in time";
/// Why a waiter is told to ask again.
const UNRECORDED: &str = "the agent's start isn't recorded yet";

/// What the hooks keep between requests: what each agent is doing, its waiter, its mail in
/// flight, and its turn.
#[derive(Debug)]
pub struct Hooks {
    activity: StdMutex<Tracker>,
    waiters: Arc<Waiters>,
    pub(crate) mailbox: Arc<Mailbox>,
    /// The approvals and questions open, and the hooks held for their answers.
    pub approvals: Arc<Approvals>,
    /// Each agent's latest stop its account's limit may explain.
    pub(crate) limits: Arc<Limits>,
    /// The signs of life kept for starts not yet recorded.
    pub(crate) signs: Arc<Signs>,
    /// The status lines kept for starts not yet recorded.
    pub(crate) reports: Arc<Reports>,
    /// The status lines being handled, and the newest each agent's gave meanwhile.
    lines: Lines<Line>,
    /// The terminals of starts that wait on their title.
    pub titles: Arc<crate::titles::Titles>,
    /// The agents whose queued mail is being pushed.
    pub(crate) pushers: Arc<crate::mail::Pushers>,
    /// The running agents followed as their TUIs move between sessions, and whose mail is held.
    pub(crate) follows: Arc<crate::channels::follow::Follows>,
    /// The sessions no agent is on any more, for their harness's server to be let go of.
    pub(crate) releases: Arc<crate::channels::release::Releases>,
    /// Each agent's turn, and the order its hooks came in: see [`Claimed`].
    order: StdMutex<HashMap<AgentId, Claimed>>,
    pending: PendingHooks,
    start_wait: Duration,
}

/// An agent's turn, which one hook at a time holds from its binding's check to its last fact, as
/// do a close, a respawn and a server's facts; and the order the agent's hooks came in.
///
/// A hook waiting on the agent's start waits outside the turn, so as not to hold up the respawn
/// that records that start; so hooks may take the turn out of the order they came in. A hook is
/// numbered as it comes, before it waits on anything, and a `SessionStart` that a later one has
/// overtaken doesn't move the agent: the agent stays on the session started last. A waiter told
/// to ask again keeps the number it first came with, so a session started while it paused still
/// overtakes it. Came means
/// reached [`Hooks::ingest`]: two hooks that reach the daemon within the moment it takes to
/// read who sent each may still be numbered out of the order they were sent in.
#[derive(Debug, Default)]
struct Claimed {
    turn: Arc<tokio::sync::Mutex<()>>,
    /// The claims made on the agent and not yet given up, whether at its turn or not.
    claims: usize,
    /// The claims waiting on the turn or holding it.
    at_turn: usize,
    /// The claims of hooks waiting on the agent's start.
    on_start: usize,
    /// The number the next hook to come takes.
    next: u64,
    /// The number of the latest hook that came from the session the agent is moved to, once one
    /// has: a `SessionStart` from the agent's own TUI.
    started: Option<u64>,
    /// The number of each waiter told to ask again, by its client's process, and until when it is
    /// kept: the entry is kept with it.
    again: HashMap<i64, (u64, Instant)>,
}

/// A claim on an agent's entry, for a hook that came or for a wait on its turn: the entry is
/// forgotten once the last claim on it goes, however the hook that made it ends, unless a waiter
/// is to ask again.
#[derive(Debug)]
struct Claim<'a> {
    hooks: &'a Hooks,
    agent: AgentId,
    turn: Arc<tokio::sync::Mutex<()>>,
    /// The hook's number, for a hook.
    came: Option<u64>,
    at_turn: bool,
}

impl Drop for Claim<'_> {
    fn drop(&mut self) {
        let mut order = self.hooks.order();
        if let Some(claimed) = order.get_mut(&self.agent) {
            claimed.claims = claimed.claims.saturating_sub(1);
            if self.at_turn {
                claimed.at_turn = claimed.at_turn.saturating_sub(1);
            }
            if claimed.claims == 0 && claimed.again.is_empty() {
                order.remove(&self.agent);
            }
        }
    }
}

impl<'a> Claim<'a> {
    /// Counts the hook as waiting on the agent's start, until what it gives is dropped.
    fn waiting_on_start(&self) -> OnStart<'_, 'a> {
        if let Some(claimed) = self.hooks.order().get_mut(&self.agent) {
            claimed.on_start += 1;
        }
        OnStart(self)
    }

    /// Waits for the agent's turn, and holds it until the turn is dropped.
    async fn into_turn(mut self) -> Turn<'a> {
        if let Some(claimed) = self.hooks.order().get_mut(&self.agent) {
            claimed.at_turn += 1;
        }
        self.at_turn = true;
        Turn {
            _held: Arc::clone(&self.turn).lock_owned().await,
            claim: self,
        }
    }
}

/// A hook counted as waiting on its agent's start, until it is dropped.
#[derive(Debug)]
struct OnStart<'c, 'a>(&'c Claim<'a>);

impl Drop for OnStart<'_, '_> {
    fn drop(&mut self) {
        if let Some(claimed) = self.0.hooks.order().get_mut(&self.0.agent) {
            claimed.on_start = claimed.on_start.saturating_sub(1);
        }
    }
}

/// An agent's turn, held until it is dropped.
#[derive(Debug)]
struct Turn<'a> {
    _held: tokio::sync::OwnedMutexGuard<()>,
    claim: Claim<'a>,
}

impl Turn<'_> {
    /// Whether a hook that came after this one came from the session the agent is moved to.
    fn overtaken(&self) -> bool {
        let order = self.claim.hooks.order();
        let started = order.get(&self.claim.agent).and_then(|c| c.started);
        started
            .zip(self.claim.came)
            .is_some_and(|(started, came)| started > came)
    }

    /// This hook came from the session the agent is moved to.
    fn started(&self) {
        let mut order = self.claim.hooks.order();
        if let (Some(claimed), Some(came)) = (order.get_mut(&self.claim.agent), self.claim.came) {
            claimed.started = claimed.started.max(Some(came));
        }
    }

    /// Keeps this hook's number for when its client, the process `pid`, asks again.
    fn asks_again(&self, pid: i64) {
        let mut order = self.claim.hooks.order();
        if let (Some(claimed), Some(came)) = (order.get_mut(&self.claim.agent), self.claim.came) {
            let until = Instant::now() + ASKS_AGAIN_WITHIN;
            claimed.again.insert(pid, (came, until));
        }
    }
}

impl Default for Hooks {
    fn default() -> Self {
        Self::waiting(START_WAIT)
    }
}

/// The reply that leaves the harness to go on as it would.
fn quiet() -> HookReply {
    HookReply {
        exit_code: 0,
        stdout: String::new(),
        stderr: String::new(),
        offered: Vec::new(),
    }
}

/// `reply` as the hook client reads it (`frameHookReply`): stdout then stderr as the body, with
/// where one ends, the exit code and the offers in headers.
fn framed(reply: &HookReply) -> Response {
    let mut body = Vec::with_capacity(reply.stdout.len() + reply.stderr.len());
    body.extend_from_slice(reply.stdout.as_bytes());
    body.extend_from_slice(reply.stderr.as_bytes());
    let offered: Vec<&str> = reply.offered.iter().map(OfferToken::as_str).collect();
    (
        [
            (header::CONTENT_TYPE.as_str(), HOOK_REPLY_TYPE.to_owned()),
            ("bazhen-exit-code", reply.exit_code.to_string()),
            ("bazhen-offered", offered.join(",")),
            ("bazhen-stdout-bytes", reply.stdout.len().to_string()),
        ],
        body,
    )
        .into_response()
}

/// Whether a hook client of `version` speaks this daemon's hook protocol: the same major, as
/// text, as `isCompatible` compares them, so `01.0` is another major than `1.0`. The edge has
/// already held `version` to the protocol's shape.
fn compatible(version: &str) -> bool {
    let major = |version: &str| version.split('.').next().map(str::to_owned);
    major(version) == major(HOOK_PROTOCOL_VERSION)
}

/// `text`, cut to `CLIP_CHARS` characters.
fn clip(text: &str) -> String {
    match text.char_indices().nth(CLIP_CHARS) {
        Some((at, _)) => format!("{}…", text.get(..at).unwrap_or(text)),
        None => text.to_owned(),
    }
}

/// `text`, clipped, as a JSON string.
fn quoted(text: &str) -> String {
    serde_json::to_string(&clip(text)).unwrap_or_default()
}

/// Logs a hook dropped; the status line, which redraws too often to warn of, at debug.
fn dropped(event: &str, said: &str, why: &str) {
    if event == STATUS_LINE {
        tracing::debug!("dropped a status line of agent {said}: {why}");
    } else {
        tracing::warn!("dropped the {} hook for agent {said}: {why}", quoted(event));
    }
}

/// The socket's peer, read, where the request came over the socket.
async fn peer_of(shared: &AgentsShared, socket: Option<Extension<PeerSocket>>) -> Option<PeerRead> {
    match socket {
        Some(Extension(socket)) => Some(shared.peers.read(&socket).await),
        None => None,
    }
}

/// `POST /v1/hooks`: a hook a harness ran, from the hook client.
pub async fn hook(
    State(shared): State<AgentsShared>,
    socket: Option<Extension<PeerSocket>>,
    holdable: Option<Extension<Holdable>>,
    place: Option<Extension<Place>>,
    arrived: Option<Extension<Arrived>>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let arrived = arrived.map_or_else(Instant::now, |Extension(Arrived(at))| at);
    let hook = match edge::<HookRequest>(&body) {
        Ok(hook) => hook,
        Err(refused) => {
            tracing::warn!(
                "dropped a hook request it can't read: {} ({} bytes)",
                hook_refusal_logged(&body, refused),
                body.len()
            );
            return framed(&quiet());
        }
    };
    let token = presented_by(&headers).token;
    if hook.event.as_str() == STATUS_LINE {
        let reading = {
            let shared = shared.clone();
            async move { peer_of(&shared, socket).await }
        };
        return status_line(&shared, hook, token, reading, arrived, place.map(|p| p.0)).await;
    }
    let read = peer_of(&shared, socket).await;
    let holdable = holdable.map(|Extension(holdable)| holdable);
    let place = place.map(|Extension(place)| place);
    let connection = Connection {
        place,
        holdable: holdable.as_ref(),
    };
    taken(&shared, hook, token, read, connection, arrived).await
}

/// What a hook's request holds of its connection: its place under the listener's cap and in the
/// drain, which the hook's ingest keeps until it ends, and what holds the connection open for its
/// answer.
#[derive(Default)]
struct Connection<'a> {
    place: Option<Place>,
    holdable: Option<&'a Holdable>,
}

/// A status line's report, as it waits to be handled.
#[derive(Debug)]
struct Line {
    hook: HookRequest,
    peer: Option<Peer>,
}

/// Handles a status line's report, its caller read by `reading`, to its end on the agents'
/// tracker, even once its client has stopped waiting. The client waits only a moment, and takes
/// nothing from the answer; a report dropped with the request would be lost until the status line
/// next redraws, which an idle TUI may never do. An agent's reports are handled one at a time,
/// and of those given meanwhile only the newest after it, so a slow store can't pile them up. Each
/// is numbered before its caller is read, so one read after a later report is dropped.
async fn status_line(
    shared: &AgentsShared,
    hook: HookRequest,
    token: Option<String>,
    reading: impl Future<Output = Option<PeerRead>> + Send + 'static,
    arrived: Instant,
    place: Option<Place>,
) -> Response {
    let came = shared.hooks.lines.came();
    let handled = {
        let shared = shared.clone();
        async move {
            let read = reading.await;
            let _place = place;
            let Ok((agent, peer, _pending)) = caller(&shared, &hook, token, read, arrived).await
            else {
                return;
            };
            let Some(handling) = shared.hooks.lines.hand(&agent, came, Line { hook, peer }) else {
                return;
            };
            for line in handling {
                let peer = line.peer.as_ref();
                if let Err(why) = shared.hooks.ingest(&shared, &agent, &line.hook, peer).await {
                    dropped(STATUS_LINE, agent.as_str(), &why);
                }
            }
        }
    };
    match &shared.agents {
        Some(agents) => {
            if let Err(err) = agents.spawn(handled).await {
                tracing::warn!(
                    "bazhen: a status line's report {}",
                    crate::joined::ended(&err)
                );
            }
        }
        None => handled.await,
    }
    framed(&quiet())
}

/// How a hook whose caller isn't identified as an agent is answered.
enum Unidentified {
    /// Told to try again, saying why.
    Retry(String),
    Quiet,
}

impl Unidentified {
    fn answer(self) -> Response {
        match self {
            Self::Retry(why) => retry_soon(&why),
            Self::Quiet => framed(&quiet()),
        }
    }
}

// Hooks waiting for a respawn and those that would overtake them after the record.
// The terminal names the agent. No turn is claimed until identification succeeds.
type PendingHooks = tokio::sync::watch::Sender<Vec<Arc<(AgentId, Instant)>>>;

struct Pending {
    hooks: PendingHooks,
    entry: Arc<(AgentId, Instant)>,
}

impl Drop for Pending {
    fn drop(&mut self) {
        self.hooks
            .send_modify(|all| all.retain(|e| !Arc::ptr_eq(e, &self.entry)));
    }
}

impl Pending {
    async fn after_start(
        &self,
        shared: &AgentsShared,
        event: &str,
        read: Option<PeerRead>,
        presented: Presented,
    ) -> Option<Result<Identity, String>> {
        let (agent, arrived) = self.entry.as_ref();
        let harnesses = shared.agents.as_ref()?.harnesses();
        let limit = shared.hooks.start_wait;
        // Until we know the harness, even the binding lookup must fit the shortest deadline.
        let lookup = harnesses
            .iter()
            .filter_map(|(_, h)| h.hook_start_wait(event))
            .fold(limit, Duration::min)
            .checked_sub(arrived.elapsed())?;
        let binding = match tokio::time::timeout(lookup, binding_of(&shared.store, agent))
            .await
            .ok()?
        {
            Ok(binding) => binding?,
            Err(why) => return Some(Err(why)),
        };
        let harness = crate::mail::harness_of(harnesses, &binding)?;
        let within = harness.hook_start_wait(event).unwrap_or(limit).min(limit);
        let remaining = within.checked_sub(arrived.elapsed())?;
        tokio::time::timeout(remaining, async {
            shared.hooks.started(&shared.store, agent, None).await?;
            // Check arrival order after the commit, since identification can finish out of order.
            let mut queue = self.hooks.subscribe();
            queue
                .wait_for(|all| {
                    all.iter()
                        .filter(|e| e.0 == *agent)
                        .min_by_key(|e| e.1)
                        .is_some_and(|e| Arc::ptr_eq(e, &self.entry))
                })
                .await
                .map_err(|err| err.to_string())?;
            identified(&shared.store, &shared.peers, read, presented).await
        })
        .await
        .ok()
    }
}

/// The agent `hook` comes from, as its caller is identified, and the process it was read as; or,
/// for a hook that is dropped, how it is answered.
async fn caller(
    shared: &AgentsShared,
    hook: &HookRequest,
    token: Option<String>,
    read: Option<PeerRead>,
    arrived: Instant,
) -> Result<(AgentId, Option<Peer>, Option<Pending>), Unidentified> {
    let (event, said) = (hook.event.as_str(), hook.agent_id.as_str());
    let version = hook.protocol_version.as_str();
    if !compatible(version) {
        let why = format!(
            "its protocol {} isn't {HOOK_PROTOCOL_VERSION}'s",
            clip(version)
        );
        dropped(event, said, &why);
        return Err(Unidentified::Quiet);
    }
    let peer = match &read {
        Some(PeerRead::Read(peer)) => Some(peer.clone()),
        _ => None,
    };
    let presented = Presented {
        token,
        said: Some(said.to_owned()),
        thread: None,
        thread_agent: None,
    };
    let (store, peers) = (&shared.store, &shared.peers);
    let first = identified_for_hook(store, peers, read.clone(), presented.clone()).await;
    let hooks = &shared.hooks.pending;
    let (fallback, behind) = match first {
        Ok((Identity::Agent(agent), _))
            if hooks.borrow().iter().any(|e| e.0 == agent && e.1 < arrived) =>
        {
            let late = Identity::Refused {
                reason: "an earlier hook is still waiting after a respawn".to_owned(),
                retry: true,
            };
            (Ok(late), Some(agent))
        }
        Ok((refused, Some(agent))) if event != "wait" => (Ok(refused), Some(agent)),
        other => (other.map(|(identity, _)| identity), None),
    };
    let pending = behind.map(|agent| {
        let entry = Arc::new((agent, arrived));
        hooks.send_modify(|all| all.push(entry.clone()));
        Pending {
            hooks: hooks.clone(),
            entry,
        }
    });
    let identity = match &pending {
        Some(waiting) => waiting
            .after_start(shared, event, read, presented)
            .await
            .unwrap_or(fallback),
        None => fallback,
    };
    match identity {
        Ok(Identity::Agent(agent)) => Ok((agent, peer, pending)),
        Ok(Identity::Refused {
            reason,
            retry: true,
        }) => {
            if event == "wait" {
                tracing::warn!("the waiter retries: agent {said}: {reason}");
            } else {
                dropped(event, said, &reason);
            }
            Err(Unidentified::Retry(reason))
        }
        Ok(Identity::Refused { reason, .. }) => {
            dropped(event, said, &format!("refused, {reason}"));
            Err(Unidentified::Quiet)
        }
        Ok(Identity::Human) => {
            dropped(event, said, NO_SUCH_AGENT);
            Err(Unidentified::Quiet)
        }
        Err(err) => {
            dropped(event, said, &format!("its caller can't be read: {err}"));
            Err(Unidentified::Quiet)
        }
    }
}

/// The process `agent`'s terminal runs, where the host shows it. One that can't be looked up is
/// logged and left unknown: its request is held all the same.
async fn its_process(
    shared: &AgentsShared,
    agent: &AgentId,
) -> Option<Box<dyn crate::terminals::Process>> {
    match shared.agents.as_ref()?.terminal_process(agent).await {
        Ok(process) => process,
        Err(err) => {
            tracing::warn!("bazhen: agent {agent}'s process can't be looked up: {err}");
            None
        }
    }
}

async fn taken(
    shared: &AgentsShared,
    hook: HookRequest,
    token: Option<String>,
    read: Option<PeerRead>,
    connection: Connection<'_>,
    arrived: Instant,
) -> Response {
    let (agent, peer, pending) = match caller(shared, &hook, token, read, arrived).await {
        Ok(caller) => caller,
        Err(unidentified) => return unidentified.answer(),
    };
    let (event, said) = (hook.event.clone(), hook.agent_id.clone());
    let Connection { place, holdable } = connection;
    match ingested(shared, &agent, hook, peer, place, arrived, pending).await {
        Ok(Answering::Held(mut waiting)) => {
            let _holding = holdable.map(Holdable::hold);
            framed(&waiting.answered().await)
        }
        Ok(Answering::Approval(approving)) => {
            let _holding = holdable.map(Holdable::hold);
            framed(&approving.answered().await.unwrap_or_else(quiet))
        }
        Ok(Answering::Now(reply)) => framed(&reply),
        Ok(Answering::Quiet) => framed(&quiet()),
        Ok(Answering::Unrecorded) => {
            tracing::warn!(
                "bazhen: agent {}'s start isn't recorded yet; the waiter retries",
                quoted(said.as_str())
            );
            retry_soon(UNRECORDED)
        }
        Err(why) => {
            dropped(event.as_str(), said.as_str(), &why);
            framed(&quiet())
        }
    }
}

/// Ingests `hook` for `agent` to its end on the agents' tracker, even once its client has stopped
/// waiting, as one past its deadline does: a hook dropped with its request would lose the facts it
/// hadn't applied and, once queued on the agent's turn, its place ahead of the agent's later hooks.
/// The ingest keeps the connection's `place` until it ends, so a client that posts and goes can't
/// leave more of them running than the listener holds connections. For a client that has gone, it
/// holds the hook for nothing that would answer it: it registers no waiter and holds no approval,
/// and an answer it made before the client went is dropped, read or not.
async fn ingested(
    shared: &AgentsShared,
    agent: &AgentId,
    hook: HookRequest,
    peer: Option<Peer>,
    place: Option<Place>,
    arrived: Instant,
    pending: Option<Pending>,
) -> Result<Answering, String> {
    let Some(agents) = &shared.agents else {
        return Err(NO_AGENTS.to_owned());
    };
    let (sent, answer) = tokio::sync::oneshot::channel();
    let (shared, agent) = (shared.clone(), agent.clone());
    agents.spawn(async move {
        let _place = place;
        let _pending = pending;
        let gone = || sent.is_closed();
        let hooks = &shared.hooks;
        let answering = hooks
            .ingest_since(&shared, &agent, &hook, peer.as_ref(), arrived, &gone)
            .await;
        // An approval's answer offers the agent's mail as it drops, sent or not.
        let _ = sent.send(answering);
    });
    answer
        .await
        .map_err(|_| "its ingest ended before it answered".to_owned())?
}

/// An approval's hook, held for the human's answer, which offers the agent's mail once the hold
/// ends without the inbox's answer: run out, or dropped as its client went, whether the route
/// read it or not.
#[derive(Debug)]
struct Approving {
    /// Dropped before `unanswered`, as fields drop in order: its item's close is queued on the
    /// writer before the offer asks the writer whether an approval still holds the mail back.
    holding: Holding,
    unanswered: Unanswered,
}

impl Approving {
    /// The human's answer from the inbox, or none once the hold ends some other way, which
    /// offers the agent's mail.
    async fn answered(self: Box<Self>) -> Option<HookReply> {
        let Self {
            holding,
            mut unanswered,
        } = *self;
        let reply = holding.answered().await;
        if reply.is_some() {
            unanswered.agent = None;
        }
        reply
    }
}

/// Offers an agent's mail once the hold on its approval ends without the inbox's answer, run out
/// or its client gone: Claude Code's own dialog decides it, and the waiter beside it takes mail.
#[derive(Debug)]
struct Unanswered {
    shared: AgentsShared,
    agent: Option<AgentId>,
}

impl Drop for Unanswered {
    fn drop(&mut self) {
        let (Some(agent), Some(agents)) = (self.agent.take(), self.shared.agents.clone()) else {
            return;
        };
        let shared = self.shared.clone();
        agents.spawn(async move {
            if let Err(err) = shared.hooks.mailbox.offer(&shared, &agent).await {
                tracing::warn!("bazhen: couldn't offer mail to {agent}: {err}");
            }
        });
    }
}

/// `POST /v1/hooks/ack`: the hook client wrote a reply's offered messages. An ack that can't be
/// read, or names no agent, is answered all the same: the client has nothing to do with the
/// answer but wait for it.
pub async fn ack(
    State(shared): State<AgentsShared>,
    socket: Option<Extension<PeerSocket>>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let Ok(ack) = edge::<HookAck>(&body) else {
        return answered();
    };
    let read = peer_of(&shared, socket).await;
    acked(&shared, &ack, presented_by(&headers).token, read).await
}

/// What an ack is answered with: nothing, for the client has nothing to do with it.
fn answered() -> Response {
    axum::Json(serde_json::json!({})).into_response()
}

/// Confirms the offers `ack` names, once it identifies the agent acking them.
async fn acked(
    shared: &AgentsShared,
    ack: &HookAck,
    token: Option<String>,
    read: Option<PeerRead>,
) -> Response {
    let presented = Presented {
        token,
        said: Some(ack.agent_id.as_str().to_owned()),
        thread: None,
        thread_agent: None,
    };
    match identified(&shared.store, &shared.peers, read, presented).await {
        Ok(Identity::Agent(agent)) => {
            if let Err(err) = shared.hooks.mailbox.ack(shared, &agent, &ack.offered).await {
                tracing::warn!("bazhen: dropped an ack of agent {agent}'s mail: {err}");
            }
            answered()
        }
        Ok(Identity::Refused {
            reason,
            retry: true,
        }) => retry_soon(&reason),
        _ => answered(),
    }
}

/// Why no harness here takes the hooks of the agent of `binding`.
fn not_served(binding: &AgentBinding) -> String {
    let harness = quoted(&binding.harness);
    match &binding.launcher {
        Some(launcher) => format!(
            "config.toml names no launcher {} for {harness}: add it there, then restart the daemon",
            quoted(launcher)
        ),
        None => format!("its harness {harness} isn't served"),
    }
}

/// The launcher an agent was started through, as its harness reads its hooks by it.
fn through_launcher(binding: &AgentBinding) -> Option<ThroughLauncher> {
    binding.launcher.as_ref().map(|_| ThroughLauncher {
        shortened_at: binding.compact_window_tokens.map(u64::from),
    })
}

/// What the store says of `agent`, as its hooks are checked against it.
async fn binding_of(store: &Writer, agent: &AgentId) -> Result<Option<AgentBinding>, String> {
    let id = agent.as_str().to_owned();
    store
        .run(move |store| store.reads().agent_binding(&id))
        .await
        .map_err(|err| err.to_string())?
        .map_err(|err| err.to_string())
}

/// Runs `write` in one transaction on the store's writer.
/// An item a harness asks for.
struct Asking<'a> {
    key: &'a ToolKey,
    summary: &'a str,
    detail: Option<&'a ApprovalDetail>,
    input: Option<&'a ToolInput>,
    /// The questions, none for an approval.
    asks: Option<&'a Vec<AskedQuestion>>,
    kind: AttentionKind,
    session: Option<&'a str>,
    /// The server that asks it, none for a hook.
    served: Option<&'a ServerId>,
    /// What it holds for the human's answer, made as it opens.
    hold: Option<Hold>,
}

/// Where a report came from: the hook whose process is `pid`, a `waiter`'s or not, as its
/// harness reads its reply, or the harness's own server.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Source<'a> {
    Hook { pid: i64, waiter: bool },
    Server(&'a ServerId),
}

impl<'a> Source<'a> {
    fn hook_pid(self) -> Option<i64> {
        match self {
            Self::Hook { pid, .. } => Some(pid),
            Self::Server(_) => None,
        }
    }

    fn waiter(self) -> bool {
        matches!(self, Self::Hook { waiter: true, .. })
    }

    fn server(self) -> Option<&'a ServerId> {
        match self {
            Self::Hook { .. } => None,
            Self::Server(server) => Some(server),
        }
    }
}

/// The reason an item closes for, as its harness says it was settled.
pub(crate) fn settled_for(how: Settled) -> AttentionClosedReason {
    match how {
        Settled::AnsweredInTui => AttentionClosedReason::AnsweredInTui,
        Settled::Superseded => AttentionClosedReason::Superseded,
        Settled::AgentClosed => AttentionClosedReason::AgentClosed,
        Settled::Stale => AttentionClosedReason::Stale,
    }
}

async fn write<T: Send + 'static>(
    store: &Writer,
    write: impl FnOnce(&bazhen_store::Writer<'_>) -> Result<T, bazhen_store::AppendError>
    + Send
    + 'static,
) -> Result<T, String> {
    store
        .run(move |store: &mut Store| store.write(write))
        .await
        .map_err(|err| err.to_string())?
        .map_err(|err| err.to_string())
}

/// How a hook is answered.
#[derive(Debug)]
enum Answering {
    Quiet,
    /// A waiter's hook, its agent's start still being recorded: its client asks again.
    Unrecorded,
    Now(HookReply),
    /// Held, until mail or a newer waiter answers it.
    Held(Waiting),
    /// An approval's hook, held for the human's answer; awaited once the agent's turn is let go,
    /// so the agent's other hooks go on meanwhile.
    Approval(Box<Approving>),
}

/// What a hook's report passes, as the daemon finds the session it came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Passes {
    in_session: bool,
    owner: bool,
}

impl Passes {
    fn passes(self, gate: Gate) -> bool {
        match gate {
            Gate::None => true,
            Gate::InSession => self.in_session,
            Gate::Owner => self.owner,
        }
    }
}

/// Counts what `agent`'s session `session` says it has spent by `now` to the day `now` is on this
/// machine. A count that fails is logged, and what else came with it goes on. The session's next
/// report makes it up, unless the failed one was the session's first, of which the next can't tell
/// what was new.
pub(crate) fn count_spent(
    store: &mut Store,
    agent: &AgentId,
    session: &str,
    spent: &Spent,
    now: jiff::Timestamp,
) {
    let day = now.to_zoned(jiff::tz::TimeZone::system()).date();
    let counted: Result<_, bazhen_store::AppendError> =
        store.write(|w| Ok(w.count_spent(agent, session, spent, day)?));
    if let Err(err) = counted {
        tracing::warn!("can't count what agent {agent} spent: {err}");
    }
}

/// Has `agent`, on `session`, be lent its tools by the server it was `seen` at, or by none. What was
/// said as it ended comes after its end was taken in, so its state is read once this is.
async fn seen_at(
    shared: &AgentsShared,
    agent: &AgentId,
    session: Option<&str>,
    seen: Option<(std::net::SocketAddr, String)>,
) -> Result<(), String> {
    let place = seen
        .zip(session)
        .map(|((at, folder), session)| bazhen_lent::Place {
            session: session.to_owned(),
            at,
            folder,
        });
    let is_there = place.is_some();
    shared.lent.put(agent, place);
    if is_there {
        let binding = binding_of(&shared.store, agent).await?;
        let state = binding.as_ref().map(|binding| binding.state.as_str());
        if !matches!(state, Some("starting" | "running" | "unknown")) {
            shared.lent.ended(agent);
        }
    }
    Ok(())
}

/// Takes in that a hook on `session` said how many tokens `agent`'s context holds, and of what
/// window of its model's, and reminds the agent when that calls for it.
async fn filled_by(shared: &AgentsShared, agent: &AgentId, session: Option<&str>, fact: &Observed) {
    if let (Some(session), Some(filled)) = (session, Filled::told(fact)) {
        let due = reminders::reading(shared, agent, session, filled).await;
        reminders::answer(shared, agent, due, Over::Mail).await;
    }
}

/// Claude hooks and opencode summaries get mail. A server is answered on its connection.
async fn compacted_by(
    shared: &AgentsShared,
    agent: &AgentId,
    sign: CompactedSign,
    hook: Option<CompactedHook>,
    by_mail: bool,
) -> Result<(), String> {
    let id = agent.clone();
    let recorded = write(&shared.store, move |w| w.record_compaction(&id, sign, hook)).await?;
    if by_mail && recorded.is_some() {
        shared.reminders.shortened(agent);
        reminders::remind(shared, agent, MemoryMoment::Shortened, Over::Mail).await;
    }
    Ok(())
}

impl Hooks {
    /// Hooks whose start wait is `start_wait`.
    pub(crate) fn waiting(start_wait: Duration) -> Self {
        Self::with_deadlines(start_wait, Deadlines::default())
    }

    /// Hooks whose start wait is `start_wait`, and whose mail's deadlines are `deadlines`.
    pub(crate) fn with_deadlines(start_wait: Duration, deadlines: Deadlines) -> Self {
        // One nudge for all that changes what the views show with no event.
        let approvals = Arc::<Approvals>::default();
        let waiters = Arc::new(Waiters::nudging(approvals.nudge.clone()));
        Self {
            activity: StdMutex::new(Tracker::default()),
            mailbox: Arc::new(Mailbox::new(Arc::clone(&waiters), deadlines)),
            waiters,
            follows: Arc::new(
                crate::channels::follow::Follows::default().nudging(approvals.nudge.clone()),
            ),
            releases: Arc::default(),
            approvals,
            limits: Arc::default(),
            signs: Arc::default(),
            reports: Arc::default(),
            lines: Lines::default(),
            titles: Arc::default(),
            pushers: Arc::default(),
            order: StdMutex::new(HashMap::new()),
            pending: tokio::sync::watch::Sender::new(Vec::new()),
            start_wait,
        }
    }

    /// Reads `hook` for `agent` through its harness, and applies what it says. A waiter its gate
    /// passes is registered, and comes back to be held; a fold is answered with the mail it
    /// takes.
    async fn ingest(
        &self,
        shared: &AgentsShared,
        agent: &AgentId,
        hook: &HookRequest,
        peer: Option<&Peer>,
    ) -> Result<Answering, String> {
        self.ingest_since(shared, agent, hook, peer, Instant::now(), &|| false)
            .await
    }

    /// As [`Self::ingest`], for a hook whose request `arrived` then: its client's wait started
    /// before, and a fold is answered only while it still waits. Once `gone` says its client has
    /// stopped waiting, its facts are applied all the same, but its waiter isn't registered and an
    /// approval it asks opens with no hold on the hook, left to the TUI.
    async fn ingest_since(
        &self,
        shared: &AgentsShared,
        agent: &AgentId,
        hook: &HookRequest,
        peer: Option<&Peer>,
        arrived: Instant,
        gone: &(dyn Fn() -> bool + Sync),
    ) -> Result<Answering, String> {
        let came = self.claim(agent, Some(hook.pid));
        let binding = binding_of(&shared.store, agent)
            .await?
            .ok_or(NO_SUCH_AGENT)?;
        let harnesses = shared
            .agents
            .as_ref()
            .map(|agents| agents.harnesses())
            .ok_or(NO_AGENTS)?;
        let harness =
            crate::mail::harness_of(harnesses, &binding).ok_or_else(|| not_served(&binding))?;
        let session = binding.session.as_ref().map(SessionRef::from);
        let report = Report::Hook {
            event: hook.event.as_str(),
            payload: hook.payload.get().as_bytes(),
        };
        let offered = mailbox::offered(shared, agent).await?;
        let context = IngestContext {
            agent: Some(agent),
            offered: &offered,
            session: session.as_ref(),
            elsewhere: binding.elsewhere,
            launcher: through_launcher(&binding),
        };
        let ingested = harness.ingest(report, &context);
        let origin = ingested.origin.clone().unwrap_or(Origin {
            session: None,
            transcript: None,
            subagent: None,
        });
        let owned = |gate| gate == Gate::Owner;
        let asks_owner =
            owned(ingested.reply_gate) || ingested.observed.iter().any(|keyed| owned(keyed.gate));
        let starts = ingested.observed.iter().any(|keyed| {
            owned(keyed.gate) && matches!(keyed.fact, Observed::SessionStarted { .. })
        });
        // Only the agent's own session, and no subagent of it, can own the agent.
        let may_own = asks_owner && origin.subagent.is_none() && origin.session.is_some();
        // Read before the start is recorded, this says only whether to wait on it: who owns the
        // agent, and whether the hook moves it, is decided in its turn.
        if may_own && !binding::in_session(&binding, &origin) {
            let _waiting = came.waiting_on_start();
            let within = harness.hook_start_wait(hook.event.as_str());
            self.started(&shared.store, agent, within).await?;
        }
        let turn = came.into_turn().await;
        let rebinds = may_own && starts && !turn.overtaken();
        let passes = self
            .passes(shared, agent, &origin, peer, may_own, rebinds)
            .await?;
        if may_own && starts && passes.owner {
            turn.started();
            // Ahead of the rest of the start, so a start that fails from here on still leaves no
            // waiter of the session it ended to take the agent's mail.
            self.waiters.release(agent);
        }
        if passes.owner {
            transcript(&shared.store, agent, &origin).await?;
        }
        if asks_owner && !passes.owner {
            let binding = binding_of(&shared.store, agent).await?.filter(|_| may_own);
            let Unowned {
                why,
                unbound,
                unrecorded,
            } = unowned(binding.as_ref(), &origin);
            if unrecorded && matches!(ingested.reply, Reply::Hold(Held::Waiter)) {
                turn.asks_again(hook.pid);
                return Ok(Answering::Unrecorded);
            }
            if owned(ingested.reply_gate) {
                return Err(why);
            }
            // Another session's facts for the owner are dropped as a matter of course, as a
            // nested TUI's are. An agent on no session refusing its own is not: it stays starting.
            if unbound {
                dropped(hook.event.as_str(), hook.agent_id.as_str(), &why);
            }
        }
        let mut held = match ingested.reply {
            Reply::Hold(Held::Approval { wait_ms, .. }) if !gone() => Some(Hold::Hook {
                wait: wait_ms.map(Duration::from_millis),
                store: shared.store.clone(),
                stop: shared.stop.token().clone(),
                process: its_process(shared, agent).await,
                answers: true,
            }),
            _ => None,
        };
        let source = Source::Hook {
            pid: hook.pid,
            waiter: matches!(ingested.reply, Reply::Hold(Held::Waiter)),
        };
        let observed = (&ingested.observed[..], &mut held);
        let holding = self
            .apply(shared, agent, source, &origin, (passes, peer), observed)
            .await?;
        // A start wait ends short of when the hook's client gives up, so a reply by then reaches it.
        let by = harness
            .hook_start_wait(hook.event.as_str())
            .and_then(|within| arrived.checked_add(within));
        if gone() && matches!(ingested.reply, Reply::Hold(Held::Waiter)) {
            return Ok(Answering::Quiet);
        }
        self.reply(shared, agent, &ingested.reply, holding, by)
            .await
    }

    /// What the report passes, once a report that started a session the agent's terminal runs
    /// has moved the agent to it.
    async fn passes(
        &self,
        shared: &AgentsShared,
        agent: &AgentId,
        origin: &Origin,
        peer: Option<&Peer>,
        may_own: bool,
        rebinds: bool,
    ) -> Result<Passes, String> {
        let binding = binding_of(&shared.store, agent)
            .await?
            .ok_or(NO_SUCH_AGENT)?;
        let in_session = binding::in_session(&binding, origin);
        let owner = may_own
            && (in_session
                || (rebinds && rebind(&shared.store, agent, &binding, origin, peer).await?));
        Ok(Passes {
            in_session: in_session || owner,
            owner,
        })
    }

    /// Applies each fact for `agent` that its gate passes, in order, from `source`. The facts not
    /// applied here land with the mailbox, readiness, approvals and turns. The first item a fact
    /// opens, or asks again, takes `held`, the report's request; answers its hook's holding.
    async fn apply(
        &self,
        shared: &AgentsShared,
        agent: &AgentId,
        source: Source<'_>,
        origin: &Origin,
        (passes, peer): (Passes, Option<&Peer>),
        (observed, held): (&[bazhen_harness::Keyed], &mut Option<Hold>),
    ) -> Result<Option<Holding>, String> {
        let subagent = origin.subagent.as_deref();
        let session = origin.session.as_ref().map(|session| session.id.as_str());
        let mut asked = None;
        let waits_on = self.waits_on(agent, observed);
        for keyed in observed {
            if !matches!(&keyed.key, Key::Agent(id) if id == agent) {
                continue;
            }
            if waits_on && matches!(keyed.fact, Observed::Activity(_)) {
                continue;
            }
            if let (Observed::Usage { usage, spent }, Gate::InSession) = (&keyed.fact, keyed.gate) {
                self.usage(shared, agent, origin, usage, spent.as_ref())
                    .await?;
                continue;
            }
            if !passes.passes(keyed.gate) {
                continue;
            }
            let request = (&keyed.fact, session, source.server());
            if let Some(opened) = self.requests(shared, agent, request, held).await? {
                asked = asked.or(opened);
                continue;
            }
            if self.left(agent, subagent, &keyed.fact, source.waiter()) {
                continue;
            }
            let change = match &keyed.fact {
                Observed::Ready { sign } => {
                    self.ready(shared, agent, *sign, passes, peer).await?;
                    continue;
                }
                // Its session isn't checked, so what it spent isn't counted.
                Observed::Usage { usage, .. } => {
                    let (limits, agent, usage) =
                        (Arc::clone(&self.limits), agent.clone(), usage.clone());
                    let now = jiff::Timestamp::now();
                    write(&shared.store, move |w| limits.usage(w, &agent, &usage, now)).await?;
                    continue;
                }
                Observed::Filled { .. } => {
                    filled_by(shared, agent, session, &keyed.fact).await;
                    continue;
                }
                Observed::Activity(doing) => Change::Doing(doing.clone()),
                Observed::SubagentStarted { id } => Change::SubagentStarted(id.clone()),
                Observed::SubagentStopped { id } => Change::SubagentStopped(id.clone()),
                Observed::SessionStarted { compacted } => {
                    let mailbox = &self.mailbox;
                    mailbox.session_started(shared, agent, *compacted).await?;
                    if !*compacted {
                        self.tracker().session_started(agent);
                    }
                    continue;
                }
                Observed::PromptStarted { .. }
                | Observed::TurnEnded { .. }
                | Observed::TurnFailed { .. }
                | Observed::MailTaken { .. } => {
                    self.mail_read(shared, agent, &keyed.fact).await?;
                    continue;
                }
                Observed::SeenAt(seen) => {
                    seen_at(shared, agent, session, seen.clone()).await?;
                    continue;
                }
                Observed::TurnStarted => {
                    let agent = agent.clone();
                    write(&shared.store, move |w| w.turn_started(&agent)).await?;
                    continue;
                }
                Observed::MessageObserved { use_id, sent } => {
                    observed::observe(shared, agent, use_id, sent).await?;
                    continue;
                }
                Observed::LastSummary { id, sign } => {
                    if session.is_some_and(|s| shared.reminders.new_summary(agent, s, id)) {
                        compacted_by(shared, agent, *sign, None, true).await?;
                    }
                    continue;
                }
                Observed::Compacted { sign } => {
                    let compacted = source.hook_pid().map(|pid| CompactedHook {
                        session_id: origin.session.as_ref().map(|s| s.id.clone()),
                        pid,
                    });
                    let by_mail = compacted.is_some();
                    compacted_by(shared, agent, *sign, compacted, by_mail).await?;
                    continue;
                }
                _ => continue,
            };
            let waiter = source.waiter();
            let Some(doing) = self.tracker().observe(agent, subagent, waiter, change) else {
                continue;
            };
            self.doing(shared, agent, doing).await?;
        }
        Ok(asked)
    }

    /// Keeps what `fact` says a turn of `agent` left going on, or has ended since, and whether it
    /// says any; a `waiter` may say it again.
    fn left(&self, agent: &AgentId, subagent: Option<&str>, fact: &Observed, waiter: bool) -> bool {
        match fact {
            // What the agent does after it, the turn's end itself says next.
            Observed::SubagentsLeft { running, others } if subagent.is_none() => {
                self.tracker().turn_over(agent, running, *others);
                return true;
            }
            Observed::Background { items, live } => {
                let now = format!("{:.3}", jiff::Timestamp::now());
                let as_of = (!live).then_some(now);
                let said = Background {
                    items: items.clone(),
                    as_of,
                    live: *live,
                };
                self.tracker().has_in_background(agent, said, waiter);
            }
            Observed::BackgroundOver(ids) => self.tracker().background_over(agent, ids),
            _ => return false,
        }
        self.approvals.nudge.nudge();
        true
    }

    /// What `agent` has in the background, as its harness last said.
    pub(crate) fn background(&self, agent: &AgentId) -> Option<Background> {
        self.tracker().background(agent)
    }

    /// Whether `observed` has a prompt sent beside a request that still waits, which leaves `agent`
    /// waiting.
    fn waits_on(&self, agent: &AgentId, observed: &[bazhen_harness::Keyed]) -> bool {
        observed.iter().any(|keyed| {
            matches!(&keyed.fact, Observed::PromptStarted { prompt_id, .. }
                if self.approvals.asks_in_turn(agent, prompt_id.as_deref()))
        })
    }

    /// Applies a fact that says which of `agent`'s mail it read: a prompt that carries some, the end
    /// of a turn that did, or a message its harness has.
    async fn mail_read(
        &self,
        shared: &AgentsShared,
        agent: &AgentId,
        fact: &Observed,
    ) -> Result<(), String> {
        let mailbox = &self.mailbox;
        match fact {
            Observed::PromptStarted { prompt_id, carries } => {
                let prompt = prompt_id.as_deref();
                mailbox.prompt_started(shared, agent, prompt, carries).await
            }
            Observed::TurnEnded { prompt_id } => {
                let prompt = prompt_id.as_deref();
                mailbox.turn_ended(shared, agent, prompt, false).await
            }
            Observed::TurnFailed { prompt_id, error } => {
                let prompt = prompt_id.as_deref();
                mailbox.turn_ended(shared, agent, prompt, true).await?;
                let (agent, error) = (agent.clone(), error.clone());
                write(&shared.store, move |w| {
                    w.turn_failed(&agent, error.as_deref())
                })
                .await
                .map(drop)
            }
            Observed::MailTaken { message_id } => mailbox.taken(shared, agent, message_id).await,
            _ => Ok(()),
        }
    }

    /// Records what the agent is now doing: as its harness's word, `limited` where its account's
    /// limit stopped it, or as the mark a restart left.
    async fn doing(
        &self,
        shared: &AgentsShared,
        agent: &AgentId,
        doing: Doing,
    ) -> Result<(), String> {
        let now = jiff::Timestamp::now();
        let (activity, limit) = match doing {
            Doing::Said(said) => {
                let activity = Activity {
                    value: said.value,
                    source: ActivitySource::Native,
                    confidence: 1.0,
                    observed_at: format!("{now:.3}"),
                    detail: said.detail,
                    resets_at: None,
                };
                (activity, said.limit)
            }
            Doing::Kept(value) => (marked_restarted(value, now), None),
        };
        let (limits, agent) = (Arc::clone(&self.limits), agent.clone());
        write(&shared.store, move |w| {
            let latest = w.reads().latest_activity(agent.as_str())?;
            let activity = restated(latest.as_ref(), activity);
            limits.record(w, &agent, activity, limit, now)
        })
        .await
        .map(drop)
    }

    /// Applies a fact about the requests `agent`'s harness asks, from `session`: a call started or
    /// settled, a request asked, and what ends the requests asked before it. None for a fact about
    /// something else, which a new prompt and a new session also are, once their requests are
    /// settled; else the holding of the hook its item holds, where it opened one taking `held`.
    async fn requests(
        &self,
        shared: &AgentsShared,
        agent: &AgentId,
        (fact, session, served): (&Observed, Option<&str>, Option<&ServerId>),
        held: &mut Option<Hold>,
    ) -> Result<Option<Option<Holding>>, String> {
        let answered = AttentionClosedReason::AnsweredInTui;
        match fact {
            Observed::ToolStarted { key, use_id } => {
                // One too long to keep is matched by nothing, rather than by a cut another shares.
                if use_id.len() <= observed::USE_ID_MAX {
                    let approvals = &self.approvals;
                    approvals.started(agent, key.clone(), use_id.clone());
                }
            }
            Observed::ToolSettled { use_id } => {
                let ids = self.approvals.tool_settled(agent, use_id);
                self.approvals.settle(&shared.store, ids, answered).await?;
            }
            Observed::ApprovalSettled { key, how } => {
                let reason = settled_for(*how);
                self.settle(shared, agent, |entry| &entry.key == key, reason)
                    .await?;
            }
            Observed::ApprovalAsked {
                key,
                summary,
                detail,
                input,
            } => {
                let asking = Asking {
                    key,
                    summary,
                    detail: detail.as_ref(),
                    input: input.as_ref(),
                    asks: None,
                    kind: AttentionKind::Approval,
                    session,
                    served,
                    hold: held.take(),
                };
                let opened = self.ask(shared, agent, asking).await?;
                return Ok(Some(opened.and_then(|(_, holding)| holding)));
            }
            Observed::QuestionAsked {
                key,
                summary,
                asks,
                here,
            } => {
                let asking = Asking {
                    key,
                    summary,
                    detail: None,
                    input: None,
                    asks: Some(asks),
                    kind: AttentionKind::Question,
                    session,
                    served,
                    hold: held.take().and_then(|hold| hold.answered(*here)),
                };
                let opened = self.ask(shared, agent, asking).await?;
                return Ok(Some(opened.and_then(|(_, holding)| holding)));
            }
            Observed::AskedOnScreen(asked) => {
                self.asked_on_screen(shared, agent, (asked, session, served))
                    .await?;
            }
            Observed::TurnOver => {
                let main =
                    |entry: &Entry| entry.key.main_agent() && entry.session.as_deref() == session;
                self.settle(shared, agent, main, answered).await?;
                self.approvals.forget_tools(agent);
            }
            Observed::SubagentOver { id } => {
                let its = |entry: &Entry| entry.key.caller.as_ref() == Some(id);
                self.settle(shared, agent, its, answered).await?;
            }
            // A message sent beside an open request is a prompt of the turn that asked it, and the
            // request still waits. After a "No" or an Esc, the next prompt is of a turn of its own.
            Observed::PromptStarted { prompt_id, .. } => {
                let prompt = prompt_id.as_deref();
                let over = |entry: &Entry| {
                    entry.session.as_deref() == session
                        && !approvals::of_turn(&entry.key, prompt)
                        && !entry.outlives_its_turn()
                };
                self.settle(shared, agent, over, answered).await?;
                self.approvals.forget_tools_before(agent, prompt);
                return Ok(None);
            }
            Observed::SessionStarted { compacted: false } => {
                let other = |entry: &Entry| {
                    entry.session.as_deref() != session && !entry.outlives_its_turn()
                };
                let superseded = AttentionClosedReason::Superseded;
                self.settle(shared, agent, other, superseded).await?;
                self.approvals.forget_tools(agent);
                return Ok(None);
            }
            _ => return Ok(None),
        }
        Ok(Some(None))
    }

    /// Has `agent`'s open items be the requests `asked` that its screen alone takes an answer to.
    async fn asked_on_screen(
        &self,
        shared: &AgentsShared,
        agent: &AgentId,
        (asked, session, served): (&[(ToolKey, String)], Option<&str>, Option<&ServerId>),
    ) -> Result<(), String> {
        let over = |entry: &Entry| !asked.iter().any(|(key, _)| entry.key == *key);
        let answered = AttentionClosedReason::AnsweredInTui;
        self.settle(shared, agent, over, answered).await?;
        for (key, summary) in asked {
            let open = self.approvals.matching(agent, |entry| entry.key == *key);
            if !open.is_empty() {
                continue;
            }
            let asking = Asking {
                key,
                summary,
                detail: None,
                input: None,
                asks: None,
                kind: AttentionKind::Question,
                session,
                served,
                hold: None,
            };
            self.ask(shared, agent, asking).await?;
        }
        Ok(())
    }

    /// Opens the item `agent`'s harness asks under `key`, about the earliest call started under
    /// it that no request has taken, holding what its hold makes; none for an agent gone or going.
    /// One its server asks again opens nothing: the item it opened before is marked asked again
    /// and holds the new request. An approval the approver is asked about first is held with no item
    /// open yet. Answers the item, and its hook's holding where it holds one.
    async fn ask(
        &self,
        shared: &AgentsShared,
        agent: &AgentId,
        asking: Asking<'_>,
    ) -> Result<Option<(AttentionId, Option<Holding>)>, String> {
        let time = (asking.kind == AttentionKind::Approval)
            .then(|| shared.live.now().deny_after)
            .flatten();
        let use_id = self.approvals.take_use_id(agent, asking.key);
        // Started here, as the writer's thread has no clock of tokio's.
        let (clock, running) = time.map(Clock::start).unzip();
        let card = Card {
            agent: agent.clone(),
            kind: asking.kind,
            summary: asking.summary.to_owned(),
            detail: asking.detail.cloned(),
            asks: asking.asks.cloned().unwrap_or_default(),
            use_id: use_id.clone(),
            main_agent: asking.key.main_agent(),
        };
        let mut entry = Entry {
            agent: agent.clone(),
            key: asking.key.clone(),
            session: asking.session.map(str::to_owned),
            use_id,
            asks: asking.asks.cloned(),
            responder: None,
            served: asking.served.map(|server| approvals::Served {
                server: server.clone(),
                asked_since: true,
            }),
            clock,
            asking: None,
        };
        let (approvals, served, mut hold) = (
            Arc::clone(&self.approvals),
            asking.served.cloned(),
            asking.hold,
        );
        let input = asking.input.cloned();
        let asked_on = shared.clone();
        let may_ask_first = card.kind == AttentionKind::Approval
            && card.detail.is_some()
            && hold.is_some()
            && shared.agents.is_some();
        // In one job on the writer, so that no claim comes between finding an item asked before
        // and marking it, nor between opening one and registering it, and no reader sees an item
        // open before what answers it is held.
        let found = shared
            .store
            .run(move |store: &mut Store| {
                if let Some((id, holding)) =
                    served.and_then(|server| approvals.asked_again(&server, &entry.key, &mut hold))
                {
                    return Ok(Some((id, holding, None)));
                }
                let id = bazhen_store::mint_attention()?;
                let by = may_ask_first
                    .then(|| crate::approver::in_force(&asked_on, store))
                    .flatten();
                if by.is_none() && !store.write(|w| card.open(w, &id))? {
                    return Ok(None);
                }
                let (responder, holding) = hold.map(|hold| approvals.holder(&id, hold)).unzip();
                entry.responder = responder;
                let first = by.map(|by| {
                    let over = CancellationToken::new();
                    entry.asking = Some(over.clone().drop_guard());
                    entry.clock = None;
                    crate::approver::Asking {
                        id: id.clone(),
                        card,
                        input,
                        by,
                        time,
                        over,
                    }
                });
                approvals.opened(id.clone(), entry);
                Ok(Some((id, holding.flatten(), first)))
            })
            .await
            .map_err(|err| err.to_string())?
            .map_err(|err: bazhen_store::AppendError| err.to_string())?;
        let Some((id, holding, first)) = found else {
            return Ok(None);
        };
        // One asked again keeps the clock it has: the new one went with its entry, so it ends
        // here, as does that of one the approver is asked about first.
        if let Some(agents) = &shared.agents {
            if let Some(first) = first {
                agents.spawn(first.run(shared.clone(), Arc::clone(agents)));
            } else if let Some(running) = running {
                agents.spawn(running.run(shared.clone(), Arc::clone(agents), id.clone()));
            }
        }
        Ok(Some((id, holding)))
    }

    /// Closes `agent`'s open items that `settles` picks, for `reason`.
    async fn settle(
        &self,
        shared: &AgentsShared,
        agent: &AgentId,
        settles: impl Fn(&Entry) -> bool,
        reason: AttentionClosedReason,
    ) -> Result<(), String> {
        let ids = self.approvals.matching(agent, settles);
        self.approvals.settle(&shared.store, ids, reason).await
    }

    /// Registers `agent`'s waiter, where the report holds one, but for an agent that has closed,
    /// whose waiter is answered at once. A newer waiter answers the one it replaces, as does a
    /// session that started over, whose start only a waiter reports.
    async fn waits(
        &self,
        shared: &AgentsShared,
        agent: &AgentId,
    ) -> Result<Option<Waiting>, String> {
        let closed = binding_of(&shared.store, agent)
            .await?
            .is_none_or(|binding| binding.state == "closed");
        if closed {
            return Ok(None);
        }
        let waiting = self.waiters.wait(agent);
        self.mailbox.offer(shared, agent).await?;
        Ok(Some(waiting))
    }

    /// How the report's hook is answered, once its facts are applied: a waiter is held, with any
    /// queued mail offered to it, a fold takes the mail that fits while its client takes a reply,
    /// until `by`, and an approval waits on the `holding` of the hook its item holds.
    async fn reply(
        &self,
        shared: &AgentsShared,
        agent: &AgentId,
        reply: &Reply,
        holding: Option<Holding>,
        by: Option<Instant>,
    ) -> Result<Answering, String> {
        match reply {
            Reply::Hold(Held::Waiter) => Ok(match self.waits(shared, agent).await? {
                Some(waiting) => Answering::Held(waiting),
                None => Answering::Quiet,
            }),
            Reply::Hold(Held::Fold { prompt_id }) => {
                let folded = self.mailbox.fold(shared, agent, prompt_id, by).await?;
                Ok(Answering::Now(folded))
            }
            Reply::Hold(Held::Approval { .. }) => Ok(holding.map_or(Answering::Quiet, |holding| {
                Answering::Approval(Box::new(Approving {
                    holding,
                    unanswered: Unanswered {
                        shared: shared.clone(),
                        agent: Some(agent.clone()),
                    },
                }))
            })),
            // It hands over no mail, so there is none to record as offered.
            Reply::Now(output) => Ok(Answering::Now(HookReply {
                exit_code: output.exit_code,
                stdout: output.stdout.clone(),
                stderr: output.stderr.clone(),
                offered: Vec::new(),
            })),
            Reply::Quiet => Ok(Answering::Quiet),
        }
    }

    fn tracker(&self) -> std::sync::MutexGuard<'_, Tracker> {
        self.activity
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Answers the waiter `agent` holds quiet, where its close is recorded, as a close answered
    /// with its shells unsettled has. Taken in its turn, so a hook that read the agent as open
    /// before the close registers its waiter first, to be answered here, and one after reads it
    /// closed and holds none.
    pub(crate) async fn closed(&self, store: &Writer, agent: &AgentId) {
        let _turn = self.turn(agent).await;
        match binding_of(store, agent).await {
            Ok(binding)
                if binding
                    .as_ref()
                    .is_none_or(|binding| binding.state == "closed") =>
            {
                self.waiters.release(agent);
                let ids = self.approvals.matching(agent, |_| true);
                let closed = AttentionClosedReason::AgentClosed;
                if let Err(why) = self.approvals.settle(store, ids, closed).await {
                    tracing::warn!("bazhen: agent {agent}'s approvals stay open: {why}");
                }
                self.approvals.forget_tools(agent);
            }
            Ok(_) => {}
            Err(why) => tracing::warn!(
                "bazhen: agent {agent}'s waiter is kept: whether it closed can't be read: {why}"
            ),
        }
    }

    /// The daemon started with each agent running or starting on a harness its hooks report for
    /// already under way: each reads idle where a wait would still judge it so, as a parked agent
    /// sends no hook, and else unknown, and its waiters' word is passed over, until a hook of its
    /// own session says what it is doing. Read after the start's reconcile, so an agent it
    /// found gone isn't marked, and before any hook is taken. Each is marked only once the store
    /// has recorded it.
    ///
    /// # Errors
    ///
    /// The store's, reading the agents or recording the marks: none is marked.
    pub async fn restarted(&self, store: &Writer, harnesses: &Harnesses) -> Result<(), String> {
        let live = store
            .run(
                |store| -> rusqlite::Result<Vec<(AgentId, String, Activity)>> {
                    let reads = store.reads();
                    let mut live = Vec::new();
                    for agent in reads.recoverable_agents()? {
                        if !matches!(agent.state, AgentState::Running | AgentState::Starting) {
                            continue;
                        }
                        if let Some(binding) = reads.agent_binding(agent.agent_id.as_str())? {
                            let turn = reads.turn_after_mail(agent.agent_id.as_str())?;
                            let doing = if was_idle(&turn) {
                                ActivityValue::Idle
                            } else {
                                ActivityValue::Unknown
                            };
                            let mut mark = marked_restarted(doing, jiff::Timestamp::now());
                            // Waits use the new event ID. The list shows when idle began.
                            if doing == ActivityValue::Idle
                                && let Some(last) = turn.activity
                                && last.value == ActivityValue::Idle
                            {
                                mark.observed_at = last.observed_at;
                            }
                            live.push((agent.agent_id, binding.harness, mark));
                        }
                    }
                    Ok(live)
                },
            )
            .await
            .map_err(|err| err.to_string())?
            .map_err(|err| err.to_string())?;
        let hooked = |harness: &str| {
            HarnessId::parse(harness)
                .and_then(|id| harnesses.get(id))
                .is_some_and(|h| h.capabilities().activity == bazhen_harness::ActivitySource::Hooks)
        };
        let marks: Vec<(AgentId, Activity)> = live
            .into_iter()
            .filter(|(_, harness, _)| hooked(harness))
            .map(|(agent, _, mark)| (agent, mark))
            .collect();
        let marked = write(store, move |w| {
            for (agent, mark) in &marks {
                w.record_activity(agent, mark)?;
            }
            Ok(marks)
        })
        .await?;
        let mut tracker = self.tracker();
        for (agent, mark) in &marked {
            tracker.restarted(agent, mark.value);
        }
        Ok(())
    }

    /// `agent`'s last process is gone for good, as a respawn or relaunch replaces it: nothing it
    /// was doing says anything of the new one, its waiter is answered and its mail in flight
    /// queued again, as a new session's start does, and the requests it asked can't be answered
    /// there now. Taken in its turn, as `closed` is.
    async fn replaced(&self, shared: &AgentsShared, agent: &AgentId) {
        let _turn = self.turn(agent).await;
        self.tracker().replaced(agent);
        self.waiters.release(agent);
        if let Err(why) = self.mailbox.session_started(shared, agent, false).await {
            tracing::warn!("bazhen: agent {agent}'s mail in flight stays as it was: {why}");
        }
        let superseded = AttentionClosedReason::Superseded;
        if let Err(why) = self.settle(shared, agent, |_| true, superseded).await {
            tracing::warn!("bazhen: agent {agent}'s approvals stay open: {why}");
        }
    }

    /// Answers, as `closed` does, the waiter of each agent that holds one and reads closed or
    /// has no binding: what a close missed, as one a dead daemon recorded, is caught up on here.
    pub(crate) async fn release_closed(&self, store: &Writer) {
        for agent in self.waiters.agents() {
            self.closed(store, &agent).await;
        }
    }

    /// A waiter for `agent`, as a hook that holds one registers it.
    #[cfg(test)]
    pub(crate) fn waiter(&self, agent: &AgentId) -> Waiting {
        self.waiters.wait(agent)
    }

    /// What such a waiter is answered with, registered before this returns.
    #[cfg(feature = "testing")]
    pub fn waited(&self, agent: &AgentId) -> impl Future<Output = HookReply> + use<> {
        let mut waiting = self.waiters.wait(agent);
        async move { waiting.answered().await }
    }

    /// Whether `agent` holds a waiter.
    #[cfg(test)]
    pub(crate) fn holds_waiter(&self, agent: &AgentId) -> bool {
        self.waiters.holds(agent)
    }

    /// How many of `agent`'s hooks wait on its start; none once its entry is forgotten.
    #[cfg(test)]
    pub(crate) fn start_waits(&self, agent: &AgentId) -> Option<usize> {
        self.order().get(agent).map(|claimed| claimed.on_start)
    }

    /// How many hold or wait on `agent`'s turn; none once its entry is forgotten.
    #[cfg(test)]
    pub(crate) fn turn_claims(&self, agent: &AgentId) -> Option<usize> {
        self.order().get(agent).map(|claimed| claimed.at_turn)
    }

    fn order(&self) -> std::sync::MutexGuard<'_, HashMap<AgentId, Claimed>> {
        self.order
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Claims `agent`'s entry, numbered when it is for a hook that came, from its client's
    /// process: as it first was, for one told to ask again.
    fn claim(&self, agent: &AgentId, hook: Option<i64>) -> Claim<'_> {
        let mut order = self.order();
        let claimed = order.entry(agent.clone()).or_default();
        claimed.claims += 1;
        let now = Instant::now();
        claimed.again.retain(|_, (_, until)| *until > now);
        let came = hook.map(|pid| {
            if let Some((came, _)) = claimed.again.remove(&pid) {
                return came;
            }
            claimed.next += 1;
            claimed.next - 1
        });
        Claim {
            hooks: self,
            agent: agent.clone(),
            turn: Arc::clone(&claimed.turn),
            came,
            at_turn: false,
        }
    }

    /// Forgets the status lines of `agent`, which has closed.
    pub(crate) fn forget_lines(&self, agent: &AgentId) {
        self.lines.forget(agent);
    }

    /// Forgets the waiters of `agent`, which has closed, that were to ask again.
    pub(crate) fn forget_asks(&self, agent: &AgentId) {
        let mut order = self.order();
        if let Some(claimed) = order.get_mut(agent) {
            claimed.again.clear();
            if claimed.claims == 0 {
                order.remove(agent);
            }
        }
    }

    /// Takes `agent`'s turn.
    async fn turn(&self, agent: &AgentId) -> Turn<'_> {
        self.claim(agent, None).into_turn().await
    }

    /// The agent's harness gave a sign of life, from its own session. From the TUI its terminal
    /// started, while the agent starts and its terminal runs, it records the harness up and pushes
    /// the agent's queued mail, for a harness that takes mail by push. Otherwise, as when the hook
    /// came before its start was recorded, the sign is kept for that start, with the newest event
    /// as it was kept and who sent it. One job on the writer decides which, so the start's commit,
    /// and the follower's taking of a sign kept for it, come either wholly before it or after it:
    /// the sign counts whichever comes first.
    async fn ready(
        &self,
        shared: &AgentsShared,
        agent: &AgentId,
        sign: ReadySign,
        passes: Passes,
        peer: Option<&Peer>,
    ) -> Result<(), String> {
        if !passes.owner {
            return Ok(());
        }
        let (signs, id, peer) = (Arc::clone(&self.signs), agent.clone(), peer.cloned());
        let recorded = shared
            .store
            .run(move |store| -> Result<bool, bazhen_store::AppendError> {
                let binding = store.reads().agent_binding(id.as_str())?;
                let here = binding.is_some_and(|b| ran_from_pane(&b, peer.as_ref()));
                if here && store.write(|w| w.record_ready(&id, sign))?.is_some() {
                    return Ok(true);
                }
                if let Some(peer) = peer {
                    let stamp = store.reads().latest_event_id()?;
                    signs.remember(&id, Sign { sign, peer }, stamp);
                }
                Ok(false)
            })
            .await
            .map_err(|err| err.to_string())?
            .map_err(|err| err.to_string())?;
        if recorded {
            crate::mail::push_queued(shared, agent);
        }
        Ok(())
    }

    /// The usage the agent's status line reports from `origin`. While the agent's start is being
    /// recorded, it is kept for that start, which records it only if it binds the agent to the
    /// report's session: a launch binds its session only once its start is recorded, and a
    /// respawn's start clears the usage the process before it reported. Otherwise it is recorded
    /// when it is from the agent's session, and what was kept goes, as this is newer. One job on
    /// the writer decides which, so the start's commit, and the follower's taking of a report kept
    /// for it, come either wholly before it or after it.
    async fn usage(
        &self,
        shared: &AgentsShared,
        agent: &AgentId,
        origin: &Origin,
        usage: &Usage,
        spent: Option<&Spent>,
    ) -> Result<(), String> {
        let (reports, limits) = (Arc::clone(&self.reports), Arc::clone(&self.limits));
        let (id, origin, usage) = (agent.clone(), origin.clone(), usage.clone());
        let spent = spent.cloned();
        let unused = shared
            .store
            .run(
                move |store| -> Result<Option<&str>, bazhen_store::AppendError> {
                    let Some(binding) = store.reads().agent_binding(id.as_str())? else {
                        return Ok(Some(NO_SUCH_AGENT));
                    };
                    if binding::starting(&binding) {
                        let (Some(session), None) = (origin.session, origin.subagent) else {
                            return Ok(Some("it came from no session of its own during its start"));
                        };
                        let stamp = store.reads().latest_event_id()?;
                        let line = StatusLine {
                            usage,
                            spent,
                            session,
                        };
                        reports.remember(&id, line, stamp);
                        return Ok(None);
                    }
                    if !binding::in_session(&binding, &origin) {
                        return Ok(Some("it came from a session the agent isn't on"));
                    }
                    reports.forget(&id);
                    let now = jiff::Timestamp::now();
                    store.write(|w| limits.usage(w, &id, &usage, now))?;
                    if let (Some(session), Some(spent)) = (&origin.session, &spent) {
                        count_spent(store, &id, &session.id, spent, now);
                    }
                    Ok(None)
                },
            )
            .await
            .map_err(|err| err.to_string())?
            .map_err(|err| err.to_string())?;
        if let Some(why) = unused {
            tracing::debug!("dropped usage agent {agent} reported: {why}");
        }
        Ok(())
    }

    /// Waits, at most the start wait and at most `within`, while `agent`'s start is still being
    /// recorded.
    async fn started(
        &self,
        store: &Writer,
        agent: &AgentId,
        within: Option<Duration>,
    ) -> Result<(), String> {
        let mut committed = store.committed();
        let recorded = async {
            loop {
                committed.borrow_and_update();
                match binding_of(store, agent).await? {
                    Some(binding) if binding::starting(&binding) => {}
                    _ => return Ok(()),
                }
                if committed.changed().await.is_err() {
                    return Ok(());
                }
            }
        };
        let wait = within.map_or(self.start_wait, |within| within.min(self.start_wait));
        tokio::time::timeout(wait, recorded).await.unwrap_or(Ok(()))
    }
}

/// Why a hook that asks to speak for its agent doesn't.
struct Unowned {
    why: String,
    /// The agent is on no session.
    unbound: bool,
    /// The agent's start is still being recorded, or was just now: the same hook may yet own it,
    /// and a waiter ended here would leave the agent none. A fresh relaunch starts still bound to
    /// the session it leaves.
    unrecorded: bool,
}

/// Why a hook from `origin` doesn't own the agent, whose `binding` is given where the hook may own
/// one, read since it was found not to.
fn unowned(binding: Option<&AgentBinding>, origin: &Origin) -> Unowned {
    let unbound = binding.is_some_and(|binding| binding.session.is_none());
    let unrecorded = binding
        .is_some_and(|binding| binding::in_session(binding, origin) || binding::starting(binding));
    let why = match &origin.session {
        _ if origin.subagent.is_some() => "it ran in a subagent".to_owned(),
        _ if unbound => UNBOUND.to_owned(),
        Some(session) => format!("session {} isn't the agent's", quoted(&session.id)),
        None => "session none isn't the agent's".to_owned(),
    };
    Unowned {
        why,
        unbound,
        unrecorded,
    }
}

/// Whether the hook's caller ran from the TUI `binding`'s terminal started, on the line the
/// kernel vouched for.
pub(crate) fn ran_from_pane(binding: &AgentBinding, peer: Option<&Peer>) -> bool {
    let root = binding.locator.as_deref().and_then(root_of);
    peer.zip(root)
        .is_some_and(|(peer, root)| binding::ran_by_pane(peer, root))
}

/// Records the transcript of the session `origin` ran in, as `agent`'s, where it names one.
async fn transcript(store: &Writer, agent: &AgentId, origin: &Origin) -> Result<(), String> {
    let (Some(session), Some(path)) = (&origin.session, &origin.transcript) else {
        return Ok(());
    };
    let (agent, session, path) = (agent.clone(), session.id.clone(), path.clone());
    write(store, move |w| w.record_transcript(&agent, &session, &path))
        .await
        .map(drop)
}

/// Moves `agent` to the session `origin` started, when its caller ran from the agent's terminal
/// itself: a nested session's start never moves it.
async fn rebind(
    store: &Writer,
    agent: &AgentId,
    binding: &AgentBinding,
    origin: &Origin,
    peer: Option<&Peer>,
) -> Result<bool, String> {
    let Some(session) = &origin.session else {
        return Ok(false);
    };
    if !ran_from_pane(binding, peer) {
        tracing::warn!(
            "agent {} stays on its session: SessionStart of {} wasn't its pane's",
            agent.as_str(),
            quoted(&session.id)
        );
        return Ok(false);
    }
    let (agent, kind, id) = (agent.clone(), session.kind, session.id.clone());
    write(store, move |w| w.bind_session(&agent, kind, &id)).await?;
    Ok(true)
}

/// `agent`'s last process is gone for good, as a respawn or relaunch replaces it: see
/// [`Hooks::replaced`].
pub fn replaced(
    shared: &AgentsShared,
    agent: &AgentId,
) -> impl std::future::Future<Output = ()> + Send + 'static {
    let (shared, agent) = (shared.clone(), agent.clone());
    async move { shared.hooks.replaced(&shared, &agent).await }
}

/// What the daemon records of an agent it started under, which it reads as doing `value`.
fn marked_restarted(value: ActivityValue, now: jiff::Timestamp) -> Activity {
    Activity {
        value,
        source: ActivitySource::Heuristic,
        confidence: 1.0,
        observed_at: format!("{now:.3}"),
        detail: Some(RESTARTED.to_owned()),
        resets_at: None,
    }
}

/// `activity` as recorded over `latest`. One that says the agent does what it already did, with no
/// detail of its own, as a pickup says again of a thread, keeps showing that its moves aren't
/// followed: only its follow clears that.
fn restated(latest: Option<&Activity>, activity: Activity) -> Activity {
    match latest {
        Some(latest)
            if latest.value == activity.value
                && activity.detail.is_none()
                && shows_untracked(latest.detail.as_deref()) =>
        {
            Activity {
                detail: latest.detail.clone(),
                ..activity
            }
        }
        _ => activity,
    }
}

#[cfg(test)]
mod tests;
