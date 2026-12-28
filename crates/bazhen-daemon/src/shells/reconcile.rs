//! What a restarted daemon makes of its shells: each the store records is matched against what the
//! runtime runs, by the rules agents go by. A runtime that can't be read concludes nothing about
//! its shells, and a shell the runtime doesn't list is lost only once what ran it is provably
//! gone. A shell whose process exited while the daemon was down is closed, as it would have been
//! at once. The shells a start couldn't settle are tried again each tick, and only those: any
//! other was opened by this daemon, which settles it itself. A shell a daemon died opening, which
//! recorded nowhere it runs, is proved never started by its own socket, needing no read of the
//! runtime's whole listing; one neither listed nor proved for long is given up, recorded closing,
//! so it holds no start while whatever may yet answer for it is still closed. A shell this daemon
//! opened whose start left it opening, its record of running or failing lost, joins them once
//! past its deadline, and is given up and closed the same way, but only while no holder is
//! recorded for it.

use std::collections::{BTreeSet, HashMap};
use std::sync::PoisonError;

use bazhen_protocol::events::{TerminalFailed, TerminalFailedReason};
use bazhen_protocol::ids::TerminalId;
use bazhen_protocol::shells::TerminalState;
use bazhen_store::{Actor, ShellRow, TerminalChange};

use super::{
    RUNTIME, ShellError, Shells, Unended, adopted, adopts, gone_from, incarnation, recorded,
};
use crate::agents::lifecycle::Doing;
use crate::terminals::{FoundShell, ShellsFound, TerminalError};

/// The shells a start read and couldn't settle yet, those a close since left closing, and what the
/// last try of them said, so a failure that lasts is said once.
#[derive(Debug, Default)]
pub(crate) struct Unreconciled {
    kept: BTreeSet<String>,
    /// Of `kept`, the shells this daemon opened and its start left opening.
    abandoned: BTreeSet<String>,
    said: Vec<String>,
    /// Why the last look for abandoned shells couldn't read them, said once.
    unswept: Option<String>,
}

/// Why a shell wasn't settled.
#[derive(Debug)]
enum Unsettled {
    /// A later try may settle it: the store or its runtime couldn't be reached just now.
    Again(ShellError),
    /// The runtime doesn't list it, and what ran it isn't proven gone: it may still run where
    /// no read reaches, or its holder may yet bind its socket again or be shown gone.
    Unproven,
    /// No try can: it is left as it is.
    Never(ShellError),
}

impl From<ShellError> for Unsettled {
    fn from(err: ShellError) -> Self {
        Self::Again(err)
    }
}

impl Unsettled {
    /// The runtime's failure `doing` it for shell `id`, kept to try again only where a later try
    /// may get past it.
    fn of(id: &str, doing: Doing, cause: TerminalError) -> Self {
        if cause.forceable() {
            Self::Again(super::from_runtime(id, doing, cause))
        } else {
            Self::Never(super::from_runtime(id, doing, cause))
        }
    }

    /// The same, of a shell read in `state`: a close that is recorded stands, so its shell is tried
    /// again until what runs it has ended.
    fn of_a_shell_in(self, state: TerminalState) -> Self {
        match self {
            Self::Never(err) if state == TerminalState::Closing => Self::Again(err),
            unsettled => unsettled,
        }
    }
}

/// What one try of the kept shells left: those to try again, and what it said of them.
struct Tried {
    kept: BTreeSet<String>,
    said: Vec<String>,
}

/// Whether a shell in `state` may still be running, as `recoverable_shells` reads them.
fn recoverable(state: TerminalState) -> bool {
    !matches!(
        state,
        TerminalState::Lost | TerminalState::Closed | TerminalState::Failed
    )
}

impl Shells {
    /// Matches the runtime's shells against the store's, before anything else acts on them, then
    /// closes the holders still listed for shells that ended (`close_strays`).
    /// Run it before the runtime's events are followed: an exit told meanwhile waits, and then
    /// finds the shell as this left it. What it can't settle, `reconcile_again` tries again.
    ///
    /// # Errors
    ///
    /// When the store can't be read: no shell is known to settle.
    pub(crate) async fn reconcile(&self) -> Result<(), ShellError> {
        let kept = self
            .deps
            .store
            .run(|store| store.reads().recoverable_shells())
            .await??;
        let (ours, unrouted): (Vec<ShellRow>, Vec<ShellRow>) = kept
            .into_iter()
            .partition(|shell| shell.runtime_kind == RUNTIME);
        for shell in &unrouted {
            self.lose_unrouted(shell).await?;
        }
        self.unreconciled
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .kept = ours
            .iter()
            .map(|shell| shell.id.as_str().to_owned())
            .collect();
        self.settle_kept().await;
        self.close_strays().await;
        Ok(())
    }

    /// Tries the shell `id` again each tick until it is settled: its close is recorded, and failed.
    pub(super) fn try_again(&self, id: &TerminalId) {
        self.unreconciled
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .kept
            .insert(id.as_str().to_owned());
    }

    /// Tries again each shell the start's reconcile couldn't settle, each a close since left
    /// closing, and each this daemon's start left opening past its deadline, saying once when the
    /// last of them is.
    pub(crate) async fn reconcile_again(&self) {
        self.sweep_abandoned().await;
        if self.unreconciled_ids().is_empty() {
            return;
        }
        if self.settle_kept().await {
            tracing::info!("bazhen: reconcile: settled the shells it couldn't before");
        }
    }

    /// Keeps each shell this daemon opened that is still opening past its deadline with no
    /// holder recorded: its start ended without recording it running or failed. Each is timed
    /// from when this daemon began opening it, on a clock no step of the wall clock moves.
    async fn sweep_abandoned(&self) {
        let read = self
            .deps
            .store
            .run(|store| store.reads().recoverable_shells())
            .await
            .map_err(ShellError::from)
            .and_then(|read| read.map_err(ShellError::from));
        let abandoned: Vec<String> = match &read {
            Ok(shells) => {
                let mut opening = self.opening.lock().unwrap_or_else(PoisonError::into_inner);
                opening.retain(|id, _| {
                    shells.iter().any(|shell| {
                        shell.id.as_str() == id && shell.state == TerminalState::Creating
                    })
                });
                shells
                    .iter()
                    .filter(|shell| {
                        shell.runtime_kind == RUNTIME
                            && shell.state == TerminalState::Creating
                            && recorded(shell).is_none()
                            && opening
                                .get(shell.id.as_str())
                                .is_some_and(|began| began.elapsed() >= self.give_up)
                    })
                    .map(|shell| shell.id.as_str().to_owned())
                    .collect()
            }
            Err(_) => Vec::new(),
        };
        let mut unreconciled = self
            .unreconciled
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let unswept = read
            .err()
            .map(|err| format!("could not read the shells to find those left opening: {err}"));
        if let Some(said) = &unswept
            && unreconciled.unswept.as_ref() != Some(said)
        {
            tracing::warn!("bazhen: reconcile: {said}");
        }
        unreconciled.unswept = unswept;
        for id in abandoned {
            if unreconciled.kept.insert(id.clone()) {
                unreconciled.abandoned.insert(id);
            }
        }
    }

