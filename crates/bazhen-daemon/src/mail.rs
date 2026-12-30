//! `POST /v1/agents/:id/messages`: mail for an agent, by how its harness takes it. Mail a harness
//! takes from its hooks is queued for them. Mail a harness takes by push is handed to it. A harness
//! that takes none refuses the send, as does one that takes none for the agent now.

use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex as StdMutex, MutexGuard, PoisonError};
use std::time::Duration;

use axum::body::Bytes;
use axum::extract::rejection::QueryRejection;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use bazhen_harness::{
    AgentRef, BoxFuture, ChannelPort, Delivery, Handed, Harness, Harnesses, Outgoing, Output,
    PushPort, Pushed, RunError, RunPort, ServerId, SessionKey, SessionRef, StillWaits,
};
use bazhen_protocol::daemon::ErrorCode;
use bazhen_protocol::edge::edge;
use bazhen_protocol::ids::{AgentId, AttentionId, MessageId};
use bazhen_protocol::mail::{
    MESSAGES_PAGE, MailboxState, MessageSender, SendMessageRequest, SendMessageResponse,
};
use bazhen_protocol::mail_events::{
    MailAccepted, MailRequeued, MailUndeliverable, RequeueReason, UndeliverableReason,
};
use bazhen_protocol::text::quote_note;
use bazhen_store::{
    AgentBinding, AppendError, MailChange, NewMail, OnceError, Store, ViewError,
    Writer as StoreWriter,
};
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::agents::Agents;
use crate::callers::{Caller, caller_of};
use crate::channel::reconnect::Channel;
use crate::channel::rpc::Rpc;
use crate::channels::follow::Follows;
use crate::hooks;
use crate::layer::{MailWording, PeerMail, PeerPlace, WordMail};
use crate::routes::{PathId, Shared, fail, internal};

/// A message's limit in the mailbox, once composed, in UTF-16 code units as `body.length` counts
/// them (`MAIL_LIMIT`).
pub const MAIL_LIMIT: usize = 20_000;

/// How long `text` is as the mailbox counts it: in UTF-16 code units, as `body.length` does.
pub fn length(text: &str) -> usize {
    text.encode_utf16().count()
}

/// The agent states that take no more mail: one closing, closed or failed to start gives up what
/// it has (`GONE`).
pub const GONE: [&str; 3] = ["closing", "closed", "failed"];

/// The agent states whose mail stays queued, to be pushed once the agent runs or given up as it
/// closes: one starting may be held at a dialog, and one ended or closing has no process to take
/// it. Codex 0.177.4 never answers for a thread again, a resume of it included, once it is sent
/// mail as it unloads.
const HELD: [&str; 4] = ["starting", "exited", "lost", "closing"];

/// The caller states from which an agent may no longer send (`CLOSED_CALLER`).
pub const CLOSED_CALLER: [&str; 4] = ["closing", "closed", "failed", "lost"];

/// How many times a message is pushed before it is given up as undeliverable.
const PUSH_ATTEMPTS: u32 = 3;

/// The wait after a push's first failure, doubled after each one after it.
const PUSH_RETRY: Duration = Duration::from_secs(1);

/// What this daemon runs a harness's commands on, as a harness that takes mail by push runs one to
/// hand it over. Each push is handed a port of its own over it ([`Port`]), with its harness's
/// channel.
#[derive(Clone)]
pub(crate) struct PushTo(pub(crate) Arc<dyn RunPort>);

/// The port one push is handed: the daemon's commands, and the connection to its harness's
/// server that was up as it was handed it, which fails at once once that connection drops.
struct Port<'a> {
    run: &'a dyn RunPort,
    connection: Option<Rpc>,
}

impl RunPort for Port<'_> {
    fn run<'a>(
        &'a self,
        argv: &'a [String],
        timeout: Duration,
    ) -> BoxFuture<'a, Result<Output, RunError>> {
        self.run.run(argv, timeout)
    }
}

impl PushPort for Port<'_> {
    fn channel(&self) -> Option<&dyn ChannelPort> {
        self.connection
            .as_ref()
            .map(|connection| connection as &dyn ChannelPort)
    }
}

impl std::fmt::Debug for PushTo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("PushTo")
    }
}

/// Why a send queued nothing.
#[derive(Debug)]
pub(crate) enum Sending {
    Invalid(String),
    /// The path names no agent: by its id, none the store knows; by its name, none live.
    Unnamed(String),
    /// The path names no agent here, but one of another computer.
    Elsewhere(crate::away::Elsewhere),
    /// No agent of that description, as `UnknownAgent` words it.
    NoAgent(String),
    Gone {
        agent: String,
        state: String,
    },
    /// It works on another computer, where Bazhen hands it nothing yet.
    Remote(AgentId),
    ToSelf,
    /// The human wrote to an agent on another computer.
    HumanAway,
    /// No such computer, or no such agent on it, as this says.
    NotAway(String),
    /// The composed message, at this many UTF-16 code units, is past `MAIL_LIMIT`.
    TooLong(usize),
    Once(OnceError),
    Unavailable,
    Internal(String),
}

