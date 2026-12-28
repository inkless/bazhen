//! The commands on an agent once it is launched: each runs in its agent's turn, a repeated key
//! gets the first answer, and otherwise the agent must be in a state the command accepts, at the
//! generation it names.

use std::sync::Arc;

use bazhen_core::agent::agent_commands;
use bazhen_harness::Harnesses;
use bazhen_holder_proto::body::{ExitStatus, Exited};
use bazhen_protocol::agent_events::{AgentExited, AgentSignalled};
use bazhen_protocol::agents::{
    AgentCommand, AgentCommandResponse, AgentState, CloseAgentRequest, SignalAgentRequest,
};
use bazhen_protocol::ids::{AgentId, TerminalId};
use bazhen_protocol::mail_events::{MailUndeliverable, UndeliverableReason};
use bazhen_protocol::record::Record;
use bazhen_store::{
    Actor, AgentChange, AgentTerminal, AppendError, MailChange, NewEvent, Writer as StoreWriter,
    start_unsettled, takes_exit,
};
use serde::Serialize;

use super::{AgentError, Agents, Preparing};
use crate::layer::OnCloses;
use crate::mail::{Handing, Queued};
use crate::stays::Stays;
use crate::terminals::{Recorded, TerminalError};

/// The request as the idempotency key keeps it, as `JSON.stringify` writes
/// `{ command, agentId, ...req }`: the command first, then the agent, then the request's keys in
/// its schema's order.
#[derive(Serialize)]
struct Asked<'a, R> {
    command: &'a str,
    #[serde(rename = "agentId")]
    agent_id: &'a str,
    #[serde(flatten)]
    request: &'a R,
}

pub(super) fn asked<R: Serialize>(
    command: &str,
    agent_id: &str,
    request: &R,
) -> Result<String, AgentError> {
    serde_json::to_string(&Asked {
        command,
        agent_id,
        request,
    })
    .map_err(|e| AgentError::Internal(e.to_string()))
}

/// What a command found: the first answer to its key, or the agent it may act on.
pub(super) enum Begun {
    Prior(AgentCommandResponse),
    Found(AgentTerminal),
}

/// Whether the agent is offered `command` now.
pub(super) fn offers(command: AgentCommand) -> impl Fn(&AgentTerminal) -> bool {
    move |found| agent_commands(found.state, found.terminal_state).contains(&command)
}

/// Where the agent's terminal runs, once a runtime has confirmed it.
pub(super) fn recorded(found: &AgentTerminal) -> Option<Recorded> {
    Some(Recorded {
        terminal_id: found.terminal_id.clone()?,
        locator: found.locator.clone()?,
    })
}

/// What a forced close leaves running, as its log line says it.
fn still_running(found: &AgentTerminal) -> String {
    let field = |name: &str| {
        found
            .locator
            .as_deref()
            .and_then(|text| serde_json::from_str::<Record<String>>(text).ok())
            .and_then(|locator| {
                locator
                    .entries()
                    .iter()
                    .find(|(key, _)| key == name)
                    .map(|(_, value)| value.clone())
            })
            .unwrap_or_else(|| "unknown".to_owned())
    };
    format!(
        "its holder (pid {}) may still be running it",
        field("holderPid")
    )
}

/// The agent's process exited, as its terminal's stream told before any view hears of it
/// (`told`): recorded then, ahead of the runtime's next report, so whoever acts on the exit finds
/// the agent exited. Only the exit of the generation recorded is taken, by a terminal whose
/// state takes one; any other is the runtime's report to read. A terminal no agent runs in now
/// is no agent's.
pub(crate) fn told(
    w: &StoreWriter<'_>,
    terminal: &TerminalId,
    exit: &Exited,
) -> Result<(), AppendError> {
    exited_at(w, terminal, exit.generation.get(), &exit.status)
}

/// `told`, of the process of `generation` that ended as `status` says, however the daemon heard.
pub(crate) fn exited_at(
    w: &StoreWriter<'_>,
    terminal: &TerminalId,
    generation: u64,
    status: &ExitStatus,
) -> Result<(), AppendError> {
    let Some(found) = w.reads().agent_of_terminal(terminal.as_str())? else {
        return Ok(());
    };
    if found.generation != Some(generation) || !found.terminal_state.is_some_and(takes_exit) {
        return Ok(());
    }
    w.append(&NewEvent::Agent {
        agent: found.agent_id,
        actor: Actor::System.as_str().to_owned(),
        change: AgentChange::Exited(AgentExited {
            exit: crate::stream::hub::exit_status(status),
        }),
    })?;
    Ok(())
}

/// Who a command `by` an agent came from, as its events say it: the human for none.
pub(super) fn asker(by: Option<&AgentId>) -> String {
    by.map_or(Actor::User.as_str(), AgentId::as_str).to_owned()
}

/// Appends one change to `agent`, as `actor` made it.
pub(super) fn append(
    w: &StoreWriter<'_>,
    agent: &AgentId,
    actor: Actor,
    change: AgentChange,
) -> Result<u64, AgentError> {
    append_as(w, agent, actor.as_str(), change)
}

