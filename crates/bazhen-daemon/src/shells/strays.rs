//! Closing the holders the runtime still lists for shells the store records closed or failed: a
//! forced close records past a holder it couldn't end, and a start recorded failed may yet have
//! started one. Nothing else reads a shell once it has ended, so such a holder would run on with
//! nothing to end it.

use std::collections::{HashMap, HashSet};
use std::sync::PoisonError;

use bazhen_protocol::ids::TerminalId;
use bazhen_protocol::shells::TerminalState;
use bazhen_store::ShellRow;

use super::{RUNTIME, Shells};
use crate::terminals::FoundShell;

/// The ticks between sweeps nothing asked for: a minute of five-second ticks. A sweep says hello
/// to every holder, and one that accepts but never answers holds the tick for its whole wait, so
/// the tick sweeps only when something may have left a stray, and otherwise rarely.
const SWEEP_EVERY: u32 = 12;

/// The longest wait, in sweeps, before a holder whose close failed is tried again: five minutes
/// of sweeps nothing asked for.
const MAX_BACKOFF: u32 = 5;

/// What the sweep carries from one sweep to the next: each stray it couldn't close, the last
/// failure of a whole read, so a lasting one is said once, whether a sweep was asked for, and the
/// ticks since the last one nothing asked for.
#[derive(Debug, Default)]
pub(crate) struct Strays {
    failed: HashMap<String, Failed>,
    fault: Option<String>,
    asked: bool,
    ticks: u32,
}

/// A stray whose last close failed: what that failure said, and the sweeps before it is tried
/// again.
#[derive(Debug)]
struct Failed {
    said: String,
    wait: u32,
    backoff: u32,
}

/// Whether `shell` has ended for good on this runtime: no command or settle puts a holder back
/// under it.
fn ended(shell: &ShellRow) -> bool {
    shell.runtime_kind == RUNTIME
        && matches!(shell.state, TerminalState::Closed | TerminalState::Failed)
}

impl Shells {
    /// Asks the next tick to sweep: a shell was just recorded closed or failed while its holder may
    /// still run.
    pub(crate) fn sweep_strays_soon(&self) {
        self.strays().asked = true;
    }

    /// Sweeps on the tick after one was asked for, and otherwise every `SWEEP_EVERY` ticks, for a
    /// stray nothing asked about, such as one whose close failed or a holder that answers late.
    pub(crate) async fn close_strays_on_tick(&self) {
        let due = {
            let mut strays = self.strays();
            strays.ticks = (strays.ticks + 1) % SWEEP_EVERY;
            std::mem::take(&mut strays.asked) || strays.ticks == 0
        };
        if due {
            self.close_strays().await;
        }
    }

    /// Closes each holder the runtime lists for a shell this store records closed or failed,
    /// ending what runs in it. The start runs it, and the tick when `close_strays_on_tick` says.
    ///
    /// A holder is closed only when the runtime lists it as its own: at that terminal's socket in
    /// this daemon's root, saying hello as that terminal, with this runtime's tags. Its shell must
    /// be one this store recorded on this runtime, and ended. The close goes to the holder at the
    /// pid and start it was listed with, and one that has changed since refuses it. Its mark isn't
    /// asked for. A mark tells the holder a record names from another launch at its pid, but here
    /// no record is matched: the shell has ended, so any holder still answering for it is surplus,
    /// whichever launch it is. A holder whose mark couldn't be proved would otherwise run for good.
    ///
    /// A holder of a shell this store never recorded is left alone, as one another store may
    /// own, and so is one of a shell still running, opening, closing or lost, which reconcile and
    /// the shell's commands answer for. One a command holds the turn of, one that couldn't be
    /// read, and one whose last close failed and is still waiting out its backoff are left for a
    /// later sweep.
    ///
    /// A stray the runtime lists as unreadable, one that accepts but never says hello, is never
    /// closed here: it can't be told apart from a holder another store owns. It is only kept from
    /// hiding the strays that can be read.
    pub(crate) async fn close_strays(&self) {
        let read = match self.deps.terminals.shells().await {
            Ok(read) => {
                self.strays().fault = None;
                read
            }
            Err(err) => {
                let said = format!("could not read the {RUNTIME} shells: {err}");
                let mut strays = self.strays();
                if strays.fault.as_ref() != Some(&said) {
                    tracing::warn!("bazhen: shells: strays: {said}");
                }
                strays.fault = Some(said);
                return;
            }
        };
        let listed: HashSet<String> = read
            .found
            .iter()
            .map(|found| found.terminal.terminal_id.as_str())
            .chain(read.unreadable.iter().map(TerminalId::as_str))
            .map(str::to_owned)
            .collect();
        self.strays().failed.retain(|id, _| listed.contains(id));
        for found in &read.found {
            if self.stray_due(found.terminal.terminal_id.as_str()) {
                self.close_stray(found).await;
            }
        }
    }

