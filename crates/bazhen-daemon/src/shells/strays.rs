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
use crate::terminals::{FoundShell, Recorded, Unanswering};
use crate::unanswered::{Look, Unanswered};

/// The ticks between sweeps nothing asked for: a minute of five-second ticks. A sweep says hello
/// to every holder, and one that accepts but never answers holds the tick for its whole wait, so
/// the tick sweeps only when something may have left a stray, and otherwise rarely.
const SWEEP_EVERY: u32 = 12;

/// The longest wait, in sweeps, before a holder whose close failed is tried again: five minutes
/// of sweeps nothing asked for.
const MAX_BACKOFF: u32 = 5;

/// What the sweep carries from one sweep to the next: each stray it couldn't close, each whose
/// holder hasn't answered since first seen so, the last failure of a whole read, so a lasting one
/// is said once, whether a sweep was asked for, and the ticks since the last one nothing asked
/// for.
#[derive(Debug, Default)]
pub(crate) struct Strays {
    failed: HashMap<String, Failed>,
    unanswered: Unanswered,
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
    /// A stray the runtime lists as unreadable, one that accepts but never says hello, or as
    /// unservable, one that speaks no protocol this build does, can't be asked to close. It is
    /// ended by the runtime's signal instead, on the same terms as to its shell, and only once it
    /// is still listed so on a sweep `UNANSWERED_FOR` after the one that first saw it so: a holder
    /// only slow to answer isn't ended for one missed hello. Nothing asks for a sweep for such a
    /// holder, so its sweeps come every `SWEEP_EVERY` ticks, and it is ended on the first of them
    /// at least `UNANSWERED_FOR` after the first look: a minute or two after it. The runtime
    /// sends it only to the pid the kernel names as listening at that terminal's socket, and only
    /// when that pid is the holder this store recorded for the shell, or one the runtime's create
    /// started there, and still is.
    ///
    /// On macOS the runtime also lists a stray whose socket refused the connection, as a hung
    /// holder's does once its accept queue is full. It is ended on the same terms, but only while
    /// the holder recorded for the shell still runs: a socket file a killed holder left refuses one
    /// too, and is passed over without a word.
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
        let refused: HashSet<&TerminalId> = read.refused.iter().collect();
        let unanswering: Vec<&TerminalId> = read
            .unreadable
            .iter()
            .chain(&read.unservable)
            .chain(&read.refused)
            .collect();
        let listed: HashSet<&str> = read
            .found
            .iter()
            .map(|found| found.terminal.terminal_id.as_str())
            .chain(unanswering.iter().map(|id| id.as_str()))
            .collect();
        {
            let mut strays = self.strays();
            strays.failed.retain(|id, _| listed.contains(id.as_str()));
            strays
                .unanswered
                .retain(|id| unanswering.iter().any(|listed| listed.as_str() == id));
        }
        for found in &read.found {
            if self.stray_due(found.terminal.terminal_id.as_str()) {
                self.close_stray(found).await;
            }
        }
        for id in unanswering {
            if self.stray_due(id.as_str()) {
                self.end_stray(id, refused.contains(id)).await;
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

    /// Ends the holder of `id` that can't be read or spoken to if its shell has ended, in the
    /// shell's turn unless a command holds it, once it has gone unanswered long enough. One whose
    /// socket `refused` the connection is a hung holder's only while the holder recorded for it
    /// still runs: otherwise it is a file a dead holder left, and is passed over, unsaid.
    async fn end_stray(&self, terminal: &TerminalId, refused: bool) {
        let id = terminal.as_str();
        let Some(_turn) = self.deps.turns.try_take(id) else {
            return;
        };
        let shell = match self.shell(id).await {
            Ok(Some(shell)) if ended(&shell) => shell,
            Ok(_) => {
                self.stray_forgotten(id);
                return;
            }
            Err(err) => {
                self.stray_failed(id, format!("shell {id} couldn't be read: {err}"));
                return;
            }
        };
        let state = shell.state.as_str();
        let recorded = shell.locator.map(|locator| Recorded {
            terminal_id: terminal.clone(),
            locator,
        });
        if refused {
            let runs = match &recorded {
                Some(recorded) => !self.deps.terminals.gone(recorded).await,
                None => false,
            };
            if !runs {
                self.stray_forgotten(id);
                return;
            }
        }
        let look = self.strays().unanswered.look(id);
        match look {
            Look::First => {
                tracing::warn!(
                    "bazhen: shells: shell {id} was recorded {state} while its holder still runs, and that holder doesn't answer; it is ended if it still doesn't in a minute"
                );
                return;
            }
            Look::Waiting => return,
            Look::Due => {}
        }
        match self
            .deps
            .terminals
            .end_unanswering(terminal, recorded.as_ref())
            .await
        {
            Ok(Unanswering::Ended { pid }) => {
                self.stray_forgotten(id);
                tracing::warn!(
                    "bazhen: shells: sent SIGKILL to holder pid {pid} of shell {id}, which was recorded {state}: it went a minute unanswered, and the kernel showed it as the holder recorded or started for that shell"
                );
            }
            Ok(Unanswering::Answers | Unanswering::Gone) => self.stray_forgotten(id),
            Ok(Unanswering::Left(why)) => self.stray_failed(
                id,
                format!(
                    "shell {id} was recorded {state} while its holder still runs and doesn't answer, and that holder is left running: {why}"
                ),
            ),
            Err(err) => self.stray_failed(
                id,
                format!(
                    "shell {id} was recorded {state} while its holder still runs and doesn't answer, and that holder can't be ended: {err}"
                ),
            ),
        }
    }

    /// Forgets the stray `id` names: its shell is no longer ended, or its holder answers or has
    /// gone.
    fn stray_forgotten(&self, id: &str) {
        let mut strays = self.strays();
        strays.failed.remove(id);
        strays.unanswered.forget(id);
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
    use crate::shells::tests::{Harness, setup};
    use std::time::Duration;

    use crate::terminals::fake::HOLDER_PID;
    use crate::testing::{Said, runtime};
    use crate::unanswered::UNANSWERED_FOR;

    /// Sweeps a moment apart, then one `UNANSWERED_FOR` after the first.
    const TWO_LOOKS: [Duration; 3] = [
        Duration::ZERO,
        Duration::from_secs(5),
        Duration::from_secs(55),
    ];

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
            assert!(self.shells.close(&id, &plain, None).await.is_err());
            self.shells
                .close(&id, &forced(&format!("{key}-force")), None)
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

        /// The holders the runtime was asked to end as unanswering, and did.
        fn ended_unanswering(&self) -> Vec<String> {
            self.fake.state.lock().unwrap().unanswering_ended.clone()
        }

        /// Whether `id` runs after each sweep, each `after` the last.
        async fn runs_after_sweeps(&self, id: &str, after: &[Duration]) -> Vec<bool> {
            let mut runs = Vec::new();
            for by in after {
                self.aged(*by);
                self.shells.close_strays().await;
                runs.push(self.runs(id));
            }
            runs
        }

        /// Ages every unanswering holder's first look `by`.
        fn aged(&self, by: Duration) {
            self.shells
                .strays
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .unanswered
                .backdate(by);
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
            let unconfirmed = h.shells.close(&id, &plain, None).await;
            assert!(
                matches!(&unconfirmed, Err(ShellError::Closing { why, .. }) if matches!(**why, ShellError::ServerUnconfirmed(_))),
                "{unconfirmed:?}"
            );
            h.shells.close(&id, &forced("dismiss"), None).await.unwrap();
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
    fn ends_the_unanswering_holder_of_a_shell_closed_past_it_once_it_goes_a_minute_unanswered() {
        let h = setup(100);
        let said = Said::default();
        let _logging = said.logging();
        runtime().block_on(async {
            let id = h.closed_past_its_holder("open").await;
            h.fake.set(|state| {
                state.unreadable.insert(id.clone());
            });
            let runs = h.runs_after_sweeps(&id, &TWO_LOOKS).await;
            assert_eq!(
                (
                    runs,
                    h.ended_unanswering(),
                    h.closed_holders(),
                    said.times(&format!(
                        "sent SIGKILL to holder pid {HOLDER_PID} of shell {id}, which was recorded closed"
                    )),
                    h.strays_failed(),
                ),
                (vec![true, true, false], vec![id], Vec::<String>::new(), 1, 0)
            );
        });
    }

    /// On macOS a hung holder whose accept queue is full refuses every connection, and the
    /// runtime lists its shell refused. While the holder recorded for the shell still runs, it is
    /// ended as an unreadable one is, once it goes a minute so.
    #[test]
    fn ends_the_refused_holder_of_a_shell_closed_past_it_while_that_holder_runs() {
        let h = setup(100);
        runtime().block_on(async {
            let id = h.closed_past_its_holder("open").await;
            h.fake.set(|state| {
                state.refused.insert(id.clone());
            });
            let runs = h.runs_after_sweeps(&id, &TWO_LOOKS).await;
            assert_eq!(
                (runs, h.ended_unanswering()),
                (vec![true, true, false], vec![id])
            );
        });
    }

    /// A socket file a killed holder left refuses a connection too, and its shell is listed
    /// refused, but the holder recorded for it runs no more: it is passed over, asked of no one
    /// and said nothing of.
    #[test]
    fn passes_over_a_refused_shell_whose_recorded_holder_is_gone_without_a_word() {
        let h = setup(100);
        let said = Said::default();
        let _logging = said.logging();
        runtime().block_on(async {
            let id = h.closed_past_its_holder("open").await;
            h.fake.set(|state| {
                state.refused.insert(id.clone());
            });
            h.fake.gone(&id);
            for _ in 0..4 {
                h.aged(UNANSWERED_FOR);
                h.shells.close_strays().await;
            }
            let asked = h.fake.state.lock().unwrap().unanswering_asked;
            assert_eq!(
                (asked, said.times("doesn't answer"), h.strays_failed()),
                (0, 0, 0)
            );
        });
    }

    #[test]
    fn ends_the_outdated_holder_of_a_shell_closed_past_it_once_it_goes_a_minute_unanswered() {
        let h = setup(100);
        runtime().block_on(async {
            let id = h.closed_past_its_holder("open").await;
            h.fake.set(|state| {
                state.unservable.insert(id.clone());
            });
            let runs = h.runs_after_sweeps(&id, &TWO_LOOKS).await;
            assert_eq!(
                (runs, h.ended_unanswering()),
                (vec![true, true, false], vec![id])
            );
        });
    }

    #[test]
    fn sends_nothing_to_a_stray_for_one_missed_hello_and_closes_it_once_it_answers() {
        let h = setup(100);
        runtime().block_on(async {
            let id = h.closed_past_its_holder("open").await;
            h.fake.set(|state| {
                state.unreadable.insert(id.clone());
            });
            let first = h.runs_after_sweeps(&id, &[Duration::ZERO]).await;
            h.fake.set(|state| state.unreadable.clear());
            let then = h.runs_after_sweeps(&id, &[UNANSWERED_FOR]).await;
            assert_eq!(
                (first, then, h.ended_unanswering(), h.closed_holders()),
                (vec![true], vec![false], Vec::<String>::new(), vec![id])
            );
        });
    }

    #[test]
    fn leaves_unanswering_holders_it_cant_prove_belong_to_an_ended_shell() {
        let h = setup(100);
        let said = Said::default();
        let _logging = said.logging();
        runtime().block_on(async {
            let running = h.open("running").await.unwrap();
            let unrecorded = h.opening_unanswered().await;
            h.record_closed(&unrecorded).await;
            h.start_unrecorded(&unrecorded, None);
            let unknown = TerminalId::mint(1, [7; 16]).as_str().to_owned();
            h.start_unrecorded(&unknown, None);
            let all = [running, unrecorded.clone(), unknown];
            h.fake.set(|state| state.unreadable.extend(all.iter().cloned()));
            for _ in 0..8 {
                h.aged(UNANSWERED_FOR);
                h.shells.close_strays().await;
            }
            assert_eq!(
                (
                    h.ended_unanswering(),
                    h.closed_holders(),
                    all.iter().filter(|id| h.runs(id)).count(),
                    said.times(&format!("shell {unrecorded} was recorded closed while its holder still runs and doesn't answer, and that holder is left running")),
                ),
                (Vec::<String>::new(), Vec::<String>::new(), all.len(), 1)
            );
        });
    }

    #[test]
    fn leaves_an_unanswering_stray_a_command_holds_the_turn_of_until_it_is_let_go() {
        let h = setup(100);
        runtime().block_on(async {
            let id = h.closed_past_its_holder("open").await;
            h.fake.set(|state| {
                state.unreadable.insert(id.clone());
            });
            let turn = h.shells.deps.turns.try_take(&id).unwrap();
            let held = h.runs_after_sweeps(&id, &[UNANSWERED_FOR; 3]).await;
            drop(turn);
            let let_go = h.runs_after_sweeps(&id, &TWO_LOOKS).await;
            assert_eq!(
                (held, let_go),
                (vec![true, true, true], vec![true, true, false])
            );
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
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn sweeps_on_the_tick_after_the_close_of_a_failed_shell_whose_create_may_have_started_a_holder()
    {
        bazhen_test_signal::require_sandbox().unwrap();
        let h = setup(100);
        runtime().block_on(async {
            h.fake.set(|state| state.answers_unknown = true);
            let Err(ShellError::OpenFailed(id)) = h.open("open").await else {
                panic!("an open whose create went unanswered didn't fail");
            };
            h.fake.set(|state| state.answers_unknown = false);
            let restarted = h.again(None);
            let dismiss = CloseShellRequest {
                force: None,
                ..forced("dismiss")
            };
            let closed = restarted.close(&id, &dismiss, None).await.is_ok();
            let before = h.runs(&id);
            restarted.close_strays_on_tick().await;
            assert_eq!(
                (closed, before, h.runs(&id), h.closed_holders()),
                (true, true, false, vec![id])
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
            let unconfirmed = h.shells.close(&opening, &plain, None).await;
            assert!(
                matches!(&unconfirmed, Err(ShellError::Closing { why, .. }) if matches!(**why, ShellError::ServerUnconfirmed(_))),
                "{unconfirmed:?}"
            );
            h.shells
                .close(&opening, &forced("dismiss"), None)
                .await
                .unwrap();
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