/// `append`, by `actor` as the event says it: an agent's id, where an agent made the change.
pub(super) fn append_as(
    w: &StoreWriter<'_>,
    agent: &AgentId,
    actor: &str,
    change: AgentChange,
) -> Result<u64, AgentError> {
    Ok(w.append(&NewEvent::Agent {
        agent: agent.clone(),
        actor: actor.to_owned(),
        change,
    })?)
}

/// What a close's write needs to tell those it ends and lift what it strands: the harnesses its
/// mail goes through, and where that mail is handed once the write commits.
#[derive(Debug, Clone)]
pub(crate) struct Closing {
    harnesses: Arc<Harnesses>,
    handing: Handing,
    layers: OnCloses,
}

/// A close as its write recorded it.
#[derive(Debug)]
pub(crate) struct Closed {
    pub(crate) ids: Vec<u64>,
    pub(crate) mail: ClosedMail,
}

/// The mail a close's write queued, handed over for delivery when this drops: after the write
/// commits, whichever way its caller lets go of it, so none is left queued until a restart. One
/// dropped where its write rolled back hands over mail that isn't queued, which delivers nothing.
#[derive(Debug)]
#[must_use = "it hands its mail over as it drops: drop it after the write commits"]
pub(crate) struct ClosedMail {
    handing: Handing,
    queued: Vec<Queued>,
}

impl Drop for ClosedMail {
    fn drop(&mut self) {
        for queued in self.queued.drain(..) {
            if self.handing.send(queued).is_err() {
                return;
            }
        }
    }
}

/// Records `agent` closed, as `actor` closed it, and what its end does (`ended`), in the caller's
/// transaction.
pub(crate) fn record_closed(
    w: &StoreWriter<'_>,
    closing: &Closing,
    agent: &AgentId,
    actor: &str,
) -> Result<Closed, AgentError> {
    let closed = append_as(w, agent, actor, AgentChange::Closed)?;
    let mut ids = vec![closed];
    let ended = ended(w, closing, agent, closed)?;
    ids.extend(ended.ids);
    Ok(Closed {
        ids,
        mail: ended.mail,
    })
}

/// Records the mail still on its way to `agent` undeliverable, as it ended, closed or failed to
/// start: in the caller's transaction, so no mail is left on its way to an agent recorded ended but
/// a row whose id no message could have, which `in_flight_mail` skips. Then each layer's hook on
/// its end runs, in the same write, given the id of the `event` that recorded it: what a layer
/// keeps on an agent, it ends there. Every agent that ends runs them, once, as neither state is
/// left.
pub(crate) fn ended(
    w: &StoreWriter<'_>,
    closing: &Closing,
    agent: &AgentId,
    event: u64,
) -> Result<Closed, AgentError> {
    let mut ids = Vec::new();
    for message in w.reads().in_flight_mail(agent.as_str())? {
        ids.push(w.append(&NewEvent::Mail {
            message,
            actor: Actor::System.as_str().to_owned(),
            change: MailChange::Undeliverable(MailUndeliverable {
                reason: UndeliverableReason::AgentClosed,
            }),
        })?);
    }
    let mut queued = Vec::new();
    ids.extend(
        closing
            .layers
            .run(w, &closing.harnesses, agent, event, &mut queued)?,
    );
    Ok(Closed {
        ids,
        mail: ClosedMail {
            handing: closing.handing.clone(),
            queued,
        },
    })
}

/// What a command was doing to an agent, or to a shell, when its runtime failed, for the words
/// its answer uses.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Doing {
    /// Asking whether a shell may be closed, before its close is recorded.
    Close,
    /// Finishing a close already recorded, which stands however this goes.
    Closing,
    Signal,
    /// A respawn or a relaunch.
    Start,
    /// Taking a shell's agent off its terminal.
    Unlink,
}

/// What a command acts on, for the nouns and next steps its answer words.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Subject {
    Agent,
    Shell,
}

impl Subject {
    const fn noun(self) -> &'static str {
        match self {
            Self::Agent => "agent",
            Self::Shell => "shell",
        }
    }
}

impl Doing {
    /// The agent, as the command would have left it: "closed".
    const fn done(self) -> &'static str {
        match self {
            Self::Close | Self::Closing => "closed",
            Self::Signal => "signalled",
            Self::Start => "started again",
            Self::Unlink => "unlinked",
        }
    }

    /// What may be done once its holder's process has ended, or nothing for a close, which is
    /// finished then without being asked. A shell is restarted where an agent is relaunched.
    const fn after(self, subject: Subject) -> Option<&'static str> {
        match (subject, self) {
            (_, Self::Closing) => None,
            (Subject::Agent, _) => Some("relaunch it"),
            (Subject::Shell, Self::Close) => Some("close it again, or restart it"),
            (Subject::Shell, _) => Some("restart it, or close it"),
        }
    }
}

/// Why `noun` `id`'s command can't be done: its terminal runs on a holder this version of Bazhen
/// can't serve.
pub(crate) fn unservable_words(
    subject: Subject,
    id: &str,
    doing: Doing,
    protocol: &[String],
    holder_pid: Option<u64>,
) -> String {
    let holder = holder_pid.map_or_else(
        || "its holder".to_owned(),
        |pid| format!("its holder, pid {pid},"),
    );
    let then = doing
        .after(subject)
        .map_or_else(String::new, |then| format!(". Once it has, {then}."));
    format!(
        "{} {id}'s terminal runs on a holder that speaks only {}, which this version of Bazhen doesn't, so it can't be {} from here: {holder} keeps running until its process is ended{then}",
        subject.noun(),
        protocol.join(", "),
        doing.done(),
    )
}