    fn strays(&self) -> std::sync::MutexGuard<'_, Strays> {
        self.strays.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether the stray `id` names is tried this sweep: one whose last close failed waits out its
    /// backoff first.
    fn stray_due(&self, id: &str) -> bool {
        match self.strays().failed.get_mut(id) {
            Some(failed) if failed.wait > 0 => {
                failed.wait -= 1;
                false
            }
            _ => true,
        }
    }

    /// Closes `found` if its shell has ended, in the shell's turn unless a command holds it.
    async fn close_stray(&self, found: &FoundShell) {
        let id = found.terminal.terminal_id.as_str();
        let Some(_turn) = self.deps.turns.try_take(id) else {
            return;
        };
        let shell = match self.shell(id).await {
            Ok(Some(shell)) if ended(&shell) => shell,
            Ok(_) => {
                self.strays().failed.remove(id);
                return;
            }
            Err(err) => {
                self.stray_failed(id, format!("shell {id} couldn't be read: {err}"));
                return;
            }
        };
        let state = shell.state.as_str();
        match self.deps.terminals.close(&found.terminal).await {
            Ok(()) => {
                self.strays().failed.remove(id);
                tracing::info!(
                    "bazhen: shells: closed the holder still running shell {id}, which was recorded {state}"
                );
            }
            Err(err) => self.stray_failed(
                id,
                format!(
                    "shell {id} was recorded {state} while its holder still runs, and that holder can't be closed: {err}"
                ),
            ),
        }
    }

    /// Notes that the stray `id` names couldn't be closed, saying why unless that was said last,
    /// and waits twice as long as last time, up to `MAX_BACKOFF`, before trying it again.
    fn stray_failed(&self, id: &str, said: String) {
        let mut strays = self.strays();
        let failed = strays.failed.entry(id.to_owned()).or_insert(Failed {
            said: String::new(),
            wait: 0,
            backoff: 0,
        });
        if failed.said != said {
            tracing::warn!("bazhen: shells: {said}; trying again later");
        }
        failed.backoff = (failed.backoff * 2).clamp(1, MAX_BACKOFF);
        failed.wait = failed.backoff;
        failed.said = said;
    }
}

#[cfg(test)]
mod tests {
    use bazhen_protocol::events::{TerminalClosed, TerminalClosedReason, TerminalOpened};
    use bazhen_protocol::shells::CloseShellRequest;
    use bazhen_store::{Actor, NewEvent, TerminalChange};

    use super::*;
    use crate::shells::ShellError;
    use crate::shells::tests::{Harness, Said, setup};
    use crate::testing::runtime;

    fn forced(key: &str) -> CloseShellRequest {
        CloseShellRequest {
            idempotency_key: key.to_owned(),
            generation: 0,
            confirm_busy: Some(true),
            confirmed_program: None,
            force: Some(true),
        }
    }

    impl Harness {
        /// A running shell the store records closed, its holder still running, as a forced
        /// close leaves one whose holder couldn't be closed.
        async fn closed_past_its_holder(&self, key: &str) -> String {
            let id = self.open(key).await.unwrap();
            self.record_closed(&id).await;
            id
        }

        async fn record_closed(&self, id: &str) {
            self.record_as(id, TerminalChange::Closing).await;
            self.record_as(
                id,
                TerminalChange::Closed(TerminalClosed {
                    reason: TerminalClosedReason::User,
                }),
            )
            .await;
        }

        /// A running shell whose close failed, closed again by force through the close command.
        async fn forced_past_its_holder(&self, key: &str) -> String {
            let id = self.open(key).await.unwrap();
            self.fake.set(|state| state.fail_closes = true);
            let plain = CloseShellRequest {
                force: None,
                ..forced(&format!("{key}-close"))
            };
            assert!(self.shells.close(&id, &plain).await.is_err());
            self.shells
                .close(&id, &forced(&format!("{key}-force")))
                .await
                .unwrap();
            self.fake.set(|state| state.fail_closes = false);
            id
        }

        fn runs(&self, id: &str) -> bool {
            self.fake
                .state
                .lock()
                .unwrap()
                .running
                .get(id)
                .is_some_and(|running| !running.gone)
        }

        fn closed_holders(&self) -> Vec<String> {
            self.fake.state.lock().unwrap().closed.clone()
        }

