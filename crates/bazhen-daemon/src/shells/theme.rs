//! The theme the user chose, on the shells that are running: each one's holder answers its
//! programs in it, then the store records it, which has every page showing the shell repaint.

use bazhen_protocol::events::TerminalThemeChanged;
use bazhen_protocol::ids::TerminalId;
use bazhen_protocol::shells::{ShellsThemeRequest, ShellsThemeResponse, TerminalState, TuiTheme};
use bazhen_store::{Actor, TerminalChange};
use futures_util::future::try_join_all;

use super::{ShellError, Shells, asked, recorded};

/// The turn a choice of theme takes, which no terminal's or agent's id is.
const CHOICE: &str = "the shells' theme";

impl Shells {
    /// Draws every running shell in the theme chosen, and says which kept their old one. Choices
    /// are made one at a time, in the order they came, so the last one is what every shell ends
    /// in; one repeated under its key changes nothing.
    pub(crate) async fn draw_in(
        &self,
        req: &ShellsThemeRequest,
    ) -> Result<ShellsThemeResponse, ShellError> {
        let request = asked("theme", None, req)?;
        let _turn = self.deps.turns.take(CHOICE).await;
        let (key, first) = (req.idempotency_key.clone(), request.clone());
        let prior = self.write(move |w| Ok(w.replay(&key, &first)?)).await?;
        if let Some(prior) = prior {
            return Ok(prior);
        }
        let shells = self
            .deps
            .store
            .run(|store| store.reads().recoverable_shells())
            .await??;
        let kept = try_join_all(shells.iter().map(|shell| self.draw(&shell.id, req.theme)));
        let kept = kept.await?.into_iter().flatten().collect();
        let response = ShellsThemeResponse { kept };
        let (key, answer) = (req.idempotency_key.clone(), response.clone());
        self.write(move |w| Ok(w.answered(&key, &request, &answer)?))
            .await?;
        Ok(response)
    }

