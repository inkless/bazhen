//! Each served harness's own server, for a harness that runs one: a channel to it, connected
//! while the daemon serves an agent on one of its sessions, and one task that hands each event the
//! channel tells to the hooks before it reads the next, so a request the server asks again on a
//! new connection lands ahead of what the connection says of its sessions.

use std::sync::Arc;
use std::time::Duration;

use bazhen_harness::{
    Bound, Held, IngestContext, Key, LaunchRequest, Observed, Reply, Report, RunPort, SessionKey,
    SessionRef,
};
use bazhen_protocol::agents::HarnessId;
use bazhen_protocol::ids::{AgentId, AttentionId};
use bazhen_store::Reads;
use serde_json::Value;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;

use crate::channel::reconnect::{Channel, Event, FIRST_RETRY, Options};
use crate::channel::rpc::{Inbound, Rpc};
use crate::commands::Commands;
use crate::hooks::approvals::{Responder, ServerHold};
use crate::hooks::channel::served_on;
use crate::routes::Shared;
use crate::writer::Writer;
use reload::Clocks;

/// How many events a channel tells ahead of the task that reads them before it waits for it.
const QUEUE: usize = 256;

/// The most of a version a server names that is recorded, in bytes.
const VERSION_CAP: usize = 128;

/// The channel to each served harness's server, for the harnesses that run one.
#[derive(Debug, Default)]
pub(crate) struct Channels(Vec<(HarnessId, Channel)>);

impl Channels {
    pub(crate) fn get(&self, harness: HarnessId) -> Option<&Channel> {
        self.0
            .iter()
            .find_map(|(id, channel)| (*id == harness).then_some(channel))
    }
}

/// Starts a channel to the server of each harness `shared`'s agents run that has one, and its
/// task, both on `tracker` until `stop`, and hands the agents the channels to start theirs over:
/// once the agents are reconciled, so a channel picks up only the sessions still served. It
/// connects at once if the daemon serves an agent on one of its sessions; `run` runs the
/// harness's command that starts its server where none listens.
pub(crate) fn start(
    shared: &Shared,
    run: &Arc<Commands>,
    tracker: &TaskTracker,
    stop: &CancellationToken,
) {
    start_retrying(shared, run, tracker, stop, FIRST_RETRY);
}

/// [`start`], each channel first waiting `first_retry` to connect again once a connection ends.
fn start_retrying(
    shared: &Shared,
    run: &Arc<Commands>,
    tracker: &TaskTracker,
    stop: &CancellationToken,
    first_retry: Duration,
) {
    let Some(agents) = shared.agents.as_ref() else {
        return;
    };
    let mut channels = Vec::new();
    for harness in HarnessId::ALL {
        let Some(session) = agents
            .harnesses()
            .get(harness)
            .and_then(bazhen_harness::Harness::session)
        else {
            continue;
        };
        let (events, told) = mpsc::channel(QUEUE);
        let store = shared.store.clone();
        let options = Options {
            session,
            bound: Box::new(move || bound(&store, harness)),
            run: Arc::clone(run) as Arc<dyn RunPort>,
            events,
            first_retry,
        };
        channels.push((harness, Channel::start(options, tracker, stop.clone())));
        let clocks = Arc::new(Clocks::new(harness, tracker.clone(), stop.clone()));
        tracker.spawn(hear(shared.clone(), clocks, told));
        tracker.spawn(follow::drive(shared.clone(), harness, stop.clone()));
    }
    agents.serve(Channels(channels));
}

/// The agents the daemon serves on `harness`'s sessions, as its server picks each up again: on
/// the session it is bound to, with what its launch set that a pickup gives again. None while the
/// store can't be read, which the next connection reads again.
fn bound(store: &Writer, harness: HarnessId) -> Vec<Bound> {
    read_bound(store, harness).unwrap_or_else(|err| {
        tracing::warn!(
            "bazhen: the agents on {}'s sessions can't be read: {err}",
            harness.as_str()
        );
        Vec::new()
    })
}

fn read_bound(store: &Writer, harness: HarnessId) -> rusqlite::Result<Vec<Bound>> {
    let reader = store.reader()?;
    let reads = reader.reads();
    let mut bound = Vec::new();
    for id in reads.served_agents(harness)? {
        bound.extend(bound_of(reads, &id)?);
    }
    Ok(bound)
}

