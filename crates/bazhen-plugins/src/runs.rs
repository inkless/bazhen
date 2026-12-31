//! A run of one part of a confirmed plugin, and how it ended.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use bazhen_protocol::views::PluginRun;
use bazhen_store::ConfirmedPlugin;

use super::confirm::{internal, wont_run};
use super::{Asked, Ended, Held, PluginError, Plugins, Stands, Wanted};
use crate::own_copy::{Outcome, Turn, failure};
use crate::writer::Writer;
use bazhen_core::text::printable_lines;

/// How a run that `ended` failed, with what it said of that, if it did.
fn problem(ended: &Outcome) -> Option<String> {
    Some(why(&failure(ended)?, ended))
}

/// `how` a run that `ended` failed, with what it said of that.
fn why(how: &str, ended: &Outcome) -> String {
    printable_lines(&format!("{how}\n{}", ended.stderr))
}

/// How a run went that ended now with `problem`, if it had one.
fn now(problem: Option<String>) -> PluginRun {
    let at = jiff::Timestamp::now();
    PluginRun {
        at: format!("{at:.3}"),
        problem,
    }
}

impl Plugins {
    /// The turn to run `part` of the plugin `name`, once a run of it under way has ended.
    pub async fn next_turn(&self, name: &str, part: &'static str) -> Turn {
        let turn = self.copies.turn(&format!("{name}/{part}"));
        turn.lock_owned().await
    }

    /// Runs `part` of the plugin `name` once with `input` on its stdin, for who holds its `_turn`, keeps
    /// the first `kept` bytes of what it prints, and keeps how it ended for Settings. Dropping what this
    /// answers ends the run.
    ///
    /// # Errors
    ///
    /// Why nothing was started: a run that failed is an [`Outcome`].
    pub async fn run_in_turn(
        self: &Arc<Self>,
        store: &Writer,
        name: &str,
        part: &'static str,
        input: &[u8],
        kept: usize,
        _turn: Turn,
    ) -> Result<Outcome, PluginError> {
        let ran = self.run_unsaid(store, name, part, input, kept).await;
        let problem = match &ran {
            Ok(ended) => problem(ended),
            // It has no such part to say it of.
            Err(PluginError::NotConfirmed(_) | PluginError::NoPart { .. }) => return ran,
            Err(err) => Some(printable_lines(&err.to_string())),
        };
        self.say(name, part, now(problem));
        ran
    }

    /// Keeps for Settings that the last run of `part` of the plugin `name` ended as `run` says.
    fn say(&self, name: &str, part: &'static str, run: PluginRun) {
        self.known().runs.insert((name.to_owned(), part), run);
        self.world.nudge.nudge();
    }

    /// Asks for a run of `wanted`, unless `is_due`, given how the last one ended, says no. One that waits
    /// or is under way already is that one. Answers how it stands then.
    pub fn ask(&self, wanted: &Wanted, is_due: impl FnOnce(Option<&Ended>) -> bool) -> Stands {
        self.asks.ask(wanted, is_due)
    }

    /// Asks for a run of `wanted` only for there to be what it makes: until somebody asks for a new one,
    /// it is a first run, which is to replace nothing.
    pub fn ask_first(&self, wanted: &Wanted) {
        self.asks.ask_first(wanted);
    }

    /// Whether a run of `wanted` waits or is under way, and how the last one ended.
    pub fn stands(&self, wanted: &Wanted) -> Stands {
        self.asks.stands(wanted)
    }

    /// What was asked for or confirmed next, once there is anything. One alone may wait for it.
    pub async fn next_asked(&self) -> Asked {
        self.asks.next().await
    }

