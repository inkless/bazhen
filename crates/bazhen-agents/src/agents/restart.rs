//! Starting an agent again, at the next generation. A respawn starts an exited agent's process
//! again in the same terminal, resuming its harness session; a restart stops a running agent's
//! process and then does the same; a relaunch starts a lost agent on a
//! new terminal, resuming its session or, when asked, on a fresh one. Each is recorded requested
//! first, so a daemon that dies meanwhile leaves a record of the start under way, for an agent
//! reconcile to settle; none runs yet. One rejected leaves the agent on the terminal it had,
//! still closable.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use bazhen_client::layout::Reader;
use bazhen_harness::{
    BoxFuture, ChannelPort, ELSEWHERE, LaunchError, LaunchRequest, LaunchSpec, Launcher,
    ModelInUse, ServerId,
};
use bazhen_protocol::agent_events::{
    AgentRelaunchRejected, AgentRelaunchRequested, AgentRespawnRejected, AgentRestarted,
    AgentSignalled, RelaunchRejectedReason, RespawnRejectedReason,
};
use bazhen_protocol::agents::{
    ActivityValue, AgentCommand, AgentCommandResponse, AgentState, ExternalRef,
    RelaunchAgentRequest, RemoteWork, RespawnAgentRequest, RestartAgentRequest, Signal,
};
use bazhen_protocol::events::RuntimeRefPayload;
use bazhen_protocol::ids::{AgentId, EnvironmentId, TerminalId};
use bazhen_protocol::names::ModelName;
use bazhen_protocol::record::Record;
use bazhen_protocol::shells::TuiTheme;
use bazhen_store::{AgentChange, AgentLaunch, AgentTerminal, Drawn, Writer as StoreWriter};

use super::lifecycle::{Begun, append_as, asked, asker, from_runtime, offers, recorded};
use super::prompts::Composed;
use super::{
    AgentError, Agents, Through, check_launcher_shown, minted, reach_through, reader, session_tag,
};
use crate::budget::Counts;
use crate::channel::reconnect::Channel;
use crate::doing::Doing;
use crate::failure::failure_detail;
use crate::hooks::limits;
use crate::kept_program;
use crate::launchers::Unfound;
use crate::shells::RUNTIME;
use crate::terminals::{Kind, NewTerminal, Recorded, Restart, TerminalError};
use crate::tokens::Minted;
use crate::watching::{Judged, Watching};

/// What stopped a start once it was recorded requested.
pub(super) enum Failed {
    /// The harness wouldn't, or couldn't, give the command to start its session.
    Harness(LaunchError),
    /// The harness's own program isn't there to start.
    Unfound(Unfound),
    /// The runtime didn't start the process.
    Terminal(TerminalError),
    /// The agent's new token couldn't be made.
    Token(String),
    /// What ran the terminal the agent was lost on isn't proved gone, and may still run it, as a
    /// holder whose socket has gone may: the agent has one terminal at a time.
    Exists(TerminalId),
    /// A terminal an earlier start asked for, which recorded nothing to prove it gone by, may
    /// still be starting: once nothing could, it is proved so.
    Starting(TerminalId),
    /// No runtime confirmed where the terminal the agent was lost on ran, so nothing can prove
    /// it gone.
    Unlocated,
}

impl Failed {
    fn detail(&self) -> String {
        failure_detail(&self.why())
    }

    /// The failure's own words, for whoever reads them, as nothing has cut or redacted them yet.
    pub(super) fn why(&self) -> String {
        match self {
            Self::Harness(
                LaunchError::Refused(why)
                | LaunchError::Unavailable(why)
                | LaunchError::Unloading(why),
            )
            | Self::Token(why) => why.clone(),
            Self::Harness(LaunchError::Missing(fact)) => kept_program::missing(fact, Reader::Agent),
            Self::Unfound(unfound) => unfound.to_agent(),
            Self::Terminal(err) => err.to_string(),
            Self::Exists(terminal) => format!("terminal {terminal} isn't proved gone"),
            Self::Starting(terminal) => format!("terminal {terminal} may still be starting"),
            Self::Unlocated => "no runtime confirmed where its last terminal ran".to_owned(),
        }
    }

    /// Whether the start may have happened: the runtime was asked, and didn't say.
    fn unknown(&self) -> bool {
        matches!(self, Self::Terminal(TerminalError::Unknown(_)))
    }

    /// Why the respawn was rejected, as `agent.respawn_rejected` records it (`rejection`).
    fn respawn_rejected(&self) -> AgentRespawnRejected {
        let reason = match self {
            Self::Harness(LaunchError::Refused(_)) => RespawnRejectedReason::HarnessRefused,
            Self::Terminal(
                TerminalError::Stale(_) | TerminalError::Gone(_) | TerminalError::ProcessState(_),
            ) => RespawnRejectedReason::TerminalChanged,
            Self::Harness(
                LaunchError::Unavailable(_) | LaunchError::Unloading(_) | LaunchError::Missing(_),
            )
            | Self::Unfound(_)
            | Self::Terminal(_)
            | Self::Token(_)
            | Self::Exists(_)
            | Self::Starting(_)
            | Self::Unlocated => RespawnRejectedReason::Unavailable,
        };
        AgentRespawnRejected {
            reason,
            detail: Some(self.detail()),
        }
    }

    /// Why the relaunch was rejected, as `agent.relaunch_rejected` records it.
    fn relaunch_rejected(&self) -> AgentRelaunchRejected {
        let reason = match self {
            Self::Harness(LaunchError::Refused(_)) => RelaunchRejectedReason::HarnessRefused,
            Self::Exists(_) | Self::Starting(_) => RelaunchRejectedReason::TerminalExists,
            Self::Harness(
                LaunchError::Unavailable(_) | LaunchError::Unloading(_) | LaunchError::Missing(_),
            )
            | Self::Unfound(_)
            | Self::Terminal(_)
            | Self::Token(_)
            | Self::Unlocated => RelaunchRejectedReason::Unavailable,
        };
        AgentRelaunchRejected {
            reason,
            detail: Some(self.detail()),
        }
    }

    /// The failure as the command's answer. A harness's refusal answers with its own reason
    /// alone, as the TypeScript daemon's `launch_failed` did.
    fn answer(self, id: &str, to_person: bool) -> AgentError {
        match self {
            Self::Unfound(unfound) => AgentError::Unavailable(format!(
                "agent {id} could not be started again: {}",
                unfound.told(to_person)
            )),
            Self::Harness(LaunchError::Missing(fact)) => AgentError::Unavailable(format!(
                "agent {id} could not be started again: {}",
                kept_program::missing(&fact, reader(to_person))
            )),
            Self::Terminal(err) => from_runtime(id, Doing::Start, err),
            Self::Harness(LaunchError::Refused(why)) => {
                AgentError::HarnessRefused(failure_detail(&why))
            }
            Self::Exists(terminal) => AgentError::Conflict(format!(
                "agent {id} already has a terminal: {terminal} isn't proved gone"
            )),
            Self::Starting(terminal) => AgentError::Conflict(format!(
                "agent {id} already has a terminal: {terminal} may still be starting; try again \
                 shortly"
            )),
            Self::Harness(LaunchError::Unavailable(why) | LaunchError::Unloading(why))
            | Self::Token(why) => {
                AgentError::Unavailable(format!("agent {id} could not be started again: {why}"))
            }
            Self::Unlocated => AgentError::Unavailable(format!(
                "agent {id} could not be started again: no runtime confirmed where its last terminal ran, so nothing proves it gone"
            )),
        }
    }
}

/// What a start again gave: where its terminal runs now, the session it is on and its model, where
/// the harness said it, and the theme it drew for.
struct Resumed {
    locator: Record<String>,
    session: Option<ExternalRef>,
    theme: Option<TuiTheme>,
    model: Option<ModelInUse>,
}

/// What a relaunch refused for want of a session to resume says it can do instead.
const FRESH_INSTEAD: &str = "; relaunch it fresh to start it on a new session";

/// How long a session its server is unloading is asked for again, every [`UNLOADED_RETRY`]. Codex
/// 0.177.4 took 2 s with one MCP server on the thread, and sets itself no limit.
const UNLOADED_WITHIN: Duration = Duration::from_secs(15);
const UNLOADED_RETRY: Duration = Duration::from_millis(500);

/// What `start` answers once its server isn't unloading the session, or still is after
/// [`UNLOADED_WITHIN`].
async fn once_unloaded<F>(
    mut start: impl FnMut() -> Result<F, Failed>,
) -> Result<LaunchSpec, Failed>
where
    F: Future<Output = Result<LaunchSpec, LaunchError>>,
{
    let since = tokio::time::Instant::now();
    loop {
        let started = start()?.await;
        if !matches!(started, Err(LaunchError::Unloading(_))) || since.elapsed() >= UNLOADED_WITHIN
        {
            return started.map_err(Failed::Harness);
        }
        tokio::time::sleep(UNLOADED_RETRY).await;
    }
}

/// What a start again is started with, beside the agent.
struct Again<'a> {
    launch: &'a AgentLaunch,
    /// The channel to its harness's server, for a harness that has one.
    channel: Option<&'a Channel>,
    /// The session it resumes, or none for a fresh one.
    session: Option<&'a ExternalRef>,
    /// The environment a session it starts is in.
    environment: EnvironmentId,
    generation: u64,
    prompt: Composed,
    prompt_file: String,
    drawn: Drawn,
    launcher: Option<Launcher>,
}

/// The harness's command for a start again, on the agent's new token.
struct Command {
    argv: Vec<String>,
    env: BTreeMap<String, String>,
    theme: Option<TuiTheme>,
    session: Option<ExternalRef>,
    model: Option<ModelInUse>,
    token: Minted,
}

/// A start again that started, to be recorded with its key's answer.
struct Done {
    agent: AgentId,
    /// Who asked for it, as the event says it.
    by: String,
    /// `agent.respawned` or `agent.relaunched`.
    change: fn(AgentRestarted) -> AgentChange,
    /// The session it was bound to before it started.
    was: Option<String>,
    harness_name: Option<String>,
    prompt_hash: String,
    /// The launcher it went through as it is now, where a person asked: they were shown it.
    launcher_digest: Option<String>,
    resumed: Resumed,
}

impl Done {
    /// Records the agent started. A TUI that moved its binding while it started, as a quick
    /// /clear does, is on the newer session, read here in the same transaction.
    fn recorded(self, w: &StoreWriter<'_>) -> Result<u64, AgentError> {
        let current = w
            .reads()
            .agent_launch(self.agent.as_str())?
            .and_then(|now| now.external_ref);
        let current = current.filter(|current| Some(&current.id) != self.was.as_ref());
        let moved = current.is_some();
        let external_ref = current.or(self.resumed.session);
        let started = (self.change)(AgentRestarted {
            external_ref,
            runtime_ref: RuntimeRefPayload {
                runtime: RUNTIME.to_owned(),
                locator: self.resumed.locator,
            },
            theme: self.resumed.theme,
            harness_name: self.harness_name,
            prompt_hash: Some(self.prompt_hash),
            launcher_digest: self.launcher_digest,
        });
        let recorded = append_as(w, &self.agent, &self.by, started)?;
        // On the session it moved to instead, this isn't the one it is on.
        if let Some(model) = self.resumed.model.filter(|_| !moved) {
            limits::runs_on(w, &self.agent, model)?;
        }
        Ok(recorded)
    }
}

/// An agent found for a command, and what it was launched with.
struct Found {
    found: AgentTerminal,
    launch: AgentLaunch,
}

/// Who asks for a start again in the agent's terminal, and how.
struct Asking<'a> {
    id: &'a str,
    key: &'a str,
    /// The whole request, as its key records it.
    request: &'a str,
    by: Option<&'a AgentId>,
    /// The digest of the launcher the person asking was shown.
    shown: Option<&'a str>,
}

impl Asking<'_> {
    async fn found(
        &self,
        agents: &Agents,
        generation: u64,
        command: AgentCommand,
    ) -> Result<Result<Found, AgentCommandResponse>, AgentError> {
        agents
            .found(self.id, self.key, self.request, generation, command)
            .await
    }
}

/// What a start again in the agent's terminal needs.
struct Ready<'a> {
    agent: AgentId,
    terminal: Recorded,
    /// The generation it is at, before the start.
    generation: u64,
    launch: AgentLaunch,
    /// The session it is started again on; none for one whose session on another computer was never
    /// made, which this start makes.
    session: Option<ExternalRef>,
    /// The environment its session is in.
    environment: EnvironmentId,
    channel: Option<&'a Channel>,
    launcher: Option<Launcher>,
    launcher_digest: Option<String>,
    prompt: Composed,
    prompt_file: String,
}

/// How long a program asked to end is waited for before a restart leaves it running.
const STOPS_WITHIN: Duration = Duration::from_secs(10);

/// What a restart of an agent `doing` this would end, for a restart to be confirmed; none where
/// it would end nothing.
fn unconfirmed(doing: Option<ActivityValue>) -> Option<&'static str> {
    match doing {
        Some(
            ActivityValue::Idle
            | ActivityValue::Done
            | ActivityValue::Failed
            | ActivityValue::Limited,
        ) => None,
        Some(ActivityValue::Working) => {
            Some("is at work: what it is doing stops if it is restarted")
        }
        Some(ActivityValue::NeedsApproval) => Some(
            "is at work: what it is doing stops if it is restarted, and the permission it asks \
             for goes with it",
        ),
        Some(ActivityValue::WaitingInput) => Some(
            "is at work: what it is doing stops if it is restarted, and the question it asks \
             goes with it",
        ),
        Some(ActivityValue::Unknown) | None => Some(
            "may be at work, which Bazhen can't tell: what it may be doing stops if it is restarted",
        ),
    }
}

impl Agents {
    /// Starts an exited agent again on its harness session, at the next generation. One with no
    /// session to resume is refused with nothing recorded. `replaced` settles what the agent's
    /// hooks held of its last process, once the respawn is recorded and before the new one
    /// starts, whether or not it then does.
    ///
    /// # Errors
    ///
    /// No such agent, one that hasn't exited or has nothing to resume, or why it didn't start.
    pub async fn respawn<F>(
        &self,
        id: &str,
        req: &RespawnAgentRequest,
        by: Option<&AgentId>,
        replaced: F,
    ) -> Result<AgentCommandResponse, AgentError>
    where
        F: FnOnce(AgentId) -> BoxFuture<'static, ()> + Send,
    {
        let request = asked("respawn", id, req)?;
        let asking = Asking {
            id,
            key: &req.idempotency_key,
            request: &request,
            by,
            shown: req.launcher_digest.as_deref(),
        };
        let _turn = self.deps.turns.take(id).await;
        let found = match asking
            .found(self, req.generation, AgentCommand::Respawn)
            .await?
        {
            Ok(found) => found,
            Err(prior) => return Ok(prior),
        };
        // Known before anything happens, so it is refused with nothing recorded.
        let ready = self.ready(&asking, found).await?;
        self.start_in_place(&asking, ready, None, replaced).await
    }

    /// Stops a running agent and starts it again on its harness session, in the same terminal at
    /// the next generation. What would refuse a respawn refuses this before the agent is stopped,
    /// as does its being at work, unless that is confirmed. One that doesn't stop is left running;
    /// one that stops and doesn't start is left exited, to be respawned. `replaced` is as a
    /// respawn's.
    ///
    /// # Errors
    ///
    /// What refuses a respawn, that it is at work, or that it didn't stop or start.
    pub async fn restart<F>(
        &self,
        id: &str,
        req: &RestartAgentRequest,
        by: Option<&AgentId>,
        replaced: F,
    ) -> Result<AgentCommandResponse, AgentError>
    where
        F: FnOnce(AgentId) -> BoxFuture<'static, ()> + Send,
    {
        let request = asked("restart", id, req)?;
        let asking = Asking {
            id,
            key: &req.idempotency_key,
            request: &request,
            by,
            shown: req.launcher_digest.as_deref(),
        };
        // The agent's own turn is given back while it stops, as recording its exit takes it. This
        // one is held throughout, so the same restart asked again meanwhile waits for its answer.
        let _restarting = self.deps.turns.take(&format!("restart {id}")).await;
        let confirmed = req.confirm_busy == Some(true);
        let stopped = match self.stop(&asking, req.generation, confirmed).await? {
            Ok(stopped) => stopped,
            Err(prior) => return Ok(prior),
        };
        self.exited(id, req.generation).await?;
        let _turn = self.deps.turns.take(id).await;
        let found = match asking
            .found(self, req.generation, AgentCommand::Respawn)
            .await?
        {
            Ok(found) => found,
            Err(prior) => return Ok(prior),
        };
        let ready = self.ready(&asking, found).await?;
        // A server ends what an agent left running only while none is on its session, which this
        // one is again once its start is recorded.
        self.stopped(&ready.agent).await?;
        self.start_in_place(&asking, ready, Some(stopped), replaced)
            .await
    }

