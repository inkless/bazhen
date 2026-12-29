//! Closing an agent with its linked shells: the shells it keeps are made standalone first, and
//! every other one closes once the agent has.

use std::collections::{BTreeSet, HashMap};
use std::future::Future;

use bazhen_protocol::agents::{AgentCommandResponse, CloseAgentRequest};
use bazhen_protocol::events::{TerminalClosed, TerminalClosedReason};
use bazhen_protocol::ids::TerminalId;
use bazhen_protocol::shells::{ShellCommand, TerminalState, shell_commands};
use bazhen_store::{Actor, ShellRow, TerminalChange};
use rustix::process::Pid;

use super::{ShellError, Shells};
use crate::stays::Stays;

impl Shells {
    /// Closes `agent` with `close`, and its linked shells with it. It is refused while a shell
    /// it would close runs a program the user didn't confirm in `confirmedBusy`, naming them,
    /// unless `confirmBusy` confirms everything; `caller`, the process asking, isn't one where it
    /// leads its foreground. The shells named in `keepShells` are made
    /// standalone before the agent closes, so a shell still linked to a closed agent was never
    /// kept. Every other one is closed once the agent is; any that can't be is reported, and
    /// repeating the command finishes them. A refusal of the shells' own is `refused`'s to put in
    /// the caller's terms.
    ///
    /// # Errors
    ///
    /// `refused` of what the shells refuse, such as a program running in one, or `close`'s own.
    pub async fn close_agent<F, E>(
        &self,
        agent: &str,
        req: &CloseAgentRequest,
        caller: Option<Pid>,
        close: F,
        refused: impl Fn(ShellError) -> E,
    ) -> Result<AgentCommandResponse, E>
    where
        F: Future<Output = Result<AgentCommandResponse, E>>,
    {
        // A repeat replays the agent's first answer; what it asked was checked and done the
        // first time, so only the shells left to close are settled again.
        if !self
            .recalled(&req.idempotency_key)
            .await
            .map_err(&refused)?
        {
            self.before_agent_closes(agent, req, caller)
                .await
                .map_err(&refused)?;
        }
        let response = close.await?;
        self.settle_with_agent(agent)
            .await
            .map_err(|err| refused(unread(agent, err)))?;
        Ok(response)
    }

    /// What an agent's close asks of its shells before the agent closes: those it keeps must run
    /// beside it, those it closes must run nothing unconfirmed, and those it keeps are made
    /// standalone.
    async fn before_agent_closes(
        &self,
        agent: &str,
        req: &CloseAgentRequest,
        caller: Option<Pid>,
    ) -> Result<(), ShellError> {
        let keep: BTreeSet<&str> = req
            .keep_shells
            .iter()
            .flatten()
            .map(TerminalId::as_str)
            .collect();
        let linked = self.linked(agent).await?;
        for id in &keep {
            let running = linked
                .iter()
                .any(|s| s.id.as_str() == *id && s.state == TerminalState::Running);
            if !running {
                return Err(ShellError::Conflict(format!(
                    "shell {id} is not running beside agent {agent}"
                )));
            }
        }
        if req.confirm_busy != Some(true) {
            let confirmed: HashMap<&str, &str> = req
                .confirmed_busy
                .iter()
                .flatten()
                .map(|b| (b.terminal_id.as_str(), b.program.as_str()))
                .collect();
            let closing: Vec<&ShellRow> = linked
                .iter()
                .filter(|s| !keep.contains(s.id.as_str()))
                .collect();
            let confirmed = |id: &TerminalId| confirmed.get(id.as_str()).copied();
            self.refuse_busy(
                &format!("agent {agent}'s shells"),
                closing,
                confirmed,
                caller,
            )
            .await?;
        }
        let kept: Vec<&ShellRow> = linked
            .iter()
            .filter(|s| keep.contains(s.id.as_str()))
            .collect();
        for shell in kept {
            self.keep(shell).await?;
        }
        Ok(())
    }

