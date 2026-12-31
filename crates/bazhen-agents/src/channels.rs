//! Each server of the harnesses that run one, the harness's own and any a launcher's command
//! starts: a channel to it, connected while the daemon serves an agent on one of its sessions, and
//! one task that hands each event the channel tells to the hooks before it reads the next, so a
//! request the server asks again on a new connection lands ahead of what the connection says of
//! its sessions.

use std::sync::Arc;
use std::time::Duration;

use bazhen_harness::{
    Bound, Held, IngestContext, Key, LaunchRequest, Observed, Reply, Report, RunPort, ServerId,
    SessionKey,
};
use bazhen_protocol::agents::HarnessId;
use bazhen_protocol::ids::AgentId;
use bazhen_store::Reads;
use serde_json::Value;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;

use crate::agents_shared::AgentsShared;
use crate::channel::reconnect::{Channel, Event, FIRST_RETRY, Options};
use crate::channel::rpc::{Inbound, Rpc};
use crate::commands::Commands;
use crate::hooks::approvals::{Hold, ServerHold};
use crate::hooks::channel::{served_on_each, served_with_session};
use crate::reminders::{self, Filled};
use crate::writer::Writer;
use reload::Clocks;

/// How many events a channel tells ahead of the task that reads them before it waits for it.
const QUEUE: usize = 256;

/// The most of a version a server names that is recorded, in bytes.
const VERSION_CAP: usize = 128;

/// The channel to each server of the harnesses that run one.
#[derive(Debug, Default)]
pub(crate) struct Channels(Vec<(ServerId, Channel)>);

impl Channels {
    pub(crate) fn get(&self, server: &ServerId) -> Option<&Channel> {
        self.0
            .iter()
            .find_map(|(served, channel)| (served == server).then_some(channel))
    }
}

/// Starts a channel to each server of the harnesses `shared`'s agents run, and its task, both on
/// `tracker` until `stop`, and hands the agents the channels to start theirs over: once the agents
/// are reconciled, so a channel picks up only the sessions still served. It connects at once if
/// the daemon serves an agent on one of its sessions; `run` runs the harness's command that starts
/// its server where none listens.
pub fn start(
    shared: &AgentsShared,
    run: &Arc<Commands>,
    tracker: &TaskTracker,
    stop: &CancellationToken,
) {
    let run = Arc::clone(run) as Arc<dyn RunPort>;
    start_retrying(shared, &run, tracker, stop, FIRST_RETRY);
}

/// [`start`], each channel first waiting `first_retry` to connect again once a connection ends.
fn start_retrying(
    shared: &AgentsShared,
    run: &Arc<dyn RunPort>,
    tracker: &TaskTracker,
    stop: &CancellationToken,
    first_retry: Duration,
) {
    let Some(agents) = shared.agents.as_ref() else {
        return;
    };
    let mut channels = Vec::new();
    for (server, harness) in agents.harnesses().iter() {
        let Some(session) = harness.session() else {
            continue;
        };
        let server = server.clone();
        let (events, told) = mpsc::channel(QUEUE);
        let store = shared.store.clone();
        let nudge = shared.hooks.approvals.nudge.clone();
        let bound_on = server.clone();
        let launcher = server.launcher.as_ref();
        let kept = launcher.and_then(|name| agents.in_force().launchers.kept(name));
        let options = Options {
            session,
            bound: Box::new(move || bound(&store, &bound_on)),
            run: Arc::clone(run),
            kept,
            events,
            installing_changed: Box::new(move || nudge.nudge()),
            first_retry,
        };
        shared.hooks.releases.serve(server.clone());
        let channel = Channel::start(options, tracker, stop.clone());
        channels.push((server.clone(), channel));
        let clocks = Clocks::new(server.clone(), tracker.clone(), stop.clone());
        let clocks = Arc::new(clocks);
        tracker.spawn(hear(shared.clone(), Arc::clone(&clocks), told));
        tracker.spawn(release::drive(shared.clone(), clocks, stop.clone()));
        tracker.spawn(follow::drive(shared.clone(), server, stop.clone()));
    }
    agents.serve(Channels(channels));
}