    fn abandoned_ids(&self) -> BTreeSet<String> {
        self.unreconciled
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .abandoned
            .clone()
    }

    fn unreconciled_ids(&self) -> Vec<String> {
        let unreconciled = self
            .unreconciled
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        unreconciled.kept.iter().cloned().collect()
    }

    /// Records a shell on a runtime this daemon doesn't run as gone: nothing here can reach it.
    /// What ran it is left alone, since this daemon never started it.
    async fn lose_unrouted(&self, shell: &ShellRow) -> Result<(), ShellError> {
        let _turn = self.deps.turns.take(shell.id.as_str()).await;
        let change = if shell.state == TerminalState::Creating {
            TerminalChange::Failed(TerminalFailed {
                reason: TerminalFailedReason::DaemonRestart,
            })
        } else {
            gone_from(shell.state)
        };
        let marked = match change {
            TerminalChange::Failed(_) => "failed",
            TerminalChange::Closed(_) => "closed",
            _ => "lost",
        };
        self.record(&shell.id, Actor::System, change).await?;
        tracing::warn!(
            "bazhen: reconcile: shell {} was on {}, which this daemon doesn't run: marked {marked}, leaving whatever ran it there alone",
            shell.id,
            shell.runtime_kind
        );
        Ok(())
    }

    /// Settles the kept shells it can, keeping the rest, and says what the last try didn't.
    /// Whether none is left.
    async fn settle_kept(&self) -> bool {
        let ids = self.unreconciled_ids();
        let asked: BTreeSet<String> = ids.iter().cloned().collect();
        let tried = self.try_kept(ids, &self.abandoned_ids()).await;
        let mut unreconciled = self
            .unreconciled
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        for said in &tried.said {
            if !unreconciled.said.contains(said) {
                tracing::warn!("bazhen: reconcile: {said}");
            }
        }
        // One a close left closing meanwhile wasn't tried: it is kept for the next tick.
        unreconciled.kept.retain(|id| !asked.contains(id));
        unreconciled.kept.extend(tried.kept);
        let Unreconciled {
            kept, abandoned, ..
        } = &mut *unreconciled;
        abandoned.retain(|id| kept.contains(id));
        unreconciled.said = tried.said;
        unreconciled.kept.is_empty()
    }

    async fn try_kept(&self, ids: Vec<String>, abandoned: &BTreeSet<String>) -> Tried {
        let all = ids.iter().cloned().collect();
        let read = self
            .deps
            .store
            .run(move |store| {
                let reads = store.reads();
                let mut shells = Vec::new();
                for id in &ids {
                    shells.extend(reads.shell(id)?);
                }
                Ok::<_, rusqlite::Error>((shells, reads.local_environment()?))
            })
            .await
            .map_err(ShellError::from)
            .and_then(|read| read.map_err(ShellError::from));
        let (shells, environment) = match read {
            Ok(read) => read,
            Err(err) => {
                return Tried {
                    kept: all,
                    said: vec![format!("could not read the shells: {err}")],
                };
            }
        };
        let shells: Vec<ShellRow> = shells
            .into_iter()
            .filter(|shell| recoverable(shell.state))
            .collect();
        if shells.is_empty() {
            return Tried {
                kept: BTreeSet::new(),
                said: Vec::new(),
            };
        }
        let environment = environment.unwrap_or_default();
        let known: Vec<_> = shells.iter().filter_map(recorded).collect();
        let present = if self.deps.terminals.reachable(&known).await {
            self.deps
                .terminals
                .shells()
                .await
                .and_then(ShellsFound::whole)
                .map(|found| {
                    found
                        .into_iter()
                        .map(|f| (f.terminal.terminal_id.as_str().to_owned(), f))
                        .collect::<HashMap<String, FoundShell>>()
                })
                .map_err(|err| {
                    format!("could not read environment {environment}'s {RUNTIME} shells: {err}")
                })
        } else {
            Err(format!(
                "could not reach environment {environment}'s {RUNTIME} shells; trying again each tick"
            ))
        };
        let mut tried = Tried {
            kept: BTreeSet::new(),
            said: Vec::new(),
        };
        if let Err(unread) = &present {
            tried.said.push(unread.clone());
        }
        for shell in &shells {
            let id = shell.id.as_str();
            let found = match &present {
                Ok(present) => present.get(id),
                // What a shell its start recorded nowhere is proved by its own socket, which the
                // runtime's whole listing needn't be read for; any other waits for the listing.
                Err(_) if recorded(shell).is_none() => None,
                Err(_) => {
                    tried.kept.insert(id.to_owned());
                    continue;
                }
            };
            let settled = self
                .settle_now(&shell.id, found, abandoned.contains(id))
                .await;
            match settled.map_err(|err| err.of_a_shell_in(shell.state)) {
                Ok(()) => {}
                Err(Unsettled::Again(err)) => {
                    tried.kept.insert(id.to_owned());
                    tried
                        .said
                        .push(format!("could not settle shell {id}: {err}"));
                }
                Err(Unsettled::Unproven) => {
                    tried.kept.insert(id.to_owned());
                    tried.said.push(format!(
                        "shell {id}'s terminal may still run on its old holder; trying again each tick"
                    ));
                }
                Err(Unsettled::Never(err)) => {
                    tracing::warn!(
                        "bazhen: reconcile: can't settle shell {id}, so it is left as it is: {err}"
                    );
                }
            }
        }
        tried
    }

    /// Settles the shell `id` names as it is now, under its turn: a command or an event on it
    /// meanwhile went first, and one it closed, lost or failed is left as it is. One `abandoned`
    /// by this daemon's start is left as it is too once a holder is recorded for it.
    async fn settle_now(
        &self,
        id: &TerminalId,
        found: Option<&FoundShell>,
        abandoned: bool,
    ) -> Result<(), Unsettled> {
        let _turn = self.deps.turns.take(id.as_str()).await;
        match self.shell(id.as_str()).await? {
            Some(shell) if abandoned && recorded(&shell).is_some() => Ok(()),
            Some(shell) if recoverable(shell.state) => self.settle(&shell, found, abandoned).await,
            _ => Ok(()),
        }
    }

