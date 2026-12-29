//! The one theme, on the terminals that are running, shells' and agents': what the human chose,
//! light or dark and in whose colours, or the look of the page they are using, is recorded, then
//! each terminal's holder answers its programs in it, telling one that asked, and the store records
//! it, which has every page showing the terminal repaint.

use std::sync::{Arc, PoisonError};

use bazhen_protocol::events::TerminalThemeChanged;
use bazhen_protocol::ids::TerminalId;
use bazhen_protocol::shells::TerminalState;
use bazhen_protocol::theme::{
    ChooseColoursRequest, ChooseThemeRequest, PageLookRequest, ThemeResponse,
};
use bazhen_store::{Actor, Drawn, TerminalChange, Writer as StoreWriter};
use futures_util::future::try_join_all;

use super::{ShellError, Shells, asked, recorded};

/// The turn a change of the theme takes, which no terminal's or agent's id is.
const THEME: &str = "the theme";

/// A terminal that kept its old look.
struct Kept {
    id: TerminalId,
    /// Whether its holder is older than the colours, and so never takes them.
    is_older: bool,
}

impl Shells {
    /// Holds every page and terminal to the theme chosen, and says which terminals kept their old
    /// look.
    pub(crate) async fn choose_theme(
        self: &Arc<Self>,
        req: &ChooseThemeRequest,
    ) -> Result<ThemeResponse, ShellError> {
        let (request, theme) = (asked("theme", None, req)?, req.theme);
        let change = move |w: &StoreWriter<'_>| w.choose_theme(theme);
        self.draw_in(&req.idempotency_key, &request, change).await
    }

    /// Has every page and terminal drawn in the colours chosen, light or dark as they are, and says
    /// which terminals kept their old ones.
    pub(crate) async fn choose_colours(
        self: &Arc<Self>,
        req: &ChooseColoursRequest,
    ) -> Result<ThemeResponse, ShellError> {
        let (request, colours) = (asked("colours", None, req)?, req.colours);
        let change = move |w: &StoreWriter<'_>| w.choose_colours(colours);
        self.draw_in(&req.idempotency_key, &request, change).await
    }

    /// Has the terminals look as the page in use does, unless a light or dark is chosen, and says
    /// which kept their old look.
    pub(crate) async fn use_page_look(
        self: &Arc<Self>,
        req: &PageLookRequest,
    ) -> Result<ThemeResponse, ShellError> {
        let (request, look) = (asked("look", None, req)?, req.look);
        let change = move |w: &StoreWriter<'_>| w.use_page_look(look);
        self.draw_in(&req.idempotency_key, &request, change).await
    }