/// What a refusal says, as the answer words it.
impl std::fmt::Display for Sending {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Invalid(message)
            | Self::NoAgent(message)
            | Self::NotAway(message)
            | Self::Internal(message) => f.write_str(message),
            Self::Elsewhere(elsewhere) => write!(f, "{elsewhere}"),
            Self::HumanAway => f.write_str(
                "messages to another computer come from agents: ask one to send it, or open that \
                 computer's Bazhen",
            ),
            Self::Unnamed(reference) if AgentId::parse(reference).is_some() => {
                write!(f, "no agent {reference}")
            }
            Self::Unnamed(reference) => write!(f, "no agent {reference} by that name"),
            Self::Gone { agent, state } => write!(f, "agent {agent} is {state} and takes no mail"),
            Self::Remote(agent) => write!(
                f,
                "agent {agent} works on another computer, where it takes no messages or tasks from \
                 Bazhen yet: write to it on its own screen"
            ),
            Self::ToSelf => f.write_str("you can't send to yourself"),
            Self::TooLong(length) => write!(
                f,
                "the message to the agent would be {length} characters, over the {MAIL_LIMIT} a \
                 message may be: shorten what you wrote"
            ),
            Self::Once(OnceError::Conflict(key)) => {
                write!(
                    f,
                    "idempotency key {key} was first used for a different request"
                )
            }
            Self::Once(err) => write!(f, "{err}"),
            Self::Unavailable => f.write_str("this daemon runs no terminals"),
        }
    }
}

impl From<OnceError> for Sending {
    fn from(err: OnceError) -> Self {
        Self::Once(err)
    }
}

impl From<rusqlite::Error> for Sending {
    fn from(err: rusqlite::Error) -> Self {
        Self::Internal(err.to_string())
    }
}

impl From<AppendError> for Sending {
    fn from(err: AppendError) -> Self {
        Self::Internal(err.to_string())
    }
}

/// The request a send's key is kept for, as the TypeScript daemon kept it: `from` only for an
/// agent's own words.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct KeptSend<'a> {
    agent_id: &'a str,
    body: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    from: Option<&'a str>,
    /// The words a layer's send frames in `body`, which the message keeps as written.
    #[serde(skip_serializing_if = "Option::is_none")]
    words: Option<&'a str>,
}

/// The request an agent's send is kept for, as the TypeScript daemon kept it.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct KeptPeerSend<'a> {
    caller: &'a str,
    agent_id: &'a str,
    body: &'a str,
}

/// What an agent says to another: who says it, and its words.
#[derive(Clone, Copy)]
pub(crate) struct Said<'a> {
    pub(crate) caller: &'a AgentId,
    pub(crate) body: &'a str,
}

/// What an agent says is mail: it shows only how long it is.
impl std::fmt::Debug for Said<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Said")
            .field("caller", &self.caller)
            .field("body", &self.body.len())
            .finish()
    }
}

/// A message a write queued, and how it is to be delivered once the write commits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Queued {
    pub(crate) agent: AgentId,
    pub(crate) message: MessageId,
    pub(crate) delivery: Delivery,
}

/// Where a writer job hands what it queued, once it commits.
/// Unbounded, so a write at start, before anything drains it, neither waits nor loses mail.
pub(crate) type Handing = mpsc::UnboundedSender<Queued>;

/// Which page of an agent's messages is asked for.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct AskedPage {
    /// The page before's `next`; left out for the newest.
    before: Option<u64>,
}

/// `GET /v1/agents/:id/messages`: a page of the messages to and from the agent, newest first, with
/// who wrote each, and their words where it went through Bazhen. Only the human's: the caller guard
/// refuses an agent, as it does every route `AGENT_OPEN` doesn't name, since the words may hold what
/// someone typed.
pub(crate) async fn messages(
    State(shared): State<Shared>,
    PathId(reference): PathId,
    asked: Result<Query<AskedPage>, QueryRejection>,
) -> Response {
    let Ok(Query(AskedPage { before })) = asked else {
        return fail(
            StatusCode::BAD_REQUEST,
            ErrorCode::InvalidRequest,
            "the query takes before, the next of the page before, at most once",
        );
    };
    let store = shared.store.clone();
    let read = tokio::task::spawn_blocking(move || {
        let reader = store.reader()?;
        let reads = reader.reads();
        let Some(agent) = reads.resolve_agent(&reference)? else {
            return Ok(Err(reference));
        };
        let limit = u32::try_from(MESSAGES_PAGE).unwrap_or(u32::MAX);
        Ok::<_, ViewError>(Ok(reads.message_page(&agent, before, limit)?))
    })
    .await;
    match read {
        Ok(Ok(Ok(messages))) => axum::Json(messages).into_response(),
        Ok(Ok(Err(reference))) => fail(
            StatusCode::NOT_FOUND,
            ErrorCode::NotFound,
            &format!("no agent {reference}"),
        ),
        Ok(Err(err)) => internal(&err),
        Err(err) => internal(&crate::joined::said(&err)),
    }
}

/// `POST /v1/agents/:id/messages`: the human sends as Bazhen, an agent as itself. The
/// path names the agent by its id or its live name, resolved before the key is replayed.
pub(crate) async fn send(
    State(shared): State<Shared>,
    PathId(reference): PathId,
    caller: Option<axum::Extension<Caller>>,
    body: Bytes,
) -> Response {
    let sent = async {
        let req =
            edge::<SendMessageRequest>(&body).map_err(|refused| Sending::Invalid(refused.0))?;
        if let Some(on) = req.on.clone() {
            return crate::away::send(&shared, caller_of(caller), reference, on, req).await;
        }
        let agents = shared.agents.clone().ok_or(Sending::Unavailable)?;
        let from = worded(&shared.mail, caller_of(caller)).await?;
        let by_agent = from.is_some();
        let sent = shared
            .store
            .run(move |store| {
                let agent = store
                    .reads()
                    .resolve_agent(&reference)?
                    .and_then(|agent| AgentId::parse(&agent))
                    .ok_or_else(|| Sending::Unnamed(reference.clone()))?;
                sent(store, &agents, from.as_ref(), &agent, &req)
            })
            .await
            .map_err(|err| Sending::Internal(err.to_string()))?;
        match sent {
            // The human can't write to another computer, so isn't told of its agents.
            Err(Sending::Unnamed(reference)) if by_agent => {
                let found = crate::away::elsewhere(&shared, &reference).await;
                Err(found.map_or(Sending::Unnamed(reference), Sending::Elsewhere))
            }
            sent => sent,
        }
    };
    match sent.await {
        Ok(response) => axum::Json(response).into_response(),
        Err(err) => refusal(&err),
    }
}