    /// Asks a running agent's program to end, once nothing would refuse the start after it; the
    /// event that records it, or the first answer to the key.
    async fn stop(
        &self,
        asking: &Asking<'_>,
        generation: u64,
        confirmed: bool,
    ) -> Result<Result<u64, AgentCommandResponse>, AgentError> {
        let _turn = self.deps.turns.take(asking.id).await;
        let found = match asking
            .found(self, generation, AgentCommand::Restart)
            .await?
        {
            Ok(found) => found,
            Err(prior) => return Ok(Err(prior)),
        };
        let ready = self.ready(asking, found).await?;
        let (agent, session) = (ready.agent.clone(), ready.session.clone());
        let held_alone = self.held_alone(&ready.launch);
        // What it does on another computer goes on there.
        let confirmed = confirmed || ready.launch.remote.is_some();
        self.write(move |w| {
            refuse_taken(w, &agent, session.as_ref(), held_alone, "")?;
            let doing = w.reads().latest_activity(agent.as_str())?;
            match unconfirmed(doing.map(|doing| doing.value)).filter(|_| !confirmed) {
                Some(why) => Err(AgentError::AtWork(format!("agent {agent} {why}"))),
                None => Ok(()),
            }
        })
        .await?;
        let signal = Signal::Sigterm;
        self.deps
            .terminals
            .signal(&ready.terminal, signal)
            .await
            .map_err(|cause| from_runtime(asking.id, Doing::Signal, cause))?;
        let (agent, actor) = (ready.agent, asker(asking.by));
        let change = AgentChange::Signalled(AgentSignalled { signal });
        self.write(move |w| append_as(w, &agent, &actor, change))
            .await
            .map(Ok)
    }

    /// Waits until the agent `id` runs no more at `generation`, as the store records it.
    async fn exited(&self, id: &str, generation: u64) -> Result<(), AgentError> {
        let judge = || async {
            let id = id.to_owned();
            let now = self
                .deps
                .store
                .run(move |store| store.reads().agent_terminal(&id))
                .await??;
            let runs = now.is_some_and(|now| {
                now.state == AgentState::Running && now.generation == Some(generation)
            });
            Ok::<_, AgentError>(Judged {
                done: !runs,
                value: runs,
            })
        };
        let (first, watching) =
            Watching::first(self.deps.store.committed(), STOPS_WITHIN, judge).await?;
        if watching.until(first, judge).await? {
            return Err(AgentError::Conflict(format!(
                "agent {id} was asked to stop and still runs after {} seconds, so it wasn't \
                 started again",
                STOPS_WITHIN.as_secs()
            )));
        }
        Ok(())
    }

    /// What starting the agent `found` again in its terminal needs, or why it can't be.
    async fn ready(&self, asking: &Asking<'_>, found: Found) -> Result<Ready<'_>, AgentError> {
        let Found { found, launch } = found;
        let id = asking.id;
        let (Some(terminal), Some(generation)) = (recorded(&found), found.generation) else {
            return Err(no_terminal(id));
        };
        let environment = self.write(move |w| Ok(w.local_environment()?)).await?;
        let session = self.resumable(id, &launch, &environment, "")?;
        let environment = session
            .as_ref()
            .map_or(environment, |session| session.environment_id.clone());
        let channel = self.channel(&launch.server())?;
        let (launcher, launcher_digest) = self
            .launched_through(id, &launch, asking.by, asking.shown)
            .await?;
        let agent = found.agent_id;
        let (prompt, prompt_file) = self.prompt_for(&agent, &launch).await?;
        Ok(Ready {
            agent,
            terminal,
            generation,
            launch,
            session,
            environment,
            channel,
            launcher,
            launcher_digest,
            prompt,
            prompt_file,
        })
    }

    /// Starts an exited agent's process again in its terminal, in the agent's turn; answered with
    /// `stopped`, the event of the stop before it, where there was one.
    async fn start_in_place<F>(
        &self,
        asking: &Asking<'_>,
        ready: Ready<'_>,
        stopped: Option<u64>,
        replaced: F,
    ) -> Result<AgentCommandResponse, AgentError>
    where
        F: FnOnce(AgentId) -> BoxFuture<'static, ()> + Send,
    {
        let Ready {
            agent,
            terminal,
            generation,
            launch,
            session,
            environment,
            channel,
            launcher,
            launcher_digest,
            prompt,
            prompt_file,
        } = ready;
        let Asking {
            id,
            key,
            request,
            by,
            ..
        } = *asking;
        let (requesting, actor) = (agent.clone(), asker(by));
        let (held_alone, resuming) = (self.held_alone(&launch), session.clone());
        let requested = self
            .write(move |w| {
                refuse_taken(w, &requesting, resuming.as_ref(), held_alone, "")?;
                append_as(w, &requesting, &actor, AgentChange::RespawnRequested)
            })
            .await?;
        replaced(agent.clone()).await;
        let again = Again {
            launch: &launch,
            channel,
            session: session.as_ref(),
            environment,
            generation: generation + 1,
            prompt,
            prompt_file,
            drawn: self.drawn().await?,
            launcher,
        };
        let prompt_hash = again.prompt.hash.clone();
        let started = self.start_again(&agent, terminal, again).await;
        match started {
            // Left requested, for the daemon to settle once it can tell.
            Err(failed) if failed.unknown() => Err(failed.answer(id, by.is_none())),
            Err(failed) => {
                let (rejecting, asker) = (agent.clone(), asker(by));
                let rejected = AgentChange::RespawnRejected(failed.respawn_rejected());
                self.write(move |w| append_as(w, &rejecting, &asker, rejected))
                    .await?;
                Err(failed.answer(id, by.is_none()))
            }
            Ok(resumed) => {
                let done = Done {
                    agent: agent.clone(),
                    by: asker(by),
                    change: AgentChange::Respawned,
                    was: session.map(|session| session.id),
                    harness_name: launch.name.clone(),
                    prompt_hash,
                    launcher_digest,
                    resumed,
                };
                let finished = self.finish(&agent, key, request, move |w| {
                    let mut events: Vec<u64> = stopped.into_iter().collect();
                    events.extend([requested, done.recorded(w)?]);
                    Ok(events)
                });
                self.keep_connected(channel, finished.await)
            }
        }
    }

    /// Starts a lost agent again on a new terminal, at the next generation, resuming its
    /// harness session, or on a new one only when `fresh` asks. One that can't resume is refused
    /// with nothing recorded. The new terminal is admitted to the budget in the transaction that
    /// records it requested. `replaced` is as a respawn's.
    ///
    /// # Errors
    ///
    /// No such agent, one that isn't lost or can't resume, or why it didn't start.
    pub async fn relaunch<F>(
        &self,
        id: &str,
        req: &RelaunchAgentRequest,
        by: Option<&AgentId>,
        replaced: F,
    ) -> Result<AgentCommandResponse, AgentError>
    where
        F: FnOnce(AgentId) -> BoxFuture<'static, ()> + Send,
    {
        let request = asked("relaunch", id, req)?;
        let key = &req.idempotency_key;
        let _turn = self.deps.turns.take(id).await;
        let Found { found, launch } = match self
            .found(id, key, &request, req.generation, AgentCommand::Relaunch)
            .await?
        {
            Ok(found) => found,
            Err(prior) => return Ok(prior),
        };
        let agent = found.agent_id.clone();
        let (Some(lost), Some(generation)) = (found.terminal_id.clone(), found.generation) else {
            return Err(no_terminal(id));
        };
        let fresh = req.fresh == Some(true);
        // Known before anything happens, so it is refused with nothing recorded.
        let channel = self.channel(&launch.server())?;
        let shown = req.launcher_digest.as_deref();
        let (launcher, launcher_digest) = self.launched_through(id, &launch, by, shown).await?;
        let session = if fresh {
            None
        } else {
            let environment = self.write(move |w| Ok(w.local_environment()?)).await?;
            self.resumable(id, &launch, &environment, FRESH_INSTEAD)?
        };
        let (prompt, prompt_file) = self.prompt_for(&agent, &launch).await?;
        let terminal: TerminalId = minted()?;
        let generation = generation + 1;
        let budget = Arc::clone(&self.deps.budget);
        let (held_alone, resuming) = (self.held_alone(&launch), session.clone());
        let (requesting, actor) = (agent.clone(), asker(by));
        let change = AgentChange::RelaunchRequested(AgentRelaunchRequested {
            terminal_id: terminal.clone(),
            generation,
            fresh,
            runtime: Some(RUNTIME.to_owned()),
        });
        let new = terminal.clone();
        let (requested, environment, size) = self
            .write(move |w| {
                refuse_taken(w, &requesting, resuming.as_ref(), held_alone, FRESH_INSTEAD)?;
                let reads = w.reads();
                budget.admit(Counts {
                    open: reads.open_terminals()?,
                    starting: reads.starting_terminals()?,
                })?;
                let environment = w.local_environment()?;
                let requested = append_as(w, &requesting, &actor, change)?;
                let size = reads.terminal_size(lost.as_str())?;
                w.note_terminal_size(new.as_str(), size.0, size.1)?;
                Ok((requested, environment, size))
            })
            .await?;
        replaced(agent.clone()).await;
        let again = Again {
            launch: &launch,
            channel,
            session: session.as_ref(),
            environment,
            generation,
            prompt,
            prompt_file,
            drawn: self.drawn().await?,
            launcher,
        };
        let prompt_hash = again.prompt.hash.clone();
        let started = self
            .start_new(&agent, recorded(&found), terminal, size, again)
            .await;
        match started {
            // Left requested, for the daemon to settle once it can tell.
            Err(failed) if failed.unknown() => Err(failed.answer(id, by.is_none())),
            Err(failed) => {
                let (rejecting, asker) = (agent.clone(), asker(by));
                let rejected = AgentChange::RelaunchRejected(failed.relaunch_rejected());
                self.write(move |w| append_as(w, &rejecting, &asker, rejected))
                    .await?;
                Err(failed.answer(id, by.is_none()))
            }
            Ok(resumed) => {
                let done = Done {
                    agent: agent.clone(),
                    by: asker(by),
                    change: AgentChange::Relaunched,
                    was: session_of(&launch),
                    harness_name: launch.name.clone(),
                    prompt_hash,
                    launcher_digest,
                    resumed,
                };
                let finished = self.finish(&agent, key, &request, move |w| {
                    Ok(vec![requested, done.recorded(w)?])
                });
                let finished = finished.await;
                self.left(&launch, fresh);
                self.keep_connected(channel, finished)
            }
        }
    }

    /// Refuses a start on `server` whose harness's own program is nowhere to be found, before
    /// anything is started. A launcher's command is the person's own, and is left to fail itself.
    pub(super) fn installed(&self, server: &ServerId) -> Result<(), Unfound> {
        if server.launcher.is_some() {
            return Ok(());
        }
        match self.in_force().launchers.unfound(server.harness) {
            Some(unfound) => Err(unfound),
            None => Ok(()),
        }
    }

    /// Lets go of the session an agent relaunched `fresh` was on. It was bound to it while it
    /// started, so the session may have been picked up again for it.
    fn left(&self, launch: &AgentLaunch, fresh: bool) {
        if fresh {
            self.unused(&launch.server(), launch.external_ref.clone());
        }
    }

    /// The agent `id`, in a state `command` takes, at `generation`, with what it was launched
    /// with; or the key's first answer.
    async fn found(
        &self,
        id: &str,
        key: &str,
        request: &str,
        generation: u64,
        command: AgentCommand,
    ) -> Result<Result<Found, AgentCommandResponse>, AgentError> {
        let found = match self
            .begin(id, key, request, generation, offers(command))
            .await?
        {
            Begun::Prior(prior) => return Ok(Err(prior)),
            Begun::Found(found) => found,
        };
        let reading = found.agent_id.clone();
        let launch = self
            .write(move |w| Ok(w.reads().agent_launch(reading.as_str())?))
            .await?
            .ok_or_else(|| no_terminal(id))?;
        Ok(Ok(Found { found, launch }))
    }

    /// The session the agent is on, where its harness says it resumes; else why not, then
    /// `instead`. `can_resume` answers yes or no, so every no is worded as a session with nothing
    /// to resume yet, which is how Claude Code's reads. None for one on another computer that no
    /// session was made for yet; one whose launch picked a session there is on that one in
    /// `environment`.
    fn resumable(
        &self,
        id: &str,
        launch: &AgentLaunch,
        environment: &EnvironmentId,
        instead: &str,
    ) -> Result<Option<ExternalRef>, AgentError> {
        let why = match &launch.external_ref {
            Some(session) if self.resumes(launch) => return Ok(Some(session.clone())),
            None if let Some(work) = &launch.remote => {
                return Ok(work.session.clone().map(|id| ExternalRef {
                    environment_id: environment.clone(),
                    kind: ELSEWHERE.session_kind(),
                    id,
                }));
            }
            Some(_) => {
                format!("agent {id}'s harness has no conversation of its session to resume yet")
            }
            None => format!("agent {id} has no session to resume"),
        };
        Err(AgentError::NotResumable(format!("{why}{instead}")))
    }

    /// The launcher the agent was launched through, as `config.toml` has it now. Where a
    /// person asks, not an agent `by`, also its digest, and refused unless it is as they were
    /// `shown` it, or they have started it so.
    async fn launched_through(
        &self,
        id: &str,
        launch: &AgentLaunch,
        by: Option<&AgentId>,
        shown: Option<&str>,
    ) -> Result<(Option<Launcher>, Option<String>), AgentError> {
        let found = self
            .launcher(launch.launcher.as_ref(), launch.harness)
            .map_err(|why| {
                AgentError::Conflict(format!("agent {id} can't be started again: {why}"))
            })?;
        let Some(found) = found else {
            return Ok((None, None));
        };
        if by.is_some() {
            return Ok((Some(found.launcher), None));
        }
        let through = Through::of(&found, shown);
        self.write(move |w| check_launcher_shown(w.reads(), &through))
            .await?;
        Ok((Some(found.launcher), Some(found.digest)))
    }

    /// The prompt the agent was launched with, written again to the file its start reads.
    async fn prompt_for(
        &self,
        agent: &AgentId,
        launch: &AgentLaunch,
    ) -> Result<(Composed, String), AgentError> {
        let prompt = self.prompt_of(agent, launch).await?;
        let prompt_file = self.file_prompt(agent, &prompt)?;
        Ok((prompt, prompt_file))
    }

    /// The prompt the agent was launched with, `launch` its launch, and what it is told besides now.
    pub(crate) async fn prompt_of(
        &self,
        agent: &AgentId,
        launch: &AgentLaunch,
    ) -> Result<Composed, AgentError> {
        let (store, reading) = (self.deps.store.clone(), agent.clone());
        let (also_told, folders) = (self.deps.also_told, self.deps.folders.clone());
        let (given, name, besides) = self
            .deps
            .tracker
            .spawn_blocking(move || {
                let reader = store.reader()?;
                let reads = reader.reads();
                let given = reads.given_prompt(reading.as_str())?;
                let name = reads.launched_name(reading.as_str())?;
                let is_told = reads.told_words(reading.as_str())?;
                drop(reader);
                // A Minimal agent is told nothing more than at its launch.
                let besides = if is_told {
                    also_told.now(&store, &folders, &reading)?
                } else {
                    None
                };
                Ok::<_, rusqlite::Error>((given, name, besides))
            })
            .await
            .map_err(|err| {
                AgentError::Internal(format!(
                    "a given prompt's read {}",
                    crate::joined::ended(&err)
                ))
            })??;
        if let Some(text) = given {
            return Ok(Composed::given(text).and(besides.as_deref()));
        }
        // An agent launched before its prompt was kept is told what one launched now with
        // its labels is: the words it was launched with, if a layer's haven't changed since.
        let folder = self.folder_beyond(&launch.project).await?;
        let told = self.told(launch.labels.clone()).await?;
        Ok(Composed::naming(&told.prompt, folder.as_deref())
            .named(name.as_deref().unwrap_or_default())
            .and(besides.as_deref()))
    }

    /// Whether a session of the agent's harness is one agent's at a time.
    fn held_alone(&self, launch: &AgentLaunch) -> bool {
        self.deps
            .harnesses
            .get(launch.harness)
            .is_some_and(bazhen_harness::Harness::session_held_alone)
    }

    /// Whether the agent's harness says its session resumes, by what its reports said of it.
    fn resumes(&self, launch: &AgentLaunch) -> bool {
        self.deps
            .harnesses
            .get(launch.harness)
            .is_some_and(|harness| {
                harness.can_resume(&bazhen_harness::Evidence {
                    transcript: launch.transcript.as_deref(),
                })
            })
    }

    /// Starts the agent's process again in its terminal, at its next generation.
    async fn start_again(
        &self,
        agent: &AgentId,
        terminal: Recorded,
        again: Again<'_>,
    ) -> Result<Resumed, Failed> {
        let (cwd, generation) = (again.launch.cwd.clone(), again.generation);
        let colours = again.drawn.colours;
        let command = self.command_for(agent, again).await?;
        let restart = Restart {
            argv: command.argv,
            cwd,
            env: command.env,
            theme: command.theme,
            colours,
            generation,
        };
        match self.deps.terminals.respawn(&terminal, restart).await {
            Ok(locator) => {
                command.token.kept().await;
                Ok(Resumed {
                    locator,
                    session: command.session,
                    theme: command.theme,
                    model: command.model,
                })
            }
            // The holder may have started it, with the token's file, which it may still read.
            Err(err @ TerminalError::Unknown(_)) => Err(Failed::Terminal(err)),
            Err(err) => {
                command.token.abandoned().await;
                Err(Failed::Terminal(err))
            }
        }
    }

    /// Starts the agent on the new terminal `terminal`, once the one it was lost on, `lost`, is
    /// proved gone, at `size`, the columns and rows that one last had.
    async fn start_new(
        &self,
        agent: &AgentId,
        lost: Option<Recorded>,
        terminal: TerminalId,
        (cols, rows): (Option<u16>, Option<u16>),
        again: Again<'_>,
    ) -> Result<Resumed, Failed> {
        self.refuse_unless_gone(agent, lost, &terminal).await?;
        let server = again.launch.server();
        let (cwd, generation) = (again.launch.cwd.clone(), again.generation);
        let colours = again.drawn.colours;
        let command = self.command_for(agent, again).await?;
        let harness_session = match command.session.as_ref().map(session_tag).transpose() {
            Ok(tag) => tag,
            Err(err) => {
                command.token.abandoned().await;
                self.unused(&server, command.session);
                return Err(Failed::Harness(LaunchError::Unavailable(err.to_string())));
            }
        };
        let spec = NewTerminal {
            terminal_id: terminal.clone(),
            kind: Kind::Agent {
                agent_id: agent.clone(),
                harness_session,
            },
            argv: command.argv,
            cwd,
            env: command.env,
            theme: command.theme,
            colours,
            cols,
            rows,
            generation,
        };
        match self.deps.terminals.create(spec).await {
            Ok(locator) => {
                command.token.kept().await;
                Ok(Resumed {
                    locator,
                    session: command.session,
                    theme: command.theme,
                    model: command.model,
                })
            }
            Err(err) => {
                self.refused(terminal);
                // A holder that may run started with the token's file, which it may still read.
                if !matches!(err, TerminalError::Unknown(_)) {
                    command.token.abandoned().await;
                    self.unused(&server, command.session);
                }
                Err(Failed::Terminal(err))
            }
        }
    }

    /// Refuses a new terminal for an agent until what ran its lost one is proved gone: no holder
    /// answers for it, and its process is no longer the one recorded. One whose holder can't be
    /// reached, or whose socket has gone while it runs, isn't proved gone, so two TUIs never run
    /// one agent. Every other terminal made for it and not closed is asked of too, `terminal`,
    /// the one it starts on, aside: a start before that a daemon never saw through may have
    /// spawned a holder that answers late.
    async fn refuse_unless_gone(
        &self,
        agent: &AgentId,
        lost: Option<Recorded>,
        terminal: &TerminalId,
    ) -> Result<(), Failed> {
        let lost = lost.ok_or(Failed::Unlocated)?;
        if !self.deps.terminals.gone(&lost).await {
            return Err(Failed::Exists(lost.terminal_id));
        }
        let id = agent.as_str().to_owned();
        let rows = self
            .write(move |w| Ok(w.reads().agent_terminals(&id)?))
            .await
            .map_err(|err| Failed::Terminal(TerminalError::Other(err.to_string())))?;
        for row in rows {
            let Some(id) = row.terminal_id.clone() else {
                continue;
            };
            if &id == terminal || id == lost.terminal_id {
                continue;
            }
            if let Some(at) = recorded(&row) {
                if !self.deps.terminals.gone(&at).await {
                    return Err(Failed::Exists(id));
                }
            } else if !self.unstarted(&id).await {
                return Err(Failed::Starting(id));
            }
        }
        Ok(())
    }

    /// The launcher's model, for an agent on another computer that begins a session with none
    /// recorded, as one whose launch picked a session has: that one kept its own.
    fn model_there(&self, again: &Again<'_>) -> Option<ModelName> {
        let launch = again.launch;
        if again.session.is_some() || launch.remote.is_none() {
            return None;
        }
        let found = self.launcher(launch.launcher.as_ref(), launch.harness);
        found.ok().flatten()?.model
    }

    /// The harness's command to start the agent on its session, or on a fresh one, and the new
    /// token it starts with.
    async fn command_for(&self, agent: &AgentId, again: Again<'_>) -> Result<Command, Failed> {
        let server = again.launch.server();
        let harness = self.deps.harnesses.at(&server).ok_or_else(|| {
            Failed::Harness(LaunchError::Unavailable(format!(
                "this environment cannot run {server}"
            )))
        })?;
        self.installed(&server).map_err(Failed::Unfound)?;
        let model = again.launch.model.clone();
        let model = model.or_else(|| self.model_there(&again));
        let instructions_changed =
            again.launch.prompt_hash.as_deref() != Some(again.prompt.hash.as_str());
        let (instructions, instructions_file) = again.prompt.handed(again.prompt_file);
        let folder = self
            .folder_beyond(&again.launch.project)
            .await
            .map_err(|err| Failed::Harness(LaunchError::Unavailable(err.to_string())))?;
        let skills = self
            .skills_of(agent, harness, again.launcher.is_some())
            .await;
        let request = LaunchRequest {
            cwd: again.launch.cwd.clone(),
            theme: Some(again.drawn.look),
            instructions_changed,
            instructions,
            instructions_file,
            name: again.launch.name.clone().filter(|name| !name.is_empty()),
            compact_window_tokens: again.launch.compact_window_tokens.map(u64::from),
            model,
            effort: again.launch.effort.clone(),
            permission_mode: again.launch.permission_mode,
            agent: Some(agent.clone()),
            launcher: again.launcher,
            folder,
            // Without a session to go on with it begins one, whichever its launch picked.
            remote: again.launch.remote.clone().map(|work| RemoteWork {
                session: None,
                ..work
            }),
            skills,
        };
        reach_through(&request, again.channel)
            .await
            .map_err(Failed::Harness)?;
        if again.session.is_some() {
            self.deps.hooks.releases.settled(&server).await;
        }
        let channel = again.channel.map(|c| c as &dyn ChannelPort);
        let start = || match again.session {
            Some(session) => harness.resume(&request, session, channel).ok_or_else(|| {
                Failed::Harness(LaunchError::Refused(
                    "its harness starts no session again".to_owned(),
                ))
            }),
            None => Ok(harness.launch(&request, channel)),
        };
        let LaunchSpec {
            argv,
            env,
            theme,
            session,
            model,
        } = once_unloaded(start).await?;
        let session = session.map(|session| ExternalRef {
            environment_id: again.environment,
            kind: session.kind,
            id: session.id,
        });
        let token = match self.deps.tokens.mint(agent).await {
            Ok(token) => token,
            Err(err) => {
                self.unused(&again.launch.server(), session);
                return Err(Failed::Token(err.to_string()));
            }
        };
        let (argv, env) = self.process_of(agent, &token.file, argv, env);
        Ok(Command {
            argv,
            env,
            theme,
            session,
            model,
            token,
        })
    }
}

/// Refuses to start `agent` again on a session another agent holds, for a harness whose sessions
/// are one agent's at a time. It reads in the transaction that records the start requested, so
/// the agent that was found holding the session is the one holding it when the start is recorded.
fn refuse_taken(
    w: &StoreWriter<'_>,
    agent: &AgentId,
    session: Option<&ExternalRef>,
    held_alone: bool,
    instead: &str,
) -> Result<(), AgentError> {
    let Some(session) = session.filter(|_| held_alone) else {
        return Ok(());
    };
    let others: Vec<String> = w
        .reads()
        .session_holders(session)?
        .into_iter()
        .filter(|holder| holder != agent.as_str())
        .collect();
    if others.is_empty() {
        return Ok(());
    }
    Err(AgentError::SessionTaken(format!(
        "agent {agent} can't resume session {}: {} is on it too{instead}",
        session.id,
        others.join(", ")
    )))
}

/// Refused: the agent has no terminal recorded to start it again from.
fn no_terminal(id: &str) -> AgentError {
    AgentError::Conflict(format!("agent {id} has no terminal recorded"))
}

/// The harness session `launch` was last on.
fn session_of(launch: &AgentLaunch) -> Option<String> {
    let session = launch.external_ref.as_ref()?;
    Some(session.id.clone())
}

#[cfg(test)]
pub(crate) mod tests {
    use std::convert::Infallible;
    use std::sync::{Arc, Mutex};