/// The agent `id` as its server picks it up: on the session it is bound to, with what its
/// launch set. None for an agent bound to no session.
fn bound_of(reads: Reads<'_>, id: &str) -> rusqlite::Result<Option<Bound>> {
    let (Some(agent), Some(launch)) = (AgentId::parse(id), reads.agent_launch(id)?) else {
        return Ok(None);
    };
    let Some(session) = launch.external_ref else {
        return Ok(None);
    };
    Ok(Some(Bound {
        agent,
        session,
        launch: LaunchRequest {
            cwd: launch.cwd,
            theme: launch.theme,
            instructions: None,
            instructions_file: None,
            instructions_changed: false,
            name: launch.name.filter(|name| !name.is_empty()),
            compact_window_tokens: launch.compact_window_tokens.map(u64::from),
        },
    }))
}

/// The same for one agent, read on the store's own thread.
async fn read_bound_of(store: &Writer, agent: &AgentId) -> Result<Option<Bound>, String> {
    let id = agent.as_str().to_owned();
    store
        .run(move |store| bound_of(store.reads(), &id))
        .await
        .map_err(|err| err.to_string())?
        .map_err(|err| err.to_string())
}

/// Hands each event a harness's channel tells to the hooks, one at a time, until the channel
/// ends, and picks up each session its server unloads on `clocks`.
async fn hear(shared: Shared, clocks: Arc<Clocks>, mut told: mpsc::Receiver<Event>) {
    let harness = clocks.harness();
    while let Some(event) = told.recv().await {
        if let Err(why) = heard(&shared, &clocks, event).await {
            tracing::warn!(
                "bazhen: what {}'s server said wasn't all applied: {why}",
                harness.as_str()
            );
        }
    }
}

async fn heard(shared: &Shared, clocks: &Arc<Clocks>, event: Event) -> Result<(), String> {
    let harness = clocks.harness();
    match event {
        Event::Inbound { message, on } => inbound(shared, clocks, message, on).await,
        Event::Version(Some(version)) => recorded(shared, harness, version).await,
        // A server that names none leaves the last one recorded.
        Event::Version(None) => Ok(()),
        // The server asked again each request it still holds before this is told, so what it
        // hasn't is stale. Only a new connection does: a session picked up again on the same one
        // asks again only its own, and stales nothing.
        Event::Connected(observed) => {
            let resumed: Vec<SessionKey> = observed
                .iter()
                .filter_map(|keyed| match (&keyed.key, &keyed.fact) {
                    (Key::Session(session), Observed::Resumed) => Some(session.clone()),
                    _ => None,
                })
                .collect();
            let swept = shared.hooks.connected(shared, harness).await;
            let applied = shared.hooks.channel(shared, harness, observed, None).await;
            // A follow that waited for a connection tries again on this one.
            shared.hooks.follows.connected(harness);
            // The turns that take a resumed session's mail will be seen now: what is still queued
            // for its agent is handed over again, as after a daemon that stopped mid hand-over.
            for session in resumed {
                match served_on(shared, harness, &session).await {
                    Ok(Some(agent)) => crate::mail::push_queued(shared, &agent),
                    Ok(None) => {}
                    // The other resumed sessions' mail still goes.
                    Err(why) => tracing::warn!(
                        "bazhen: whose mail a resumed session holds wasn't read: {why}"
                    ),
                }
            }
            swept.and(applied.map(drop))
        }
        Event::Reloaded(observed) => {
            let applied = shared.hooks.channel(shared, harness, observed, None).await;
            applied.map(drop)
        }
        Event::Disconnected(observed) => {
            shared.hooks.approvals.disconnected(harness);
            let applied = shared.hooks.channel(shared, harness, observed, None).await;
            applied.map(drop)
        }
    }
}

/// Records the version `harness`'s server answered a handshake on, when it isn't the last one
/// recorded: no more than its first [`VERSION_CAP`] bytes, as the server names what it likes.
async fn recorded(shared: &Shared, harness: HarnessId, mut version: String) -> Result<(), String> {
    let mut cap = VERSION_CAP.min(version.len());
    while !version.is_char_boundary(cap) {
        cap -= 1;
    }
    version.truncate(cap);
    shared
        .store
        .run(move |store| store.write(|w| w.record_harness_version(harness, &version)))
        .await
        .map_err(|err| err.to_string())?
        .map(|_| ())
        .map_err(|err| err.to_string())
}