    /// Records `change`, then draws every terminal in the look it left, but for those of agents a
    /// command holds, which are drawn after it. Changes are made one at a time, in the order they
    /// came, so the last one is what every terminal ends in; one repeated under its key changes
    /// nothing. The look is recorded before the terminals are read, so a shell opened meanwhile
    /// either is among them or starts in it.
    async fn draw_in<T>(
        self: &Arc<Self>,
        key: &str,
        request: &str,
        change: impl FnOnce(&StoreWriter<'_>) -> rusqlite::Result<T> + Send + 'static,
    ) -> Result<ThemeResponse, ShellError> {
        let _turn = self.deps.turns.take(THEME).await;
        let (first_key, first) = (key.to_owned(), request.to_owned());
        let begun = self.write(move |w| {
            if let Some(prior) = w.replay::<ThemeResponse>(&first_key, &first)? {
                return Ok(Err(prior));
            }
            change(w)?;
            Ok(Ok((w.reads().drawn()?, w.reads().themed_terminals()?)))
        });
        let (look, terminals) = match begun.await? {
            Ok(begun) => begun,
            Err(prior) => return Ok(prior),
        };
        self.nudge.nudge();
        let drawn = terminals.iter().map(|(id, turn)| async move {
            let _turn = if turn == id {
                self.deps.turns.take(turn).await
            } else if let Some(free) = self.deps.turns.try_take(turn) {
                free
            } else {
                self.draw_later(id.clone(), turn.clone());
                return Ok(None);
            };
            self.draw(id, turn, look).await
        });
        let kept = try_join_all(drawn);
        let kept: Vec<_> = kept.await?.into_iter().flatten().collect();
        let older = kept.iter().filter(|kept| kept.is_older);
        let response = ThemeResponse {
            older: older.map(|kept| kept.id.clone()).collect(),
            kept: kept.into_iter().map(|kept| kept.id).collect(),
        };
        let (key, request, answer) = (key.to_owned(), request.to_owned(), response.clone());
        self.write(move |w| Ok(w.answered(&key, &request, &answer)?))
            .await?;
        Ok(response)
    }

    /// Has terminal `id` drawn once the command that holds its agent, whose turn is `turn`, is
    /// through, in the look recorded by then: a start may take minutes, as while git checks out a
    /// worktree. A terminal already waiting isn't put in again. The daemon's stop ends the wait.
    fn draw_later(self: &Arc<Self>, id: String, turn: String) {
        let is_first = self
            .undrawn
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(id.clone());
        if !is_first {
            return;
        }
        let (shells, stop) = (Arc::clone(self), self.deps.stop.clone());
        self.deps.tracker.spawn(async move {
            let taken = stop.run_until_cancelled(shells.deps.turns.take(&turn));
            let Some(_turn) = taken.await else {
                return;
            };
            // Before the look is read, so a change recorded after that waits anew.
            shells
                .undrawn
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .remove(&id);
            let drawn = async {
                let look = shells.deps.store.run(|s| s.reads().drawn());
                shells.draw(&id, &turn, look.await??).await
            };
            if let Err(err) = drawn.await {
                tracing::warn!("bazhen: terminal {id} keeps its theme: {err}");
            }
        });
    }

    /// Draws one terminal in `theme` of `colours`, with its `turn` held: what it is if it kept its
    /// old one, or its old colours, as an older holder does. One still opening is started in what is
    /// recorded here. A running one's holder is told even when the record has the theme already, as
    /// an earlier try may have reached one and not the other. An agent's that was started in no
    /// theme, as one through a launcher may be, stays in none and takes the colours alone.
    async fn draw(
        &self,
        id: &str,
        turn: &str,
        Drawn {
            look: theme,
            colours,
        }: Drawn,
    ) -> Result<Option<Kept>, ShellError> {
        let read = id.to_owned();
        let found = self.deps.store.run(move |s| s.reads().terminal(&read));
        let Some(found) = found.await?? else {
            return Ok(None);
        };
        let theme = (turn == id || found.theme.is_some()).then_some(theme);
        let kept = |is_older| {
            Some(Kept {
                id: found.id.clone(),
                is_older,
            })
        };
        let mut is_older = false;
        match found.state {
            TerminalState::Creating => {}
            TerminalState::Running => {
                let Some(terminal) = recorded(&found) else {
                    return Ok(kept(false));
                };
                let set = self.deps.terminals.set_theme(&terminal, theme, colours);
                match set.await {
                    Ok(takes) => is_older = !takes,
                    Err(cause) => {
                        tracing::warn!("bazhen: terminal {id} keeps its theme: {cause}");
                        return Ok(kept(false));
                    }
                }
            }
            _ => return Ok(None),
        }
        if let Some(theme) = theme
            && found.theme != Some(theme)
        {
            let change = TerminalChange::ThemeChanged(TerminalThemeChanged { theme });
            self.record(&found.id, Actor::User, change).await?;
        }
        Ok(if is_older { kept(true) } else { None })
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use bazhen_protocol::shells::TuiTheme::{self, Dark, Light};
    use bazhen_protocol::theme::{Colours, Theme};

    use super::*;
    use crate::agents::tests::{Fixture, request, stubbed};
    use crate::shells::tests::{Harness, opening, setup};
    use crate::terminals::TerminalError;
    use crate::terminals::fake::Held;
    use crate::testing::{pull, runtime};

    fn choosing(key: &str, look: TuiTheme) -> ChooseThemeRequest {
        ChooseThemeRequest {
            idempotency_key: key.to_owned(),
            theme: match look {
                Light => Theme::Light,
                Dark => Theme::Dark,
            },
        }
    }

    fn using(key: &str, look: TuiTheme) -> PageLookRequest {
        PageLookRequest {
            idempotency_key: key.to_owned(),
            look,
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
            let done = h.shells.choose_theme(&choosing("t", Light)).await.unwrap();
            assert_eq!(
                ids.each_ref().map(|id| h.drawn(id)),
                [(Some(Light), Some(Light)); 2]
            );
            assert!(done.kept.is_empty(), "{:?}", done.kept);
        });
    }

    fn colouring(key: &str, colours: Colours) -> ChooseColoursRequest {
        ChooseColoursRequest {
            idempotency_key: key.to_owned(),
            colours,
        }
    }

    #[test]
    fn draws_every_running_shell_in_the_colours_chosen_light_or_dark_as_it_was() {
        let h = setup(100);
        runtime().block_on(async {
            let before = h.open("a").await.unwrap();
            h.shells.choose_theme(&choosing("t", Light)).await.unwrap();
            let gruvbox = colouring("c", Colours::Gruvbox);
            let done = h.shells.choose_colours(&gruvbox).await.unwrap();
            let after = h.open("b").await.unwrap();
            let shown = [&before, &after].map(|id| (h.fake.spec_of(id).colours, h.drawn(id)));
            assert_eq!(shown, [(Colours::Gruvbox, (Some(Light), Some(Light))); 2]);
            assert!(done.kept.is_empty(), "{:?}", done.kept);
            h.shells.choose_theme(&choosing("d", Dark)).await.unwrap();
            assert_eq!(h.fake.spec_of(&before).colours, Colours::Gruvbox);
        });
    }

    #[test]
    fn names_a_shell_whose_older_holder_takes_the_theme_and_not_the_colours() {
        let h = setup(100);
        runtime().block_on(async {
            let older = h.open("a").await.unwrap();
            h.open("b").await.unwrap();
            let ignored = |s: &mut crate::terminals::fake::State| {
                s.palettes_ignored.insert(older.clone());
            };
            h.fake.set(ignored);
            let gruvbox = colouring("c", Colours::Gruvbox);
            h.shells.choose_theme(&choosing("t", Light)).await.unwrap();
            let done = h.shells.choose_colours(&gruvbox).await.unwrap();
            let named = [done.kept, done.older].concat();
            let named: Vec<_> = named.iter().map(|id| id.as_str().to_owned()).collect();
            assert_eq!(named, [older.as_str(), older.as_str()]);
            assert_eq!(h.drawn(&older), (Some(Light), Some(Light)));
        });
    }

    #[test]
    fn leaves_a_lost_shell_the_theme_it_had() {
        let h = setup(100);
        runtime().block_on(async {
            let lost = h.lost(Dark).await;
            let open = h.open("a").await.unwrap();
            let done = h.shells.choose_theme(&choosing("t", Light)).await.unwrap();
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
            h.shells.choose_theme(&choosing("t1", Dark)).await.unwrap();
            h.fake.state.lock().unwrap().themes_refused.insert(
                mute.clone(),
                TerminalError::Unreachable("it doesn't answer".to_owned()),
            );
            let first = h.shells.choose_theme(&choosing("t2", Light)).await.unwrap();
            let kept: Vec<_> = first.kept.iter().map(|id| id.as_str().to_owned()).collect();
            assert_eq!(kept, [mute.as_str()]);
            assert_eq!(first.older, vec![]);
            assert_eq!(
                (h.drawn(&mute), h.drawn(&other)),
                ((Some(Dark), Some(Dark)), (Some(Light), Some(Light)))
            );
            h.fake.state.lock().unwrap().themes_refused.clear();
            let again = h.shells.choose_theme(&choosing("t3", Light)).await.unwrap();
            assert_eq!(h.drawn(&mute), (Some(Light), Some(Light)));
            assert!(again.kept.is_empty(), "{:?}", again.kept);
        });
    }

    #[test]
    fn tells_the_holder_a_theme_the_record_already_has() {
        let h = setup(100);
        runtime().block_on(async {
            let id = h.open("a").await.unwrap();
            h.shells.choose_theme(&choosing("t1", Dark)).await.unwrap();
            let terminal = recorded(&h.shell(&id).unwrap()).unwrap();
            let runtime = &h.shells.deps.terminals;
            runtime
                .set_theme(&terminal, Some(Light), Colours::Bazhen)
                .await
                .unwrap();
            assert_eq!(h.drawn(&id), (Some(Light), Some(Dark)));
            h.shells.choose_theme(&choosing("t2", Dark)).await.unwrap();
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
                tokio::join!(h.shells.choose_theme(&second), async {
                    while !turns.waiting(THEME) && h.drawn(&quick).1 == Some(Light) {
                        tokio::task::yield_now().await;
                    }
                    let meanwhile = h.drawn(&quick);
                    drop(slows_turn);
                    meanwhile
                })
            };
            let both = async { tokio::join!(h.shells.choose_theme(&first), while_the_first_waits) };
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
            let first = h.shells.choose_theme(&choosing("t1", Light)).await.unwrap();
            h.shells.choose_theme(&choosing("t2", Dark)).await.unwrap();
            let again = h.shells.choose_theme(&choosing("t1", Light)).await.unwrap();
            assert_eq!((again, h.drawn(&id)), (first, (Some(Dark), Some(Dark))));
        });
    }