    use bazhen_harness::LaunchError;
    use bazhen_protocol::agent_events::{AgentExited, AgentReady, ReadySign};
    use bazhen_protocol::agents::{
        Activity, ActivitySource, ExitStatus, LaunchAgentRequest, LaunchInstructions,
        PermissionMode, RemoteStart,
    };
    use bazhen_protocol::names::{Effort, ModelName};

    use super::*;
    use crate::agents::elsewhere::tests::{beside_devbox, finding, found_there, through_devbox};
    use crate::agents::testing::{
        try_ended, try_exited, try_exited_on, try_launched_on, try_lost, try_lost_on, try_told,
    };
    use crate::agents::tests::{
        ASK_THEM, Fixture, MISSING, RESTART_IT, START_IT, UNFOUND, WORK, behind_gateway, gateway,
        gateway_digest, no_claude, request, stubbed, through_gateway,
    };
    use crate::agents_testing::fake::Acts as _;
    use crate::agents_testing::runtime;
    use crate::agents_testing::stub_harness::{STUB_RESUME_ARGV, STUB_SESSION, StubHarness, pull};
    use crate::launchers::Launchers;
    use crate::promised::{AlsoTold, AlsoToldOf};
    use crate::writer::Writer;

    /// An agent launched on `stub` as terminals look light, which it draws dark, whose process
    /// has since exited; and its generation.
    pub(crate) fn exited(stub: &StubHarness) -> (Fixture, AgentId, u64) {
        try_exited(stub).unwrap()
    }

    /// An agent launched on `f` whose process has since exited, as `exited`; and its generation.
    pub(crate) fn exited_on(f: Fixture) -> (Fixture, AgentId, u64) {
        try_exited_on(f).unwrap()
    }

    /// The same as `exited`, but its terminal has since been lost.
    pub(crate) fn lost(stub: &StubHarness) -> (Fixture, AgentId, u64) {
        try_lost(stub).unwrap()
    }

    /// The same, on `f`.
    fn lost_on(f: Fixture) -> (Fixture, AgentId, u64) {
        try_lost_on(f).unwrap()
    }

    /// `agent` recorded as `change` says its terminal ended; with its generation.
    fn ended(f: Fixture, agent: AgentId, change: AgentChange) -> (Fixture, AgentId, u64) {
        try_ended(f, agent, change).unwrap()
    }

    /// Records `change` of `agent`, as the daemon hears it.
    async fn told(f: &Fixture, agent: &AgentId, change: AgentChange) {
        try_told(f, agent, change).await.unwrap();
    }

    fn launched_on(f: Fixture) -> (Fixture, AgentId) {
        try_launched_on(f).unwrap()
    }

    fn found(f: &Fixture, agent: &AgentId) -> bazhen_store::AgentTerminal {
        f.store
            .reader()
            .unwrap()
            .reads()
            .agent_terminal(agent.as_str())
            .unwrap()
            .unwrap()
    }

    fn respawning(key: &str, generation: u64) -> RespawnAgentRequest {
        RespawnAgentRequest {
            idempotency_key: key.to_owned(),
            generation,
            launcher_digest: None,
        }
    }

    /// What each call of `replaced` was given, with the last event recorded when it was.
    type Calls = Arc<Mutex<Vec<(AgentId, Option<String>)>>>;

    /// A `replaced` that records each call into `calls`.
    fn recording(
        f: &Fixture,
        calls: &Calls,
    ) -> impl FnOnce(AgentId) -> BoxFuture<'static, ()> + Send + use<> {
        let (store, calls) = (f.store.clone(), Arc::clone(calls));
        move |agent| {
            Box::pin(async move {
                let reader = store.reader().unwrap();
                let last = reader
                    .reads()
                    .events(0, 1000)
                    .unwrap()
                    .pop()
                    .map(|e| e.kind);
                calls.lock().unwrap().push((agent, last));
            })
        }
    }

    fn respawned(f: &Fixture) -> Vec<(String, Restart)> {
        let mut respawned = Vec::new();
        f.fake()
            .set(|state| respawned = std::mem::take(&mut state.respawned));
        respawned
    }

    /// An agent launched on `f`, its harness up and last reported `doing`; and its generation.
    fn running_on(f: Fixture, doing: Option<ActivityValue>) -> (Fixture, AgentId, u64) {
        running(launched_on(f), doing)
    }

    /// The same, of an `agent` launched already.
    fn running(
        (f, agent): (Fixture, AgentId),
        doing: Option<ActivityValue>,
    ) -> (Fixture, AgentId, u64) {
        let ready = AgentChange::Ready(AgentReady {
            sign: ReadySign::ClaudeHook,
        });
        let (f, agent, generation) = ended(f, agent, ready);
        if let Some(value) = doing {
            let activity = Activity {
                value,
                source: ActivitySource::Native,
                confidence: 1.0,
                observed_at: "2026-12-26T10:00:00.000Z".to_owned(),
                detail: None,
                resets_at: None,
            };
            runtime().block_on(told(&f, &agent, AgentChange::Activity(activity)));
        }
        (f, agent, generation)
    }

    fn restarting(key: &str, generation: u64) -> RestartAgentRequest {
        RestartAgentRequest {
            idempotency_key: key.to_owned(),
            generation,
            launcher_digest: None,
            confirm_busy: None,
        }
    }

    /// Waits until an agent is recorded signalled once more than the `before` times it was, which
    /// it is once its program was asked to end.
    async fn asked_to_end(f: &Fixture, before: usize) {
        let mut committed = f.store.committed();
        while f.fake_signalled().len() <= before || f.last_of("agent.signalled").is_none() {
            committed.changed().await.unwrap();
        }
    }