/// Hands a message just queued over as `queued` says: pushed, with the agent's mail queued before
/// it, or offered to the agent's waiter.
pub(crate) async fn deliver(shared: &Shared, queued: Queued) {
    let Queued {
        agent, delivery, ..
    } = queued;
    match delivery {
        Delivery::Push => push_queued(shared, &agent),
        Delivery::Pull => {
            // Queued, the message waits for the next waiter or tool call when this fails.
            if let Err(err) = shared.hooks.mailbox.offer(shared, &agent).await {
                tracing::warn!("bazhen: couldn't offer mail to {agent}: {err}");
            }
        }
        Delivery::None => {}
    }
}

/// Delivers each message handed over on the channel, in the order handed, until the daemon stops
/// or nothing is left to hand any. A stop still delivers what was handed before it: each was
/// committed, and is owed its push or offer.
pub(crate) async fn hand_over(
    shared: Shared,
    mut handed: mpsc::UnboundedReceiver<Queued>,
    stop: CancellationToken,
) {
    loop {
        let queued = tokio::select! {
            biased;
            () = stop.cancelled() => break,
            queued = handed.recv() => queued,
        };
        let Some(queued) = queued else {
            return;
        };
        deliver(&shared, queued).await;
    }
    while let Ok(queued) = handed.try_recv() {
        deliver(&shared, queued).await;
    }
}

/// The agent `caller`, if one is, with the wording of its mail in force now, taken off the route's
/// thread, as it may read files, and before the store's write, so that write reads none.
///
/// # Errors
///
/// [`Sending::Internal`] when the wording couldn't be taken.
pub(crate) async fn worded(
    mail: &WordMail,
    caller: Option<AgentId>,
) -> Result<Option<Wording>, Sending> {
    let Some(caller) = caller else {
        return Ok(None);
    };
    let mail = mail.clone();
    let wording = tokio::task::spawn_blocking(move || mail.now())
        .await
        .map_err(|err| Sending::Internal(crate::joined::said(&err)))?;
    Ok(Some(Wording { caller, wording }))
}

/// An agent sending as itself, and the wording of its mail it was taken with.
#[derive(Debug)]
pub(crate) struct Wording {
    pub(crate) caller: AgentId,
    pub(crate) wording: MailWording,
}

/// The send, as the human's, or as the agent `from`'s.
fn sent(
    store: &mut Store,
    agents: &Agents,
    from: Option<&Wording>,
    agent: &AgentId,
    req: &SendMessageRequest,
) -> Result<SendMessageResponse, Sending> {
    let harnesses = agents.harnesses();
    let mut fresh = Vec::new();
    let response = match from {
        None => {
            let kept = kept(agent, &req.body, None, None)?;
            store.once(&req.idempotency_key, &kept, |w| {
                queue_written(w, harnesses, agent, NewMail::human(&req.body), &mut fresh)
            })?
        }
        Some(from) => store.write(|w| {
            send_in(
                w,
                harnesses,
                &from.wording,
                agent,
                &req.idempotency_key,
                Said {
                    caller: &from.caller,
                    body: &req.body,
                },
                &mut fresh,
            )
        })?,
    };
    // Committed: handed over here, so a caller gone before the answer leaves none of its mail
    // behind.
    agents.hand(fresh);
    Ok(response)
}

/// An agent's own message `said` to `agent`, in a write under `key`, as an agent's send is: worded
/// by `wording` from the sender and its words, or as a note where it sends to itself, and once per
/// key, the queued message under a key of its own derived from it (`tasks.send`).
///
/// It writes nothing before it can't fail for `agent`: each refusal, `queue`'s of mail too long
/// or of an agent that takes no mail now or is gone among them, comes before the message is
/// queued and before either key is answered.
pub(crate) fn send_in(
    w: &StoreWriter<'_>,
    harnesses: &Harnesses,
    wording: &MailWording,
    agent: &AgentId,
    key: &str,
    said: Said<'_>,
    fresh: &mut Vec<Queued>,
) -> Result<SendMessageResponse, Sending> {
    let caller = said.caller;
    let peer_kept = serde_json::to_string(&KeptPeerSend {
        caller: caller.as_str(),
        agent_id: agent.as_str(),
        body: said.body,
    })
    .map_err(OnceError::from)?;
    if let Some(prior) = w.replay(key, &peer_kept)? {
        return Ok(prior);
    }
    let reads = w.reads();
    let open = reads
        .agent_state(caller.as_str())?
        .is_some_and(|state| !CLOSED_CALLER.contains(&state.as_str()));
    if !open {
        return Err(Sending::NoAgent(format!("no agent {caller} that is open")));
    }
    let text = if caller == agent {
        format!("A note you left yourself:\n\n{}", quote_note(said.body))
    } else {
        let sender = reads
            .sender(caller.as_str())?
            .ok_or_else(|| Sending::NoAgent(format!("no agent {caller}")))?;
        wording.word(&PeerMail {
            from: caller,
            name: &sender.name,
            place: PeerPlace::Here {
                harness: &sender.harness,
                cwd: &sender.cwd,
            },
            body: said.body,
        })
    };
    let sent_key = format!("{key}:sent");
    let kept = kept(agent, &text, Some(caller), None)?;
    let response = if let Some(prior) = w.replay(&sent_key, &kept)? {
        prior
    } else {
        let mail = NewMail {
            body: &text,
            sender: MessageSender::Agent {
                agent_id: caller.clone(),
            },
            words: Some(said.body),
            answers: None,
        };
        let response = queue_written(w, harnesses, agent, mail, fresh)?;
        w.answered(&sent_key, &kept, &response)?;
        response
    };
    w.answered(key, &peer_kept, &response)?;
    Ok(response)
}