    /// Draws one shell in `theme` if it runs, in its turn: its id if it kept its old one. Its holder
    /// is told even when the record has the theme already, as an earlier try may have reached one
    /// and not the other.
    async fn draw(
        &self,
        id: &TerminalId,
        theme: TuiTheme,
    ) -> Result<Option<TerminalId>, ShellError> {
        let _turn = self.deps.turns.take(id.as_str()).await;
        let found = self.shell(id.as_str()).await?;
        let Some(found) = found.filter(|shell| shell.state == TerminalState::Running) else {
            return Ok(None);
        };
        let Some(terminal) = recorded(&found) else {
            return Ok(Some(found.id));
        };
        if let Err(cause) = self.deps.terminals.set_theme(&terminal, theme).await {
            tracing::warn!("bazhen: shell {id} keeps its theme: {cause}");
            return Ok(Some(found.id));
        }
        if found.theme != Some(theme) {
            let change = TerminalChange::ThemeChanged(TerminalThemeChanged { theme });
            self.record(id, Actor::User, change).await?;
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use bazhen_protocol::shells::TuiTheme::{Dark, Light};

    use super::*;
    use crate::shells::tests::{Harness, setup};
    use crate::terminals::TerminalError;
    use crate::testing::runtime;

    fn choosing(key: &str, theme: TuiTheme) -> ShellsThemeRequest {
        ShellsThemeRequest {
            idempotency_key: key.to_owned(),
            theme,
        }
    }

    impl Harness {
        /// The theme shell `id`'s holder answers in, and the one recorded for it.
        fn drawn(&self, id: &str) -> (Option<TuiTheme>, Option<TuiTheme>) {
            (self.fake.spec_of(id).theme, self.shell(id).unwrap().theme)
        }
    }

    #[test]
    fn draws_every_running_shell_in_the_theme_chosen_its_holder_and_the_record_alike() {
        let h = setup(100);
        runtime().block_on(async {
            let ids = [h.open("a").await.unwrap(), h.open("b").await.unwrap()];
            let done = h.shells.draw_in(&choosing("t", Light)).await.unwrap();
            assert_eq!(
                ids.each_ref().map(|id| h.drawn(id)),
                [(Some(Light), Some(Light)); 2]
            );
            assert!(done.kept.is_empty(), "{:?}", done.kept);
        });
    }

    #[test]
    fn leaves_a_lost_shell_the_theme_it_had() {
        let h = setup(100);
        runtime().block_on(async {
            let lost = h.lost(Dark).await;
            let open = h.open("a").await.unwrap();
            let done = h.shells.draw_in(&choosing("t", Light)).await.unwrap();
            assert_eq!(
                (h.shell(&lost).unwrap().theme, h.shell(&open).unwrap().theme),
                (Some(Dark), Some(Light))
            );
            assert!(done.kept.is_empty(), "{:?}", done.kept);
        });
    }

    #[test]
    fn names_a_shell_whose_holder_doesnt_answer_which_keeps_its_theme_until_chosen_again() {
        let h = setup(100);
        runtime().block_on(async {
            let mute = h.open("a").await.unwrap();
            let other = h.open("b").await.unwrap();
            h.shells.draw_in(&choosing("t1", Dark)).await.unwrap();
            h.fake.state.lock().unwrap().themes_refused.insert(
                mute.clone(),
                TerminalError::Unreachable("it doesn't answer".to_owned()),
            );
            let first = h.shells.draw_in(&choosing("t2", Light)).await.unwrap();
            let kept: Vec<_> = first.kept.iter().map(|id| id.as_str().to_owned()).collect();
            assert_eq!(kept, [mute.as_str()]);
            assert_eq!(
                (h.drawn(&mute), h.drawn(&other)),
                ((Some(Dark), Some(Dark)), (Some(Light), Some(Light)))
            );
            h.fake.state.lock().unwrap().themes_refused.clear();
            let again = h.shells.draw_in(&choosing("t3", Light)).await.unwrap();
            assert_eq!(h.drawn(&mute), (Some(Light), Some(Light)));
            assert!(again.kept.is_empty(), "{:?}", again.kept);
        });
    }

    #[test]
    fn tells_the_holder_a_theme_the_record_already_has() {
        let h = setup(100);
        runtime().block_on(async {
            let id = h.open("a").await.unwrap();
            h.shells.draw_in(&choosing("t1", Dark)).await.unwrap();
            let terminal = recorded(&h.shell(&id).unwrap()).unwrap();
            let runtime = &h.shells.deps.terminals;
            runtime.set_theme(&terminal, Light).await.unwrap();
            assert_eq!(h.drawn(&id), (Some(Light), Some(Dark)));
            h.shells.draw_in(&choosing("t2", Dark)).await.unwrap();
            assert_eq!(h.drawn(&id), (Some(Dark), Some(Dark)));
        });
    }

    #[test]
    fn reaches_no_shell_with_a_choice_before_the_one_ahead_of_it_is_through() {
        let h = setup(100);
        runtime().block_on(async {
            let slow = h.open("a").await.unwrap();
            let quick = h.open("b").await.unwrap();
            let turns = &h.shells.deps.turns;
            let slows_turn = turns.take(&slow).await;
            let (first, second) = [("t1", Light), ("t2", Dark)]
                .map(|(key, theme)| choosing(key, theme))
                .into();
            let while_the_first_waits = async {
                while h.drawn(&quick).1 != Some(Light) {
                    tokio::task::yield_now().await;
                }
                tokio::join!(h.shells.draw_in(&second), async {
                    while !turns.waiting(CHOICE) && h.drawn(&quick).1 == Some(Light) {
                        tokio::task::yield_now().await;
                    }
                    let meanwhile = h.drawn(&quick);
                    drop(slows_turn);
                    meanwhile
                })
            };
            let both = async { tokio::join!(h.shells.draw_in(&first), while_the_first_waits) };
            let (first, (second, meanwhile)) = tokio::time::timeout(Duration::from_secs(10), both)
                .await
                .expect("the choices didn't end");
            assert_eq!(meanwhile, (Some(Light), Some(Light)));
            assert_eq!(
                [h.drawn(&slow), h.drawn(&quick)],
                [(Some(Dark), Some(Dark)); 2]
            );
            assert_eq!(
                [first.unwrap().kept, second.unwrap().kept],
                [vec![], vec![]]
            );
        });
    }

    #[test]
    fn answers_a_repeated_key_as_it_first_did_undoing_no_later_choice() {
        let h = setup(100);
        runtime().block_on(async {
            let id = h.open("a").await.unwrap();
            let first = h.shells.draw_in(&choosing("t1", Light)).await.unwrap();
            h.shells.draw_in(&choosing("t2", Dark)).await.unwrap();
            let again = h.shells.draw_in(&choosing("t1", Light)).await.unwrap();
            assert_eq!((again, h.drawn(&id)), (first, (Some(Dark), Some(Dark))));
        });
    }
}