    /// `agent`'s program ends, and `then` is recorded of it in its turn, as the watch records an
    /// exit.
    async fn ends(f: &Fixture, agent: &AgentId, then: AgentChange) {
        f.fake_exit_unseen(&f.terminal_of(agent.as_str()));
        let _turn = f.agents.deps.turns.take(agent.as_str()).await;
        told(f, agent, then).await;
    }

    /// What a restart of `agent` answers, its program ending as `then` says once it is asked to.
    fn restarted(
        f: &Fixture,
        agent: &AgentId,
        req: &RestartAgentRequest,
        then: AgentChange,
    ) -> Result<AgentCommandResponse, AgentError> {
        let (calls, before) = (Calls::default(), f.fake_signalled().len());
        runtime().block_on(async {
            let restart = f
                .agents
                .restart(agent.as_str(), req, None, recording(f, &calls));
            let ending = async {
                asked_to_end(f, before).await;
                ends(f, agent, then).await;
            };
            let mut restart = std::pin::pin!(restart);
            tokio::select! {
                answer = &mut restart => return answer,
                () = ending => {}
            }
            restart.await
        })
    }

    fn unknown_exit() -> AgentChange {
        AgentChange::Exited(AgentExited {
            exit: ExitStatus::Unknown,
        })
    }

    #[test]
    fn restarts_a_running_agent_on_its_session_in_its_terminal_once_its_program_has_ended() {
        let stub = StubHarness::new(pull()).resuming();
        let (f, agent, generation) = running_on(stubbed(&stub), Some(ActivityValue::Idle));
        let terminal = f.terminal_of(agent.as_str());
        let before = f.types().len();
        f.looks(TuiTheme::Light);
        let req = restarting("r-1", generation);
        let [first, again] = [(); 2].map(|()| restarted(&f, &agent, &req, unknown_exit()));
        let now = found(&f, &agent);
        let started: Vec<(String, Vec<String>, u64)> = respawned(&f)
            .into_iter()
            .map(|(terminal, restart)| (terminal, restart.argv, restart.generation))
            .collect();
        let asked: Vec<Option<TuiTheme>> = stub
            .resumes_asked
            .lock()
            .unwrap()
            .iter()
            .map(|(request, _)| request.theme)
            .collect();
        let mut argv: Vec<String> = STUB_RESUME_ARGV.map(str::to_owned).to_vec();
        argv.push(STUB_SESSION.to_owned());
        assert_eq!(
            (
                f.types().split_off(before),
                first.as_ref().map(|first| first.event_ids.len()),
                first == again,
                f.fake_signalled(),
                started,
                asked,
                (now.state, now.generation),
            ),
            (
                [
                    "agent.signalled",
                    "agent.exited",
                    "agent.respawn_requested",
                    "agent.respawned"
                ]
                .map(str::to_owned)
                .to_vec(),
                Ok(3),
                true,
                vec![(terminal.clone(), Signal::Sigterm)],
                vec![(terminal, argv, generation + 1)],
                vec![Some(TuiTheme::Light)],
                (AgentState::Starting, Some(generation + 1)),
            )
        );
    }

    /// An agent on `stub` through `devbox`, on another computer, last reported `doing`.
    fn elsewhere(
        stub: &StubHarness,
        session: Option<&str>,
        doing: Option<ActivityValue>,
    ) -> (Fixture, AgentId, u64) {
        let f = beside_devbox(stub);
        let req = LaunchAgentRequest {
            remote: session.map(|id| RemoteStart {
                folder: None,
                session: Some(id.to_owned()),
            }),
            ..through_devbox("k-1")
        };
        let agent = runtime().block_on(f.launch(req)).unwrap().agent_id;
        running((f, agent), doing)
    }

    #[test]
    fn restarts_one_on_another_computer_at_work_unasked_as_that_goes_on_there() {
        for doing in [ActivityValue::Working, ActivityValue::Unknown] {
            let stub = finding(found_there());
            let (f, agent, generation) = elsewhere(&stub, Some("ses_1"), Some(doing));
            let looked = stub.looks.lock().unwrap().len();
            let req = restarting("r-1", generation);
            restarted(&f, &agent, &req, unknown_exit()).unwrap();
            let resumed = stub.resumes_asked.lock().unwrap();
            let [(request, session)] = resumed.as_slice() else {
                panic!("not resumed once: {resumed:?}");
            };
            let folder = request.remote.as_ref().map(|work| work.folder.as_str());
            assert_eq!(
                (session.id.as_str(), folder),
                ("ses_1", Some("/work/app/web"))
            );
            let looks = stub.looks.lock().unwrap().len();
            assert_eq!(looks, looked, "its computer may be away");
        }
    }

    #[test]
    fn a_fresh_relaunch_leaves_the_session_picked_elsewhere_and_begins_on_the_launchers_model() {
        let stub = finding(found_there());
        let (f, agent, _) = elsewhere(&stub, Some("ses_1"), None);
        f.fake().gone(&f.terminal_of(agent.as_str()));
        let (f, agent, generation) = ended(f, agent, AgentChange::Lost);
        let req = relaunching("r-1", generation, Some(true));
        let calls = Calls::default();
        let relaunch = f
            .agents
            .relaunch(agent.as_str(), &req, None, recording(&f, &calls));
        runtime().block_on(relaunch).unwrap();
        let (f, agent, generation) = running((f, agent), None);
        restarted(&f, &agent, &restarting("r-2", generation), unknown_exit()).unwrap();
        let launches = stub.launches.lock().unwrap();
        let begun = launches.iter().map(|asked| {
            let picked = asked.remote.as_ref()?.session.as_deref();
            Some((picked, asked.model.as_ref().map(ModelName::as_str)))
        });
        let fresh = Some((None, Some("maker/big")));
        assert_eq!(
            begun.collect::<Vec<_>>(),
            [Some((Some("ses_1"), None)), fresh, fresh]
        );
        assert_eq!(stub.resumes_asked.lock().unwrap().len(), 0);
    }

    #[test]
    fn starts_one_again_whose_session_on_another_computer_was_never_made() {
        let stub = finding(found_there());
        let (f, agent, generation) = elsewhere(&stub, None, None);
        restarted(&f, &agent, &restarting("r-1", generation), unknown_exit()).unwrap();
        let launches = stub.launches.lock().unwrap();
        let started: Vec<_> = launches.iter().map(|asked| asked.remote.clone()).collect();
        let work = Some(RemoteWork {
            folder: "/work/app".to_owned(),
            on: Some("a".to_owned()),
            session: None,
        });
        assert_eq!(started, [work.clone(), work]);
        assert_eq!(stub.resumes_asked.lock().unwrap().len(), 0);
    }

    #[test]
    fn an_agent_in_ask_restarts_one_on_another_computer_nobody_was_shown() {
        let stub = finding(found_there());
        let f = beside_devbox(&stub);
        let digest = through_devbox("k-0").launcher_digest.unwrap();
        let by = LaunchAgentRequest {
            permission_mode: Some(PermissionMode::Ask),
            ..request("by")
        };
        let by = runtime().block_on(f.launch(by)).unwrap().agent_id;
        let asked = LaunchAgentRequest {
            remote: Some(RemoteStart {
                folder: None,
                session: Some("ses_1".to_owned()),
            }),
            launcher_digest: None,
            ..through_devbox("k-1")
        };
        let agent = runtime()
            .block_on(f.agents.launch_by(&asked, &by))
            .unwrap()
            .agent_id;
        let (f, agent, generation) = running((f, agent), None);
        let started = f
            .store
            .reader()
            .unwrap()
            .reads()
            .person_started_launcher(&digest);
        assert!(!started.unwrap(), "nobody was shown the launcher");
        let req = restarting("r-1", generation);
        let (calls, before) = (Calls::default(), f.fake_signalled().len());
        let restarted = runtime().block_on(async {
            let restart = f
                .agents
                .restart(agent.as_str(), &req, Some(&by), recording(&f, &calls));
            let ending = async {
                asked_to_end(&f, before).await;
                ends(&f, &agent, unknown_exit()).await;
            };
            let mut restart = std::pin::pin!(restart);
            tokio::select! {
                answer = &mut restart => return answer,
                () = ending => {}
            }
            restart.await
        });
        assert!(restarted.is_ok(), "{restarted:?}");
        assert_eq!(stub.resumes_asked.lock().unwrap().len(), 1);
    }

    #[test]
    fn restarts_an_agent_at_work_or_that_may_be_only_once_that_is_confirmed() {
        let refused = |doing: Option<ActivityValue>| {
            let stub = StubHarness::new(pull()).resuming();
            let (f, agent, generation) = running_on(stubbed(&stub), doing);
            let before = f.types().len();
            let req = restarting("r-1", generation);
            let refused = restarted(&f, &agent, &req, unknown_exit()).err();
            if refused.is_some() {
                assert_eq!((f.types().len(), f.fake_signalled()), (before, Vec::new()));
                let confirmed = RestartAgentRequest {
                    confirm_busy: Some(true),
                    ..restarting("r-2", generation)
                };
                restarted(&f, &agent, &confirmed, unknown_exit()).unwrap();
            }
            assert_eq!(respawned(&f).len(), 1);
            refused.map(|why| {
                assert!(matches!(why, AgentError::AtWork(_)), "{why:?}");
                why.to_string().replace(agent.as_str(), "it")
            })
        };
        let says = |what: &str| Some(what.to_owned());
        assert_eq!(
            [
                None,
                Some(ActivityValue::Unknown),
                Some(ActivityValue::Working),
                Some(ActivityValue::NeedsApproval),
                Some(ActivityValue::WaitingInput),
                Some(ActivityValue::Idle),
                Some(ActivityValue::Done),
                Some(ActivityValue::Failed),
                Some(ActivityValue::Limited),
            ]
            .map(refused),
            [
                says(
                    "agent it may be at work, which Bazhen can't tell: what it may be doing stops if it is restarted"
                ),
                says(
                    "agent it may be at work, which Bazhen can't tell: what it may be doing stops if it is restarted"
                ),
                says("agent it is at work: what it is doing stops if it is restarted"),
                says(
                    "agent it is at work: what it is doing stops if it is restarted, and the permission it asks for goes with it"
                ),
                says(
                    "agent it is at work: what it is doing stops if it is restarted, and the question it asks goes with it"
                ),
                None,
                None,
                None,
                None,
            ]
        );
    }

    /// Binds both agents to one session, as only a store written to otherwise holds them.
    fn bound_alike(f: &Fixture, agents: [&AgentId; 2]) {
        let bound = agents.map(ToString::to_string);
        runtime()
            .block_on(f.store.run(move |store| {
                store.write(|w| {
                    for id in &bound {
                        w.connection().execute(
                            "UPDATE agent_sessions SET external_ref =
                               json_set(external_ref, '$.id', 't-1')
                             WHERE id = ?",
                            [id],
                        )?;
                    }
                    Ok::<_, rusqlite::Error>(())
                })
            }))
            .unwrap()
            .unwrap();
    }

    #[test]
    fn refuses_a_restart_whose_start_would_be_refused_leaving_the_agent_running() {
        let idle = Some(ActivityValue::Idle);
        let refused = |(f, agent, generation): (Fixture, AgentId, u64), shown| {
            let before = f.types();
            let req = RestartAgentRequest {
                launcher_digest: shown,
                ..restarting("r-1", generation)
            };
            let refused = restarted(&f, &agent, &req, unknown_exit()).unwrap_err();
            assert_eq!((f.types(), f.fake_signalled()), (before, Vec::new()));
            refused
        };
        let no_conversation = running_on(stubbed(&StubHarness::new(pull())), idle);
        let f = behind_gateway(&StubHarness::new(pull()).resuming());
        let launched = runtime()
            .block_on(f.launch(through_gateway("k-1")))
            .unwrap();
        let behind = running((f, launched.agent_id), idle);
        let alone = StubHarness::new(pull()).resuming().held_alone();
        let held = running_on(stubbed(&alone), idle);
        let other = runtime()
            .block_on(held.0.launch(request("k-2")))
            .unwrap()
            .agent_id;
        bound_alike(&held.0, [&held.1, &other]);
        let refused = [
            refused(no_conversation, None),
            refused(behind, Some(gateway_digest(&["moved", "claude"]))),
            refused(held, None),
        ];
        assert!(
            matches!(
                refused,
                [
                    AgentError::NotResumable(_),
                    AgentError::LauncherChanged(_),
                    AgentError::SessionTaken(_)
                ]
            ),
            "{refused:?}"
        );
    }

    #[test]
    fn leaves_an_agent_that_doesnt_end_when_asked_running_and_says_so() {
        let stub = StubHarness::new(pull()).resuming();
        let (f, agent, generation) = running_on(stubbed(&stub), Some(ActivityValue::Idle));
        let calls = Calls::default();
        let kept = crate::agents_testing::try_paused()
            .unwrap()
            .block_on(f.agents.restart(
                agent.as_str(),
                &restarting("r-1", generation),
                None,
                recording(&f, &calls),
            ));
        assert_eq!(
            (
                kept.map_err(|err| err.to_string()),
                found(&f, &agent).state,
                f.types().last().cloned(),
                respawned(&f).len(),
            ),
            (
                Err(format!(
                    "agent {agent} was asked to stop and still runs after 10 seconds, so it \
                     wasn't started again"
                )),
                AgentState::Running,
                Some("agent.signalled".to_owned()),
                0,
            )
        );
    }

    #[test]
    fn leaves_an_agent_whose_start_fails_after_its_stop_exited_with_the_reason_recorded() {
        let stub = StubHarness::new(pull()).resuming();
        let (f, agent, generation) = running_on(stubbed(&stub), Some(ActivityValue::Idle));
        f.fake().set(|state| {
            state.respawns_refused = Some(TerminalError::Other("no room for it".to_owned()));
        });
        let req = restarting("r-1", generation);
        let failed = restarted(&f, &agent, &req, unknown_exit());
        let now = found(&f, &agent);
        assert_eq!(
            (
                matches!(failed, Err(AgentError::Unavailable(why)) if why.contains("no room")),
                f.last("agent.respawn_rejected")["detail"].clone(),
                bazhen_core::agent::agent_commands(now.state, now.terminal_state),
                now.generation,
            ),
            (
                true,
                serde_json::json!("no room for it"),
                vec![AgentCommand::Close, AgentCommand::Respawn],
                Some(generation),
            )
        );
    }

    #[test]
    fn starts_no_agent_again_that_was_closed_while_it_ended() {
        let stub = StubHarness::new(pull()).resuming();
        let (f, agent, generation) = running_on(stubbed(&stub), Some(ActivityValue::Idle));
        let req = restarting("r-1", generation);
        let refused = restarted(&f, &agent, &req, AgentChange::Closing);
        assert_eq!(
            (refused, respawned(&f).len()),
            (
                Err(AgentError::Conflict(format!("agent {agent} is closing"))),
                0
            )
        );
    }

    #[test]
    fn answers_a_restart_asked_again_while_it_runs_as_the_first_stopping_the_agent_once() {
        let stub = StubHarness::new(pull()).resuming();
        let (f, agent, generation) = running_on(stubbed(&stub), Some(ActivityValue::Idle));
        let calls = Calls::default();
        let req = restarting("r-1", generation);
        let id = agent.as_str();
        let restarting = format!("restart {id}");
        let (first, again, ()) = runtime().block_on(async {
            let first = f.agents.restart(id, &req, None, recording(&f, &calls));
            let again = async {
                asked_to_end(&f, 0).await;
                f.agents
                    .restart(id, &req, None, recording(&f, &calls))
                    .await
            };
            let ending = async {
                while !f.agents.deps.turns.waiting(&restarting) && f.fake_signalled().len() < 2 {
                    tokio::task::yield_now().await;
                }
                ends(&f, &agent, unknown_exit()).await;
            };
            tokio::join!(first, again, ending)
        });
        assert_eq!(
            (first.is_ok(), first == again, f.fake_signalled().len()),
            (true, true, 1)
        );
    }