    /// Whether `key` already answered a command.
    async fn recalled(&self, key: &str) -> Result<bool, ShellError> {
        let key = key.to_owned();
        self.write(move |w| Ok(w.recall(&key)?.is_some())).await
    }

    async fn linked(&self, agent: &str) -> Result<Vec<ShellRow>, ShellError> {
        let agent = agent.to_owned();
        Ok(self
            .deps
            .store
            .run(move |store| store.reads().linked_shells(&agent))
            .await??)
    }

    /// Makes a shell standalone in the store first, then where it runs. A tag left behind names
    /// an agent nothing links it to any more, which reconcile drops.
    async fn keep(&self, shell: &ShellRow) -> Result<(), ShellError> {
        let _turn = self.deps.turns.take(shell.id.as_str()).await;
        self.record(&shell.id, Actor::User, TerminalChange::Unlinked)
            .await?;
        if let Err(err) = self.untag(shell).await {
            tracing::warn!(
                "bazhen: shell {}: kept, but its terminal still names its agent: {err}",
                shell.id
            );
        }
        Ok(())
    }

    /// Closes the shells still linked to agents that closed or failed: those a close left, as one
    /// a daemon died in, one whose shells couldn't all be closed, or one the daemon recorded
    /// closed itself. An agent a command holds is left for the next try. The start runs it, and
    /// each tick.
    pub async fn settle_orphans(&self) {
        let read = self
            .deps
            .store
            .run(|store| store.reads().agents_with_orphaned_shells())
            .await;
        let agents = match read {
            Ok(Ok(agents)) => agents,
            Ok(Err(err)) => {
                tracing::warn!("bazhen: shells: could not read the closed agents' shells: {err}");
                return;
            }
            Err(err) => {
                tracing::warn!("bazhen: shells: could not read the closed agents' shells: {err}");
                return;
            }
        };
        for agent in agents {
            let Some(_turn) = self.deps.turns.try_take(&agent) else {
                continue;
            };
            // Each shell it couldn't close was said as it failed.
            if let Err(err) = self.settle_with_agent(&agent).await {
                tracing::debug!("bazhen: shells: {err}; tried again next tick");
            }
        }
    }

    /// Closes each shell still linked to `agent`, each in its own turn, reporting those it
    /// couldn't.
    async fn settle_with_agent(&self, agent: &str) -> Result<(), ShellError> {
        let mut unsettled = Vec::new();
        for shell in self.linked(agent).await? {
            let id = shell.id.as_str();
            let _turn = self.deps.turns.take(id).await;
            if let Err(err) = self.close_with_agent(id).await {
                tracing::warn!("bazhen: shell {id}: could not close it with its agent: {err}");
                unsettled.push(id.to_owned());
            }
        }
        if unsettled.is_empty() {
            return Ok(());
        }
        let (said, stays) = match unsettled.as_slice() {
            [one] => (format!("its shell {one} hasn't yet"), Stays::Answers),
            all => (
                format!("its shells {} haven't yet", all.join(", ")),
                Stays::ShellsAnswer,
            ),
        };
        Err(ShellError::Closing {
            why: Box::new(ShellError::Unavailable(format!(
                "agent {agent} closed, but {said}"
            ))),
            stays,
        })
    }

    /// Closes a shell its agent's close takes, recorded closing before anything ends.
    async fn close_with_agent(&self, id: &str) -> Result<(), ShellError> {
        let Some(found) = self.shell(id).await? else {
            return Ok(());
        };
        if !shell_commands(found.state, false).contains(&ShellCommand::Close) {
            return Ok(());
        }
        if found.state != TerminalState::Closing {
            self.record(&found.id, Actor::System, TerminalChange::Closing)
                .await?;
        }
        if found.state != TerminalState::Lost {
            self.end(&found, false).await?;
        }
        self.record(
            &found.id,
            Actor::System,
            TerminalChange::Closed(TerminalClosed {
                reason: TerminalClosedReason::AgentClosed,
            }),
        )
        .await?;
        Ok(())
    }
}