    async fn settle(
        &self,
        shell: &ShellRow,
        found: Option<&FoundShell>,
        abandoned: bool,
    ) -> Result<(), Unsettled> {
        let id = &shell.id;
        if shell.state == TerminalState::Creating {
            return self.settle_opening(shell, found, abandoned).await;
        }
        if recorded(shell).is_none() && shell.state == TerminalState::Closing {
            return self.settle_unrecorded_close(shell, found).await;
        }
        if let Some(found) = found
            && shell.state == TerminalState::Closing
            && !found.dead
            && let Some(terminal) = recorded(shell)
        {
            // Its close was cut short with its holder still running: it is ended where the
            // close recorded it, which a holder that isn't that one refuses.
            self.deps
                .terminals
                .close(&terminal)
                .await
                .map_err(|cause| Unsettled::of(id.as_str(), Doing::Closing, cause))?;
            return Ok(self
                .record(id, Actor::System, gone_from(shell.state))
                .await
                .map(drop)?);
        }
        if let Some(found) = found {
            let adopts = adopts(shell, &found.terminal);
            if adopts {
                let change = adopted(shell, &found.terminal).map_err(Unsettled::Never)?;
                self.record(id, Actor::System, change).await?;
            }
            if found.dead {
                return if adopts {
                    self.ended(id.as_str()).await
                } else {
                    self.ending(shell).await
                };
            }
            // A shell kept as standalone whose terminal kept its agent: the store is what links
            // it.
            if found.linked_agent_id.is_some() && shell.linked_agent_id.is_none() {
                self.deps
                    .terminals
                    .unlink(&found.terminal)
                    .await
                    .map_err(|cause| Unsettled::of(id.as_str(), Doing::Unlink, cause))?;
            }
            return Ok(());
        }
        if let Some(terminal) = recorded(shell)
            && !self.deps.terminals.gone(&terminal).await
        {
            return Err(Unsettled::Unproven);
        }
        Ok(self
            .record(id, Actor::System, gone_from(shell.state))
            .await
            .map(drop)?)
    }

    /// Settles a shell a daemon died opening: the terminal tagged with it is the shell, or none
    /// started once its own socket proves it. One neither seen nor proved by the time the daemon
    /// gives up is recorded closing, so its start no longer holds a slot while whatever may run
    /// it is still closed once it answers. One this daemon's start left opening, `abandoned`, is
    /// already past its own deadline: it is never recorded failed by a restart, but given up at
    /// once, and closed as such a one is.
    async fn settle_opening(
        &self,
        shell: &ShellRow,
        found: Option<&FoundShell>,
        abandoned: bool,
    ) -> Result<(), Unsettled> {
        let id = &shell.id;
        if let Some(found) = found {
            let running =
                TerminalChange::Running(incarnation(&found.terminal).map_err(Unsettled::Never)?);
            self.record(id, Actor::System, running).await?;
            if found.dead {
                self.ended(id.as_str()).await?;
            }
            return Ok(());
        }
        if !abandoned && self.unstarted(id).await {
            let failed = TerminalChange::Failed(TerminalFailed {
                reason: TerminalFailedReason::DaemonRestart,
            });
            return Ok(self.record(id, Actor::System, failed).await.map(drop)?);
        }
        if abandoned || self.started.elapsed() >= self.give_up {
            self.record(id, Actor::System, TerminalChange::Closing)
                .await?;
            tracing::warn!(
                "bazhen: reconcile: gave up opening shell {id}, which nothing shows started or not; closing it once its holder answers or is proved never to have started"
            );
        }
        Err(Unsettled::Unproven)
    }

    /// Settles the close of a shell a daemon died opening: at the holder the runtime lists for
    /// it, or recorded closed once its own socket proves none started.
    async fn settle_unrecorded_close(
        &self,
        shell: &ShellRow,
        found: Option<&FoundShell>,
    ) -> Result<(), Unsettled> {
        let id = &shell.id;
        if let Some(found) = found {
            self.deps
                .terminals
                .close(&found.terminal)
                .await
                .map_err(|cause| Unsettled::of(id.as_str(), Doing::Closing, cause))?;
        } else if !self.unstarted(id).await {
            return Err(Unsettled::Unproven);
        }
        Ok(self
            .record(id, Actor::System, gone_from(shell.state))
            .await
            .map(drop)?)
    }

    /// Ends the shell `id` names as it is now, its process having exited.
    async fn ended(&self, id: &str) -> Result<(), Unsettled> {
        let shell = self
            .shell(id)
            .await?
            .ok_or_else(|| ShellError::Unknown(id.to_owned()))?;
        self.ending(&shell).await
    }

    async fn ending(&self, shell: &ShellRow) -> Result<(), Unsettled> {
        self.end_exited(shell)
            .await
            .map_err(|unended| match unended {
                Unended::Again(err) => Unsettled::Again(err),
                Unended::Never { err, .. } => Unsettled::Never(err),
            })
    }
}

#[cfg(test)]
mod tests {
    use bazhen_protocol::events::RuntimeRefPayload;
    use bazhen_protocol::events::{TerminalIncarnation as Incarnation, TerminalOpened};
    use bazhen_protocol::ids::{AgentId, TerminalId};
    use std::sync::Arc;

    use bazhen_store::NewEvent;

    use super::*;
    use crate::shells::tests::{Harness, Said, setup};
    use crate::terminals::fake::{Held, MARK, Reach, Running, locator_at, unreadable};
    use crate::testing::runtime;

    const AGENT: &str = "agent_0190a1b2c3d47abc8def0123456789ad";

    impl Harness {
        /// A shell the store records opening on the holder runtime, which the runtime started
        /// nothing for.
        pub(crate) async fn opening_unanswered(&self) -> String {
            self.store
                .run(|store| {
                    store.write(|w| {
                        let terminal = w.mint_terminal()?;
                        w.append(&NewEvent::Terminal {
                            terminal: terminal.clone(),
                            actor: Actor::User,
                            change: TerminalChange::Opened(TerminalOpened {
                                environment_id: w.local_environment()?,
                                cwd: "/".to_owned(),
                                linked_agent_id: None,
                                theme: None,
                                restart_of: None,
                                runtime: Some(RUNTIME.to_owned()),
                            }),
                        })?;
                        Ok::<_, bazhen_store::AppendError>(terminal.as_str().to_owned())
                    })
                })
                .await
                .unwrap()
                .unwrap()
        }

        /// The runtime starts a terminal for `id`, as one the daemon died before recording.
        pub(crate) fn start_unrecorded(&self, id: &str, linked: Option<&str>) {
            let spec = crate::terminals::NewTerminal {
                terminal_id: TerminalId::parse(id).unwrap(),
                kind: crate::terminals::Kind::Shell {
                    linked_agent_id: linked.and_then(AgentId::parse),
                },
                argv: vec!["/bin/zsh".to_owned()],
                cwd: "/".to_owned(),
                env: std::collections::BTreeMap::new(),
                theme: None,
                colours: bazhen_protocol::theme::Colours::Bazhen,
                cols: None,
                rows: None,
                generation: 0,
            };
            self.fake.set(|state| {
                state.running.insert(
                    id.to_owned(),
                    Running {
                        spec,
                        foreground: None,
                        cwd: None,
                        exited: false,
                        gone: false,
                        generation: 0,
                        title: String::new(),
                    },
                );
            });
        }

        async fn record_running(&self, id: &str) {
            let incarnation = Incarnation {
                runtime_ref: RuntimeRefPayload {
                    runtime: RUNTIME.to_owned(),
                    locator: locator_at(id, 0),
                },
            };
            self.shells
                .record(
                    &TerminalId::parse(id).unwrap(),
                    Actor::System,
                    TerminalChange::Running(incarnation),
                )
                .await
                .unwrap();
        }