/// Bazhen's own mail to `agent`, sent in a verb's write under `key`, a key derived from the
/// verb's, as the TypeScript daemon sent it: a retry of the verb sends it no second time.
pub(crate) fn send_under(
    w: &StoreWriter<'_>,
    harnesses: &Harnesses,
    agent: &AgentId,
    key: &str,
    body: &str,
    fresh: &mut Vec<Queued>,
) -> Result<SendMessageResponse, Sending> {
    once_under(w, agent, key, body, || {
        queue(w, harnesses, agent, bazhen(body), fresh)
    })
}

/// Mail Bazhen composed: `body` is its own words.
pub(crate) fn bazhen(body: &str) -> NewMail<'_> {
    NewMail {
        body,
        sender: MessageSender::Bazhen,
        words: None,
        answers: None,
    }
}

/// A sender's own words as a layer sends them.
#[derive(Clone, Copy)]
pub(crate) struct Framed<'a> {
    /// What its agent reads: the layer's wording around `words`.
    pub text: &'a str,
    /// What the message keeps, as they were written.
    pub words: &'a str,
    /// The item for the human they answer.
    pub answers: Option<&'a AttentionId>,
}

/// The words of `from`, an agent, or of the human for `None`, to `agent`, once under `key`, as a
/// layer sends them. A repeat of the key answers the first before any check, as `send_in` does;
/// past that, a sender that isn't open, a send to itself, and words that aren't a message's body by
/// the edge's rule are refused before anything is written.
pub(crate) fn send_as(
    w: &StoreWriter<'_>,
    harnesses: &Harnesses,
    from: Option<&AgentId>,
    agent: &AgentId,
    key: &str,
    said: Framed<'_>,
    fresh: &mut Vec<Queued>,
) -> Result<SendMessageResponse, Sending> {
    let Framed {
        text,
        words,
        answers,
    } = said;
    let kept = kept(agent, text, from, Some(words))?;
    if let Some(prior) = w.replay(key, &kept)? {
        return Ok(prior);
    }
    let sender = match from {
        None => MessageSender::Human,
        Some(caller) => {
            let open = w
                .reads()
                .agent_state(caller.as_str())?
                .is_some_and(|state| !CLOSED_CALLER.contains(&state.as_str()));
            if !open {
                return Err(Sending::NoAgent(format!("no agent {caller} that is open")));
            }
            if caller == agent {
                return Err(Sending::ToSelf);
            }
            MessageSender::Agent {
                agent_id: caller.clone(),
            }
        }
    };
    bazhen_protocol::edge::message_body(words).map_err(|refused| Sending::Invalid(refused.0))?;
    let mail = NewMail {
        body: text,
        sender,
        words: Some(words),
        answers: answers.cloned(),
    };
    let response = queue_written(w, harnesses, agent, mail, fresh)?;
    w.answered(key, &kept, &response)?;
    Ok(response)
}

/// What `queued` queues `body` as, once under `key`.
fn once_under(
    w: &StoreWriter<'_>,
    agent: &AgentId,
    key: &str,
    body: &str,
    queued: impl FnOnce() -> Result<SendMessageResponse, Sending>,
) -> Result<SendMessageResponse, Sending> {
    let kept = kept(agent, body, None, None)?;
    if let Some(prior) = w.replay(key, &kept)? {
        return Ok(prior);
    }
    let response = queued()?;
    w.answered(key, &kept, &response)?;
    Ok(response)
}

fn kept(
    agent: &AgentId,
    body: &str,
    from: Option<&AgentId>,
    words: Option<&str>,
) -> Result<String, OnceError> {
    Ok(serde_json::to_string(&KeptSend {
        agent_id: agent.as_str(),
        body,
        from: from.map(AgentId::as_str),
        words,
    })?)
}

/// Refuses mail longer than a mailbox takes (`MAIL_LIMIT`).
pub(crate) fn within_limit(body: &str) -> Result<(), Sending> {
    let long = length(body);
    if long > MAIL_LIMIT {
        return Err(Sending::TooLong(long));
    }
    Ok(())
}

/// Queues `body` for `agent`, if it is within the limit and its harness takes mail for it now,
/// adding to `fresh` how it is to be delivered once the write commits. The limit is checked first,
/// so mail too long is refused even to an agent that takes none, which `tell` would leave untold.
pub(crate) fn queue(
    w: &StoreWriter<'_>,
    harnesses: &Harnesses,
    agent: &AgentId,
    mail: NewMail<'_>,
    fresh: &mut Vec<Queued>,
) -> Result<SendMessageResponse, Sending> {
    within_limit(mail.body)?;
    queue_written(w, harnesses, agent, mail, fresh)
}

/// Queues mail carrying what a sender wrote, the human or an agent, for `agent`, as `queue` does
/// but past the limit too. The edge bounds a sender's words, in code points, and nothing Bazhen
/// adds to them, a header naming the sender or quoting, may refuse words it took. Mail a verb
/// composes goes through `queue`.
pub(crate) fn queue_written(
    w: &StoreWriter<'_>,
    harnesses: &Harnesses,
    agent: &AgentId,
    mail: NewMail<'_>,
    fresh: &mut Vec<Queued>,
) -> Result<SendMessageResponse, Sending> {
    let takes_none = || Sending::NoAgent(format!("no agent {agent} that takes mail"));
    let binding = w
        .reads()
        .agent_binding(agent.as_str())?
        .ok_or_else(takes_none)?;
    let harness = harness_of(harnesses, &binding).ok_or_else(takes_none)?;
    let delivery = harness.capabilities().delivery;
    if delivery == Delivery::None {
        return Err(takes_none());
    }
    if binding.elsewhere {
        return Err(Sending::Remote(agent.clone()));
    }
    if GONE.contains(&binding.state.as_str()) {
        return Err(Sending::Gone {
            agent: agent.as_str().to_owned(),
            state: binding.state,
        });
    }
    let session = binding.session.as_ref().map(SessionRef::from);
    // An agent whose launch is on its way has no session until it runs, and its mail is held till
    // then, so what its launch queues for it isn't refused for the want of one.
    if !w.reads().agent_launching(agent.as_str())? {
        harness
            .accepts_mail(&AgentRef {
                session: session.as_ref(),
            })
            .map_err(|refusal| Sending::NoAgent(format!("no agent {agent} {}", refusal.reason)))?;
    }
    let (message_id, event) = w.queue_mail(agent, mail)?;
    fresh.push(Queued {
        agent: agent.clone(),
        message: message_id.clone(),
        delivery,
    });
    Ok(SendMessageResponse {
        message_id,
        event_ids: vec![event],
    })
}

