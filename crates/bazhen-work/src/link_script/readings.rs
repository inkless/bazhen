//! Whose turn it is to read which links: each link goes to the first plugin by name that wants it, if
//! one does, and each plugin is given its links by its own interval. Kept in memory alone, so after a
//! start each reads all its links.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use bazhen_protocol::ids::LinkId;
use tokio::time::Instant;

use super::Asked;
use crate::plugin_parts::{EVERY, Links};

/// A plugin as it was confirmed: once a change of it is, it is another, which has read nothing.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct Reader {
    pub(super) name: String,
    pub(super) fingerprint: String,
}

/// A confirmed plugin that reads links.
#[derive(Debug, Clone)]
pub(crate) struct LinksPlugin {
    pub(crate) name: String,
    pub(crate) fingerprint: String,
    pub(crate) links: Links,
}

/// Links to be read by one reader, and how often it reads all of its own.
pub(super) struct Turn {
    pub(super) reader: Reader,
    pub(super) every: Duration,
    pub(super) links: Vec<Asked>,
}

/// Links that aren't read now, and how often they are to be.
pub(super) struct Waiting {
    pub(super) every: Duration,
    pub(super) links: Vec<Asked>,
}

/// What became of the links a reader was given, but for those it did what it could for.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Left {
    /// Those of a run that failed which it didn't answer for.
    pub(super) failed: Vec<LinkId>,
    /// Those it wasn't given after all, as it is no longer confirmed.
    pub(super) not_given: Vec<LinkId>,
}

#[derive(Debug, Default)]
struct Reading {
    /// When it last began to read all its links.
    all: Option<Instant>,
    /// The links it was given since, each with when to give it again before all are, if it is to be.
    given: HashMap<LinkId, Option<Instant>>,
    /// The links of its run under way; none while there is no such run.
    under_way: HashSet<LinkId>,
}

/// What each reader has read since the daemon started.
#[derive(Debug, Default)]
pub(super) struct Readings(HashMap<Reader, Reading>);

impl Readings {
    /// Shares out `links` as of `now` among `plugins`, in their order: the turns that begin now, and
    /// the links that wait, those no plugin wants among them. A link of a run under way is in neither.
    pub(super) fn begin(
        &mut self,
        links: Vec<Asked>,
        plugins: &[LinksPlugin],
        now: Instant,
    ) -> (Vec<Turn>, Vec<Waiting>) {
        let mut turns: Vec<Turn> = plugins
            .iter()
            .map(|plugin| Turn {
                reader: Reader {
                    name: plugin.name.clone(),
                    fingerprint: plugin.fingerprint.clone(),
                },
                every: plugin.links.every,
                links: Vec::new(),
            })
            .collect();
        self.0.retain(|reader, reading| {
            !reading.under_way.is_empty() || turns.iter().any(|turn| turn.reader == *reader)
        });
        let mut unwanted = Vec::new();
        for asked in links {
            let id = &asked.link.id;
            if self
                .0
                .values()
                .any(|reading| reading.under_way.contains(id))
            {
                continue;
            }
            let wants = |plugin: &LinksPlugin| plugin.links.wants(&asked.link.address);
            let first = plugins.iter().position(wants);
            match first.and_then(|first| turns.get_mut(first)) {
                Some(turn) => turn.links.push(asked),
                None => unwanted.push(asked),
            }
        }
        let shared = turns.into_iter().map(|turn| self.due(turn, now));
        let (due, mut waiting): (Vec<_>, Vec<_>) = shared.unzip();
        waiting.push(Waiting {
            every: EVERY,
            links: unwanted,
        });
        (
            due.into_iter()
                .filter(|turn| !turn.links.is_empty())
                .collect(),
            waiting,
        )
    }

    /// `turn`, which has all the links of its reader, as what of it begins `now` and what waits.
    fn due(&mut self, turn: Turn, now: Instant) -> (Turn, Waiting) {
        let Turn {
            reader,
            every,
            links,
        } = turn;
        let reading = self.0.entry(reader.clone()).or_default();
        let is_due = |asked: &Asked| match reading.given.get(&asked.link.id) {
            None => true,
            Some(again) => again.is_some_and(|again| again <= now),
        };
        let is_free = reading.under_way.is_empty();
        let whole = is_free
            && reading
                .all
                .is_none_or(|all| now.duration_since(all) >= every);
        let (due, waiting): (Vec<_>, Vec<_>) = links
            .into_iter()
            .partition(|asked| whole || is_free && is_due(asked));
        if !due.is_empty() {
            if whole {
                reading.all = Some(now);
                reading.given.clear();
            }
            let ids = || due.iter().map(|asked| asked.link.id.clone());
            reading.given.extend(ids().map(|id| (id, None)));
            reading.under_way.extend(ids());
        }
        (
            Turn {
                reader,
                every,
                links: due,
            },
            Waiting {
                every,
                links: waiting,
            },
        )
    }

    /// The turn of `reader`, which reads all its links `every` so often, that began at `began` has
    /// ended, with `left`.
    pub(super) fn end(&mut self, reader: &Reader, every: Duration, began: Instant, left: Left) {
        let Some(reading) = self.0.get_mut(reader) else {
            return;
        };
        reading.under_way.clear();
        for id in &left.not_given {
            reading.given.remove(id);
        }
        let again = began + EVERY.min(every);
        let failed = left.failed.into_iter().map(|id| (id, Some(again)));
        reading.given.extend(failed);
    }
}

#[cfg(test)]
mod tests;