        /// Each event of the shell `id` names, by type and actor, oldest first.
        fn events_of(&self, id: &str) -> Vec<(String, String)> {
            let reader = self.store.reader().unwrap();
            let events = reader.reads().events(0, 1000).unwrap();
            events
                .into_iter()
                .filter(|e| e.entity_id == id)
                .map(|e| (e.kind, e.actor))
                .collect()
        }

        /// How many terminals the store counts as starting, as the budget admits by.
        pub(crate) fn starting(&self) -> u64 {
            self.store
                .reader()
                .unwrap()
                .reads()
                .starting_terminals()
                .unwrap()
        }

        /// Returns once a command or settle waits for the shell's turn behind the one holding it.
        /// Panics if none has within 10 s, so a retry that neither waits nor ends fails the test.
        async fn turn_awaited(&self, id: &str) {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
            loop {
                let waiting = self.shells.deps.turns.waiting(id);
                if waiting {
                    return;
                }
                assert!(
                    std::time::Instant::now() < deadline,
                    "nothing waited for shell {id}'s turn within 10 s"
                );
                tokio::task::yield_now().await;
            }
        }

        /// The generation the shell's recorded locator names.
        fn locator_generation(&self, id: &str) -> Option<String> {
            let locator: bazhen_protocol::record::Record<String> =
                serde_json::from_str(&self.shell(id)?.locator?).ok()?;
            locator
                .entries()
                .iter()
                .find(|(key, _)| key == "generation")
                .map(|(_, value)| value.clone())
        }
    }

    #[test]
    fn marks_a_shell_lost_once_its_holder_is_gone() {
        let h = setup(100);
        runtime().block_on(async {
            let id = h.open("open").await.unwrap();
            h.fake.gone(&id);
            h.shells.reconcile().await.unwrap();
            assert_eq!(h.state_of(&id), Some(TerminalState::Lost));
        });
    }

    #[test]
    fn closes_a_shell_whose_shell_exited_while_the_daemon_was_down_rather_than_call_it_lost() {
        let h = setup(100);
        runtime().block_on(async {
            let id = h.open("open").await.unwrap();
            h.fake.exit_unseen(&id);
            h.shells.reconcile().await.unwrap();
            assert_eq!(
                (h.state_of(&id), h.fake.carries(&id)),
                (Some(TerminalState::Closed), false)
            );
        });
    }

    #[test]
    fn adopts_a_process_started_in_a_shells_terminal_while_the_daemon_was_down() {
        let h = setup(100);
        runtime().block_on(async {
            let id = h.open("open").await.unwrap();
            h.fake.exit_unseen(&id);
            h.fake.respawn_unseen(&id);
            h.shells.reconcile().await.unwrap();
            let adopted: Vec<_> = h
                .events_of(&id)
                .into_iter()
                .filter(|(kind, _)| kind == "terminal.process_adopted")
                .map(|(_, actor)| actor)
                .collect();
            assert_eq!(
                (
                    h.state_of(&id),
                    h.shell(&id).map(|s| s.generation),
                    h.locator_generation(&id),
                    adopted
                ),
                (
                    Some(TerminalState::Running),
                    Some(1),
                    Some("1".to_owned()),
                    vec!["system".to_owned()]
                )
            );
        });
    }

    #[test]
    fn keeps_the_recorded_mark_adopting_a_process_found_where_its_holder_s_mark_wasnt_proved() {
        let h = setup(100);
        runtime().block_on(async {
            h.fake.set(|state| state.mark = Some(MARK));
            let id = h.open("open").await.unwrap();
            h.fake.set(|state| state.mark = None);
            h.fake.exit_unseen(&id);
            h.fake.respawn_unseen(&id);
            h.shells.reconcile().await.unwrap();
            assert_eq!(
                (h.locator_generation(&id), h.recorded_mark(&id)),
                (Some("1".to_owned()), Some(MARK.to_string()))
            );
        });
    }

    /// A holder found at the shell's socket, pid and start with a mark not the one recorded is
    /// another launch at that pid: nothing of it is adopted, signalled or closed, and the shell
    /// is left as it was, each time reconcile finds it.
    #[test]
    fn adopts_nothing_of_a_holder_found_with_a_mark_not_the_one_recorded() {
        let h = setup(100);
        runtime().block_on(async {
            h.fake.set(|state| state.mark = Some(MARK));
            let id = h.open("open").await.unwrap();
            h.fake.set(|state| state.mark = Some(MARK + 1));
            h.fake.exit_unseen(&id);
            h.fake.respawn_unseen(&id);
            let events = h.events_of(&id).len();
            let reconciled = [
                h.shells.reconcile().await.is_ok(),
                h.shells.reconcile().await.is_ok(),
            ];
            let (signalled, closed) = {
                let mut seen = (0, 0);
                h.fake
                    .set(|state| seen = (state.signalled.len(), state.closed.len()));
                seen
            };
            assert_eq!(
                (
                    reconciled,
                    h.events_of(&id).len() - events,
                    h.state_of(&id),
                    h.locator_generation(&id),
                    h.recorded_mark(&id),
                    (signalled, closed),
                ),
                (
                    [true, true],
                    0,
                    Some(TerminalState::Running),
                    Some("0".to_owned()),
                    Some(MARK.to_string()),
                    (0, 0),
                )
            );
        });
    }

    #[test]
    fn adopts_a_process_that_ended_while_the_daemon_was_down_closing_the_shell_at_its_generation() {
        let h = setup(100);
        runtime().block_on(async {
            let id = h.open("open").await.unwrap();
            h.fake.exit_unseen(&id);
            h.fake.respawn_unseen(&id);
            h.fake.exit_unseen(&id);
            h.shells.reconcile().await.unwrap();
            let kinds: Vec<_> = h.events_of(&id).into_iter().map(|(kind, _)| kind).collect();
            assert_eq!(
                (
                    h.state_of(&id),
                    h.shell(&id).map(|s| s.generation),
                    &kinds[kinds.len() - 3..]
                ),
                (
                    Some(TerminalState::Closed),
                    Some(1),
                    &[
                        "terminal.process_adopted".to_owned(),
                        "terminal.closing".to_owned(),
                        "terminal.closed".to_owned()
                    ][..]
                )
            );
        });
    }

    #[test]
    fn leaves_a_running_shell_running() {
        let h = setup(100);
        runtime().block_on(async {
            let id = h.open("open").await.unwrap();
            h.shells.reconcile().await.unwrap();
            assert_eq!(h.state_of(&id), Some(TerminalState::Running));
        });
    }