/// The agents the daemon serves on `server`'s sessions, as it picks each up again: on
/// the session it is bound to, with what its launch set that a pickup gives again. None while the
/// store can't be read, which the next connection reads again; an agent whose launch can't be
/// read is left out, and the rest are picked up.
fn bound(store: &Writer, server: &ServerId) -> Vec<Bound> {
    read_bound(store, server).unwrap_or_else(|err| {
        tracing::warn!("bazhen: the agents on {server}'s sessions can't be read: {err}");
        Vec::new()
    })
}

fn read_bound(store: &Writer, server: &ServerId) -> rusqlite::Result<Vec<Bound>> {
    let reader = store.reader()?;
    let reads = reader.reads();
    let mut bound = Vec::new();
    for id in reads.served_agents(server)? {
        match bound_of(reads, &id) {
            Ok(agent) => bound.extend(agent),
            Err(err) => tracing::warn!(
                "bazhen: {id} on {server}'s sessions isn't picked up, as its launch can't be read: {err}"
            ),
        }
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
        session,
        launch: LaunchRequest {
            cwd: launch.cwd,
            theme: launch.theme,
            instructions: None,
            instructions_file: None,
            instructions_changed: false,
            name: launch.name.filter(|name| !name.is_empty()),
            compact_window_tokens: launch.compact_window_tokens.map(u64::from),
            model: launch.model,
            effort: launch.effort,
            permission_mode: launch.permission_mode,
            agent: Some(agent.clone()),
            launcher: None,
            // The thread keeps the one it was started with.
            folder: None,
            remote: None,
            // As it keeps these.
            skills: None,
        },
        agent,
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

/// Hands each event a server's channel tells to the hooks, one at a time, until the channel
/// ends, and picks up each session the server unloads on `clocks`.
async fn hear(shared: AgentsShared, clocks: Arc<Clocks>, mut told: mpsc::Receiver<Event>) {
    while let Some(event) = told.recv().await {
        if let Err(why) = heard(&shared, &clocks, event).await {
            tracing::warn!(
                "bazhen: what {}'s server said wasn't all applied: {why}",
                clocks.server()
            );
        }
    }
}

async fn heard(shared: &AgentsShared, clocks: &Arc<Clocks>, event: Event) -> Result<(), String> {
    let server = clocks.server();
    match event {
        Event::Inbound { message, on } => inbound(shared, clocks, message, on).await,
        // The harness's version is its own server's, and a server that names none leaves the last
        // one recorded.
        Event::Version(Some(version)) if server.launcher.is_none() => {
            recorded(shared, server.harness, version).await
        }
        Event::Version(_) => Ok(()),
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
            let swept = shared.hooks.connected(shared, server).await;
            let applied = shared
                .hooks
                .channel(shared, server, observed, None, None)
                .await;
            // A follow that waited for a connection tries again on this one.
            shared.hooks.follows.connected(server);
            // The turns that take a resumed session's mail will be seen now, and those begun before
            // are asked for: what is still queued for its agent is handed over again, as after a
            // daemon that stopped mid hand-over.
            match served_on_each(shared, server, resumed).await {
                Ok(agents) => {
                    for agent in agents.into_values() {
                        match agent {
                            Ok(Some(agent)) => crate::mail::told_again(shared, &agent),
                            Ok(None) => {}
                            // The other resumed sessions' mail still goes.
                            Err(why) => tracing::warn!(
                                "bazhen: whose mail a resumed session holds wasn't read: {why}"
                            ),
                        }
                    }
                }
                Err(why) => {
                    tracing::warn!("bazhen: whose mail a resumed session holds wasn't read: {why}");
                }
            }
            swept.and(applied.map(drop))
        }
        Event::Reloaded(observed) | Event::Unserved(observed) => {
            let applied = shared
                .hooks
                .channel(shared, server, observed, None, None)
                .await;
            applied.map(drop)
        }
        Event::Disconnected(observed) => {
            shared.hooks.approvals.disconnected(server);
            let applied = shared
                .hooks
                .channel(shared, server, observed, None, None)
                .await;
            applied.map(drop)
        }
    }
}

/// Records the version `harness`'s server answered a handshake on, when it isn't the last one
/// recorded: no more than its first [`VERSION_CAP`] bytes, as the server names what it likes.
async fn recorded(
    shared: &AgentsShared,
    harness: HarnessId,
    mut version: String,
) -> Result<(), String> {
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
/// on `clocks`. A request the inbox can answer is held by the item it opens, or asks again, to
/// be answered on the connection `on` it came on; the harness's own TUI, which the server asks it
/// of too, may answer it first. A request asked again replaces the one held, which came on a
/// connection gone, or which the server no longer waits on.
async fn inbound(
    shared: &AgentsShared,
    clocks: &Arc<Clocks>,
    message: Inbound,
    on: Rpc,
) -> Result<(), String> {
    let server = clocks.server();
    let agents = shared.agents.as_ref();
    let Some(harness) = agents.and_then(|a| a.harnesses().at(server)) else {
        return Ok(());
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
    let (agent, bound_to) = match &session {
        Some(session) => served_with_session(shared, server, session).await?,
        None => (None, None),
    };
    let context = IngestContext {
        agent: agent.as_ref(),
        offered: &[],
        session: bound_to.as_ref(),
        elsewhere: false,
        launcher: None,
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
            shared.hooks.follows.announced(server, session.clone());
        }
        if let (Key::Session(on), Observed::ToolsFailed { why }) = (&keyed.key, &keyed.fact) {
            let whose = agent.as_ref().map_or_else(
                || format!("the agent on session {}", on.0),
                |agent| format!("agent {agent}"),
            );
            tracing::warn!(
                "bazhen: {whose} has none of Bazhen's tools: {} couldn't start them: {}",
                server.harness.as_str(),
                why.as_deref().unwrap_or("it doesn't say why")
            );
        }
    }
    // Apart from what else the server says, which waits for none of it.
    if let (Some(session), Some(agent)) = (&session, &agent)
        && ingested
            .observed
            .iter()
            .any(|keyed| matches!(keyed.fact, Observed::Compacted { .. }))
    {
        shared.reminders.shortened(agent);
        clocks.instruct(shared, agent.clone(), session.clone(), on.clone());
    }
    if let (Some(session), Some(agent)) = (&session, &agent) {
        for keyed in &ingested.observed {
            if let Some(filled) = Filled::told(&keyed.fact) {
                let due = reminders::reading(shared, agent, &session.0, filled).await;
                clocks.filled(shared, agent.clone(), session.clone(), on.clone(), due);
            }
        }
    }
    let routed = session.as_ref().map(|session| (session, agent.as_ref()));
    let holds = matches!(ingested.reply, Reply::Hold(Held::Approval { .. }));
    let held = request.filter(|_| holds).map(|request| {
        Hold::Server(ServerHold {
            on: on.clone(),
            id: request,
            method,
        })
    });
    shared
        .hooks
        .channel(shared, server, ingested.observed, routed, held)
        .await?;
    picked_up_again(shared, clocks, unloaded, routed, &on).await
}

/// Has `clocks` pick up again each of `unloaded`, told of on `on`, for the agent on it: `routed`'s
/// is the one found already.
async fn picked_up_again(
    shared: &AgentsShared,
    clocks: &Arc<Clocks>,
    unloaded: Vec<SessionKey>,
    routed: Option<(&SessionKey, Option<&AgentId>)>,
    on: &Rpc,
) -> Result<(), String> {
    let (routed_session, others): (Vec<_>, Vec<_>) = unloaded
        .into_iter()
        .partition(|session| Some(session) == routed.map(|(session, _)| session));
    if let Some((_, Some(agent))) = routed {
        for session in routed_session {
            clocks.unloaded(shared, agent.clone(), session, on.clone());
        }
    }
    let agents = served_on_each(shared, clocks.server(), others.clone()).await?;
    for session in others {
        if let Some(agent) = agents.get(&session).cloned().transpose()?.flatten() {
            clocks.unloaded(shared, agent, session, on.clone());
        }
    }
    Ok(())
}

pub mod follow;
mod instruct;
pub(crate) mod release;
mod reload;

#[cfg(test)]
mod tests;