    /// The spec a harness answers once it has the session again.
    fn spec() -> LaunchSpec {
        LaunchSpec {
            argv: vec!["codex".to_owned()],
            env: Vec::new(),
            theme: None,
            session: None,
            model: None,
        }
    }

    /// How [`once_unloaded`] ends, and after how long, with its server unloading the session for
    /// `unloads` and answering `then` after.
    fn asked_while_unloading(
        unloads: Duration,
        then: &Result<LaunchSpec, LaunchError>,
    ) -> (Result<LaunchSpec, LaunchError>, Duration) {
        crate::agents_testing::try_paused()
            .unwrap()
            .block_on(async {
                let since = tokio::time::Instant::now();
                let ended = once_unloaded(|| {
                    let answer = if since.elapsed() < unloads {
                        Err(LaunchError::Unloading("still closing".to_owned()))
                    } else {
                        then.clone()
                    };
                    Ok(std::future::ready(answer))
                })
                .await
                .map_err(|failed| match failed {
                    Failed::Harness(err) => err,
                    other => LaunchError::Unavailable(other.detail()),
                });
                (ended, since.elapsed())
            })
    }

    #[test]
    fn asks_for_a_session_again_until_its_server_has_unloaded_it() {
        let (ended, took) = asked_while_unloading(Duration::from_secs(12), &Ok(spec()));
        assert_eq!((ended, took), (Ok(spec()), Duration::from_secs(12)));
    }