    #[test]
    fn settles_a_shell_the_daemon_died_opening_by_whether_its_terminal_appeared() {
        let h = setup(100);
        runtime().block_on(async {
            let appeared = h.opening_unanswered().await;
            let never = h.opening_unanswered().await;
            h.start_unrecorded(&appeared, None);
            h.shells.reconcile().await.unwrap();
            assert_eq!(
                [h.state_of(&appeared), h.state_of(&never)],
                [Some(TerminalState::Running), Some(TerminalState::Failed)]
            );
            assert_eq!(h.locator_generation(&appeared), Some("0".to_owned()));
            assert_eq!(h.fake.state.lock().unwrap().running.len(), 1);
        });
    }

    #[test]
    fn finishes_the_close_of_a_shell_left_closing_once_its_holder_is_gone() {
        let h = setup(100);
        runtime().block_on(async {
            let id = h.open("open").await.unwrap();
            h.shells
                .record(
                    &TerminalId::parse(&id).unwrap(),
                    Actor::User,
                    TerminalChange::Closing,
                )
                .await
                .unwrap();
            h.fake.gone(&id);
            h.shells.reconcile().await.unwrap();
            assert_eq!(h.state_of(&id), Some(TerminalState::Closed));
        });
    }

    #[test]
    fn closes_a_shell_the_daemon_died_opening_whose_shell_then_exited() {
        let h = setup(100);
        runtime().block_on(async {
            let id = h.opening_unanswered().await;
            h.start_unrecorded(&id, None);
            h.fake.exit_unseen(&id);
            h.shells.reconcile().await.unwrap();
            assert_eq!(
                (h.state_of(&id), h.fake.carries(&id)),
                (Some(TerminalState::Closed), false)
            );
        });
    }

    #[test]
    fn drops_the_agent_from_a_kept_shells_terminal_that_still_names_it() {
        let h = setup(100);
        runtime().block_on(async {
            let id = h.opening_unanswered().await;
            h.start_unrecorded(&id, Some(AGENT));
            h.record_running(&id).await;
            h.shells.reconcile().await.unwrap();
            assert_eq!(
                (h.state_of(&id), h.fake.spec_of(&id).kind),
                (
                    Some(TerminalState::Running),
                    crate::terminals::Kind::Shell {
                        linked_agent_id: None
                    }
                )
            );
        });
    }

    #[test]
    fn concludes_nothing_while_the_runtime_cant_be_reached() {
        let h = setup(100);
        runtime().block_on(async {
            let id = h.open("open").await.unwrap();
            h.fake.gone(&id);
            h.fake.set(|state| state.reach = Reach::Unreachable);
            h.shells.reconcile().await.unwrap();
            assert_eq!(h.state_of(&id), Some(TerminalState::Running));
        });
    }

    #[test]
    fn says_it_could_not_read_the_runtimes_shells_and_concludes_nothing() {
        let h = setup(100);
        let said = Said::default();
        let _logging = said.logging();
        runtime().block_on(async {
            let id = h.open("open").await.unwrap();
            h.fake.gone(&id);
            h.fake.set(|state| state.reads_refused = Some(unreadable()));
            h.shells.reconcile().await.unwrap();
            assert_eq!(h.state_of(&id), Some(TerminalState::Running));
            assert_eq!(said.times("reconcile: could not read environment"), 1);
        });
    }

    #[test]
    fn leaves_a_shell_the_runtime_doesnt_list_while_what_ran_it_may_still_run_it() {
        let h = setup(100);
        let said = Said::default();
        let _logging = said.logging();
        runtime().block_on(async {
            let id = h.open("open").await.unwrap();
            h.fake.set(|state| {
                state.running.remove(&id);
                state.unproven.insert(id.clone());
            });
            h.shells.reconcile().await.unwrap();
            assert_eq!(h.state_of(&id), Some(TerminalState::Running));
            assert_eq!(
                said.times(&format!(
                    "reconcile: shell {id}'s terminal may still run on its old holder; trying again each tick"
                )),
                1
            );
        });
    }

    #[test]
    fn marks_a_shell_on_a_runtime_this_daemon_doesnt_run_lost_once_and_leaves_the_rest() {
        let h = setup(100);
        let said = Said::default();
        let _logging = said.logging();
        runtime().block_on(async {
            let id = h.open("open").await.unwrap();
            let ours = h.open("ours").await.unwrap();
            let on_tmux = id.clone();
            h.store
                .run(move |store| {
                    store.write(|w| {
                        w.connection().execute(
                            "UPDATE terminals SET runtime_kind = 'tmux' WHERE id = ?",
                            [&on_tmux],
                        )
                    })
                })
                .await
                .unwrap()
                .unwrap();
            h.shells.reconcile().await.unwrap();
            h.shells.reconcile().await.unwrap();
            let lost = |id: &str| {
                h.events_of(id)
                    .iter()
                    .filter(|(kind, _)| kind == "terminal.lost")
                    .count()
            };
            assert_eq!(
                (h.state_of(&id), lost(&id), h.state_of(&ours), lost(&ours)),
                (
                    Some(TerminalState::Lost),
                    1,
                    Some(TerminalState::Running),
                    0
                )
            );
            assert_eq!(
                said.times(&format!(
                    "reconcile: shell {id} was on tmux, which this daemon doesn't run: marked lost, leaving whatever ran it there alone"
                )),
                1
            );
        });
    }

    #[test]
    fn settles_each_state_a_shell_on_another_runtime_was_left_in_once_asking_the_runtime_nothing() {
        let h = setup(100);
        let said = Said::default();
        let _logging = said.logging();
        runtime().block_on(async {
            let mut cases = Vec::new();
            for (key, state, settled, event) in [
                ("creating", "creating", TerminalState::Failed, "terminal.failed"),
                ("closing", "closing", TerminalState::Closed, "terminal.closed"),
                ("exited", "exited", TerminalState::Lost, "terminal.lost"),
            ] {
                let id = h.open(key).await.unwrap();
                let at = id.clone();
                h.store
                    .run(move |store| {
                        store.write(|w| {
                            w.connection().execute(
                                "UPDATE terminals SET runtime_kind = 'tmux', state = ? WHERE id = ?",
                                [state, at.as_str()],
                            )
                        })
                    })
                    .await
                    .unwrap()
                    .unwrap();
                cases.push((id, settled, event));
            }
            h.fake.set(|state| state.closed.clear());
            h.shells.reconcile().await.unwrap();
            h.shells.reconcile().await.unwrap();
            let mut asked = Vec::new();
            h.fake.set(|state| {
                asked.extend(state.closed.iter().cloned());
                asked.extend(state.respawned.iter().map(|(id, _)| id.clone()));
                asked.extend(state.unlinked.iter().cloned());
                asked.extend(state.signalled.iter().map(|(id, _)| id.clone()));
            });
            for (id, settled, event) in cases {
                let recorded = h
                    .events_of(&id)
                    .iter()
                    .filter(|(kind, _)| kind == event)
                    .count();
                let logged = said.times(&format!(
                    "reconcile: shell {id} was on tmux, which this daemon doesn't run: marked {}, leaving whatever ran it there alone",
                    event.trim_start_matches("terminal.")
                ));
                assert_eq!(
                    (h.state_of(&id), recorded, asked.contains(&id), logged),
                    (Some(settled), 1, false, 1),
                    "{id}"
                );
            }
        });
    }