/// The harness that talks to the server the agent of `binding` is on.
pub(crate) fn harness_of<'a>(
    harnesses: &'a Harnesses,
    binding: &AgentBinding,
) -> Option<&'a dyn Harness> {
    harnesses.at(&binding.server()?)
}

/// The wording of a daemon no layer gives one: the sender's words alone, each line quoted, so none
/// passes for Bazhen's own.
pub(crate) fn unworded() -> WordMail {
    WordMail::new(|| MailWording::new(|mail| quote_note(mail.body)))
}

/// The agents whose queued mail a pusher pushes, each marked once its queue is to be read again.
/// One pusher at a time pushes an agent's mail, oldest first, so none is pushed twice, nor ahead
/// of mail queued before it.
#[derive(Debug, Default)]
pub(crate) struct Pushers {
    running: StdMutex<HashMap<AgentId, bool>>,
    /// What each agent's harness is yet to be asked of the mail it took.
    asks: StdMutex<HashMap<AgentId, Ask>>,
    /// The agents asked to start, whose harness is to say what it dropped before it is handed more.
    starting: StdMutex<HashSet<AgentId>>,
}

/// What an agent's harness is asked of the mail it took, the more of the two last.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Ask {
    /// Which of it a turn took, as the daemon is told of the agent's session again.
    Taken,
    /// That, and then to go on with the rest, as the agent has started.
    GoOn,
}

impl Pushers {
    fn pushing(&self) -> MutexGuard<'_, HashMap<AgentId, bool>> {
        self.running.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn asks(&self) -> MutexGuard<'_, HashMap<AgentId, Ask>> {
        self.asks.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The harness of `agent` is to be asked `ask`, or more where it was to be already.
    fn ask(&self, agent: &AgentId, ask: Ask) {
        let mut asks = self.asks();
        let asked = asks.entry(agent.clone()).or_insert(ask);
        *asked = ask.max(*asked);
    }

    /// `agent` is closed, and starts no more.
    pub(crate) fn forget(&self, agent: &AgentId) {
        self.asks().remove(agent);
        self.starting().remove(agent);
    }

    fn starting(&self) -> MutexGuard<'_, HashSet<AgentId>> {
        self.starting.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `agent` was asked to start: once it is up, its harness is asked what it dropped.
    pub(crate) fn starts(&self, agent: &AgentId) {
        self.starting().insert(agent.clone());
    }

    /// The start `agent` was asked for came to nothing.
    pub(crate) fn starts_no_more(&self, agent: &AgentId) {
        self.starting().remove(agent);
    }

    /// Whether a pusher is to start for `agent`, as none runs; one that runs is marked to read
    /// its queue again.
    fn wake(&self, agent: &AgentId) -> bool {
        match self.pushing().entry(agent.clone()) {
            Entry::Occupied(mut running) => {
                *running.get_mut() = true;
                false
            }
            Entry::Vacant(none) => {
                none.insert(false);
                true
            }
        }
    }

    /// Whether no pusher runs, so no push is on its way.
    #[cfg(test)]
    pub(crate) fn idle(&self) -> bool {
        self.pushing().is_empty()
    }

    /// The pusher reads `agent`'s queue: a wake from here on reads it again.
    fn reading(&self, agent: &AgentId) {
        if let Some(marked) = self.pushing().get_mut(agent) {
            *marked = false;
        }
    }

    /// Whether `agent`'s pusher ends, as no wake came since it read the queue; under the lock a
    /// wake takes, so a wake after this starts a pusher of its own.
    fn done(&self, agent: &AgentId) -> bool {
        let mut pushing = self.pushing();
        if pushing.get(agent).copied() == Some(true) {
            return false;
        }
        pushing.remove(agent);
        true
    }
}

/// An agent's pusher, which ends its run however its task ends: one cut short by a failed read,
/// or a panic, leaves none marked running with nothing running.
struct Pusher {
    pushers: Arc<Pushers>,
    agent: AgentId,
    done: bool,
}

impl Drop for Pusher {
    fn drop(&mut self) {
        if !self.done {
            self.pushers.pushing().remove(&self.agent);
        }
    }
}

impl Pusher {
    /// Pushes the agent's queued mail, oldest first, until none is left that a wake since the
    /// last read asks for. A harness that can't take it now holds what is left for the next wake.
    async fn run(
        &mut self,
        store: &crate::writer::Writer,
        agents: &Agents,
        run: &dyn RunPort,
        follows: &Arc<Follows>,
    ) -> Result<(), String> {
        loop {
            self.pushers.reading(&self.agent);
            hand_again(store, agents, follows, &self.pushers, &self.agent).await?;
            let mut handed_over = true;
            for message in queued(store, agents, &self.agent).await? {
                let pushed = push(store, agents, run, follows, &message, &self.agent).await?;
                if pushed == Push::NotNow {
                    handed_over = false;
                    break;
                }
            }
            if handed_over {
                ask_harness(store, agents, follows, &self.pushers, &self.agent).await?;
            }
            if self.pushers.done(&self.agent) {
                self.done = true;
                return Ok(());
            }
        }
    }
}