        /// A shell the store records opening on `runtime`.
        async fn opened_on(&self, runtime: &str) -> String {
            let runtime = runtime.to_owned();
            self.store
                .run(move |store| {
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
                                runtime: Some(runtime),
                            }),
                        })?;
                        Ok::<_, bazhen_store::AppendError>(terminal.as_str().to_owned())
                    })
                })
                .await
                .unwrap()
                .unwrap()
        }

        async fn record_as(&self, id: &str, change: TerminalChange) {
            self.shells
                .record(&TerminalId::parse(id).unwrap(), Actor::System, change)
                .await
                .unwrap();
        }

        fn strays_failed(&self) -> usize {
            self.shells
                .strays
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .failed
                .len()
        }
    }

    #[test]
    fn closes_at_start_the_holder_of_a_running_shell_recorded_closed_past_it() {
        let h = setup(100);
        runtime().block_on(async {
            let id = h.closed_past_its_holder("open").await;
            let before = (h.state_of(&id), h.runs(&id));
            h.shells.reconcile().await.unwrap();
            assert_eq!(
                (before, h.runs(&id), h.closed_holders()),
                ((Some(TerminalState::Closed), true), false, vec![id])
            );
        });
    }

    #[test]
    fn closes_at_start_a_holder_that_answers_after_its_opening_shell_was_recorded_closed() {
        let h = setup(100);
        runtime().block_on(async {
            let id = h.opening_unanswered().await;
            h.record_closed(&id).await;
            h.start_unrecorded(&id, None);
            h.shells.reconcile().await.unwrap();
            assert_eq!(
                (h.state_of(&id), h.runs(&id), h.closed_holders()),
                (Some(TerminalState::Closed), false, vec![id])
            );
        });
    }

    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn closes_at_start_the_holder_of_a_running_shell_closed_by_force_past_it() {
        bazhen_test_signal::require_sandbox().unwrap();
        let h = setup(100);
        runtime().block_on(async {
            let id = h.forced_past_its_holder("open").await;
            let before = (h.state_of(&id), h.runs(&id));
            h.shells.reconcile().await.unwrap();
            assert_eq!(
                (before, h.runs(&id), h.closed_holders()),
                ((Some(TerminalState::Closed), true), false, vec![id])
            );
        });
    }

    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn closes_at_start_a_holder_that_answers_after_its_opening_shell_was_dismissed() {
        bazhen_test_signal::require_sandbox().unwrap();
        let h = setup(100);
        runtime().block_on(async {
            let id = h.opening_unanswered().await;
            h.fake.set(|state| {
                state.unproven.insert(id.clone());
            });
            let plain = CloseShellRequest {
                force: None,
                ..forced("close")
            };
            let unconfirmed = h.shells.close(&id, &plain).await;
            assert!(
                matches!(unconfirmed, Err(ShellError::ServerUnconfirmed(_))),
                "{unconfirmed:?}"
            );
            h.shells.close(&id, &forced("dismiss")).await.unwrap();
            h.start_unrecorded(&id, None);
            h.shells.reconcile().await.unwrap();
            assert_eq!(
                (h.state_of(&id), h.runs(&id), h.closed_holders()),
                (Some(TerminalState::Closed), false, vec![id])
            );
        });
    }

    #[test]
    fn closes_at_start_the_holder_of_a_shell_recorded_failed_whose_create_did_start_it() {
        let h = setup(100);
        runtime().block_on(async {
            h.fake.set(|state| state.answers_unknown = true);
            let Err(ShellError::OpenFailed(id)) = h.open("open").await else {
                panic!("an open whose create went unanswered didn't fail");
            };
            h.fake.set(|state| state.answers_unknown = false);
            let before = (h.state_of(&id), h.runs(&id));
            h.shells.reconcile().await.unwrap();
            assert_eq!(
                (before, h.runs(&id), h.closed_holders()),
                ((Some(TerminalState::Failed), true), false, vec![id])
            );
        });
    }

    #[test]
    fn leaves_the_holders_of_shells_that_havent_ended_on_this_runtime() {
        let h = setup(100);
        runtime().block_on(async {
            let running = h.open("running").await.unwrap();
            let opening = h.opening_unanswered().await;
            h.start_unrecorded(&opening, None);
            let closing = h.open("closing").await.unwrap();
            h.record_as(&closing, TerminalChange::Closing).await;
            let lost = h.open("lost").await.unwrap();
            h.record_as(&lost, TerminalChange::Lost).await;
            let elsewhere = h.opened_on("tmux").await;
            h.record_as(
                &elsewhere,
                TerminalChange::Failed(bazhen_protocol::events::TerminalFailed {
                    reason: bazhen_protocol::events::TerminalFailedReason::OpenRejected,
                }),
            )
            .await;
            h.start_unrecorded(&elsewhere, None);
            let unknown = TerminalId::mint(1, [7; 16]).as_str().to_owned();
            h.start_unrecorded(&unknown, None);
            h.shells.close_strays().await;
            let all = [running, opening, closing, lost, elsewhere, unknown];
            assert_eq!(
                (
                    h.closed_holders(),
                    all.iter().filter(|id| h.runs(id)).count()
                ),
                (Vec::<String>::new(), all.len())
            );
        });
    }

    #[test]
    fn leaves_a_stray_a_command_holds_the_turn_of_until_it_is_let_go() {
        let h = setup(100);
        runtime().block_on(async {
            let id = h.closed_past_its_holder("open").await;
            let turn = h.shells.deps.turns.try_take(&id).unwrap();
            h.shells.close_strays().await;
            let held = h.runs(&id);
            drop(turn);
            h.shells.close_strays().await;
            assert_eq!((held, h.runs(&id)), (true, false));
        });
    }

    #[test]
    fn closes_a_readable_stray_while_another_cant_be_read() {
        let h = setup(100);
        runtime().block_on(async {
            let unread = h.closed_past_its_holder("unread").await;
            let read = h.closed_past_its_holder("read").await;
            h.fake.set(|state| {
                state.unreadable.insert(unread.clone());
            });
            h.shells.close_strays().await;
            let first = (h.runs(&unread), h.runs(&read));
            h.fake.set(|state| state.unreadable.clear());
            h.shells.close_strays().await;
            assert_eq!((first, h.runs(&unread)), ((true, false), false));
        });
    }

    #[test]
    fn tries_a_stray_whose_close_keeps_failing_less_often_and_says_so_once() {
        let h = setup(100);
        let said = Said::default();
        let _logging = said.logging();
        runtime().block_on(async {
            let id = h.closed_past_its_holder("open").await;
            h.fake.set(|state| state.fail_closes = true);
            let closes = h.count_closes();
            for _ in 0..6 {
                h.shells.close_strays().await;
            }
            let tried = closes.load(std::sync::atomic::Ordering::SeqCst);
            h.fake.set(|state| state.fail_closes = false);
            for _ in 0..5 {
                h.shells.close_strays().await;
            }
            assert_eq!(
                (
                    tried,
                    said.times(&format!("shell {id} was recorded closed")),
                    h.runs(&id),
                    h.strays_failed()
                ),
                (3, 1, false, 0)
            );
        });
    }

    #[test]
    fn forgets_a_stray_whose_close_failed_once_it_is_no_longer_listed() {
        let h = setup(100);
        runtime().block_on(async {
            let id = h.closed_past_its_holder("open").await;
            h.fake.set(|state| state.fail_closes = true);
            h.shells.close_strays().await;
            let kept = h.strays_failed();
            h.fake.set(|state| {
                state.running.remove(&id);
            });
            h.shells.close_strays().await;
            assert_eq!((kept, h.strays_failed()), (1, 0));
        });
    }

    #[test]
    fn sweeps_on_the_tick_after_an_open_whose_create_may_have_started_a_holder_failed() {
        let h = setup(100);
        runtime().block_on(async {
            h.fake.set(|state| state.answers_unknown = true);
            let Err(ShellError::OpenFailed(id)) = h.open("open").await else {
                panic!("an open whose create went unanswered didn't fail");
            };
            h.fake.set(|state| state.answers_unknown = false);
            let before = h.runs(&id);
            h.shells.close_strays_on_tick().await;
            assert_eq!(
                (before, h.runs(&id), h.closed_holders()),
                (true, false, vec![id])
            );
        });
    }

    #[test]
    fn sweeps_for_a_stray_nothing_asked_about_once_a_minute_of_ticks() {
        let h = setup(100);
        runtime().block_on(async {
            let id = h.closed_past_its_holder("open").await;
            for _ in 1..SWEEP_EVERY {
                h.shells.close_strays_on_tick().await;
            }
            let before = h.runs(&id);
            h.shells.close_strays_on_tick().await;
            assert_eq!(
                (before, h.runs(&id), h.closed_holders()),
                (true, false, vec![id])
            );
        });
    }

    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn sweeps_on_the_tick_after_a_close_by_force_leaves_a_holder_running() {
        bazhen_test_signal::require_sandbox().unwrap();
        let h = setup(100);
        runtime().block_on(async {
            let running = h.forced_past_its_holder("running").await;
            let opening = h.opening_unanswered().await;
            h.fake.set(|state| {
                state.unproven.insert(opening.clone());
            });
            let plain = CloseShellRequest {
                force: None,
                ..forced("close")
            };
            let unconfirmed = h.shells.close(&opening, &plain).await;
            assert!(
                matches!(unconfirmed, Err(ShellError::ServerUnconfirmed(_))),
                "{unconfirmed:?}"
            );
            h.shells.close(&opening, &forced("dismiss")).await.unwrap();
            h.start_unrecorded(&opening, None);
            let before = (h.runs(&running), h.runs(&opening));
            h.shells.close_strays_on_tick().await;
            let mut closed = h.closed_holders();
            closed.sort();
            let mut both = vec![running.clone(), opening.clone()];
            both.sort();
            assert_eq!(
                (before, h.runs(&running), h.runs(&opening), closed),
                ((true, true), false, false, both)
            );
        });
    }
}