    #[test]
    fn asks_for_a_session_no_more_once_refused_otherwise_or_unloading_too_long() {
        let refused = Err(LaunchError::Refused("no such thread".to_owned()));
        let still = Err(LaunchError::Unloading("still closing".to_owned()));
        assert_eq!(
            [
                asked_while_unloading(Duration::ZERO, &refused),
                asked_while_unloading(Duration::from_secs(2), &refused),
                asked_while_unloading(Duration::from_secs(60), &Ok(spec())),
            ],
            [
                (refused.clone(), Duration::ZERO),
                (refused, Duration::from_secs(2)),
                (still, UNLOADED_WITHIN),
            ]
        );
    }

    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn starts_an_exited_agent_again_on_its_session_at_the_next_generation_waiting_on_its_harness() {
        bazhen_test_signal::require_sandbox().unwrap();
        let stub = StubHarness::new(pull()).resuming().on_model("gpt-5.5");
        let (f, agent, generation) = exited(&stub);
        let terminal = f.terminal_of(agent.as_str());
        let before = f.types().len();
        let calls = Calls::default();
        let id = agent.as_str();
        let [first, again] = [(); 2].map(|()| {
            runtime().block_on(f.agents.respawn(
                id,
                &respawning("r-1", generation),
                None,
                recording(&f, &calls),
            ))
        });
        let now = found(&f, &agent);
        let asked: Vec<Option<TuiTheme>> = stub
            .resumes_asked
            .lock()
            .unwrap()
            .iter()
            .map(|(request, _)| request.theme)
            .collect();
        let started: Vec<(String, Vec<String>, u64, Option<String>)> = respawned(&f)
            .into_iter()
            .map(|(terminal, restart)| {
                let id = restart.env.get("BAZHEN_AGENT_ID").cloned();
                (terminal, restart.argv, restart.generation, id)
            })
            .collect();
        let mut argv: Vec<String> = STUB_RESUME_ARGV.map(str::to_owned).to_vec();
        argv.push(STUB_SESSION.to_owned());
        assert_eq!(
            (
                f.types().split_off(before),
                first.as_ref().map(|first| first.event_ids.len()),
                first == again,
                calls.lock().unwrap().clone(),
                asked,
                started,
                (
                    now.state,
                    now.generation,
                    now.terminal_id.map(|t| t.as_str().to_owned())
                ),
            ),
            (
                vec![
                    "agent.respawn_requested".to_owned(),
                    "agent.respawned".to_owned(),
                    // The model it is on again.
                    "agent.usage".to_owned()
                ],
                Ok(2),
                true,
                vec![(agent.clone(), Some("agent.respawn_requested".to_owned()))],
                vec![Some(TuiTheme::Light)],
                vec![(terminal.clone(), argv, generation + 1, Some(id.to_owned()))],
                (AgentState::Starting, Some(generation + 1), Some(terminal)),
            )
        );
    }

    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn refuses_an_agent_whose_harness_has_no_conversation_to_resume_recording_nothing() {
        bazhen_test_signal::require_sandbox().unwrap();
        let stub = StubHarness::new(pull());
        let (f, agent, generation) = exited(&stub);
        let before = f.types().len();
        let calls = Calls::default();
        let id = agent.as_str();
        let refused = runtime().block_on(f.agents.respawn(
            id,
            &respawning("r-1", generation),
            None,
            recording(&f, &calls),
        ));
        assert_eq!(
            (
                refused,
                f.types().split_off(before),
                calls.lock().unwrap().len(),
                respawned(&f).len(),
                stub.resumes_asked.lock().unwrap().len(),
            ),
            (
                Err(AgentError::NotResumable(format!(
                    "agent {id}'s harness has no conversation of its session to resume yet"
                ))),
                Vec::<String>::new(),
                0,
                0,
                0
            )
        );
    }

    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn rejects_a_respawn_its_runtime_refuses_leaving_the_agent_exited_on_its_terminal() {
        bazhen_test_signal::require_sandbox().unwrap();
        let stub = StubHarness::new(pull()).resuming();
        let (f, agent, generation) = exited(&stub);
        let terminal = f.terminal_of(agent.as_str());
        let before = f.types().len();
        f.fake().set(|state| {
            state.respawns_refused = Some(TerminalError::ProcessState("still running".to_owned()));
        });
        let calls = Calls::default();
        let id = agent.as_str();
        let refused = runtime().block_on(f.agents.respawn(
            id,
            &respawning("r-1", generation),
            None,
            recording(&f, &calls),
        ));
        let now = found(&f, &agent);
        assert_eq!(
            (
                refused,
                f.types().split_off(before),
                f.last_of("agent.respawn_rejected")
                    .map(|p| p["reason"].clone()),
                calls.lock().unwrap().len(),
                (
                    now.state,
                    now.generation,
                    now.terminal_id.map(|t| t.as_str().to_owned())
                ),
            ),
            (
                Err(AgentError::Conflict("still running".to_owned())),
                vec![
                    "agent.respawn_requested".to_owned(),
                    "agent.respawn_rejected".to_owned()
                ],
                Some(serde_json::json!("terminal_changed")),
                1,
                (AgentState::Exited, Some(generation), Some(terminal)),
            )
        );
    }

    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn rejects_a_respawn_its_harness_refuses_as_a_failed_launch_with_its_reason_starting_nothing() {
        bazhen_test_signal::require_sandbox().unwrap();
        let stub = StubHarness::new(pull())
            .resuming()
            .refusing_resumes(LaunchError::Refused("session archived".to_owned()));
        let (f, agent, generation) = exited(&stub);
        let calls = Calls::default();
        let id = agent.as_str();
        let refused = runtime().block_on(f.agents.respawn(
            id,
            &respawning("r-1", generation),
            None,
            recording(&f, &calls),
        ));
        assert_eq!(
            (
                refused,
                f.last_of("agent.respawn_rejected")
                    .map(|p| p["reason"].clone()),
                calls.lock().unwrap().len(),
                respawned(&f).len(),
            ),
            (
                Err(AgentError::HarnessRefused("session archived".to_owned())),
                Some(serde_json::json!("harness_refused")),
                1,
                0,
            )
        );
    }

    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn keeps_the_session_its_tui_moved_to_while_it_started_again() {
        bazhen_test_signal::require_sandbox().unwrap();
        let stub = StubHarness::new(pull()).resuming().on_model("gpt-5.5");
        let (f, agent, generation) = exited(&stub);
        let launch = |f: &Fixture| {
            f.store
                .reader()
                .unwrap()
                .reads()
                .agent_launch(agent.as_str())
                .unwrap()
                .unwrap()
        };
        let moved = ExternalRef {
            id: "moved-session".to_owned(),
            ..launch(&f).external_ref.unwrap()
        };
        let store = f.store.clone();
        let moving = moved.clone();
        // A quick /clear in the new TUI, told while the respawn is under way.
        let replaced = move |agent: AgentId| -> BoxFuture<'static, ()> {
            Box::pin(async move {
                store
                    .run(move |store| {
                        store.write(|w| {
                            w.append(&bazhen_store::NewEvent::Agent {
                                agent,
                                actor: bazhen_store::Actor::System.as_str().to_owned(),
                                change: AgentChange::ExternalRefUpdated(
                                    bazhen_protocol::agent_events::AgentExternalRefUpdated {
                                        external_ref: moving,
                                    },
                                ),
                            })
                        })
                    })
                    .await
                    .unwrap()
                    .unwrap();
            })
        };
        let answer = runtime().block_on(f.agents.respawn(
            agent.as_str(),
            &respawning("r-1", generation),
            None,
            replaced,
        ));
        assert_eq!(
            (
                answer.map(|answer| answer.event_ids.len()),
                launch(&f).external_ref,
                f.last_of("agent.respawned")
                    .map(|p| p["externalRef"]["id"].clone()),
                f.model_of(&agent),
            ),
            (
                Ok(2),
                Some(moved),
                Some(serde_json::json!("moved-session")),
                None
            )
        );
    }

    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn refuses_to_start_an_exited_agent_whose_holder_is_gone_again_until_the_watch_loses_it() {
        bazhen_test_signal::require_sandbox().unwrap();
        let stub = StubHarness::new(pull()).resuming();
        let (f, agent, generation) = exited(&stub);
        let terminal = f.terminal_of(agent.as_str());
        f.fake().gone(&terminal);
        let at = crate::agents_testing::fake::recorded_at(&terminal, generation);
        runtime()
            .block_on(f.agents.observed(crate::terminals::Event::Lost(at)))
            .unwrap();
        let id = agent.as_str();
        let conflicts = |answer: Result<AgentCommandResponse, AgentError>| {
            matches!(answer, Err(AgentError::Conflict(_)))
        };
        let respawned = conflicts(runtime().block_on(f.agents.respawn(
            id,
            &respawning("r-1", generation),
            None,
            recording(&f, &Calls::default()),
        )));
        let relaunched = conflicts(runtime().block_on(f.agents.relaunch(
            id,
            &relaunching("l-1", generation, None),
            None,
            recording(&f, &Calls::default()),
        )));
        let then = found(&f, &agent).state;
        runtime().block_on(f.agents.tick());
        assert_eq!(
            (respawned, relaunched, then, found(&f, &agent).state),
            (true, true, AgentState::Exited, AgentState::Lost)
        );
    }

    fn relaunching(key: &str, generation: u64, fresh: Option<bool>) -> RelaunchAgentRequest {
        RelaunchAgentRequest {
            idempotency_key: key.to_owned(),
            generation,
            fresh,
            launcher_digest: None,
        }
    }

    /// The agent's terminal now, and the command, generation and agent it was created with,
    /// where the runtime created one.
    fn created(f: &Fixture, agent: &AgentId) -> Option<(String, Vec<String>, u64, Option<String>)> {
        let terminal = found(f, agent).terminal_id?.as_str().to_owned();
        let mut spec = None;
        f.fake()
            .set(|state| spec = state.running.get(&terminal).map(|r| r.spec.clone()));
        let spec = spec?;
        let id = spec.env.get("BAZHEN_AGENT_ID").cloned();
        Some((terminal, spec.argv, spec.generation, id))
    }

    #[test]
    fn relaunches_a_lost_agent_on_a_new_terminal_at_the_next_generation_resuming_its_session() {
        let stub = StubHarness::new(pull()).resuming();
        let (f, agent, generation) = lost(&stub);
        let was = f.terminal_of(agent.as_str());
        let before = f.types().len();
        let calls = Calls::default();
        let id = agent.as_str();
        let [first, again] = [(); 2].map(|()| {
            runtime().block_on(f.agents.relaunch(
                id,
                &relaunching("r-1", generation, None),
                None,
                recording(&f, &calls),
            ))
        });
        let now = found(&f, &agent);
        let asked: Vec<Option<TuiTheme>> = stub
            .resumes_asked
            .lock()
            .unwrap()
            .iter()
            .map(|(request, _)| request.theme)
            .collect();
        let started = created(&f, &agent)
            .map(|(terminal, argv, at, as_agent)| (terminal != was, argv, at, as_agent));
        let mut resumed: Vec<String> = STUB_RESUME_ARGV.map(str::to_owned).to_vec();
        resumed.push(STUB_SESSION.to_owned());
        assert_eq!(
            (
                f.types().split_off(before),
                first.as_ref().map(|first| first.event_ids.len()),
                first == again,
                calls.lock().unwrap().clone(),
                asked,
                started,
                (now.state, now.generation),
            ),
            (
                vec![
                    "agent.relaunch_requested".to_owned(),
                    "agent.relaunched".to_owned()
                ],
                Ok(2),
                true,
                vec![(agent.clone(), Some("agent.relaunch_requested".to_owned()))],
                vec![Some(TuiTheme::Light)],
                Some((true, resumed, generation + 1, Some(id.to_owned()))),
                (AgentState::Starting, Some(generation + 1)),
            )
        );
    }

    #[test]
    fn relaunches_nothing_where_its_program_is_missing() {
        let (_bin, env) = no_claude();
        let stub = StubHarness::new(pull()).resuming();
        let unfound = |refused| {
            let (f, agent, generation) = lost(&stub);
            f.agents.in_force().launchers.look_in(&env);
            f.fake().set(|state| state.creates_refused = Some(refused));
            let failed = runtime().block_on(f.agents.relaunch(
                agent.as_str(),
                &relaunching("r-1", generation, None),
                None,
                recording(&f, &Calls::default()),
            ));
            let recorded = f.last("agent.relaunch_rejected")["detail"].to_string();
            [failed.unwrap_err().to_string(), recorded].map(|said| said.contains(UNFOUND))
        };
        assert_eq!(
            [
                unfound(TerminalError::Other("no holder".to_owned())),
                unfound(TerminalError::Gone("no terminal".to_owned())),
            ],
            [[true, true], [true, true]]
        );
    }

    #[test]
    fn tells_an_agent_whose_relaunch_finds_no_program_to_ask_the_person_and_keeps_that() {
        let (_bin, env) = no_claude();
        let stub = StubHarness::new(pull()).resuming();
        let told = |by_agent: bool| {
            let (f, agent, generation) = lost(&stub);
            let by = by_agent.then(|| f.launched_by(None, "k-by"));
            f.agents.in_force().launchers.look_in(&env);
            let failed = runtime().block_on(f.agents.relaunch(
                agent.as_str(),
                &relaunching("r-1", generation, None),
                by.as_ref(),
                recording(&f, &Calls::default()),
            ));
            let kept = f.last("agent.relaunch_rejected")["detail"]
                .as_str()
                .unwrap()
                .to_owned();
            [failed.unwrap_err().to_string(), kept]
                .map(|said| [RESTART_IT, ASK_THEM].map(|end| said.ends_with(end)))
        };
        assert_eq!(
            [told(false), told(true)],
            [
                [[true, false], [false, true]],
                [[false, true], [false, true]],
            ]
        );
    }

    #[test]
    fn tells_an_agent_whose_relaunch_lacks_a_program_of_bazhens_to_ask_the_person_and_keeps_that() {
        let missing = LaunchError::Missing(MISSING.to_owned());
        let stub = StubHarness::new(pull())
            .resuming()
            .refusing_resumes(missing);
        let told = |by_agent: bool| {
            let (f, agent, generation) = lost(&stub);
            let by = by_agent.then(|| f.launched_by(None, "k-by"));
            let failed = runtime().block_on(f.agents.relaunch(
                agent.as_str(),
                &relaunching("r-1", generation, None),
                by.as_ref(),
                recording(&f, &Calls::default()),
            ));
            let kept = f.last("agent.relaunch_rejected")["detail"]
                .as_str()
                .unwrap()
                .to_owned();
            [failed.unwrap_err().to_string(), kept].map(|said| {
                assert!(said.contains(MISSING), "{said}");
                [START_IT, ASK_THEM].map(|end| said.ends_with(end))
            })
        };
        assert_eq!(
            [told(false), told(true)],
            [
                [[true, false], [false, true]],
                [[false, true], [false, true]],
            ]
        );
    }

    #[test]
    fn relaunches_an_agent_at_the_size_it_last_had_and_again_if_lost_before_a_view_opened_it() {
        let stub = StubHarness::new(pull()).resuming();
        let (f, agent, generation) = lost(&stub);
        let terminal = f.terminal_of(agent.as_str());
        runtime()
            .block_on(f.store.run(move |store| {
                store.write(|w| w.note_terminal_size(&terminal, Some(80), Some(24)))
            }))
            .unwrap()
            .unwrap();
        let relaunch = |f: &Fixture, key: &str, generation| {
            runtime()
                .block_on(f.agents.relaunch(
                    agent.as_str(),
                    &relaunching(key, generation, None),
                    None,
                    recording(f, &Calls::default()),
                ))
                .unwrap();
            f.fake().created_at(&f.terminal_of(agent.as_str()))
        };
        let first = relaunch(&f, "r-1", generation);
        f.fake().gone(&f.terminal_of(agent.as_str()));
        let (f, _, generation) = ended(f, agent.clone(), AgentChange::Lost);
        let second = relaunch(&f, "r-2", generation);
        assert_eq!([first, second], [Some((Some(80), Some(24))); 2]);
    }

    #[test]
    fn relaunches_an_agent_no_view_opened_at_the_size_it_was_launched_at() {
        let f = stubbed(&StubHarness::new(pull()).resuming());
        let launch = LaunchAgentRequest {
            cols: Some(132),
            rows: Some(43),
            ..request("k-1")
        };
        let agent = runtime().block_on(f.launch(launch)).unwrap().agent_id;
        f.fake().gone(&f.terminal_of(agent.as_str()));
        let (f, agent, generation) = ended(f, agent, AgentChange::Lost);
        runtime()
            .block_on(f.agents.relaunch(
                agent.as_str(),
                &relaunching("r-1", generation, None),
                None,
                recording(&f, &Calls::default()),
            ))
            .unwrap();
        assert_eq!(
            f.fake().created_at(&f.terminal_of(agent.as_str())),
            Some((Some(132), Some(43)))
        );
    }

    #[test]
    fn relaunches_an_agent_with_the_model_and_mode_it_was_launched_with() {
        let stub = StubHarness::new(pull()).resuming();
        let f = stubbed(&stub);
        let launch = LaunchAgentRequest {
            model: ModelName::parse("opus"),
            permission_mode: Some(PermissionMode::AcceptEdits),
            ..request("k-1")
        };
        let agent = runtime().block_on(f.launch(launch)).unwrap().agent_id;
        f.fake().gone(&f.terminal_of(agent.as_str()));
        let (f, agent, generation) = ended(f, agent, AgentChange::Lost);
        let calls = Calls::default();
        runtime()
            .block_on(f.agents.relaunch(
                agent.as_str(),
                &relaunching("r-1", generation, None),
                None,
                recording(&f, &calls),
            ))
            .unwrap();
        let asked: Vec<_> = stub
            .resumes_asked
            .lock()
            .unwrap()
            .iter()
            .map(|(request, _)| (request.model.clone(), request.permission_mode))
            .collect();
        assert_eq!(
            asked,
            [(ModelName::parse("opus"), Some(PermissionMode::AcceptEdits))]
        );
    }

    #[test]
    fn relaunches_an_agent_at_the_effort_it_was_launched_with_without_checking_it_again() {
        let stub = StubHarness::new(pull()).resuming();
        let f = behind_gateway(&stub);
        let launch = LaunchAgentRequest {
            effort: Effort::parse("high"),
            ..through_gateway("k-1")
        };
        let agent = runtime().block_on(f.launch(launch)).unwrap().agent_id;
        f.fake().gone(&f.terminal_of(agent.as_str()));
        let (f, agent, generation) = ended(f, agent, AgentChange::Lost);
        let calls = Calls::default();
        runtime()
            .block_on(f.agents.relaunch(
                agent.as_str(),
                &relaunching("r-1", generation, None),
                None,
                recording(&f, &calls),
            ))
            .unwrap();
        let asked: Vec<_> = stub
            .resumes_asked
            .lock()
            .unwrap()
            .iter()
            .map(|(request, _)| request.effort.clone())
            .collect();
        assert_eq!(asked, [Effort::parse("high")]);
    }

    /// An agent a person launched through `gateway`, lost since.
    fn lost_behind_gateway(stub: &StubHarness) -> (Fixture, AgentId, u64) {
        let f = behind_gateway(stub);
        let launched = runtime()
            .block_on(f.launch(through_gateway("k-1")))
            .unwrap();
        let agent = launched.agent_id;
        f.fake().gone(&f.terminal_of(agent.as_str()));
        ended(f, agent, AgentChange::Lost)
    }

    #[test]
    fn relaunches_an_agent_through_its_launcher_as_config_has_it_now() {
        let stub = StubHarness::new(pull()).resuming();
        let (f, agent, generation) = lost_behind_gateway(&stub);
        let was = f.last("agent.launched")["launcherDigest"].clone();
        let later = f
            .agents
            .restarted_naming(true, gateway(&["moved", "claude"]));
        runtime()
            .block_on(later.relaunch(
                agent.as_str(),
                &RelaunchAgentRequest {
                    launcher_digest: Some(gateway_digest(&["moved", "claude"])),
                    ..relaunching("r-1", generation, None)
                },
                None,
                recording(&f, &Calls::default()),
            ))
            .unwrap();
        let asked = stub.resumes_asked.lock().unwrap();
        let (request, _) = asked.last().unwrap();
        assert_eq!(
            request.launcher.as_ref().unwrap().command,
            ["moved", "claude"]
        );
        let now = f.last("agent.relaunched")["launcherDigest"].clone();
        assert_ne!(now, was);
        let started = |digest: &serde_json::Value| {
            let reader = f.store.reader().unwrap();
            let digest = digest.as_str().unwrap();
            reader.reads().person_started_launcher(digest).unwrap()
        };
        assert_eq!((started(&now), started(&was)), (true, false));
    }

    #[test]
    fn relaunches_fresh_through_the_agents_launcher() {
        let stub = StubHarness::new(pull());
        let (f, agent, generation) = lost_behind_gateway(&stub);
        runtime()
            .block_on(f.agents.relaunch(
                agent.as_str(),
                &relaunching("r-1", generation, Some(true)),
                None,
                recording(&f, &Calls::default()),
            ))
            .unwrap();
        let launches = stub.launches.lock().unwrap();
        let commands: Vec<_> = launches
            .iter()
            .map(|request| request.launcher.as_ref().unwrap().command.clone())
            .collect();
        assert_eq!(commands, [["wrapper", "claude"], ["wrapper", "claude"]]);
    }

    /// What a start again answers when `gateway` runs `moved claude`, which nobody was shown.
    fn moved_unseen() -> Result<AgentCommandResponse, AgentError> {
        Err(AgentError::LauncherChanged(
            "nothing was started: the launcher gateway runs `moved claude` now, which isn't what \
             you were shown. Start it again if that should run"
                .to_owned(),
        ))
    }

    #[test]
    fn refuses_a_relaunch_through_a_launcher_changed_since_it_was_shown_recording_nothing() {
        for shown in [None, Some(gateway_digest(&["wrapper", "claude"]))] {
            let stub = StubHarness::new(pull()).resuming();
            let (f, agent, generation) = lost_behind_gateway(&stub);
            let later = f
                .agents
                .restarted_naming(true, gateway(&["moved", "claude"]));
            let before = f.types().len();
            let relaunched = runtime().block_on(later.relaunch(
                agent.as_str(),
                &RelaunchAgentRequest {
                    launcher_digest: shown,
                    ..relaunching("r-1", generation, None)
                },
                None,
                recording(&f, &Calls::default()),
            ));
            assert_eq!((relaunched, f.types().len()), (moved_unseen(), before));
            assert_eq!(stub.resumes_asked.lock().unwrap().len(), 0);
        }
    }

    #[test]
    fn relaunches_an_agent_for_another_through_a_launcher_no_person_was_shown_recording_no_digest()
    {
        let stub = StubHarness::new(pull()).resuming();
        let (f, agent, generation) = lost_behind_gateway(&stub);
        let by = f.launched_by(None, "k-2");
        let later = f
            .agents
            .restarted_naming(true, gateway(&["moved", "claude"]));
        runtime()
            .block_on(later.relaunch(
                agent.as_str(),
                &RelaunchAgentRequest {
                    launcher_digest: Some(gateway_digest(&["moved", "claude"])),
                    ..relaunching("r-1", generation, None)
                },
                Some(&by),
                recording(&f, &Calls::default()),
            ))
            .unwrap();
        let asked = stub.resumes_asked.lock().unwrap();
        let (request, _) = asked.last().unwrap();
        assert_eq!(
            request.launcher.as_ref().unwrap().command,
            ["moved", "claude"]
        );
        assert_eq!(f.last("agent.relaunched").get("launcherDigest"), None);
    }

    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn refuses_a_respawn_through_a_launcher_changed_since_it_was_shown_recording_nothing() {
        bazhen_test_signal::require_sandbox().unwrap();
        for shown in [None, Some(gateway_digest(&["wrapper", "claude"]))] {
            let stub = StubHarness::new(pull()).resuming();
            let f = behind_gateway(&stub);
            let launched = runtime()
                .block_on(f.launch(through_gateway("k-1")))
                .unwrap();
            let exit = AgentChange::Exited(AgentExited {
                exit: ExitStatus::Unknown,
            });
            let (f, agent, generation) = ended(f, launched.agent_id, exit);
            let later = f
                .agents
                .restarted_naming(true, gateway(&["moved", "claude"]));
            let before = f.types().len();
            let respawned = runtime().block_on(later.respawn(
                agent.as_str(),
                &RespawnAgentRequest {
                    launcher_digest: shown,
                    ..respawning("r-1", generation)
                },
                None,
                recording(&f, &Calls::default()),
            ));
            assert_eq!((respawned, f.types().len()), (moved_unseen(), before));
            assert_eq!(stub.resumes_asked.lock().unwrap().len(), 0);
        }
    }

    #[test]
    fn refuses_to_relaunch_an_agent_whose_launcher_is_gone_recording_nothing() {
        let stub = StubHarness::new(pull()).resuming();
        let (f, agent, generation) = lost_behind_gateway(&stub);
        let before = f.types().len();
        let later = f.agents.restarted_naming(true, Launchers::default());
        let id = agent.as_str();
        let refused = runtime().block_on(later.relaunch(
            id,
            &relaunching("r-1", generation, Some(true)),
            None,
            recording(&f, &Calls::default()),
        ));
        assert_eq!(
            (refused, f.types().len()),
            (
                Err(AgentError::Conflict(format!(
                    "agent {id} can't be started again: config.toml names no launcher gateway: \
                     add it there, then run `bazhen config apply`"
                ))),
                before
            )
        );
        assert!(stub.launches.lock().unwrap().len() == 1, "no plain start");
    }

    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn respawns_an_agent_through_its_launcher_recording_what_the_person_started() {
        bazhen_test_signal::require_sandbox().unwrap();
        let stub = StubHarness::new(pull()).resuming();
        let f = behind_gateway(&stub);
        let launched = runtime()
            .block_on(f.launch(through_gateway("k-1")))
            .unwrap();
        f.fake_exit_unseen(&f.terminal_of(launched.agent_id.as_str()));
        let exit = AgentChange::Exited(AgentExited {
            exit: ExitStatus::Unknown,
        });
        let (f, agent, generation) = ended(f, launched.agent_id, exit);
        runtime()
            .block_on(f.agents.respawn(
                agent.as_str(),
                &respawning("r-1", generation),
                None,
                recording(&f, &Calls::default()),
            ))
            .unwrap();
        let asked = stub.resumes_asked.lock().unwrap();
        let (request, _) = asked.last().unwrap();
        assert_eq!(
            request.launcher.as_ref().unwrap().command,
            ["wrapper", "claude"]
        );
        assert_eq!(
            f.last("agent.respawned")["launcherDigest"],
            f.last("agent.launched")["launcherDigest"]
        );
    }

    #[test]
    fn relaunches_a_lost_agent_its_harness_cant_resume_on_a_fresh_session_when_asked() {
        let stub = StubHarness::new(pull());
        let (f, agent, generation) = lost(&stub);
        let launched = f.fake().spec_of(&f.terminal_of(agent.as_str())).argv;
        let id = agent.as_str();
        let answer = runtime().block_on(f.agents.relaunch(
            id,
            &relaunching("r-1", generation, Some(true)),
            None,
            recording(&f, &Calls::default()),
        ));
        let started = created(&f, &agent).map(|(_, argv, at, _)| (argv == launched, at));
        assert_eq!(
            (
                answer.map(|answer| answer.event_ids.len()),
                stub.launches.lock().unwrap().len(),
                stub.resumes_asked.lock().unwrap().len(),
                started,
            ),
            (Ok(2), 2, 0, Some((true, generation + 1)))
        );
    }

    #[test]
    fn refuses_to_relaunch_an_agent_with_no_session_recording_nothing() {
        let stub = StubHarness::new(pull()).resuming();
        let (f, agent, generation) = lost(&stub);
        let unbound = agent.as_str().to_owned();
        runtime()
            .block_on(f.store.run(move |store| {
                store.write(|w| {
                    w.connection().execute(
                        "UPDATE agent_sessions SET external_ref = NULL WHERE id = ?",
                        [unbound],
                    )?;
                    Ok::<_, rusqlite::Error>(())
                })
            }))
            .unwrap()
            .unwrap();
        let before = f.types().len();
        let id = agent.as_str();
        let refused = runtime().block_on(f.agents.relaunch(
            id,
            &relaunching("r-1", generation, None),
            None,
            recording(&f, &Calls::default()),
        ));
        assert_eq!(
            (refused, f.types().len(), found(&f, &agent).state),
            (
                Err(AgentError::NotResumable(format!(
                    "agent {id} has no session to resume; relaunch it fresh to start it on a new session"
                ))),
                before,
                AgentState::Lost
            )
        );
    }

    #[test]
    fn refuses_to_relaunch_an_agent_whose_harness_has_no_conversation_to_resume_recording_nothing()
    {
        let stub = StubHarness::new(pull());
        let (f, agent, generation) = lost(&stub);
        let before = f.types().len();
        let calls = Calls::default();
        let id = agent.as_str();
        let refused = runtime().block_on(f.agents.relaunch(
            id,
            &relaunching("r-1", generation, None),
            None,
            recording(&f, &calls),
        ));
        assert_eq!(
            (
                refused,
                f.types().len(),
                calls.lock().unwrap().len(),
                found(&f, &agent).state
            ),
            (
                Err(AgentError::NotResumable(format!(
                    "agent {id}'s harness has no conversation of its session to resume yet; relaunch it fresh to start it on a new session"
                ))),
                before,
                0,
                AgentState::Lost
            )
        );
    }

    #[test]
    fn refuses_a_relaunch_past_the_budget_recording_nothing() {
        let stub = StubHarness::new(pull()).resuming();
        let (f, agent, generation) = lost_on(crate::agents::tests::setup_with(
            crate::agents::tests::Setup {
                harnesses: stub.served_as(bazhen_protocol::agents::HarnessId::ClaudeCode),
                max: 1,
                ..crate::agents::tests::Setup::default()
            },
        ));
        // The one slot, which the lost terminal gave up, taken by another agent.
        runtime().block_on(f.launch(request("k-2"))).unwrap();
        let before = f.types().len();
        let refused = runtime().block_on(f.agents.relaunch(
            agent.as_str(),
            &relaunching("r-1", generation, None),
            None,
            recording(&f, &Calls::default()),
        ));
        assert!(matches!(refused, Err(AgentError::Limit(_))), "{refused:?}");
        assert_eq!(f.types().len(), before);
    }

    /// What a relaunch of a lost agent did.
    struct Beside {
        answer: Result<AgentCommandResponse, AgentError>,
        id: String,
        /// The terminal it was lost on.
        was: String,
        /// The events it recorded, the agent's state, whether it is still on the terminal it
        /// was lost on, and the state its new terminal was left in.
        after: (
            Vec<String>,
            AgentState,
            bool,
            Option<bazhen_protocol::shells::TerminalState>,
        ),
    }

    /// A relaunch of a lost agent, once `prepare` was given the fixture and its old terminal.
    fn relaunched_beside(prepare: impl FnOnce(&Fixture, &str)) -> Beside {
        let stub = StubHarness::new(pull()).resuming();
        let (f, agent, generation) = lost(&stub);
        let was = f.terminal_of(agent.as_str());
        prepare(&f, &was);
        let before = f.types().len();
        let answer = runtime().block_on(f.agents.relaunch(
            agent.as_str(),
            &relaunching("r-1", generation, None),
            None,
            recording(&f, &Calls::default()),
        ));
        let now = found(&f, &agent);
        let new = f
            .last_of("agent.relaunch_requested")
            .and_then(|p| p["terminalId"].as_str().map(str::to_owned))
            .and_then(|new| {
                f.store
                    .reader()
                    .unwrap()
                    .reads()
                    .terminal_state(&new)
                    .unwrap()
            });
        Beside {
            answer,
            id: agent.as_str().to_owned(),
            after: (
                f.types().split_off(before),
                now.state,
                now.terminal_id.is_some_and(|t| t.as_str() == was),
                new,
            ),
            was,
        }
    }

    /// Requested then rejected, the agent lost on its old terminal, the new one failed.
    fn rejected() -> (
        Vec<String>,
        AgentState,
        bool,
        Option<bazhen_protocol::shells::TerminalState>,
    ) {
        (
            vec![
                "agent.relaunch_requested".to_owned(),
                "agent.relaunch_rejected".to_owned(),
            ],
            AgentState::Lost,
            true,
            Some(bazhen_protocol::shells::TerminalState::Failed),
        )
    }

    #[test]
    fn refuses_a_relaunch_while_the_lost_terminal_isnt_proved_gone() {
        let Beside {
            answer,
            id,
            was,
            after,
        } = relaunched_beside(|f, was| {
            f.fake().set(|state| {
                state.unproven.insert(was.to_owned());
            });
        });
        assert_eq!(
            (answer, after),
            (
                Err(AgentError::Conflict(format!(
                    "agent {id} already has a terminal: {was} isn't proved gone"
                ))),
                rejected()
            )
        );
    }

    #[test]
    fn refuses_a_relaunch_while_a_terminal_an_earlier_one_asked_for_may_yet_start() {
        let stub = StubHarness::new(pull()).resuming();
        let (f, agent, generation) = lost(&stub);
        let relaunch = |key: &str| {
            runtime().block_on(f.agents.relaunch(
                agent.as_str(),
                &relaunching(key, generation, None),
                None,
                recording(&f, &Calls::default()),
            ))
        };
        f.fake().set(|state| {
            state.creates_refused = Some(crate::terminals::fake::refused());
            state.hello_margin = std::time::Duration::from_secs(3600);
        });
        let refused_create = relaunch("r-1");
        let asked = f
            .last("agent.relaunch_requested")
            .get("terminalId")
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned)
            .unwrap();
        f.fake().set(|state| state.creates_refused = None);
        let while_it_may_start = relaunch("r-2");
        f.fake()
            .set(|state| state.hello_margin = std::time::Duration::ZERO);
        let once_it_cant = relaunch("r-3").map(|_| ());
        assert_eq!(
            (refused_create.is_err(), while_it_may_start, once_it_cant),
            (
                true,
                Err(AgentError::Conflict(format!(
                    "agent {agent} already has a terminal: {asked} may still be starting; try \
                     again shortly"
                ))),
                Ok(())
            )
        );
    }

    #[test]
    fn refuses_a_relaunch_when_no_runtime_confirmed_where_the_lost_terminal_ran() {
        let Beside {
            answer, id, after, ..
        } = relaunched_beside(|f, was| {
            let was = was.to_owned();
            runtime()
                .block_on(f.store.run(move |store| {
                    store.write(|w| {
                        w.connection()
                            .execute("UPDATE terminals SET locator = NULL WHERE id = ?", [was])?;
                        Ok::<_, rusqlite::Error>(())
                    })
                }))
                .unwrap()
                .unwrap();
        });
        assert_eq!(
            (answer, after),
            (
                Err(AgentError::Unavailable(format!(
                    "agent {id} could not be started again: no runtime confirmed where its last terminal ran, so nothing proves it gone"
                ))),
                rejected()
            )
        );
    }

    #[test]
    fn refuses_a_relaunch_onto_a_session_another_agent_holds_naming_a_fresh_one_recording_nothing()
    {
        let stub = StubHarness::new(pull()).resuming().held_alone();
        let (f, agent, generation) = lost(&stub);
        let other = runtime()
            .block_on(f.launch(request("k-2")))
            .unwrap()
            .agent_id;
        bound_alike(&f, [&agent, &other]);
        let before = f.types().len();
        let id = agent.as_str();
        let refused = runtime().block_on(f.agents.relaunch(
            id,
            &relaunching("l-1", generation, None),
            None,
            recording(&f, &Calls::default()),
        ));
        assert_eq!(
            (refused, f.types().len(), found(&f, &agent).state),
            (
                Err(AgentError::SessionTaken(format!(
                    "agent {id} can't resume session t-1: {other} is on it too; relaunch it fresh to start it on a new session"
                ))),
                before,
                AgentState::Lost
            )
        );
    }

    /// How a start again fared with a second agent bound to its session just behind the `nth`
    /// write the start sent to the store: whether the start was recorded requested, and whether
    /// it was refused for the session's other holder. `None` once the start sent fewer writes.
    struct Raced {
        requested: bool,
        taken: bool,
        /// The start's request was recorded after the second agent had been bound.
        after_the_bind: bool,
    }

    /// Runs `start`, an agent's respawn or relaunch, with `other` bound to `agent`'s session as
    /// the `nth` write the start sends is committed: each write it sends waits behind a gate
    /// until the one before it has run.
    fn raced(
        f: &Fixture,
        agent: &AgentId,
        other: &AgentId,
        nth: u64,
        start: impl std::future::Future<Output = Result<AgentCommandResponse, AgentError>>
        + Send
        + 'static,
    ) -> Option<Raced> {
        use std::sync::atomic::{AtomicU64, Ordering};
        use std::sync::mpsc;
        let bound_at = Arc::new(AtomicU64::new(0));
        let queued = runtime().block_on(async {
            let base = f.store.jobs_sent();
            let (mut open, shut) = mpsc::channel::<()>();
            let hold = |shut: mpsc::Receiver<()>| {
                f.store
                    .queue(move |_| {
                        let _ = shut.recv();
                    })
                    .unwrap();
            };
            hold(shut);
            let started = tokio_util::task::TaskTracker::new().spawn(start);
            for sent in 1..=nth {
                // Each gap before this one cost a gate of ours, besides the start's write.
                while f.store.jobs_sent() < base + 2 * sent {
                    if started.is_finished() {
                        drop(open);
                        let _ = started.await;
                        return None;
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(1)).await;
                }
                if sent == nth {
                    let (agent, other, bound_at) =
                        (agent.to_string(), other.to_string(), Arc::clone(&bound_at));
                    f.store
                        .queue(move |store| {
                            let _ = store.write(|w| {
                                w.connection().execute(
                                    "UPDATE agent_sessions SET external_ref =
                                       (SELECT external_ref FROM agent_sessions WHERE id = ?)
                                     WHERE id = ?",
                                    [&agent, &other],
                                )?;
                                bound_at.store(w.reads().latest_event_id()?, Ordering::Relaxed);
                                Ok::<_, rusqlite::Error>(())
                            });
                        })
                        .unwrap();
                    open.send(()).unwrap();
                    break;
                }
                let next = mpsc::channel::<()>();
                hold(next.1);
                open.send(()).unwrap();
                open = next.0;
            }
            let answered = started.await.unwrap();
            // The writer answers the start before it runs what was queued behind its last write.
            f.store.run(|_| ()).await.unwrap();
            Some(answered)
        })?;
        let events = f.store.reader().unwrap().reads().events(0, 1000).unwrap();
        let requested = events
            .iter()
            .rev()
            .find(|e| e.kind.ends_with("_requested") && e.entity_id == agent.as_str());
        Some(Raced {
            requested: requested.is_some(),
            taken: matches!(queued, Err(AgentError::SessionTaken(_))),
            after_the_bind: requested.is_some_and(|e| e.id > bound_at.load(Ordering::Relaxed)),
        })
    }

    /// Every way a start again can meet a second agent binding itself to its session, in each
    /// gap between its writes: whichever came first wins, so a start recorded after the bind is
    /// never recorded for a session another agent holds. At least one meeting must be refused.
    fn never_recorded_for_a_session_bound_since(
        stub: &StubHarness,
        fixture: impl Fn(&StubHarness) -> (Fixture, AgentId, u64),
        start: impl Fn(
            Arc<Agents>,
            String,
            u64,
        ) -> BoxFuture<'static, Result<AgentCommandResponse, AgentError>>,
    ) {
        let mut met = Vec::new();
        for nth in 1..=12 {
            let (f, agent, generation) = fixture(stub);
            let other = runtime()
                .block_on(f.launch(request("k-2")))
                .unwrap()
                .agent_id;
            let apart = other.to_string();
            runtime()
                .block_on(f.store.run(move |store| {
                    store.write(|w| {
                        w.connection().execute(
                            "UPDATE agent_sessions SET external_ref =
                               json_set(external_ref, '$.id', 'another-session')
                             WHERE id = ?",
                            [apart],
                        )?;
                        Ok::<_, rusqlite::Error>(())
                    })
                }))
                .unwrap()
                .unwrap();
            let starting = start(Arc::clone(&f.agents), agent.to_string(), generation);
            let Some(raced) = raced(&f, &agent, &other, nth, starting) else {
                break;
            };
            met.push((nth, raced.requested && raced.after_the_bind, raced.taken));
        }
        let recorded_late: Vec<u64> = met
            .iter()
            .filter(|(_, late, _)| *late)
            .map(|(nth, ..)| *nth)
            .collect();
        assert_eq!(
            (recorded_late, met.iter().any(|(_, _, taken)| *taken)),
            (vec![], true),
            "(gap, recorded after the bind, refused) of each gap met: {met:?}"
        );
    }

    /// Tells each agent started again more, as a layer does.
    fn telling(store: &Writer) -> AlsoTold {
        const MORE: AlsoToldOf = |_, _, agent| Ok(Some(format!("More for {agent}.")));
        AlsoTold::new(Some((MORE, store.owner(WORK.name).unwrap())))
    }

    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn restarts_an_agent_on_its_launch_prompt_and_what_a_layer_tells_it_besides_which_isn_t_kept() {
        bazhen_test_signal::require_sandbox().unwrap();
        let stub = StubHarness::new(pull()).resuming();
        let f = crate::agents::tests::setup_with(crate::agents::tests::Setup {
            harnesses: stub.served_as(bazhen_protocol::agents::HarnessId::ClaudeCode),
            told: crate::promised::Told::new(|_| "fleet".to_owned()),
            layers: &[WORK],
            also_told: telling,
            ..crate::agents::tests::Setup::default()
        });
        let (f, agent, generation) = running_on(f, Some(ActivityValue::Idle));
        let launched = stub.launches.lock().unwrap()[0].instructions.clone();
        restarted(&f, &agent, &restarting("r-1", generation), unknown_exit()).unwrap();
        let again = stub.resumes_asked.lock().unwrap()[0].0.instructions.clone();
        let reader = f.store.reader().unwrap();
        let kept = reader.reads().given_prompt(agent.as_str()).unwrap();
        assert_eq!(
            [launched, again, kept],
            [
                Some("fleet".to_owned()),
                Some(format!("fleet\n\nMore for {agent}.")),
                Some("fleet".to_owned())
            ]
        );
    }

    /// What an agent launched with `instructions` is told then, and at a restart under a layer that
    /// tells it more; where `forgets`, what it was told at its launch isn't kept in between.
    fn told_twice(instructions: Option<LaunchInstructions>, forgets: bool) -> [Option<String>; 2] {
        let stub = StubHarness::new(pull()).resuming();
        let f = crate::agents::tests::setup_with(crate::agents::tests::Setup {
            harnesses: stub.served_as(bazhen_protocol::agents::HarnessId::ClaudeCode),
            told: crate::promised::Told::new(|_| "fleet".to_owned()),
            layers: &[WORK],
            also_told: telling,
            ..crate::agents::tests::Setup::default()
        });
        let asked = LaunchAgentRequest {
            instructions,
            ..request("k-1")
        };
        f.looks(TuiTheme::Light);
        let agent = runtime().block_on(f.launch(asked)).unwrap().agent_id;
        if forgets {
            let gone = runtime().block_on(f.store.run(|store| {
                store.write(|w| w.connection().execute("DELETE FROM agent_prompts", ()))
            }));
            assert_eq!(gone.unwrap().unwrap(), 1);
        }
        let (f, agent, generation) = running((f, agent), Some(ActivityValue::Idle));
        restarted(&f, &agent, &restarting("r-1", generation), unknown_exit()).unwrap();
        let launched = stub.launches.lock().unwrap()[0].instructions.clone();
        let again = stub.resumes_asked.lock().unwrap()[0].0.instructions.clone();
        [launched, again].map(|told| told.map(|told| told.replace(agent.as_str(), "it")))
    }

    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn tells_an_agent_launched_on_no_instructions_nothing_besides_as_it_is_restarted() {
        bazhen_test_signal::require_sandbox().unwrap();
        let told = told_twice(Some(LaunchInstructions::None), false);
        assert_eq!(told, [None, None]);
    }

    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn tells_an_agent_whose_launch_prompt_was_not_kept_today_s_and_what_a_layer_tells_it_besides() {
        bazhen_test_signal::require_sandbox().unwrap();
        assert_eq!(
            told_twice(None, true),
            ["fleet", "fleet\n\nMore for it."].map(|told| Some(told.to_owned()))
        );
    }

    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn never_records_a_respawn_for_a_session_another_agent_bound_since_it_checked() {
        bazhen_test_signal::require_sandbox().unwrap();
        never_recorded_for_a_session_bound_since(
            &StubHarness::new(pull()).resuming().held_alone(),
            exited,
            |agents, id, generation| {
                Box::pin(async move {
                    agents
                        .respawn(&id, &respawning("r-1", generation), None, |_| {
                            Box::pin(async {})
                        })
                        .await
                })
            },
        );
    }

    #[test]
    fn never_records_a_relaunch_for_a_session_another_agent_bound_since_it_checked() {
        never_recorded_for_a_session_bound_since(
            &StubHarness::new(pull()).resuming().held_alone(),
            lost,
            |agents, id, generation| {
                Box::pin(async move {
                    agents
                        .relaunch(&id, &relaunching("l-1", generation, None), None, |_| {
                            Box::pin(async {})
                        })
                        .await
                })
            },
        );
    }

    #[test]
    fn relaunches_an_agent_on_the_prompt_it_was_given_as_it_was_given() {
        let stub = StubHarness::new(pull());
        let f = stubbed(&stub);
        let nothing = |_: &bazhen_store::Writer<'_>, _: &AgentId| Ok::<(), Infallible>(());
        let given = "Keep the notes short.".to_owned();
        let agent = runtime()
            .block_on(f.agents.launch_given(
                &request("k-1"),
                crate::agents::Given {
                    prompt: given.clone().into(),
                    labels: std::collections::BTreeMap::new(),
                    by_person: true,
                    worktree: crate::promised::Worktree::Folder,
                },
                None,
                crate::agents::unnamed(nothing),
            ))
            .unwrap()
            .answer
            .agent_id;
        f.fake().gone(&f.terminal_of(agent.as_str()));
        let (f, agent, generation) = ended(f, agent, AgentChange::Lost);
        runtime()
            .block_on(f.agents.relaunch(
                agent.as_str(),
                &relaunching("r-1", generation, Some(true)),
                None,
                recording(&f, &Calls::default()),
            ))
            .unwrap();
        let started: Vec<_> = stub
            .launches
            .lock()
            .unwrap()
            .iter()
            .map(|l| {
                let file = l.instructions_file.as_ref().unwrap();
                (
                    l.instructions.clone(),
                    std::fs::read_to_string(file).unwrap(),
                    l.instructions_changed,
                )
            })
            .collect();
        let given = Some("Keep the notes short.".to_owned());
        assert_eq!(
            started,
            [
                (given.clone(), "Keep the notes short.".to_owned(), false),
                (given, "Keep the notes short.".to_owned(), false),
            ]
        );
    }

    #[test]
    fn relaunches_an_agent_with_its_project_s_folder_again() {
        let (stub, served) = (
            StubHarness::new(pull()),
            crate::agents_testing::TempDir::new("served"),
        );
        let f = crate::agents::tests::given_folders(&stub, served.path());
        let agent = runtime()
            .block_on(f.launch(request("k-1")))
            .unwrap()
            .agent_id;
        f.fake().gone(&f.terminal_of(agent.as_str()));
        let (f, agent, generation) = ended(f, agent, AgentChange::Lost);
        runtime()
            .block_on(f.agents.relaunch(
                agent.as_str(),
                &relaunching("r-1", generation, Some(true)),
                None,
                recording(&f, &Calls::default()),
            ))
            .unwrap();
        let folders: Vec<_> = stub
            .launches
            .lock()
            .unwrap()
            .iter()
            .map(|launch| launch.folder.clone())
            .collect();
        assert!(folders[0].is_some());
        assert_eq!(folders[1], folders[0]);
    }

    #[test]
    fn relaunches_an_agent_whose_prompt_wasn_t_kept_told_its_project_s_folder() {
        let (stub, served) = (
            StubHarness::new(pull()),
            crate::agents_testing::TempDir::new("served"),
        );
        let f = crate::agents::tests::given_folders(&stub, served.path());
        let agent = runtime()
            .block_on(f.launch(request("k-1")))
            .unwrap()
            .agent_id;
        f.fake().gone(&f.terminal_of(agent.as_str()));
        let forgot = agent.as_str().to_owned();
        runtime()
            .block_on(f.store.run(move |store| {
                store.write(|w| {
                    w.connection()
                        .execute("DELETE FROM agent_prompts WHERE agent_id = ?", [forgot])
                })
            }))
            .unwrap()
            .unwrap();
        let (f, agent, generation) = ended(f, agent, AgentChange::Lost);
        runtime()
            .block_on(f.agents.relaunch(
                agent.as_str(),
                &relaunching("r-1", generation, Some(true)),
                None,
                recording(&f, &Calls::default()),
            ))
            .unwrap();
        let again = stub.launches.lock().unwrap()[1].clone();
        let folder = again.folder.unwrap();
        assert_eq!(
            (again.instructions, again.instructions_changed),
            (Some(format!("Your folder: {folder}")), false)
        );
    }

    #[test]
    fn relaunches_an_agent_given_no_instructions_on_none() {
        let stub = StubHarness::new(pull());
        let f = crate::agents::tests::setup_with(crate::agents::tests::Setup {
            harnesses: stub.served_as(bazhen_protocol::agents::HarnessId::ClaudeCode),
            told: crate::promised::Told::new(|_| "the default".to_owned()),
            ..crate::agents::tests::Setup::default()
        });
        let agent = runtime()
            .block_on(f.launch(LaunchAgentRequest {
                instructions: Some(bazhen_protocol::agents::LaunchInstructions::None),
                ..request("k-1")
            }))
            .unwrap()
            .agent_id;
        f.fake().gone(&f.terminal_of(agent.as_str()));
        let (f, agent, generation) = ended(f, agent, AgentChange::Lost);
        runtime()
            .block_on(f.agents.relaunch(
                agent.as_str(),
                &relaunching("r-1", generation, Some(true)),
                None,
                recording(&f, &Calls::default()),
            ))
            .unwrap();
        let again = stub.launches.lock().unwrap()[1].clone();
        assert_eq!(
            (
                again.instructions,
                again.instructions_file,
                again.instructions_changed
            ),
            (None, None, false)
        );
    }

    /// An agent launched from a preset by a daemon that kept no prompt: it is labelled with
    /// the preset, and its launch recorded the hash of what the preset's words were, and nothing else.
    #[test]
    fn relaunches_an_agent_launched_in_a_role_before_prompts_were_kept_on_its_roles_words() {
        let stub = StubHarness::new(pull());
        let f = crate::agents::tests::setup_with(crate::agents::tests::Setup {
            harnesses: stub.served_as(bazhen_protocol::agents::HarnessId::ClaudeCode),
            ..crate::agents::tests::Setup::default()
        });
        let word = |text: &str| bazhen_protocol::names::LabelWord::parse(text).unwrap();
        let labels = BTreeMap::from([(word("preset"), word("worker"))]);
        let words = crate::agents_testing::told()
            .now(&labels)
            .prompt
            .text()
            .to_owned();
        let nothing = |_: &bazhen_store::Writer<'_>, _: &AgentId| Ok::<(), Infallible>(());
        let agent = runtime()
            .block_on(f.agents.launch_given(
                &request("k-1"),
                crate::agents::Given {
                    prompt: words.clone().into(),
                    labels,
                    by_person: true,
                    worktree: crate::promised::Worktree::Folder,
                },
                None,
                crate::agents::unnamed(nothing),
            ))
            .unwrap()
            .answer
            .agent_id;
        f.fake().gone(&f.terminal_of(agent.as_str()));
        let forgot = agent.as_str().to_owned();
        runtime()
            .block_on(f.store.run(move |store| {
                store.write(|w| {
                    w.connection()
                        .execute("DELETE FROM agent_prompts WHERE agent_id = ?", [forgot])
                })
            }))
            .unwrap()
            .unwrap();
        let (f, agent, at) = ended(f, agent, AgentChange::Lost);
        runtime()
            .block_on(f.agents.relaunch(
                agent.as_str(),
                &relaunching("r-1", at, Some(true)),
                None,
                recording(&f, &Calls::default()),
            ))
            .unwrap();
        let started = stub.launches.lock().unwrap()[1].clone();
        assert_eq!(
            (started.instructions, started.instructions_changed),
            (Some(words), false)
        );
    }

    const KEPT: &str = "agent_01900000000070008000000000000001";
    const UNKEPT: &str = "agent_01900000000070008000000000000002";

    /// A database from before a preset was a label: two lost agents launched from a preset, one with
    /// its prompt kept.
    fn stored_with_presets(path: &std::path::Path) {
        let labelled = bazhen_store::MIGRATIONS
            .iter()
            .position(|m| m.name == "2026-12-22-agent-role-labels")
            .unwrap();
        let before = &bazhen_store::MIGRATIONS[..labelled];
        drop(bazhen_store::Store::open_with(path, before).unwrap());
        let db = rusqlite::Connection::open(path).unwrap();
        db.execute_batch(
            "INSERT INTO events (id, host_id, ts, type, entity_type, entity_id, actor, payload)
               SELECT 1, id, '2026-11-20T00:00:00.000Z', 'x', 'x', 'x', 'system', '{}' FROM host;
             INSERT INTO environments (id, kind, created_event_id) VALUES ('env_01900000000070008000000000000001', 'local', 1);",
        )
        .unwrap();
        for (agent, preset) in [(KEPT, "worker"), (UNKEPT, "lead")] {
            let terminal = agent.replace("agent_", "term_");
            let locator = crate::agents_testing::fake::recorded_at(&terminal, 0).locator;
            db.execute(
                "INSERT INTO terminals (id, host_id, state, generation, locator, kind,
                   created_event_id, updated_event_id)
                 SELECT ?, id, 'lost', 0, ?, 'agent', 1, 1 FROM host",
                [&terminal, &locator],
            )
            .unwrap();
            db.execute(
                "INSERT INTO agent_sessions (id, environment_id, harness, project, cwd, state,
                   role, terminal_id, created_event_id, updated_event_id)
                 VALUES (?, 'env_01900000000070008000000000000001', 'claude-code', 'p', '/', 'lost', ?, ?, 1, 1)",
                [agent, preset, &terminal],
            )
            .unwrap();
            db.execute(
                "UPDATE terminals SET agent_session_id = ? WHERE id = ?",
                [agent, &terminal],
            )
            .unwrap();
        }
        db.execute(
            "INSERT INTO agent_prompts (agent_id, text) VALUES (?, 'Build it.')",
            [KEPT],
        )
        .unwrap();
    }

    #[test]
    fn relaunches_agents_stored_with_a_role_before_an_upgrade_on_their_prompt_or_their_roles_words()
    {
        let stub = StubHarness::new(pull());
        let f = crate::agents::tests::setup_with(crate::agents::tests::Setup {
            harnesses: stub.served_as(bazhen_protocol::agents::HarnessId::ClaudeCode),
            stored: stored_with_presets,
            ..crate::agents::tests::Setup::default()
        });
        for agent in [KEPT, UNKEPT] {
            runtime()
                .block_on(f.agents.relaunch(
                    agent,
                    &relaunching(agent, 0, Some(true)),
                    None,
                    recording(&f, &Calls::default()),
                ))
                .unwrap();
        }
        let told: Vec<_> = stub
            .launches
            .lock()
            .unwrap()
            .iter()
            .map(|launch| launch.instructions.clone())
            .collect();
        let words = |text: &str| Some(text.to_owned());
        assert_eq!(told, [words("Build it."), words("fleet, then lead")]);
        let reader = f.store.reader().unwrap();
        let labels = [KEPT, UNKEPT].map(|agent| {
            let launch = reader.reads().agent_launch(agent).unwrap().unwrap();
            serde_json::to_string(&launch.labels).unwrap()
        });
        assert_eq!(labels, [r#"{"preset":"worker"}"#, r#"{"preset":"lead"}"#]);
    }

    #[test]
    fn relaunches_an_agent_on_its_launch_prompt_and_one_that_kept_none_on_what_it_is_told_now() {
        let stub = StubHarness::new(pull());
        let told = Arc::new(Mutex::new("fleet".to_owned()));
        let now = Arc::clone(&told);
        let f = crate::agents::tests::setup_with(crate::agents::tests::Setup {
            harnesses: stub.served_as(bazhen_protocol::agents::HarnessId::ClaudeCode),
            told: crate::promised::Told::new(move |_| now.lock().unwrap().clone()),
            ..crate::agents::tests::Setup::default()
        });
        let [kept, unkept] = ["k-1", "k-2"].map(|key| {
            let agent = runtime().block_on(f.launch(request(key))).unwrap().agent_id;
            f.fake().gone(&f.terminal_of(agent.as_str()));
            agent
        });
        let forgot = unkept.as_str().to_owned();
        runtime()
            .block_on(f.store.run(move |store| {
                store.write(|w| {
                    w.connection()
                        .execute("DELETE FROM agent_prompts WHERE agent_id = ?", [forgot])
                })
            }))
            .unwrap()
            .unwrap();
        let named = f.last("agent.launched")["name"]
            .as_str()
            .unwrap()
            .to_owned();
        "another day's fleet, {{name}}".clone_into(&mut told.lock().unwrap());
        let (f, kept, kept_at) = ended(f, kept, AgentChange::Lost);
        let (f, unkept, unkept_at) = ended(f, unkept, AgentChange::Lost);
        for (agent, generation, key) in [(&kept, kept_at, "r-1"), (&unkept, unkept_at, "r-2")] {
            runtime()
                .block_on(f.agents.relaunch(
                    agent.as_str(),
                    &relaunching(key, generation, Some(true)),
                    None,
                    recording(&f, &Calls::default()),
                ))
                .unwrap();
        }
        let started: Vec<_> = stub.launches.lock().unwrap()[2..]
            .iter()
            .map(|l| (l.instructions.clone(), l.instructions_changed))
            .collect();
        assert_eq!(
            started,
            [
                (Some("fleet".to_owned()), false),
                (Some(format!("another day's fleet, {named}")), true),
            ]
        );
    }

    /// The words an agent told "fleet" is started again on by `again`, and whether they are others
    /// than its last: once with them kept and once not, one like it being told others by then.
    fn told_again(
        ended_so: impl Fn(Fixture) -> (Fixture, AgentId, u64),
        again: impl Fn(&Fixture, &AgentId, u64) -> Result<AgentCommandResponse, AgentError>,
    ) -> [(Option<String>, bool); 2] {
        [true, false].map(|kept| {
            let stub = StubHarness::new(pull()).resuming();
            let told = Arc::new(Mutex::new("fleet".to_owned()));
            let now = Arc::clone(&told);
            let f = crate::agents::tests::setup_with(crate::agents::tests::Setup {
                harnesses: stub.served_as(bazhen_protocol::agents::HarnessId::ClaudeCode),
                told: crate::promised::Told::new(move |_| now.lock().unwrap().clone()),
                ..crate::agents::tests::Setup::default()
            });
            let (f, agent, generation) = ended_so(f);
            "another day's fleet".clone_into(&mut told.lock().unwrap());
            if !kept {
                let forgot = agent.as_str().to_owned();
                runtime()
                    .block_on(f.store.run(move |store| {
                        store.write(|w| {
                            w.connection()
                                .execute("DELETE FROM agent_prompts WHERE agent_id = ?", [forgot])
                        })
                    }))
                    .unwrap()
                    .unwrap();
            }
            again(&f, &agent, generation).unwrap();
            let asked = stub.resumes_asked.lock().unwrap();
            let [(request, _)] = asked.as_slice() else {
                panic!("resumed {} times", asked.len());
            };
            (request.instructions.clone(), request.instructions_changed)
        })
    }

    #[test]
    fn restarts_an_agent_with_the_persons_skills_as_they_are_then() {
        let stub = StubHarness::new(pull()).resuming();
        let dir = crate::testing::TempDir::new("restart-skills");
        let f = crate::agents::tests::setup_with(crate::agents::tests::Setup {
            harnesses: stub.served_as(bazhen_protocol::agents::HarnessId::ClaudeCode),
            skills: crate::agents::tests::one_skill(&dir),
            ..crate::agents::tests::Setup::default()
        });
        let (f, agent, generation) = running_on(f, Some(ActivityValue::Idle));
        let link = dir.path().join("skills/plugin/skills/ask");
        std::fs::remove_file(&link).unwrap();
        restarted(&f, &agent, &restarting("r-1", generation), unknown_exit()).unwrap();
        let asked = stub.resumes_asked.lock().unwrap();
        assert!(asked[0].0.skills.is_some());
        assert!(link.is_symlink());
    }

    /// What `told_again` answers of a start that gives the kept words, or today's with none kept.
    fn kept_or_todays() -> [(Option<String>, bool); 2] {
        [
            (Some("fleet".to_owned()), false),
            (Some("another day's fleet".to_owned()), true),
        ]
    }

    #[test]
    fn restarts_a_running_agent_on_its_launch_prompt_and_one_that_kept_none_on_todays() {
        let told = told_again(
            |f| running_on(f, Some(ActivityValue::Idle)),
            |f, agent, generation| {
                restarted(f, agent, &restarting("r-1", generation), unknown_exit())
            },
        );
        assert_eq!(told, kept_or_todays());
    }

    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn respawns_an_exited_agent_on_its_launch_prompt_and_one_that_kept_none_on_todays() {
        bazhen_test_signal::require_sandbox().unwrap();
        let told = told_again(exited_on, |f, agent, generation| {
            runtime().block_on(f.agents.respawn(
                agent.as_str(),
                &respawning("r-1", generation),
                None,
                recording(f, &Calls::default()),
            ))
        });
        assert_eq!(told, kept_or_todays());
    }
}