/// Resumes pushing the queued mail the last daemon left behind, to each agent whose harness takes
/// mail by push; other mail stays queued for its harness to pull.
pub(crate) async fn resume_queued(shared: &Shared) {
    if shared.push.is_none() {
        return;
    }
    let store = shared.store.clone();
    let agents =
        tokio::task::spawn_blocking(move || store.reader()?.reads().agents_with_queued_mail())
            .await;
    match agents {
        Ok(Ok(agents)) => {
            for agent in agents {
                push_queued(shared, &agent);
            }
        }
        Ok(Err(err)) => tracing::warn!("bazhen: couldn't read queued mail at start: {err}"),
        Err(err) => tracing::warn!(
            "bazhen: couldn't read queued mail at start: {}",
            crate::joined::said(&err)
        ),
    }
}

/// Pushes `agent`'s queued mail, on the agents' tracker, over the daemon's commands, where its
/// harness takes mail by push; with none, it stays queued. A pusher already running for
/// the agent reads its queue again instead.
pub(crate) fn push_queued(shared: &Shared, agent: &AgentId) {
    let (Some(PushTo(run)), Some(agents)) = (shared.push.clone(), shared.agents.clone()) else {
        return;
    };
    let pushers = Arc::clone(&shared.hooks.pushers);
    if !pushers.wake(agent) {
        return;
    }
    let store = shared.store.clone();
    let mut pusher = Pusher {
        pushers,
        agent: agent.clone(),
        done: false,
    };
    let agents_run = Arc::clone(&agents);
    let follows = Arc::clone(&shared.hooks.follows);
    agents.spawn(async move {
        if let Err(err) = pusher
            .run(&store, &agents_run, run.as_ref(), &follows)
            .await
        {
            tracing::warn!("bazhen: couldn't push mail to {}: {err}", pusher.agent);
        }
    });
}

/// `agent` has started: its queued mail is pushed, and its harness then asked, once, which of the
/// mail it took a turn has, and to go on with the rest.
pub(crate) fn started(shared: &Shared, agent: &AgentId) {
    shared.hooks.pushers.ask(agent, Ask::GoOn);
    push_queued(shared, agent);
}

/// The daemon is told of `agent`'s session again: its queued mail is pushed, and its harness then
/// asked, once, which of the mail it took a turn has.
pub(crate) fn told_again(shared: &Shared, agent: &AgentId) {
    shared.hooks.pushers.ask(agent, Ask::Taken);
    push_queued(shared, agent);
}

/// Queues again what the harness of `agent`, which has just started, dropped of the mail it took:
/// ahead of all that was sent later. It is asked once a start, before it is handed more or goes on
/// with what it holds, as a message whose turn is only beginning looks much like a dropped one. One
/// that gives no answer, or whose server has no connection up, holds up nothing: what it dropped
/// waits for the agent's next start. An agent whose mail is held is asked once it is let go.
async fn hand_again(
    store: &crate::writer::Writer,
    agents: &Agents,
    follows: &Arc<Follows>,
    pushers: &Pushers,
    agent: &AgentId,
) -> Result<(), String> {
    if !pushers.starting().contains(agent) {
        return Ok(());
    }
    let id = agent.clone();
    let read = store.run(move |store| {
        let reads = store.reads();
        Ok::<_, rusqlite::Error>((
            reads.agent_binding(id.as_str())?,
            reads.mail_since(id.as_str(), MailboxState::QueuedInCodex)?,
        ))
    });
    let (binding, handed) = read
        .await
        .map_err(|err| err.to_string())?
        .map_err(|err| err.to_string())?;
    let held = |binding: &AgentBinding| HELD.contains(&binding.state.as_str());
    if binding.as_ref().is_some_and(held) || follows.held(agent) {
        return Ok(());
    }
    pushers.starting().remove(agent);
    let server = binding.as_ref().and_then(AgentBinding::server);
    let harness = server
        .as_ref()
        .and_then(|server| agents.harnesses().at(server));
    let connection = server
        .as_ref()
        .and_then(|server| agents.channel(server).ok().flatten())
        .and_then(Channel::connection);
    let session = binding.and_then(|binding| binding.session);
    let (Some(harness), Some(connection), Some(session), false) =
        (harness, connection, session, handed.is_empty())
    else {
        return Ok(());
    };
    let handed = handed.into_iter().map(|(id, since)| {
        let since: jiff::Timestamp = since.parse().map_err(|err| format!("{since}: {err}"))?;
        let since = u64::try_from(since.as_second()).unwrap_or_default();
        Ok(Handed { id, since })
    });
    let handed = handed.collect::<Result<Vec<_>, String>>()?;
    let session = SessionRef::from(&session);
    let lost = match harness.lost(&session, &handed, &connection).await {
        Ok(lost) => lost,
        Err(waits) => {
            let why = waits.why;
            tracing::warn!("bazhen: mail {agent} never got may show as queued: {why}");
            return Ok(());
        }
    };
    for message in lost.iter().filter_map(|id| MessageId::parse(id)) {
        let step = message.clone();
        let queued = store.run(move |store| {
            store.write(|w| {
                let now = w.reads().message(step.as_str())?;
                if now.is_none_or(|now| now.state != MailboxState::QueuedInCodex) {
                    return Ok(());
                }
                let reason = RequeueReason::Interrupted;
                w.mail_step(&step, MailChange::Requeued(MailRequeued { reason }))?;
                Ok::<_, AppendError>(())
            })
        });
        queued
            .await
            .map_err(|err| err.to_string())?
            .map_err(|err| err.to_string())?;
        tracing::info!(
            "bazhen: message {message} to {agent} was lost with the turn that took it, and is \
             handed over again"
        );
    }
    Ok(())
}