    #[test]
    fn settles_on_a_later_try_a_shell_left_creating_while_the_runtime_couldnt_be_reached() {
        let h = setup(100);
        runtime().block_on(async {
            let id = h.opening_unanswered().await;
            h.fake.set(|state| {
                state.reach = Reach::Unreachable;
                state.unproven.insert(id.clone());
            });
            h.shells.reconcile().await.unwrap();
            let at_start = (h.state_of(&id), h.starting());
            h.fake.set(|state| {
                state.reach = Reach::Answers;
                state.unproven.clear();
            });
            h.shells.reconcile_again().await;
            assert_eq!(
                (at_start, (h.state_of(&id), h.starting())),
                (
                    (Some(TerminalState::Creating), 1),
                    (Some(TerminalState::Failed), 0)
                )
            );
        });
    }

    #[test]
    fn fails_a_shell_a_daemon_died_opening_by_its_own_socket_while_the_runtimes_shells_cant_be_read()
     {
        let h = setup(100);
        runtime().block_on(async {
            let id = h.opening_unanswered().await;
            h.fake.set(|state| state.reads_refused = Some(unreadable()));
            h.shells.reconcile().await.unwrap();
            assert_eq!(
                (h.state_of(&id), h.starting()),
                (Some(TerminalState::Failed), 0)
            );
        });
    }

    #[test]
    fn keeps_opening_a_shell_the_runtime_doesnt_list_until_its_socket_proves_none_started() {
        let h = setup(100);
        runtime().block_on(async {
            let id = h.opening_unanswered().await;
            h.fake
                .set(|state| state.hello_margin = std::time::Duration::from_secs(3600));
            h.shells.reconcile().await.unwrap();
            let unproved = h.state_of(&id);
            h.fake
                .set(|state| state.hello_margin = std::time::Duration::ZERO);
            h.shells.reconcile_again().await;
            assert_eq!(
                (unproved, h.state_of(&id)),
                (Some(TerminalState::Creating), Some(TerminalState::Failed))
            );
        });
    }

    /// Given up, a shell no longer holds a start, but stays open, and closed, until its own
    /// socket proves nothing started it.
    #[test]
    fn gives_up_opening_a_shell_unproved_past_the_limit_closing_it_once_proved_never_started() {
        let h = setup(100);
        runtime().block_on(async {
            let id = h.opening_unanswered().await;
            h.fake.set(|state| {
                state.reach = Reach::Unreachable;
                state.unproven.insert(id.clone());
            });
            h.shells.reconcile().await.unwrap();
            let within = h.state_of(&id);
            let past = h.again(None).giving_up(std::time::Duration::ZERO);
            past.reconcile().await.unwrap();
            let given_up = (h.state_of(&id), h.starting(), h.recoverable());
            past.reconcile_again().await;
            let still = h.state_of(&id);
            h.fake.set(|state| {
                state.unproven.clear();
            });
            past.reconcile_again().await;
            assert_eq!(
                (within, given_up, still, h.state_of(&id)),
                (
                    Some(TerminalState::Creating),
                    (Some(TerminalState::Closing), 0, 1),
                    Some(TerminalState::Closing),
                    Some(TerminalState::Closed)
                )
            );
        });
    }

    #[test]
    fn closes_the_holder_that_answers_for_a_shell_given_up_opening() {
        let h = setup(100);
        runtime().block_on(async {
            let id = h.opening_unanswered().await;
            h.fake.set(|state| {
                state.reach = Reach::Unreachable;
                state.unproven.insert(id.clone());
            });
            let past = h.again(None).giving_up(std::time::Duration::ZERO);
            past.reconcile().await.unwrap();
            let given_up = h.state_of(&id);
            h.start_unrecorded(&id, None);
            h.fake.set(|state| {
                state.reach = Reach::Answers;
                state.unproven.clear();
            });
            past.reconcile_again().await;
            assert_eq!(
                (given_up, h.state_of(&id), h.fake.carries(&id)),
                (
                    Some(TerminalState::Closing),
                    Some(TerminalState::Closed),
                    false
                )
            );
        });
    }

    /// A start that ended without recording its shell running or failed leaves it opening:
    /// past its deadline it is given up in the same run, and a holder that answers for it late
    /// is closed, as after a restart.
    #[test]
    fn gives_up_in_its_run_a_shell_its_start_left_opening_and_closes_a_holder_answering_late() {
        let h = setup(100);
        runtime().block_on(async {
            let now = h.again(None).giving_up(std::time::Duration::ZERO);
            let id = h.opening_unanswered().await;
            now.began_opening(&id);
            now.reconcile_again().await;
            let given_up = (h.state_of(&id), h.starting());
            h.start_unrecorded(&id, None);
            now.reconcile_again().await;
            assert_eq!(
                (given_up, h.state_of(&id), h.fake.carries(&id)),
                (
                    (Some(TerminalState::Closing), 0),
                    Some(TerminalState::Closed),
                    false
                )
            );
        });
    }

    /// A shell opened through `open` whose running record is lost is given up in the same run,
    /// timed from when the start began opening it, and its holder closed once it answers.
    #[test]
    fn gives_up_in_its_run_a_shell_opened_whose_running_record_failed() {
        let h = setup(100);
        runtime().block_on(async {
            let now = h.again(None).giving_up(std::time::Duration::ZERO);
            crate::testing::failing_appends(&h.store, "terminal.running").await;
            let opened = now
                .open(&crate::shells::tests::opening("lost-record"), None)
                .await;
            let id = h
                .listed()
                .into_iter()
                .map(|shell| shell.id.as_str().to_owned())
                .next()
                .unwrap();
            h.fake.set(|state| {
                state.reach = Reach::Unreachable;
                state.unproven.insert(id.clone());
            });
            now.reconcile_again().await;
            let given_up = (h.state_of(&id), h.starting());
            h.fake.set(|state| {
                state.reach = Reach::Answers;
                state.unproven.clear();
            });
            now.reconcile_again().await;
            assert_eq!(
                (
                    opened.is_err(),
                    given_up,
                    h.state_of(&id),
                    h.fake.carries(&id)
                ),
                (
                    true,
                    (Some(TerminalState::Closing), 0),
                    Some(TerminalState::Closed),
                    false
                )
            );
        });
    }

    /// Its start recording it running while the give-up waited for its turn, the shell is left
    /// as it is: one that ever ran is never given up.
    #[test]
    fn never_gives_up_a_shell_its_start_recorded_running_while_the_give_up_waited() {
        let h = setup(100);
        runtime().block_on(async {
            let now = h.again(None).giving_up(std::time::Duration::ZERO);
            let id = h.opening_unanswered().await;
            now.began_opening(&id);
            let turn = now.turns().take(&id).await;
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
            tokio::join!(now.reconcile_again(), async {
                while !now.turns().waiting(&id) {
                    assert!(
                        std::time::Instant::now() < deadline,
                        "nothing waited for shell {id}'s turn within 10 s"
                    );
                    tokio::task::yield_now().await;
                }
                h.record_running(&id).await;
                drop(turn);
            });
            now.reconcile_again().await;
            let kinds: Vec<String> = h.events_of(&id).into_iter().map(|(kind, _)| kind).collect();
            assert_eq!(
                (h.state_of(&id), kinds),
                (
                    Some(TerminalState::Running),
                    vec!["terminal.opened".to_owned(), "terminal.running".to_owned()]
                )
            );
        });
    }

