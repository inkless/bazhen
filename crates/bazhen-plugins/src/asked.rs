//! The runs somebody asked for, each by the part of a plugin that makes something and what it is to
//! make, which this never reads: which wait or are under way, and how the last of each ended. A run
//! asked for while it waits or is under way is that one, so two who ask make one run. All of it is in
//! memory alone: a new start of the daemon knows of no run, and makes up for none.

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Mutex, MutexGuard, PoisonError};

use bazhen_protocol::views::PluginRun;
use tokio::sync::Notify;
use tokio::time::Instant;

/// One run that can be asked for.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Wanted {
    /// The plugin's name.
    pub plugin: String,
    /// What it is confirmed by, so that a run of what was confirmed before stands for none of now.
    pub fingerprint: String,
    pub part: &'static str,
    /// What it is to make.
    pub of: String,
}

/// What there is to do next.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Asked {
    /// A paired device just confirmed the plugin of this name.
    Confirmed(String),
    Run(Wanted),
}

/// How a run that was asked for ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ended {
    pub run: PluginRun,
    /// When, by a clock nobody sets.
    pub when: Instant,
}

/// How things stand with one run that can be asked for.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Stands {
    /// Whether it waits for its turn or runs.
    pub is_under_way: bool,
    /// Whether that is only for there to be what it makes, as nobody has asked for a new one since: it
    /// replaces nothing.
    pub is_first: bool,
    /// How the last one ended; none where none did since the daemon started, or since the plugin was
    /// confirmed last.
    pub last: Option<Ended>,
}

#[derive(Debug, Default)]
struct Known {
    next: VecDeque<Asked>,
    stands: BTreeMap<Wanted, Stands>,
}

#[derive(Debug, Default)]
pub(crate) struct Asks {
    known: Mutex<Known>,
    more: Notify,
}

impl Asks {
    fn known(&self) -> MutexGuard<'_, Known> {
        self.known.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn add(&self, known: &mut Known, asked: Asked) {
        if !known.next.contains(&asked) {
            known.next.push_back(asked);
        }
        self.more.notify_one();
    }

    /// Says that a device confirmed `plugin`: what ended before it is of no more interest.
    pub(crate) fn confirmed(&self, plugin: &str) {
        let mut known = self.known();
        known.stands.retain(|wanted, stands| {
            if wanted.plugin == plugin {
                stands.last = None;
            }
            stands.last.is_some() || stands.is_under_way
        });
        self.add(&mut known, Asked::Confirmed(plugin.to_owned()));
    }

    /// How `wanted` stands.
    pub(crate) fn stands(&self, wanted: &Wanted) -> Stands {
        self.known().stands.get(wanted).cloned().unwrap_or_default()
    }

    /// Asks for `wanted`, unless `is_due`, given how its last run ended, says no. One under way already
    /// is that one, and is a first one no more. Answers how it stands then.
    pub(crate) fn ask(
        &self,
        wanted: &Wanted,
        is_due: impl FnOnce(Option<&Ended>) -> bool,
    ) -> Stands {
        let mut known = self.known();
        let stands = known.stands.get(wanted).cloned().unwrap_or_default();
        if stands.is_under_way && !stands.is_first || !is_due(stands.last.as_ref()) {
            return stands;
        }
        self.begin(&mut known, wanted, false)
    }

    /// Asks for `wanted` only for there to be what it makes, unless it is under way already.
    pub(crate) fn ask_first(&self, wanted: &Wanted) {
        let mut known = self.known();
        let stands = known.stands.get(wanted);
        if !stands.is_some_and(|stands| stands.is_under_way) {
            self.begin(&mut known, wanted, true);
        }
    }

    fn begin(&self, known: &mut Known, wanted: &Wanted, is_first: bool) -> Stands {
        let stands = known.stands.entry(wanted.clone()).or_default();
        let was_under_way = std::mem::replace(&mut stands.is_under_way, true);
        stands.is_first = is_first;
        let stands = stands.clone();
        if !was_under_way {
            self.add(known, Asked::Run(wanted.clone()));
        }
        stands
    }

    /// What there is to do next, once there is anything. One alone waits here.
    pub(crate) async fn next(&self) -> Asked {
        loop {
            // Taken before it waits: what is added in between leaves a permit.
            if let Some(asked) = self.known().next.pop_front() {
                return asked;
            }
            self.more.notified().await;
        }
    }

    /// Says that `wanted` is under way no more, as it `ended`; none where nothing ran, as nobody
    /// wants it now. Answers how the last of the same part ended that says what is wrong with it: one
    /// that failed, of all it was asked to make, else this one.
    pub(crate) fn ended(&self, wanted: &Wanted, ended: Option<PluginRun>) -> Option<PluginRun> {
        let mut known = self.known();
        let stands = known.stands.get_mut(wanted)?;
        (stands.is_under_way, stands.is_first) = (false, false);
        let run = ended?;
        stands.last = Some(Ended {
            run: run.clone(),
            when: Instant::now(),
        });
        let failed = known.stands.iter().filter_map(|(other, stands)| {
            let is_same = other.plugin == wanted.plugin
                && other.fingerprint == wanted.fingerprint
                && other.part == wanted.part;
            let last = stands.last.as_ref().filter(|_| is_same)?;
            let problem = last.run.problem.as_ref()?;
            let named = PluginRun {
                problem: Some(format!("{}: {problem}", other.of)),
                ..last.run.clone()
            };
            Some((last.when, named))
        });
        let latest = failed.max_by_key(|(when, _)| *when);
        Some(latest.map_or(run, |(_, failed)| failed))
    }
}

#[cfg(test)]
mod tests;