/// The answer to a close of `agent` that closed it, but whose shells couldn't be read for `err`:
/// each tick closes them. A failure of the daemon's own is told in the log alone.
fn unread(agent: &str, err: ShellError) -> ShellError {
    let ShellError::Internal(why) = err else {
        return err;
    };
    tracing::error!("bazhen: agent {agent} closed, but its shells couldn't be: {why}");
    ShellError::Closing {
        why: Box::new(ShellError::Unavailable(format!(
            "agent {agent} closed, but Bazhen couldn't close its shells just now; its log says why"
        ))),
        stays: Stays::ShellsRetried,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use bazhen_protocol::ids::AgentId;
    use bazhen_protocol::shells::BusyShell;

    use super::*;
    use crate::shells::tests::{Harness, agent, beside, setup};
    use crate::terminals::Kind;
    use crate::testing::runtime;

    /// Why an agent wasn't closed, as a caller may tell it.
    #[derive(Debug, PartialEq, thiserror::Error)]
    enum NotClosed {
        #[error("{0}")]
        Agent(String),
        #[error(transparent)]
        Shells(ShellError),
    }

    fn closing(key: &str) -> CloseAgentRequest {
        CloseAgentRequest {
            idempotency_key: key.to_owned(),
            generation: 0,
            force: None,
            keep_shells: None,
            confirm_busy: None,
            confirmed_busy: None,
        }
    }

    /// The agent's own close, as the agents answer it: `agent` closed by event 7.
    fn answered(agent: &AgentId) -> AgentCommandResponse {
        AgentCommandResponse {
            agent_id: agent.clone(),
            event_ids: vec![7],
        }
    }

    /// Closes `agent` with its shells, itself with `agents_own`.
    async fn close(
        h: &Harness,
        agent: &AgentId,
        req: &CloseAgentRequest,
        agents_own: impl Future<Output = Result<AgentCommandResponse, NotClosed>>,
    ) -> Result<AgentCommandResponse, NotClosed> {
        h.shells
            .close_agent(agent.as_str(), req, None, agents_own, NotClosed::Shells)
            .await
    }

    async fn opened_beside(h: &Harness, key: &str, agent: &AgentId) -> String {
        let opened = h.shells.open(&beside(key, agent), None).await.unwrap();
        opened.terminal_id.as_str().to_owned()
    }

    /// Who closed the shell, and why, as the store records it; `None` for one not closed.
    fn closed_for(h: &Harness, id: &str) -> Option<(String, String)> {
        let reader = h.store.reader().unwrap();
        let reads = reader.reads();
        let at = reads
            .last_event_id("terminal", id, "terminal.closed")
            .unwrap()?;
        let event = reads.events(at - 1, 1).unwrap().pop()?;
        Some((event.actor, event.payload))
    }

    #[test]
    fn closes_the_shells_left_linked_to_an_agent_that_failed_unless_a_command_holds_it() {
        let h = setup(100);
        runtime().block_on(async {
            let (ended, held, live) = (agent(1), agent(2), agent(3));
            for (agent, cwd) in [(&ended, "/repo/a"), (&held, "/repo/b"), (&live, "/repo/c")] {
                h.launched(agent, cwd).await;
            }
            let shells = [
                opened_beside(&h, "a", &ended).await,
                opened_beside(&h, "b", &held).await,
                opened_beside(&h, "c", &live).await,
            ];
            h.failed(&ended).await;
            h.failed(&held).await;
            let turns = std::sync::Arc::clone(h.shells.turns());
            let holding = turns.try_take(held.as_str()).unwrap();
            h.shells.settle_orphans().await;
            let while_held = shells.each_ref().map(|id| h.state_of(id));
            drop(holding);
            h.shells.settle_orphans().await;
            assert_eq!(
                (
                    while_held,
                    h.state_of(&shells[1]),
                    closed_for(&h, &shells[0])
                ),
                (
                    [
                        Some(TerminalState::Closed),
                        Some(TerminalState::Running),
                        Some(TerminalState::Running),
                    ],
                    Some(TerminalState::Closed),
                    Some((
                        "system".to_owned(),
                        r#"{"reason":"agent_closed"}"#.to_owned()
                    )),
                )
            );
        });
    }

    #[test]
    fn closes_an_agents_linked_shells_after_the_agent_keeping_those_it_names_standalone() {
        let h = setup(100);
        runtime().block_on(async {
            let (live, other) = (agent(1), agent(2));
            h.launched(&live, "/repo/live").await;
            h.launched(&other, "/repo/other").await;
            let taken = opened_beside(&h, "a", &live).await;
            let kept = opened_beside(&h, "b", &live).await;
            let standalone = h.open("c").await.unwrap();
            let elsewhere = opened_beside(&h, "d", &other).await;
            let seen = Mutex::new(None);
            let agent_closed = async {
                *seen.lock().unwrap() =
                    Some((h.state_of(&taken), h.shell(&kept).unwrap().linked_agent_id));
                Ok(answered(&live))
            };
            let req = CloseAgentRequest {
                keep_shells: Some(vec![TerminalId::parse(&kept).unwrap()]),
                ..closing("k")
            };
            let response = close(&h, &live, &req, agent_closed).await.unwrap();
            let (unlinked, kind) = {
                let state = h.fake.state.lock().unwrap();
                let kind = state.running.get(&kept).map(|r| r.spec.kind.clone());
                (state.unlinked.clone(), kind)
            };
            assert_eq!(
                (
                    response,
                    seen.into_inner().unwrap(),
                    [&taken, &kept, &standalone, &elsewhere].map(|id| h.state_of(id)),
                    closed_for(&h, &taken),
                    unlinked,
                    kind,
                ),
                (
                    answered(&live),
                    Some((Some(TerminalState::Running), None)),
                    [
                        Some(TerminalState::Closed),
                        Some(TerminalState::Running),
                        Some(TerminalState::Running),
                        Some(TerminalState::Running),
                    ],
                    Some((
                        "system".to_owned(),
                        r#"{"reason":"agent_closed"}"#.to_owned()
                    )),
                    vec![kept.clone()],
                    Some(Kind::Shell {
                        linked_agent_id: None
                    }),
                )
            );
        });
    }

    #[test]
    fn refuses_before_the_agent_closes_to_keep_a_shell_not_beside_it_or_end_an_unconfirmed_program()
    {
        let h = setup(100);
        runtime().block_on(async {
            let live = agent(1);
            h.launched(&live, "/repo/live").await;
            let busy = opened_beside(&h, "a", &live).await;
            let quiet = opened_beside(&h, "b", &live).await;
            let standalone = h.open("c").await.unwrap();
            h.fake.run_in_foreground(&busy, "vim");
            let reached = Mutex::new(0);
            let agent_closed = || async {
                *reached.lock().unwrap() += 1;
                Ok(answered(&live))
            };
            let keeping = CloseAgentRequest {
                keep_shells: Some(vec![TerminalId::parse(&standalone).unwrap()]),
                ..closing("k")
            };
            let not_beside = close(&h, &live, &keeping, agent_closed()).await;
            let unconfirmed = close(&h, &live, &closing("u"), agent_closed()).await;
            let other_program = CloseAgentRequest {
                confirmed_busy: Some(vec![BusyShell {
                    terminal_id: TerminalId::parse(&busy).unwrap(),
                    program: "less".to_owned(),
                }]),
                ..closing("o")
            };
            let misconfirmed = close(&h, &live, &other_program, agent_closed()).await;
            let refused_reached = *reached.lock().unwrap();
            let confirmed = CloseAgentRequest {
                confirmed_busy: Some(vec![BusyShell {
                    terminal_id: TerminalId::parse(&busy).unwrap(),
                    program: "vim".to_owned(),
                }]),
                ..closing("v")
            };
            let confirmed = close(&h, &live, &confirmed, agent_closed())
                .await
                .map(|_| ());
            let busy_shells = vec![BusyShell {
                terminal_id: TerminalId::parse(&busy).unwrap(),
                program: "vim".to_owned(),
            }];
            let refusal = |busy_shells: Vec<BusyShell>| {
                NotClosed::Shells(ShellError::Busy {
                    message: format!(
                        "vim is running in agent {live}'s shells; close anyway to end it"
                    ),
                    busy: busy_shells,
                })
            };
            assert_eq!(
                (not_beside, unconfirmed, misconfirmed, refused_reached),
                (
                    Err(NotClosed::Shells(ShellError::Conflict(format!(
                        "shell {standalone} is not running beside agent {live}"
                    )))),
                    Err(refusal(busy_shells.clone())),
                    Err(refusal(busy_shells)),
                    0,
                )
            );
            assert_eq!(
                (
                    confirmed,
                    [&busy, &quiet].map(|id| h.state_of(id)),
                    *reached.lock().unwrap()
                ),
                (
                    Ok(()),
                    [Some(TerminalState::Closed), Some(TerminalState::Closed)],
                    1
                )
            );
        });
    }

    #[test]
    fn settles_only_the_shells_left_when_a_recalled_key_repeats_the_close() {
        let h = setup(100);
        runtime().block_on(async {
            let live = agent(1);
            h.launched(&live, "/repo/live").await;
            let busy = opened_beside(&h, "a", &live).await;
            h.fake.run_in_foreground(&busy, "vim");
            h.shells
                .write(|w| Ok(w.remember("k", &serde_json::json!({}))?))
                .await
                .unwrap();
            let req = CloseAgentRequest {
                keep_shells: Some(vec![TerminalId::parse(&busy).unwrap()]),
                ..closing("k")
            };
            close(&h, &live, &req, async { Ok(answered(&live)) })
                .await
                .unwrap();
            assert_eq!(h.state_of(&busy), Some(TerminalState::Closed));
        });
    }

    #[test]
    fn reports_the_shells_it_could_not_close_after_the_agent_closed_and_a_repeat_finishes_them() {
        let h = setup(100);
        runtime().block_on(async {
            let live = agent(1);
            h.launched(&live, "/repo/live").await;
            let first = opened_beside(&h, "a", &live).await;
            let second = opened_beside(&h, "b", &live).await;
            h.fake.set(|state| state.fail_closes = true);
            let unsettled = close(&h, &live, &closing("k"), async { Ok(answered(&live)) }).await;
            let left = [&first, &second].map(|id| h.state_of(id));
            h.fake.set(|state| state.fail_closes = false);
            close(&h, &live, &closing("k"), async { Ok(answered(&live)) })
                .await
                .unwrap();
            assert_eq!(
                (
                    unsettled.map(drop).map_err(|err| err.to_string()),
                    left,
                    [&first, &second].map(|id| h.state_of(id))
                ),
                (
                    Err(format!(
                        "agent {live} closed, but its shells {first}, {second} haven't yet. They \
                         stay closing. Bazhen finishes that by itself once their terminals answer."
                    )),
                    [Some(TerminalState::Closing), Some(TerminalState::Closing)],
                    [Some(TerminalState::Closed), Some(TerminalState::Closed)],
                )
            );
        });
    }

    #[test]
    fn answers_the_agents_own_refusal_and_closes_none_of_its_shells() {
        let h = setup(100);
        runtime().block_on(async {
            let live = agent(1);
            h.launched(&live, "/repo/live").await;
            let shell = opened_beside(&h, "a", &live).await;
            let refused = close(&h, &live, &closing("k"), async {
                Err(NotClosed::Agent("agent is closed".to_owned()))
            })
            .await;
            assert_eq!(
                (refused, h.state_of(&shell)),
                (
                    Err(NotClosed::Agent("agent is closed".to_owned())),
                    Some(TerminalState::Running)
                )
            );
        });
    }
}