/// Why `noun` `id`'s command can't be done: its terminal is no longer where it ran, which may
/// still be running it.
pub(crate) fn unconfirmed_words(subject: Subject, id: &str, doing: Doing) -> String {
    let noun = subject.noun();
    match doing {
        Doing::Close => format!(
            "{noun} {id}'s terminal is no longer where it ran, but what ran it may still be running it; close it with force to record it closed anyway"
        ),
        Doing::Closing => format!(
            "{noun} {id}'s terminal is no longer where it ran, but what ran it may still be running it"
        ),
        Doing::Signal | Doing::Start | Doing::Unlink => format!(
            "{noun} {id}'s terminal is no longer where it ran, but what ran it may still be running it, so it can't be {}; close it, and if its close is refused the same way, close it with force to record it closed",
            doing.done()
        ),
    }
}

/// The runtime's failure as a command on agent `id`'s: typed where the caller can act on it, else
/// the environment out of reach.
pub(crate) fn from_runtime(id: &str, doing: Doing, cause: TerminalError) -> AgentError {
    match cause {
        TerminalError::Stale(_) | TerminalError::Gone(_) => AgentError::Conflict(format!(
            "agent {id}'s terminal is not the one recorded; its holder has changed"
        )),
        TerminalError::ProcessState(message) => AgentError::Conflict(message),
        TerminalError::Unservable {
            protocol,
            holder_pid,
        } => AgentError::NeedsRestart(unservable_words(
            Subject::Agent,
            id,
            doing,
            &protocol,
            holder_pid,
        )),
        TerminalError::Predates { what } if matches!(doing, Doing::Signal) => {
            AgentError::NeedsRestart(format!(
                "agent {id}'s terminal runs on a holder that predates {what}, so it can't be {} until it is relaunched",
                doing.done()
            ))
        }
        TerminalError::Unconfirmed(_) => {
            AgentError::ServerUnconfirmed(unconfirmed_words(Subject::Agent, id, doing))
        }
        TerminalError::Unknown(_) => AgentError::Unavailable(format!(
            "agent {id}'s start may have happened; the daemon settles it, and the agent's state says which"
        )),
        other @ (TerminalError::Other(_)
        | TerminalError::Predates { .. }
        | TerminalError::Unreachable(_)
        | TerminalError::Unreadable { .. }) => AgentError::Unavailable(format!(
            "could not reach the environment running agent {id}: {other}"
        )),
    }
}

/// The answer to a close of agent `id` that is recorded but failed for `err`, with nothing yet
/// that says so: it stands. A failure of the daemon's own is told in the log alone.
fn unfinished(id: &str, err: AgentError) -> AgentError {
    let (why, stays) = match err {
        AgentError::Closing { .. } => return err,
        AgentError::Internal(why) => {
            tracing::error!("bazhen: agent {id}: couldn't finish closing it: {why}");
            let said =
                format!("Bazhen couldn't finish closing agent {id} just now; its log says why");
            (AgentError::Unavailable(said), Stays::Retried)
        }
        err => (err, Stays::Answers),
    };
    AgentError::Closing {
        why: Box::new(why),
        stays,
    }
}

impl Agents {
    /// The first answer to `key`, or the agent `id` names if it accepts the command at
    /// `generation`. Taken in the agent's turn.
    pub(super) async fn begin(
        &self,
        id: &str,
        key: &str,
        request: &str,
        generation: u64,
        accepts: impl Fn(&AgentTerminal) -> bool,
    ) -> Result<Begun, AgentError> {
        let (agent, key, request) = (id.to_owned(), key.to_owned(), request.to_owned());
        let (prior, found) = self
            .write(move |w| {
                let prior = w.replay::<AgentCommandResponse>(&key, &request)?;
                let found = w.reads().agent_terminal(&agent)?;
                Ok((prior, found))
            })
            .await?;
        if let Some(prior) = prior {
            return Ok(Begun::Prior(prior));
        }
        let found = found.ok_or_else(|| AgentError::Unknown(id.to_owned()))?;
        // Held by no command, as this one holds its turn: left so by a start whose outcome
        // wasn't known, which the daemon settles.
        if !accepts(&found) && start_unsettled(found.state, found.terminal_state) {
            return Err(AgentError::Unavailable(format!(
                "agent {id}'s start is still settling: try again once its state says how it went"
            )));
        }
        if !accepts(&found) {
            return Err(AgentError::Conflict(format!(
                "agent {id} is {}",
                found.state.as_str()
            )));
        }
        if found.generation != Some(generation) {
            return Err(AgentError::Stale {
                id: id.to_owned(),
                generation: found.generation,
            });
        }
        Ok(Begun::Found(found))
    }