    #[test]
    fn follows_the_page_in_use_under_system_and_no_page_under_a_chosen_look() {
        let h = setup(100);
        runtime().block_on(async {
            let id = h.open("a").await.unwrap();
            let looks = |key: &'static str, look| {
                let h = &h;
                async move { h.shells.use_page_look(&using(key, look)).await.unwrap() }
            };
            looks("l1", Light).await;
            let mut seen = vec![h.drawn(&id)];
            h.shells.choose_theme(&choosing("t", Dark)).await.unwrap();
            looks("l2", Light).await;
            seen.push(h.drawn(&id));
            let system = ChooseThemeRequest {
                idempotency_key: "s".to_owned(),
                theme: Theme::System,
            };
            h.shells.choose_theme(&system).await.unwrap();
            seen.push(h.drawn(&id));
            looks("l3", Light).await;
            seen.push(h.drawn(&id));
            let shown = [Light, Dark, Dark, Light].map(|look| (Some(look), Some(look)));
            assert_eq!(seen, shown);
        });
    }

    /// An agent that runs in the dark, and the shells beside it.
    fn beside_an_agent() -> (Fixture, Arc<Shells>, [String; 2]) {
        let f = stubbed(&pull());
        let launched = runtime().block_on(f.launch(request("k"))).unwrap();
        let terminal = launched.terminal_id.unwrap();
        let ids = [launched.agent_id.as_str(), terminal.as_str()].map(str::to_owned);
        let shells = f.shells();
        (f, shells, ids)
    }

    async fn promptly<T>(work: impl Future<Output = T>) -> T {
        tokio::time::timeout(Duration::from_secs(5), work)
            .await
            .expect("it went on waiting for the agent")
    }

    async fn drained(tracker: &tokio_util::task::TaskTracker) {
        tracker.close();
        promptly(tracker.wait()).await;
    }

    #[test]
    fn answers_while_a_command_holds_an_agent_which_is_drawn_once_after_it_in_the_last_look() {
        let (f, shells, [agent, terminal]) = beside_an_agent();
        runtime().block_on(async {
            let turn = shells.deps.turns.take(&agent).await;
            let choices = async {
                shells.choose_theme(&choosing("t1", Light)).await.unwrap();
                shells.choose_theme(&choosing("t2", Dark)).await.unwrap()
            };
            assert_eq!(promptly(choices).await.kept, vec![]);
            assert_eq!(f.fake().state.lock().unwrap().themes_set, vec![]);
            drop(turn);
            drained(&shells.deps.tracker).await;
            assert_eq!(
                f.fake().state.lock().unwrap().themes_set,
                [(terminal, Some(Dark))]
            );
        });
    }

    #[test]
    fn has_an_agent_started_in_no_theme_take_the_colours_and_stay_in_none() {
        let (f, shells, [_, terminal]) = beside_an_agent();
        runtime().block_on(async {
            let started_in_none = |w: &StoreWriter<'_>| {
                w.connection()
                    .execute("UPDATE terminals SET theme = NULL", ())?;
                Ok(())
            };
            shells.write(started_in_none).await.unwrap();
            let gruvbox = colouring("c", Colours::Gruvbox);
            let done = shells.choose_colours(&gruvbox).await.unwrap();
            assert_eq!(done.kept, vec![]);
            let spec = f.fake().spec_of(&terminal);
            assert_eq!((spec.theme, spec.colours), (None, Colours::Gruvbox));
            let row = shells.deps.store.run({
                let terminal = terminal.clone();
                move |s| s.reads().terminal(&terminal)
            });
            assert_eq!(row.await.unwrap().unwrap().unwrap().theme, None);
        });
    }

    #[test]
    fn stops_waiting_for_an_agent_a_command_holds_as_the_daemon_stops() {
        let (f, shells, [agent, _]) = beside_an_agent();
        runtime().block_on(async {
            let _turn = shells.deps.turns.take(&agent).await;
            let light = choosing("t", Light);
            promptly(shells.choose_theme(&light)).await.unwrap();
            shells.deps.stop.cancel();
            drained(&shells.deps.tracker).await;
            assert_eq!(f.fake().state.lock().unwrap().themes_set, vec![]);
        });
    }

    #[test]
    fn starts_a_shell_still_opening_in_the_look_chosen_meanwhile() {
        let h = setup(100);
        let held = Held::shut();
        let shells = Arc::new(h.again(None).holding_opens(held.clone()));
        runtime().block_on(async {
            let opened = opening("a");
            let chosen = async {
                held.reached().await;
                let chosen = shells.choose_theme(&choosing("t", Light)).await;
                held.go.add_permits(1);
                chosen
            };
            let (opened, chosen) = tokio::join!(shells.open(&opened, None), chosen);
            let id = opened.unwrap().terminal_id;
            assert_eq!(h.drawn(id.as_str()), (Some(Light), Some(Light)));
            assert_eq!(chosen.unwrap().kept.len(), 0);
        });
    }

    #[test]
    fn has_the_views_show_the_theme_chosen_with_no_shell_to_draw() {
        let nudge = crate::nudge::Nudge::default();
        let h = setup(100);
        let shells = Arc::new(h.again(None).nudging(nudge.clone()));
        runtime().block_on(async {
            shells.choose_theme(&choosing("t", Light)).await.unwrap();
            let reader = h.store.reader().unwrap();
            let inputs = crate::views::Inputs::bare(h.store.kinds());
            let shown = crate::views::built(&reader, "theme", &inputs, &serde_json::json!({}));
            let expected = serde_json::json!({
                "fields": { "theme": "light", "look": "light", "colours": "bazhen" }, "lists": {}
            });
            assert_eq!(serde_json::to_value(shown.unwrap()).unwrap(), expected);
            assert!(nudge.was_nudged());
        });
    }
}