/// Asks the harness of `agent` what it is yet to be asked of the mail it took for the agent. An
/// agent whose mail is held, or whose server has no connection up, is left for the next wake.
async fn ask_harness(
    store: &crate::writer::Writer,
    agents: &Agents,
    follows: &Arc<Follows>,
    pushers: &Pushers,
    agent: &AgentId,
) -> Result<(), String> {
    if !pushers.asks().contains_key(agent) {
        return Ok(());
    }
    let (binding, handed) = with_handed(store, agent).await?;
    let Some(binding) = binding else {
        pushers.asks().remove(agent);
        return Ok(());
    };
    if HELD.contains(&binding.state.as_str()) || follows.held(agent) {
        return Ok(());
    }
    let (Some(server), Some(session), false) =
        (binding.server(), binding.session, handed.is_empty())
    else {
        pushers.asks().remove(agent);
        return Ok(());
    };
    let Some(harness) = agents.harnesses().at(&server) else {
        pushers.asks().remove(agent);
        return Ok(());
    };
    let connection = agents
        .channel(&server)
        .ok()
        .flatten()
        .and_then(Channel::connection);
    let Some(connection) = connection else {
        return Ok(());
    };
    // Taken before it is asked, so a start meanwhile asks again and none asks twice.
    let Some(ask) = pushers.asks().remove(agent) else {
        return Ok(());
    };
    let session = SessionRef {
        kind: session.kind,
        id: session.id,
    };
    // A connection that ended meanwhile wakes the pusher as it is up again.
    let again = |waits: StillWaits, ask| {
        if waits.again {
            pushers.ask(agent, ask);
        }
        waits.why
    };
    let taken = harness.taken(&session, &handed, &connection).await;
    let taken = taken.unwrap_or_else(|waits| {
        let why = again(waits, Ask::Taken);
        tracing::warn!("bazhen: mail {agent} has may still show as queued: {why}");
        Vec::new()
    });
    let on = SessionKey(session.id.clone());
    for message in &taken {
        if let Err(why) = hooks::channel::taken(store, server.harness, &on, message).await {
            pushers.ask(agent, Ask::Taken);
            tracing::warn!("bazhen: message {message} was taken, which wasn't recorded: {why}");
        }
    }
    if ask == Ask::Taken {
        return Ok(());
    }
    // It may have ended or moved while its harness answered, and is then asked for at a later wake.
    let now = with_handed(store, agent).await;
    let mut waiting = match now {
        Ok((Some(binding), handed))
            if !HELD.contains(&binding.state.as_str())
                && !follows.held(agent)
                && binding
                    .session
                    .as_ref()
                    .is_some_and(|now| now.id == session.id) =>
        {
            handed
        }
        left => {
            pushers.ask(agent, Ask::GoOn);
            return left.map(drop);
        }
    };
    waiting.retain(|message| !taken.contains(message));
    if waiting.is_empty() {
        return Ok(());
    }
    if let Err(waits) = harness.go_on(&session, &waiting, &connection).await {
        let why = again(waits, Ask::GoOn);
        tracing::warn!("bazhen: mail {agent}'s harness holds may wait for its next turn: {why}");
    }
    Ok(())
}

/// What `agent` is bound to, and the ids of its messages its harness took and no turn is known to
/// have.
async fn with_handed(
    store: &crate::writer::Writer,
    agent: &AgentId,
) -> Result<(Option<AgentBinding>, Vec<String>), String> {
    let id = agent.clone();
    let (binding, handed) = store
        .run(move |store| {
            let reads = store.reads();
            Ok::<_, rusqlite::Error>((
                reads.agent_binding(id.as_str())?,
                reads.mail(id.as_str(), &[MailboxState::QueuedInCodex])?,
            ))
        })
        .await
        .map_err(|err| err.to_string())?
        .map_err(|err| err.to_string())?;
    let handed = handed.into_iter().map(|message| message.id).collect();
    Ok((binding, handed))
}

/// `agent`'s queued messages, oldest first, where its harness takes mail by push.
async fn queued(
    store: &crate::writer::Writer,
    agents: &Agents,
    agent: &AgentId,
) -> Result<Vec<MessageId>, String> {
    let id = agent.clone();
    let (binding, mail) = store
        .run(move |store| {
            let reads = store.reads();
            Ok::<_, rusqlite::Error>((
                reads.agent_binding(id.as_str())?,
                reads.mail(id.as_str(), &[MailboxState::Queued])?,
            ))
        })
        .await
        .map_err(|err| err.to_string())?
        .map_err(|err| err.to_string())?;
    let pushes = binding
        .and_then(|b| harness_of(agents.harnesses(), &b))
        .is_some_and(|h| h.capabilities().delivery == Delivery::Push);
    if !pushes {
        return Ok(Vec::new());
    }
    Ok(mail
        .into_iter()
        .filter_map(|m| MessageId::parse(&m.id))
        .collect())
}

/// What came of a push.
#[derive(Debug, PartialEq, Eq)]
enum Push {
    /// It was handed over, given up, or isn't the agent's to push any more.
    Went,
    /// The harness can't take mail for the agent now.
    NotNow,
}

/// What a push reads before each attempt: the message's body while it is still queued for
/// `agent`, and the agent's server and session, unless its mail is held: it is in a state of
/// [`HELD`], or its TUI is moving between sessions.
struct Pushable {
    body: String,
    /// None for a harness this build doesn't know.
    server: Option<ServerId>,
    session: Option<SessionRef>,
}

/// Where a queued message stands now.
enum Standing {
    /// It is no longer queued for its agent: taken, or settled.
    Gone,
    /// Its agent's mail is held, as its state is one of [`HELD`] or its TUI moves.
    Held,
    Pushable(Pushable),
}