/// Reads what the server sent on `on` through its harness, for the agent served on the session
/// the harness routes it to, and applies what it says; a session it unloaded is picked up again
/// on `clocks`. A request the inbox can answer is held, to be answered on the connection `on` it
/// came on; the harness's own TUI, which the server asks it of too, may answer it first.
async fn inbound(
    shared: &Shared,
    clocks: &Arc<Clocks>,
    message: Inbound,
    on: Rpc,
) -> Result<(), String> {
    if let Some((opened, hold)) = asked(shared, clocks, message, on).await? {
        // A request asked again replaces the one held, which came on a connection gone, or which
        // the server no longer waits on.
        shared
            .hooks
            .approvals
            .hold(&opened, Responder::Server(hold));
    }
    Ok(())
}

/// The same, but for the hold: the item a request the inbox can answer opened or was asked
/// again of, and the request to hold for it.
async fn asked(
    shared: &Shared,
    clocks: &Arc<Clocks>,
    message: Inbound,
    on: Rpc,
) -> Result<Option<(AttentionId, ServerHold)>, String> {
    let id = clocks.harness();
    let Some(harness) = shared.agents.as_ref().and_then(|a| a.harnesses().get(id)) else {
        return Ok(None);
    };
    let (method, params, request) = match message {
        Inbound::Notification { method, params } => (method, params, None),
        Inbound::Request { id, method, params } => (method, params, Some(id)),
    };
    let asked = request.clone().map(|id| Value::from(id).to_string());
    let params = params.unwrap_or(Value::Null).to_string();
    let report = match &asked {
        None => Report::Notification {
            method: &method,
            params: params.as_bytes(),
        },
        Some(asked) => Report::ServerRequest {
            method: &method,
            params: params.as_bytes(),
            id: asked,
        },
    };
    let session = harness.route(&report);
    let agent = match &session {
        Some(session) => served_on(shared, id, session).await?,
        None => None,
    };
    let bound_to = match &agent {
        Some(agent) => session_of(shared, agent).await?,
        None => None,
    };
    let context = IngestContext {
        agent: agent.as_ref(),
        offered: &[],
        session: bound_to.as_ref(),
    };
    let ingested = harness.ingest(report, &context);
    let unloaded: Vec<SessionKey> = ingested
        .observed
        .iter()
        .filter_map(|keyed| match (&keyed.key, &keyed.fact) {
            (Key::Session(session), Observed::Unloaded) => Some(session.clone()),
            _ => None,
        })
        .collect();
    // Followed to on the harness's clock, which asks the harness under the lock: never here.
    for keyed in &ingested.observed {
        if let (Key::Account, Observed::SessionAnnounced { session }) = (&keyed.key, &keyed.fact) {
            shared.hooks.follows.announced(id, session.clone());
        }
    }
    let routed = session.as_ref().map(|session| (session, agent.as_ref()));
    let holds = matches!(ingested.reply, Reply::Hold(Held::Approval { .. }));
    let opened = shared
        .hooks
        .channel(shared, id, ingested.observed, routed)
        .await?;
    for session in unloaded {
        if let Some(agent) = served_on(shared, id, &session).await? {
            clocks.unloaded(shared, agent, session, on.clone());
        }
    }
    let (Some(opened), Some(request), true) = (opened, request, holds) else {
        return Ok(None);
    };
    let hold = ServerHold {
        on,
        id: request,
        method,
    };
    Ok(Some((opened, hold)))
}

/// The session `agent` is bound to, as its stored external ref names it.
async fn session_of(shared: &Shared, agent: &AgentId) -> Result<Option<SessionRef>, String> {
    let agent = agent.clone();
    let binding = shared
        .store
        .run(move |store| store.reads().agent_binding(agent.as_str()))
        .await
        .map_err(|err| err.to_string())?
        .map_err(|err| err.to_string())?;
    Ok(binding.and_then(|b| b.session).map(|session| SessionRef {
        kind: session.kind,
        id: session.id,
    }))
}

pub(crate) mod follow;
mod reload;

#[cfg(test)]
mod tests;