    /// Runs `wanted`, which was asked for, once the runs of that part under way have ended. Its stdin is
    /// what `begin` then answers, and `take` is given what it printed, the first `kept` bytes of it, where
    /// it ended well. Why either says no is how the run failed, for Settings and for who asks. Where
    /// nobody wants it any more, `begin` answers nothing and it runs nothing, or `take` answers false:
    /// then nothing is said of it, nor of a failure once the plugin is stopped or was confirmed anew.
    /// Dropping this ends the run.
    pub async fn run_asked(
        self: &Arc<Self>,
        store: &Writer,
        wanted: &Wanted,
        kept: usize,
        begin: impl AsyncFnOnce() -> Result<Option<String>, String>,
        take: impl AsyncFnOnce(&Outcome) -> Result<bool, String>,
    ) {
        let (name, part) = (&wanted.plugin, wanted.part);
        let _turn = self.next_turn(name, part).await;
        let went = async {
            let Some(input) = begin().await? else {
                return Ok(false);
            };
            let ran = self.run_unsaid(store, name, part, input.as_bytes(), kept);
            let ended = ran.await.map_err(|err| err.to_string())?;
            match problem(&ended) {
                Some(problem) => Err(problem),
                None => take(&ended).await.map_err(|how| why(&how, &ended)),
            }
        };
        let ended = match went.await {
            Ok(true) => Some(now(None)),
            Err(how) if self.is_in_force(store, wanted).await => {
                Some(now(Some(printable_lines(&how))))
            }
            Ok(false) | Err(_) => None,
        };
        if let Some(run) = self.asks.ended(wanted, ended) {
            self.say(name, part, run);
        }
    }

    /// Whether the plugin of `wanted` is still confirmed as it was. One that can't be looked up is.
    async fn is_in_force(self: &Arc<Self>, store: &Writer, wanted: &Wanted) -> bool {
        let (store, name) = (store.clone(), wanted.plugin.clone());
        let held = self.aside(move |plugins| plugins.held(&store, &name)).await;
        held.is_err()
            || held.is_ok_and(|held| {
                held.is_some_and(|held| held.confirmed.fingerprint == wanted.fingerprint)
            })
    }

    /// Runs it without keeping how it ended.
    async fn run_unsaid(
        self: &Arc<Self>,
        store: &Writer,
        name: &str,
        part: &'static str,
        input: &[u8],
        kept: usize,
    ) -> Result<Outcome, PluginError> {
        self.with_what_is_in_force(store, name, async |held| {
            let (_, parts) = held.read.as_ref().map_err(|why| wont_run(name, why))?;
            let runs = parts.iter().find(|runs| runs.name == part);
            let runs = runs.ok_or_else(|| PluginError::NoPart {
                name: name.to_owned(),
                part,
            })?;
            let limit = Duration::from_secs(runs.time_limit_seconds.into());
            let confirmed = Arc::new(held.confirmed.clone());
            let ready = async || {
                let folder = self.ready(store, Arc::clone(&confirmed)).await?;
                Ok(folder.join(&runs.run))
            };
            self.copies.run(input, limit, kept, ready).await
        })
        .await
    }

    /// What `work` answers, given what runs as `name`. Where another was confirmed before anything of
    /// it started, `work` begins once more with that one.
    async fn with_what_is_in_force<T, F: Future<Output = Result<T, PluginError>>>(
        self: &Arc<Self>,
        store: &Writer,
        name: &str,
        work: impl Fn(Held) -> F,
    ) -> Result<T, PluginError> {
        loop {
            let (from, asked) = (store.clone(), name.to_owned());
            let held = self
                .aside(move |plugins| {
                    let held = plugins.held(&from, &asked)?;
                    held.ok_or(PluginError::NotConfirmed(asked))
                })
                .await?;
            match work(held).await {
                Err(PluginError::Changed(_)) => {}
                done => return done,
            }
        }
    }

    /// The folder of the copy of what was `confirmed`, if that is still in force once the copy is
    /// ready: a stop that came meanwhile holds.
    pub(super) async fn ready(
        self: &Arc<Self>,
        store: &Writer,
        confirmed: Arc<ConfirmedPlugin>,
    ) -> Result<PathBuf, PluginError> {
        let store = store.clone();
        self.aside(move |plugins| {
            let name = &confirmed.plugin.name;
            let copy = plugins.copy(&confirmed)?;
            if copy.written {
                tracing::warn!(
                    "bazhen: the copy of the plugin {name} was gone or changed, and was written again \
                     as it was confirmed"
                );
            }
            let reader = store.reader().map_err(internal)?;
            match reader.reads().plugin_in_force(name).map_err(internal)? {
                Some(now) if now == *confirmed => Ok(copy.folder),
                Some(_) => Err(PluginError::Changed(name.clone())),
                None => Err(PluginError::NotConfirmed(name.clone())),
            }
        })
        .await
    }
}

#[cfg(test)]
mod tests;
