//! A run of one part of a confirmed plugin, and how it ended.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use bazhen_protocol::views::PluginRun;
use bazhen_store::ConfirmedPlugin;

use super::confirm::{internal, wont_run};
use super::{Held, PluginError, Plugins};
use crate::own_copy::{Outcome, Turn, failure};
use crate::writer::Writer;
use bazhen_core::text::printable_lines;

/// How a run that `ended` failed, with what it said of that, if it did.
fn problem(ended: &Outcome) -> Option<String> {
    let how = failure(ended)?;
    Some(printable_lines(&format!("{how}\n{}", ended.stderr)))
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
        let at = jiff::Timestamp::now();
        let ended = PluginRun {
            at: format!("{at:.3}"),
            problem,
        };
        self.known().runs.insert((name.to_owned(), part), ended);
        self.world.nudge.nudge();
        ran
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