    /// Only a shell still opening is said to be given up on, and when; only one a holder was
    /// recorded for is said to have started; and only one the daemon closed on its own finding,
    /// not one the user closed while it opened, is said to be given up.
    #[test]
    fn says_when_a_shell_opening_is_given_up_whether_it_started_and_whether_it_was() {
        let h = setup(100);
        runtime().block_on(async {
            h.opening_unanswered().await;
            h.open("open").await.unwrap();
            let given_up = h.opening_unanswered().await;
            h.mark(&given_up, TerminalChange::Closing).await;
            let user_closed = h.opening_unanswered().await;
            h.shells
                .record(
                    &TerminalId::parse(&user_closed).unwrap(),
                    Actor::User,
                    TerminalChange::Closing,
                )
                .await
                .unwrap();
            let time = |at: &str| at.parse::<jiff::Timestamp>().unwrap();
            let listed: Vec<(TerminalState, Option<bool>, Option<i64>, bool)> = h
                .listed()
                .into_iter()
                .map(|shell| {
                    let margin = shell.gives_up_at.as_deref().map(|at| {
                        (time(at) - time(shell.opened_at.as_deref().unwrap())).get_seconds()
                    });
                    (shell.state, shell.started, margin, shell.given_up)
                })
                .collect();
            assert_eq!(
                listed,
                vec![
                    (TerminalState::Creating, Some(false), Some(120), false),
                    (TerminalState::Running, Some(true), None, false),
                    (TerminalState::Closing, Some(false), None, true),
                    (TerminalState::Closing, Some(false), None, false),
                ]
            );
        });
    }

    #[test]
    fn closes_a_shell_left_closing_whose_holder_still_runs_it() {
        let h = setup(100);
        runtime().block_on(async {
            let id = h.open("open").await.unwrap();
            h.mark(&id, TerminalChange::Closing).await;
            h.shells.reconcile().await.unwrap();
            assert_eq!(
                (h.state_of(&id), h.fake.carries(&id)),
                (Some(TerminalState::Closed), false)
            );
        });
    }

    #[test]
    fn marks_lost_on_a_later_try_a_shell_whose_holder_went_while_the_runtime_couldnt_be_read() {
        let h = setup(100);
        runtime().block_on(async {
            let id = h.open("open").await.unwrap();
            h.fake.gone(&id);
            h.fake.set(|state| state.reads_refused = Some(unreadable()));
            h.shells.reconcile().await.unwrap();
            let at_start = h.state_of(&id);
            h.fake.set(|state| state.reads_refused = None);
            h.shells.reconcile_again().await;
            assert_eq!(
                (at_start, h.state_of(&id)),
                (Some(TerminalState::Running), Some(TerminalState::Lost))
            );
        });
    }

    #[test]
    fn never_settles_on_a_later_try_a_shell_opened_since_the_start() {
        let h = setup(100);
        runtime().block_on(async {
            let kept = h.opening_unanswered().await;
            h.fake.set(|state| {
                state.reach = Reach::Unreachable;
                state.unproven.insert(kept.clone());
            });
            h.shells.reconcile().await.unwrap();
            let since = h.opening_unanswered().await;
            h.fake.set(|state| {
                state.reach = Reach::Answers;
                state.unproven.clear();
            });
            h.shells.reconcile_again().await;
            assert_eq!(
                [h.state_of(&kept), h.state_of(&since)],
                [Some(TerminalState::Failed), Some(TerminalState::Creating)]
            );
        });
    }

    #[test]
    fn marks_lost_on_a_later_try_a_shell_whose_holder_wasnt_yet_shown_gone_at_start() {
        let h = setup(100);
        runtime().block_on(async {
            let id = h.open("open").await.unwrap();
            h.fake.set(|state| {
                state.running.remove(&id);
                state.unproven.insert(id.clone());
            });
            h.shells.reconcile().await.unwrap();
            let at_start = h.state_of(&id);
            h.fake.set(|state| {
                state.unproven.remove(&id);
            });
            h.shells.reconcile_again().await;
            assert_eq!(
                (at_start, h.state_of(&id)),
                (Some(TerminalState::Running), Some(TerminalState::Lost))
            );
        });
    }

    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn waits_for_a_users_close_of_a_kept_shell_rather_than_close_it_under_it() {
        bazhen_test_signal::require_sandbox().unwrap();
        let h = setup(100);
        runtime().block_on(async {
            let id = h.open("open").await.unwrap();
            h.fake.set(|state| state.reads_refused = Some(unreadable()));
            h.shells.reconcile().await.unwrap();
            let held = Held::shut();
            h.fake.set(|state| {
                state.reads_refused = None;
                state.hold_closes = Some(held.clone());
            });
            let shells = Arc::clone(&h.shells);
            let close = bazhen_protocol::shells::CloseShellRequest {
                idempotency_key: "c".to_owned(),
                generation: 0,
                confirm_busy: Some(true),
                confirmed_program: None,
                force: None,
            };
            let tasks = tokio_util::task::TaskTracker::new();
            let shut = id.clone();
            let closing = tasks.spawn(async move { shells.close(&shut, &close, None).await });
            // Its terminal gone, the close yet to record it closed.
            held.reached().await;
            let shells = Arc::clone(&h.shells);
            let mut trying = tasks.spawn(async move { shells.reconcile_again().await });
            let tried = tokio::select! {
                tried = &mut trying => {
                    tried.unwrap();
                    true
                }
                () = h.turn_awaited(&id) => false,
            };
            held.go.add_permits(1);
            let answered = closing.await.unwrap();
            if !tried {
                trying.await.unwrap();
            }
            let recorded_closed = h
                .events_of(&id)
                .into_iter()
                .filter(|(kind, _)| kind == "terminal.closed")
                .count();
            assert_eq!(
                (answered.is_ok(), h.state_of(&id), recorded_closed),
                (true, Some(TerminalState::Closed), 1),
                "{answered:?}"
            );
        });
    }