/// Hands a queued message to its agent's harness, trying again with backoff, and gives it up as
/// undeliverable after the last attempt. One no longer queued is left alone, as is one whose
/// agent's mail is held, which the harness can't take now.
async fn push(
    store: &crate::writer::Writer,
    agents: &Agents,
    run: &dyn RunPort,
    follows: &Arc<Follows>,
    message: &MessageId,
    agent: &AgentId,
) -> Result<Push, String> {
    let mut wait = PUSH_RETRY;
    for attempt in 1..=PUSH_ATTEMPTS {
        let now = match pushable(store, follows, message, agent).await? {
            Standing::Gone => return Ok(Push::Went),
            Standing::Held => return Ok(Push::NotNow),
            Standing::Pushable(now) => now,
        };
        let Some((server, harness)) = now
            .server
            .as_ref()
            .and_then(|server| Some((server, agents.harnesses().at(server)?)))
        else {
            return Ok(Push::Went);
        };
        // A harness that serves none, or whose channels aren't served yet, or with no connection
        // up, is handed no channel.
        let connection = agents
            .channel(server)
            .ok()
            .flatten()
            .and_then(Channel::connection);
        let port = Port { run, connection };
        let pushed = harness
            .push(
                &Outgoing {
                    message_id: message.as_str(),
                    body: &now.body,
                    session: now.session.as_ref(),
                },
                &port,
            )
            .await;
        let change = match pushed {
            Pushed::Accepted { offline } => MailChange::Accepted(MailAccepted { offline }),
            Pushed::NotNow => return Ok(Push::NotNow),
            Pushed::Failed { detail } if attempt < PUSH_ATTEMPTS => {
                tracing::warn!("bazhen: pushing {message} to {agent} failed: {detail}");
                tokio::time::sleep(wait).await;
                wait *= 2;
                continue;
            }
            Pushed::Failed { detail } => {
                tracing::warn!("bazhen: pushing {message} to {agent} failed: {detail}");
                MailChange::Undeliverable(MailUndeliverable {
                    reason: UndeliverableReason::GaveUp,
                })
            }
        };
        let (message, agent, follows) = (message.clone(), agent.clone(), Arc::clone(follows));
        // Taken by the harness, it is recorded so even for an agent started again since: pushed
        // again once that agent is up, its session would be handed it twice.
        let taken = matches!(change, MailChange::Accepted(_));
        return store
            .run(move |store| {
                store.write(|w| {
                    // A turn carrying it may have taken it before the push returned, or the agent
                    // started again, its TUI maybe held at a dialog, or began to move: read in the
                    // transaction that records it, none can come between the reading and the
                    // record. One given up as its mail was held is tried again once it is let go.
                    match pushable_in(w.reads(), &follows, &message, &agent)? {
                        Standing::Gone => Ok(Push::Went),
                        Standing::Held if !taken => Ok(Push::NotNow),
                        Standing::Held | Standing::Pushable(_) => {
                            w.mail_step(&message, change)?;
                            Ok::<_, AppendError>(Push::Went)
                        }
                    }
                })
            })
            .await
            .map_err(|err| err.to_string())?
            .map_err(|err| err.to_string());
    }
    Ok(Push::Went)
}

/// Where the message stands for `agent`: what it is pushed as while it is still queued for an
/// agent whose mail isn't held.
async fn pushable(
    store: &crate::writer::Writer,
    follows: &Arc<Follows>,
    message: &MessageId,
    agent: &AgentId,
) -> Result<Standing, String> {
    let (message, agent, follows) = (message.clone(), agent.clone(), Arc::clone(follows));
    store
        .run(move |store| pushable_in(store.reads(), &follows, &message, &agent))
        .await
        .map_err(|err| err.to_string())?
        .map_err(|err: rusqlite::Error| err.to_string())
}

/// The same, as `reads` sees it.
fn pushable_in(
    reads: bazhen_store::Reads<'_>,
    follows: &Follows,
    message: &MessageId,
    agent: &AgentId,
) -> rusqlite::Result<Standing> {
    let queued = reads
        .message(message.as_str())?
        .filter(|m| m.agent == agent.as_str() && m.state == MailboxState::Queued);
    let Some(queued) = queued else {
        return Ok(Standing::Gone);
    };
    let Some(binding) = reads.agent_binding(agent.as_str())? else {
        return Ok(Standing::Gone);
    };
    if HELD.contains(&binding.state.as_str()) || follows.held(agent) {
        return Ok(Standing::Held);
    }
    Ok(Standing::Pushable(Pushable {
        body: queued.body,
        server: binding.server(),
        session: binding.session.map(|s| SessionRef {
            kind: s.kind,
            id: s.id,
        }),
    }))
}

/// The protocol's error for a send that queued nothing, in the TypeScript daemon's words.
pub(crate) fn refusal(err: &Sending) -> Response {
    let (status, code) = match err {
        Sending::Invalid(_) | Sending::TooLong(_) => {
            (StatusCode::BAD_REQUEST, ErrorCode::InvalidRequest)
        }
        Sending::Unnamed(_) | Sending::Elsewhere(_) | Sending::NoAgent(_) | Sending::NotAway(_) => {
            (StatusCode::NOT_FOUND, ErrorCode::NotFound)
        }
        Sending::Gone { .. } | Sending::Remote(_) | Sending::Once(OnceError::Conflict(_)) => {
            (StatusCode::CONFLICT, ErrorCode::Conflict)
        }
        Sending::ToSelf | Sending::HumanAway => (StatusCode::FORBIDDEN, ErrorCode::Forbidden),
        Sending::Unavailable => (StatusCode::SERVICE_UNAVAILABLE, ErrorCode::Unavailable),
        Sending::Once(_) | Sending::Internal(_) => return internal(err),
    };
    fail(status, code, &err.to_string())
}

#[cfg(test)]
pub(crate) mod tests;