    /// Records a command's last steps, as `last` appends them, with the key's answer, in one
    /// transaction.
    pub(super) async fn finish(
        &self,
        agent: &AgentId,
        key: &str,
        request: &str,
        last: impl FnOnce(&StoreWriter<'_>) -> Result<Vec<u64>, AgentError> + Send + 'static,
    ) -> Result<AgentCommandResponse, AgentError> {
        self.finish_with(agent, key, request, move |w| Ok((last(w)?, ())))
            .await
            .map(|(response, ())| response)
    }

    /// As [`Agents::finish`], passing out what `last` returns beside its events once the write
    /// commits.
    async fn finish_with<T: Send + 'static>(
        &self,
        agent: &AgentId,
        key: &str,
        request: &str,
        last: impl FnOnce(&StoreWriter<'_>) -> Result<(Vec<u64>, T), AgentError> + Send + 'static,
    ) -> Result<(AgentCommandResponse, T), AgentError> {
        let (agent, key, request) = (agent.clone(), key.to_owned(), request.to_owned());
        self.write(move |w| {
            let (event_ids, out) = last(w)?;
            let response = AgentCommandResponse {
                event_ids,
                agent_id: agent,
            };
            w.answered(&key, &request, &response)?;
            Ok((response, out))
        })
        .await
    }

    /// What a close's write needs, to move into it.
    pub(super) fn closing(&self) -> Closing {
        Closing {
            harnesses: Arc::clone(&self.deps.harnesses),
            handing: self.deps.handing.clone(),
            layers: self.deps.on_close.clone(),
        }
    }

    /// Ends an agent and its terminal. `closing` is recorded before the terminal is touched, and
    /// never taken back: whatever fails after it, the agent stays closing, as the answer says, and
    /// the watch finishes it, or the same command does. A lost agent's terminal is already gone, so it closes without the runtime. The events
    /// say it came from the agent `by`, or the human for none; whether an agent may is the caller's
    /// to check.
    pub(crate) async fn close(
        &self,
        id: &str,
        req: &CloseAgentRequest,
        by: Option<&AgentId>,
    ) -> Result<AgentCommandResponse, AgentError> {
        let request = asked("close", id, req)?;
        let key = &req.idempotency_key;
        let force = req.force == Some(true);
        // Force only finishes a close already refused: anything else still ends its terminal.
        let accepts = |found: &AgentTerminal| {
            if force {
                found.state == AgentState::Closing
            } else {
                found.state == AgentState::Closed || offers(AgentCommand::Close)(found)
            }
        };
        // Its start holds its turn, for as long as git takes.
        if self.preparing(id) == Some(Preparing::Making) {
            return Err(AgentError::Conflict(format!(
                "agent {id}'s worktree is still being made: close it once it has started"
            )));
        }
        let _turn = self.deps.turns.take(id).await;
        let found = match self
            .begin(id, key, &request, req.generation, accepts)
            .await?
        {
            Begun::Prior(prior) => return Ok(prior),
            Begun::Found(found) => found,
        };
        let agent = found.agent_id.clone();
        if found.state == AgentState::Closed {
            return self.finish(&agent, key, &request, |_| Ok(Vec::new())).await;
        }
        let closing = if found.state == AgentState::Closing {
            let agent = id.to_owned();
            self.write(move |w| Ok(w.reads().last_event_id("agent", &agent, "agent.closing")?))
                .await?
        } else {
            let (agent, asker) = (agent.clone(), asker(by));
            Some(
                self.write(move |w| append_as(w, &agent, &asker, AgentChange::Closing))
                    .await?,
            )
        };
        self.finish_close(&found, closing, (key, &request), force, by)
            .await
            .map_err(|err| unfinished(id, err))
    }

    /// The rest of a close once `closing`, its event, is recorded: ends the terminal `found` names,
    /// then records the agent closed, with the answer to the request's key.
    async fn finish_close(
        &self,
        found: &AgentTerminal,
        closing: Option<u64>,
        (key, request): (&str, &str),
        force: bool,
        by: Option<&AgentId>,
    ) -> Result<AgentCommandResponse, AgentError> {
        let agent = found.agent_id.clone();
        if found.state != AgentState::Lost {
            self.end(found, force).await?;
        }
        self.stopped(&agent).await?;
        let (closed, deps, asker) = (agent.clone(), self.closing(), asker(by));
        let (response, mail) = self
            .finish_with(&agent, key, request, move |w| {
                let mut ids: Vec<u64> = closing.into_iter().collect();
                let recorded = record_closed(w, &deps, &closed, &asker)?;
                ids.extend(recorded.ids);
                Ok((ids, recorded.mail))
            })
            .await?;
        self.after_closed(&agent, mail).await;
        Ok(response)
    }

    /// Removes the agent's token and prompt files, once no start of it will run on them again.
    pub(super) fn forget_files(&self, agent: &AgentId) {
        self.deps.tokens.forget(agent);
        self.deps.prompts.remove(agent);
    }

    /// What follows an agent's close once it is recorded, whatever recorded it: the mail its
    /// write queued is handed over, no process runs on its token or reads its prompt again, the
    /// waiter it held is answered, its mail is forgotten, and its worktree goes if it is done with.
    pub(super) async fn after_closed(&self, agent: &AgentId, mail: ClosedMail) {
        drop(mail);
        self.forget_files(agent);
        self.deps.hooks.closed(&self.deps.store, agent).await;
        if let Err(why) = self.deps.hooks.mailbox.forget(self, agent).await {
            tracing::warn!("bazhen: agent {agent}'s mail isn't forgotten as it closed: {why}");
        }
        // Beside the close, as it asks the repository's origin first.
        drop(self.spawn(crate::worktree_routes::go_with(
            self.deps.store.clone(),
            self.deps.worktrees.clone(),
            self.deps.on_close.clone(),
            agent.clone(),
        )));
    }

    /// Closes the agent's terminal. Force records closed only what a close could not end: a
    /// terminal its old holder may still run, or one a runtime that can't be reached holds. It
    /// never skips a close that would work.
    async fn end(&self, found: &AgentTerminal, force: bool) -> Result<(), AgentError> {
        let Some(terminal) = recorded(found) else {
            return self.end_unrecorded(found, force).await;
        };
        self.close_at(found, &terminal, force).await
    }

    /// Closes a terminal whose start recorded nowhere it runs, as one whose create had no
    /// answer: the holder the runtime lists for it, or nothing once nothing could start it. What
    /// can't be proved either way is left for force, as an unreachable runtime is.
    async fn end_unrecorded(&self, found: &AgentTerminal, force: bool) -> Result<(), AgentError> {
        let Some(terminal) = found.terminal_id.clone() else {
            return Ok(());
        };
        let why = match self.deps.terminals.agents().await {
            Ok(read) => {
                let listed = read.found.into_iter().find(|listed| {
                    listed.terminal.terminal_id == terminal && listed.agent_id == found.agent_id
                });
                if let Some(listed) = listed {
                    return self.close_at(found, &listed.terminal, force).await;
                }
                if read.unreadable.contains(&terminal) {
                    "its holder's socket can't be read".to_owned()
                } else if self.unstarted(&terminal).await {
                    return Ok(());
                } else {
                    "nothing yet proves no holder started it".to_owned()
                }
            }
            Err(err) => format!("its runtime's agents can't be read: {err}"),
        };
        let id = found.agent_id.as_str();
        if force {
            tracing::warn!(
                "bazhen: agent {id} closed by force; terminal {terminal} may run, as {why}"
            );
            return Ok(());
        }
        Err(AgentError::Closing {
            why: Box::new(AgentError::ServerUnconfirmed(format!(
                "agent {id}'s terminal {terminal} may have started, and {why}"
            ))),
            stays: Stays::AnswersOrUnstarted { shell: None },
        })
    }

    /// Closes the agent's terminal where `terminal` says it runs.
    async fn close_at(
        &self,
        found: &AgentTerminal,
        terminal: &Recorded,
        force: bool,
    ) -> Result<(), AgentError> {
        match self.deps.terminals.close(terminal).await {
            Ok(()) => Ok(()),
            Err(cause) if force && cause.forceable() => {
                tracing::warn!(
                    "bazhen: agent {} closed by force; {}",
                    found.agent_id,
                    still_running(found)
                );
                Ok(())
            }
            Err(cause) => {
                let stays = Stays::after(None, &cause);
                let why = from_runtime(found.agent_id.as_str(), Doing::Closing, cause);
                Err(AgentError::Closing {
                    why: Box::new(why),
                    stays,
                })
            }
        }
    }

    /// Signals a running agent's process, for the agent `by`, or the human for none; an exit it
    /// causes is recorded when the runtime tells of it.
    pub(crate) async fn signal(
        &self,
        id: &str,
        req: &SignalAgentRequest,
        by: Option<&AgentId>,
    ) -> Result<AgentCommandResponse, AgentError> {
        let request = asked("signal", id, req)?;
        let key = &req.idempotency_key;
        let _turn = self.deps.turns.take(id).await;
        let found = match self
            .begin(
                id,
                key,
                &request,
                req.generation,
                offers(AgentCommand::Signal),
            )
            .await?
        {
            Begun::Prior(prior) => return Ok(prior),
            Begun::Found(found) => found,
        };
        let terminal = recorded(&found)
            .ok_or_else(|| AgentError::Conflict(format!("agent {id} has no terminal running")))?;
        self.deps
            .terminals
            .signal(&terminal, req.signal)
            .await
            .map_err(|cause| from_runtime(id, Doing::Signal, cause))?;
        let (agent, signal, actor) = (found.agent_id.clone(), req.signal, asker(by));
        self.finish(&found.agent_id, key, &request, move |w| {
            let change = AgentChange::Signalled(AgentSignalled { signal });
            Ok(vec![append_as(w, &agent, &actor, change)?])
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use bazhen_protocol::agents::Signal;

    use super::*;
    use crate::agents::tests::{
        Fixture, Setup, launched_in_worktree, making_a_worktree, request, setup_with,
    };
    use crate::terminals::TerminalError;
    use crate::testing::runtime;

    fn launched() -> (Fixture, AgentId, u64) {
        let f = setup_with(Setup::default());
        let launched = runtime().block_on(f.launch(request("k-1"))).unwrap();
        let generation = f
            .store
            .reader()
            .unwrap()
            .reads()
            .agent_terminal(launched.agent_id.as_str())
            .unwrap()
            .unwrap()
            .generation
            .unwrap();
        (f, launched.agent_id, generation)
    }

    fn closing(key: &str, generation: u64) -> CloseAgentRequest {
        CloseAgentRequest {
            idempotency_key: key.to_owned(),
            generation,
            force: None,
            keep_shells: None,
            confirm_busy: None,
            confirmed_busy: None,
        }
    }

    fn forcing(key: &str, generation: u64) -> CloseAgentRequest {
        CloseAgentRequest {
            force: Some(true),
            ..closing(key, generation)
        }
    }

    /// Records `change` to the agent, as the system made it.
    fn mark(f: &Fixture, agent: &AgentId, change: AgentChange) {
        let agent = agent.clone();
        runtime()
            .block_on(
                f.store
                    .run(move |store| store.write(|w| append(w, &agent, Actor::System, change))),
            )
            .unwrap()
            .unwrap();
    }

    /// Mail queued for the agent, still on its way to it.
    fn queue_mail(f: &Fixture, agent: &AgentId) {
        let agent = agent.clone();
        runtime()
            .block_on(f.store.run(move |store| {
                store.write(|w| {
                    w.append(&NewEvent::Mail {
                        message: bazhen_protocol::ids::MessageId::parse(
                            "msg_0190a1b2c3d47abc8def0123456789a1",
                        )
                        .unwrap(),
                        actor: "user".to_owned(),
                        change: MailChange::Queued(bazhen_protocol::mail_events::MailQueued {
                            agent_id: agent,
                            body: "b".to_owned(),
                            from: None,
                            words: None,
                            composed: Some(false),
                            answers: None,
                            away: None,
                        }),
                    })
                })
            }))
            .unwrap()
            .unwrap();
    }

    /// The types of the events recorded after the first `from`.
    fn since(f: &Fixture, from: usize) -> Vec<String> {
        f.types().split_off(from)
    }

    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn refuses_at_once_to_close_an_agent_whose_worktree_is_being_made() {
        bazhen_test_signal::require_sandbox().unwrap();
        let held = crate::worktrees::held::Held::new();
        let f = setup_with(Setup {
            worktrees: Some(held.worktrees()),
            ..Setup::default()
        });
        crate::worktrees::held::repository(&std::path::Path::new(&f.home).join("repo"));
        let (refused, launched) = runtime().block_on(async {
            let starting = {
                let agents = Arc::clone(&f.agents);
                tokio_util::task::TaskTracker::new()
                    .spawn(async move { launched_in_worktree(&agents, &request("k-1")).await })
            };
            let agent = making_a_worktree(&f.agents).await;
            let close = closing("c-1", 0);
            let closed = f.agents.close(agent.as_str(), &close, None);
            let refused = tokio::time::timeout(std::time::Duration::from_secs(5), closed).await;
            held.let_go();
            (refused, starting.await.unwrap())
        });
        let agent = launched.unwrap().agent_id;
        assert!(
            matches!(
                &refused,
                Ok(Err(AgentError::Conflict(why))) if why.contains("worktree is still being made")
            ),
            "{refused:?}"
        );
        assert_eq!(f.agents.preparing(agent.as_str()), None);
    }

    #[test]
    fn hands_over_the_mail_a_close_queued_however_its_caller_lets_go_of_it() {
        let (handing, mut taken) = tokio::sync::mpsc::unbounded_channel();
        let queued = |n: u8| Queued {
            agent: AgentId::parse(&format!("agent_0190a1b2c3d47abc8def0123456789a{n}")).unwrap(),
            message: bazhen_protocol::ids::MessageId::parse(&format!(
                "msg_0190a1b2c3d47abc8def0123456789b{n}"
            ))
            .unwrap(),
            delivery: bazhen_harness::Delivery::Push,
        };
        let mail = |n: u8| ClosedMail {
            handing: handing.clone(),
            queued: vec![queued(n)],
        };
        let _ = mail(1);
        let Closed { ids, .. } = Closed {
            ids: vec![7],
            mail: mail(2),
        };
        drop(Some(mail(3)));
        let handed: Vec<_> = std::iter::from_fn(|| taken.try_recv().ok()).collect();
        assert_eq!(
            (ids, handed),
            (vec![7], vec![queued(1), queued(2), queued(3)])
        );
    }

    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn closes_an_exited_agent_whose_holder_is_gone_before_the_watch_loses_it() {
        bazhen_test_signal::require_sandbox().unwrap();
        let (f, agent, generation) = launched();
        let terminal = f.terminal_of(agent.as_str());
        mark(
            &f,
            &agent,
            AgentChange::Exited(bazhen_protocol::agent_events::AgentExited {
                exit: bazhen_protocol::agents::ExitStatus::Unknown,
            }),
        );
        f.fake().gone(&terminal);
        let at = crate::terminals::fake::recorded_at(&terminal, generation);
        runtime()
            .block_on(f.agents.observed(crate::terminals::Event::Lost(at)))
            .unwrap();
        let before = f.types().len();
        let closed = runtime()
            .block_on(
                f.agents
                    .close(agent.as_str(), &closing("c-1", generation), None),
            )
            .map(|answer| answer.event_ids.len());
        runtime().block_on(f.agents.tick());
        assert_eq!(
            (closed, f.types().split_off(before)),
            (
                Ok(2),
                vec!["agent.closing".to_owned(), "agent.closed".to_owned()]
            )
        );
    }

    fn closed_terminals(f: &Fixture) -> Vec<String> {
        let mut closed = Vec::new();
        f.fake().set(|state| closed.clone_from(&state.closed));
        closed
    }

    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn closes_a_running_agent_ending_its_terminal_and_making_its_mail_on_the_way_undeliverable() {
        bazhen_test_signal::require_sandbox().unwrap();
        let (f, agent, generation) = launched();
        queue_mail(&f, &agent);
        let before = f.types().len();
        let id = agent.as_str();
        let [first, again] = [(); 2].map(|()| {
            runtime()
                .block_on(f.agents.close(id, &closing("c-1", generation), None))
                .unwrap()
        });
        let ids: Vec<u64> = (before + 1..=before + 3).map(|n| n as u64).collect();
        assert_eq!(
            (
                since(&f, before),
                first.event_ids.clone(),
                first == again,
                closed_terminals(&f),
                f.token_files(),
                f.prompts(),
            ),
            (
                vec![
                    "agent.closing".to_owned(),
                    "agent.closed".to_owned(),
                    "mailbox.undeliverable".to_owned()
                ],
                ids,
                true,
                vec![f.terminal_of(id)],
                Vec::<String>::new(),
                Vec::<String>::new(),
            )
        );
    }

    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn leaves_an_agent_closing_when_its_runtime_cant_be_reached_and_a_later_close_finishes_it() {
        bazhen_test_signal::require_sandbox().unwrap();
        let (f, agent, generation) = launched();
        let before = f.types().len();
        let id = agent.as_str();
        f.fake().set(|state| state.fail_closes = true);
        let refused = runtime().block_on(f.agents.close(id, &closing("c-1", generation), None));
        let left = since(&f, before);
        f.fake().set(|state| state.fail_closes = false);
        let finished = runtime()
            .block_on(f.agents.close(id, &closing("c-2", generation), None))
            .unwrap();
        let first_closing = before as u64 + 1;
        assert!(
            matches!(&refused, Err(AgentError::Closing { why, stays: Stays::Answers }) if matches!(&**why, AgentError::Unavailable(m) if m.starts_with(&format!("could not reach the environment running agent {id}")))),
            "{refused:?}"
        );
        assert_eq!(
            (left, finished.event_ids, closed_terminals(&f)),
            (
                vec!["agent.closing".to_owned()],
                vec![first_closing, first_closing + 1],
                vec![f.terminal_of(id)]
            )
        );
    }

    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn forces_only_a_close_already_refused_and_only_past_a_failure_force_may_record_past() {
        bazhen_test_signal::require_sandbox().unwrap();
        let (f, agent, generation) = launched();
        let id = agent.as_str();
        let early = runtime().block_on(f.agents.close(id, &forcing("c-1", generation), None));
        f.fake().set(|state| state.fail_closes = true);
        let _ = runtime().block_on(f.agents.close(id, &closing("c-2", generation), None));
        f.fake().set(|state| {
            state.fail_closes = false;
            state.closes_refused = Some(TerminalError::Stale("replaced".to_owned()));
        });
        let stale = runtime().block_on(f.agents.close(id, &forcing("c-3", generation), None));
        f.fake().set(|state| {
            state.closes_refused = None;
            state.fail_closes = true;
        });
        let forced = runtime().block_on(f.agents.close(id, &forcing("c-4", generation), None));
        assert_eq!(
            (
                early,
                stale.map(|_| ()),
                forced.map(|_| ()),
                f.types().last().cloned()
            ),
            (
                Err(AgentError::Conflict(format!("agent {id} is starting"))),
                Err(AgentError::Closing {
                    why: Box::new(AgentError::Conflict(format!(
                        "agent {id}'s terminal is not the one recorded; its holder has changed"
                    ))),
                    stays: Stays::Answers,
                }),
                Ok(()),
                Some("agent.closed".to_owned())
            )
        );
    }

    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn closes_a_lost_agent_without_asking_its_runtime() {
        bazhen_test_signal::require_sandbox().unwrap();
        let (f, agent, generation) = launched();
        mark(&f, &agent, AgentChange::Lost);
        f.fake().set(|state| state.fail_closes = true);
        let before = f.types().len();
        let closed = runtime().block_on(f.agents.close(
            agent.as_str(),
            &closing("c-1", generation),
            None,
        ));
        assert_eq!(
            (closed.map(|_| ()), since(&f, before), closed_terminals(&f)),
            (
                Ok(()),
                vec!["agent.closing".to_owned(), "agent.closed".to_owned()],
                Vec::<String>::new()
            )
        );
    }

    fn signalling(key: &str, generation: u64) -> SignalAgentRequest {
        SignalAgentRequest {
            idempotency_key: key.to_owned(),
            generation,
            signal: Signal::Sigint,
        }
    }

    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn signals_a_running_agents_process_through_its_runtime_and_records_it_once_per_key() {
        bazhen_test_signal::require_sandbox().unwrap();
        let (f, agent, generation) = launched();
        let id = agent.as_str();
        let [first, again] = [(); 2].map(|()| {
            runtime()
                .block_on(f.agents.signal(id, &signalling("s-1", generation), None))
                .unwrap()
        });
        let terminal = f.terminal_of(id);
        assert_eq!(
            (
                first.event_ids.len(),
                first == again,
                f.fake_signalled(),
                f.types().last().cloned()
            ),
            (
                1,
                true,
                vec![(terminal, Signal::Sigint)],
                Some("agent.signalled".to_owned())
            )
        );
    }

    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn refuses_a_signal_at_another_generation_or_to_an_agent_it_doesnt_know_recording_nothing() {
        bazhen_test_signal::require_sandbox().unwrap();
        let (f, agent, generation) = launched();
        let before = f.types();
        let id = agent.as_str();
        let stale = runtime().block_on(f.agents.signal(
            id,
            &signalling("s-1", generation + 1),
            None,
        ));
        let unknown = runtime().block_on(f.agents.signal(
            "agent_0190a1b2c3d47abc8def0123456789a1",
            &signalling("s-2", generation),
            None,
        ));
        assert_eq!(
            (stale, unknown, f.types() == before, f.fake_signalled()),
            (
                Err(AgentError::Stale {
                    id: id.to_owned(),
                    generation: Some(generation)
                }),
                Err(AgentError::Unknown(
                    "agent_0190a1b2c3d47abc8def0123456789a1".to_owned()
                )),
                true,
                vec![]
            )
        );
    }

    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn refuses_a_signal_to_a_process_that_has_exited_as_the_runtime_says() {
        bazhen_test_signal::require_sandbox().unwrap();
        let (f, agent, generation) = launched();
        let id = agent.as_str();
        f.fake_exit_unseen(&f.terminal_of(id));
        let refused = runtime().block_on(f.agents.signal(id, &signalling("s-1", generation), None));
        assert!(
            matches!(&refused, Err(AgentError::Conflict(m)) if m.contains("exited")),
            "{refused:?}"
        );
    }

    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn refuses_a_signal_to_an_agent_recorded_exited_without_asking_its_runtime() {
        bazhen_test_signal::require_sandbox().unwrap();
        let (f, agent, generation) = launched();
        let recorded = agent.clone();
        runtime()
            .block_on(f.store.run(move |store| {
                store.write(|w| {
                    w.append(&NewEvent::Agent {
                        agent: recorded,
                        actor: Actor::System.as_str().to_owned(),
                        change: AgentChange::Exited(bazhen_protocol::agent_events::AgentExited {
                            exit: bazhen_protocol::agents::ExitStatus::Unknown,
                        }),
                    })
                })
            }))
            .unwrap()
            .unwrap();
        let id = agent.as_str();
        let refused = runtime().block_on(f.agents.signal(id, &signalling("s-1", generation), None));
        assert_eq!(
            (refused, f.fake_signalled()),
            (
                Err(AgentError::Conflict(format!("agent {id} is exited"))),
                vec![]
            )
        );
    }

    #[test]
    fn words_a_runtime_failure_for_the_command_it_failed() {
        let worded = [Doing::Closing, Doing::Signal, Doing::Start].map(|doing| {
            let unservable = TerminalError::Unservable {
                protocol: vec!["holder/2.0".to_owned()],
                holder_pid: Some(42),
            };
            let unconfirmed = TerminalError::Unconfirmed("gone".to_owned());
            [unservable, unconfirmed].map(|cause| from_runtime("agent_x", doing, cause).to_string())
        });
        let predates = |doing: Doing| {
            let cause = TerminalError::Predates {
                what: "generation-checked signals".to_owned(),
            };
            from_runtime("agent_x", doing, cause)
        };
        assert_eq!(
            predates(Doing::Signal),
            AgentError::NeedsRestart(
                "agent agent_x's terminal runs on a holder that predates generation-checked signals, so it can't be signalled until it is relaunched"
                    .to_owned()
            )
        );
        assert!(
            [Doing::Closing, Doing::Start]
                .map(predates)
                .iter()
                .all(|answer| matches!(answer, AgentError::Unavailable(_))),
            "only a signal asks for a relaunch when its holder predates what it needs"
        );
        let unservable = |done: &str, after: &str| {
            format!(
                "agent agent_x's terminal runs on a holder that speaks only holder/2.0, which this version of Bazhen doesn't, so it can't be {done} from here: its holder, pid 42, keeps running until its process is ended{after}"
            )
        };
        let relaunch = ". Once it has, relaunch it.";
        let unconfirmed = |done: &str| {
            format!(
                "agent agent_x's terminal is no longer where it ran, but what ran it may still be running it, so it can't be {done}; close it, and if its close is refused the same way, close it with force to record it closed"
            )
        };
        assert_eq!(
            worded,
            [
                [
                    unservable("closed", ""),
                    "agent agent_x's terminal is no longer where it ran, but what ran it may still be running it".to_owned(),
                ],
                [unservable("signalled", relaunch), unconfirmed("signalled")],
                [unservable("started again", relaunch), unconfirmed("started again")],
            ]
        );
    }
}