    #[test]
    fn leaves_a_kept_shell_closed_while_a_later_try_read_the_runtime_as_it_was_closed() {
        let h = setup(100);
        let said = Said::default();
        let _logging = said.logging();
        runtime().block_on(async {
            let id = h.open("open").await.unwrap();
            h.fake.set(|state| state.reads_refused = Some(unreadable()));
            h.shells.reconcile().await.unwrap();
            let held = Held::shut();
            h.fake.set(|state| {
                state.reads_refused = None;
                state.hold_inventory = Some(held.clone());
            });
            let shells = Arc::clone(&h.shells);
            let trying = tokio_util::task::TaskTracker::new()
                .spawn(async move { shells.reconcile_again().await });
            held.reached().await;
            // A close recorded meanwhile, its holder ended.
            h.fake.set(|state| {
                state.running.remove(&id);
            });
            h.mark(&id, TerminalChange::Closing).await;
            h.mark(
                &id,
                TerminalChange::Closed(bazhen_protocol::events::TerminalClosed {
                    reason: bazhen_protocol::events::TerminalClosedReason::User,
                }),
            )
            .await;
            let closed = h.events_of(&id).len();
            held.go.add_permits(1);
            trying.await.unwrap();
            assert_eq!(
                (
                    h.state_of(&id),
                    h.events_of(&id).len(),
                    said.times("reconcile: could not settle shell"),
                    said.times("reconcile: settled the shells it couldn't before")
                ),
                (Some(TerminalState::Closed), closed, 0, 1)
            );
        });
    }

    #[test]
    fn says_a_lasting_failure_once_and_once_that_the_shells_it_kept_are_settled() {
        let h = setup(100);
        let said = Said::default();
        let _logging = said.logging();
        runtime().block_on(async {
            h.open("open").await.unwrap();
            h.fake.set(|state| state.reads_refused = Some(unreadable()));
            h.shells.reconcile().await.unwrap();
            h.shells.reconcile_again().await;
            h.shells.reconcile_again().await;
            h.fake.set(|state| state.reads_refused = None);
            h.shells.reconcile_again().await;
            h.shells.reconcile_again().await;
            assert_eq!(
                (
                    said.times("reconcile: could not read environment"),
                    said.times("reconcile: settled the shells it couldn't before")
                ),
                (1, 1)
            );
        });
    }

    #[test]
    fn closes_on_a_later_try_an_exited_shell_whose_close_failed_for_now() {
        let h = setup(100);
        runtime().block_on(async {
            let id = h.open("open").await.unwrap();
            h.fake.exit_unseen(&id);
            h.fake.set(|state| state.fail_closes = true);
            h.shells.reconcile().await.unwrap();
            let at_start = h.state_of(&id);
            h.fake.set(|state| state.fail_closes = false);
            h.shells.reconcile_again().await;
            assert_eq!(
                (at_start, h.state_of(&id)),
                (Some(TerminalState::Closing), Some(TerminalState::Closed))
            );
        });
    }

    #[test]
    fn tries_no_more_an_exited_shell_no_close_can_end() {
        let h = setup(100);
        let said = Said::default();
        let _logging = said.logging();
        runtime().block_on(async {
            let id = h.open("open").await.unwrap();
            h.fake.exit_unseen(&id);
            h.fake.set(|state| {
                state.closes_refused = Some(crate::terminals::TerminalError::Stale(
                    "another holder runs it".to_owned(),
                ));
            });
            let closes = h.count_closes();
            h.shells.reconcile().await.unwrap();
            h.shells.reconcile_again().await;
            assert_eq!(
                (
                    h.state_of(&id),
                    closes.load(std::sync::atomic::Ordering::SeqCst),
                    said.times(&format!("reconcile: can't settle shell {id}"))
                ),
                (Some(TerminalState::Closing), 1, 1)
            );
        });
    }

    /// A user's close of `id`, answered whether it was refused.
    async fn close_fails(h: &Harness, id: &str, key: &str) -> bool {
        let close = bazhen_protocol::shells::CloseShellRequest {
            idempotency_key: key.to_owned(),
            generation: 0,
            confirm_busy: Some(true),
            confirmed_program: None,
            force: None,
        };
        h.shells.close(id, &close, None).await.is_err()
    }

    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn tries_again_each_tick_only_the_shell_a_close_left_closing_saying_why_once() {
        bazhen_test_signal::require_sandbox().unwrap();
        let h = setup(100);
        let said = Said::default();
        let _logging = said.logging();
        runtime().block_on(async {
            let nobodys = h.open("a").await.unwrap();
            let left = h.open("b").await.unwrap();
            h.fake.set(|state| state.fail_closes = true);
            let failed = close_fails(&h, &left, "c").await;
            let asked = Arc::new(std::sync::Mutex::new(Vec::new()));
            let seen = Arc::clone(&asked);
            *h.fake.on_close.lock().unwrap() =
                Some(crate::terminals::fake::OnClose(Box::new(move |id| {
                    seen.lock().unwrap().push(id.to_owned());
                })));
            h.shells.reconcile_again().await;
            h.shells.reconcile_again().await;
            let told = said.times(&format!("reconcile: could not settle shell {left}"));
            h.fake.set(|state| state.fail_closes = false);
            h.shells.reconcile_again().await;
            h.shells.reconcile_again().await;
            assert_eq!(
                (failed, told, asked.lock().unwrap().clone()),
                (true, 1, vec![left.clone(); 3])
            );
            assert_eq!(
                [h.state_of(&left), h.state_of(&nobodys)],
                [Some(TerminalState::Closed), Some(TerminalState::Running)]
            );
        });
    }

    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn records_closed_a_shell_left_closing_on_a_changed_holder_once_that_has_ended() {
        bazhen_test_signal::require_sandbox().unwrap();
        let h = setup(100);
        runtime().block_on(async {
            let id = h.open("open").await.unwrap();
            h.fake.set(|state| {
                state.closes_refused = Some(TerminalError::Stale("another runs it".to_owned()));
            });
            let failed = close_fails(&h, &id, "c").await;
            h.shells.reconcile_again().await;
            let while_it_runs = h.state_of(&id);
            h.fake.set(|state| {
                state.running.remove(&id);
            });
            h.shells.reconcile_again().await;
            assert_eq!(
                (failed, while_it_runs, h.state_of(&id)),
                (
                    true,
                    Some(TerminalState::Closing),
                    Some(TerminalState::Closed)
                )
            );
        });
    }

    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn keeps_for_the_next_tick_a_shell_a_close_left_closing_while_one_tried_the_others() {
        bazhen_test_signal::require_sandbox().unwrap();
        let h = setup(100);
        runtime().block_on(async {
            let tried = h.open("a").await.unwrap();
            let since = h.open("b").await.unwrap();
            h.fake.set(|state| state.fail_closes = true);
            let first = close_fails(&h, &tried, "c").await;
            let held = Held::shut();
            h.fake
                .set(|state| state.hold_inventory = Some(held.clone()));
            let shells = Arc::clone(&h.shells);
            let trying = tokio_util::task::TaskTracker::new()
                .spawn(async move { shells.reconcile_again().await });
            held.reached().await;
            let second = close_fails(&h, &since, "d").await;
            h.fake.set(|state| {
                state.fail_closes = false;
                state.hold_inventory = None;
            });
            held.go.add_permits(1);
            trying.await.unwrap();
            h.shells.reconcile_again().await;
            assert_eq!(
                (first, second, h.state_of(&since)),
                (true, true, Some(TerminalState::Closed))
            );
        });
    }
}
