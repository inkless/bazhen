//! The plugins as the `plugins` view lists them.

use std::collections::BTreeSet;

use bazhen_protocol::views::{
    PluginChanged, PluginConfirmation, PluginPageMaker, PluginPartRow, PluginRow, PluginState,
    PluginsFields,
};
use bazhen_store::{PluginChange, WholePlugin};

use super::{Entry, Held, Known, PluginPart, Plugins};
use bazhen_core::text::printable;

/// What of `now` isn't as in `confirmed`.
fn changed(now: &WholePlugin, confirmed: &WholePlugin) -> Vec<PluginChanged> {
    [
        (now.files != confirmed.files, PluginChanged::Files),
        (now.folder != confirmed.folder, PluginChanged::Folder),
        (now.leads_to != confirmed.leads_to, PluginChanged::LeadsTo),
        (now.pages != confirmed.pages, PluginChanged::Pages),
    ]
    .into_iter()
    .filter_map(|(differs, what)| differs.then_some(what))
    .collect()
}

/// How the plugin that was read as `entry` stands, whose newest confirmation or stop is `newest`. One
/// that was stopped is, whatever its folder holds. Before the first reading, it is as it was left.
fn state(entry: Option<&Entry>, newest: Option<&PluginChange>) -> PluginState {
    if newest.is_some_and(|newest| newest.stopped) {
        return PluginState::Stopped;
    }
    let Some(entry) = entry else {
        return PluginState::Confirmed;
    };
    match (&entry.read, newest) {
        (Err(_), Some(_)) if entry.is_missing => PluginState::Missing,
        (Err(_), _) => PluginState::Unusable,
        (Ok(_), None) => PluginState::Waiting,
        (Ok(now), Some(newest)) if now.fingerprint == newest.fingerprint => PluginState::Confirmed,
        (Ok(_), Some(_)) => PluginState::Changed,
    }
}

impl Known {
    /// The plugins that run, by name, of which each comes before `held` and may want something for its
    /// `part` that `held` wants too. `newest` has each plugin's newest change, by name.
    fn before(&self, held: &Held, part: &PluginPart, newest: &[PluginChange]) -> Vec<String> {
        let Some(wanted) = held.part(part.name) else {
            return Vec::new();
        };
        newest
            .iter()
            .filter(|other| !other.stopped && other.name < wanted.plugin)
            .filter_map(|other| {
                let other = self.held.get(&other.fingerprint)?;
                let first = other.part(part.name)?;
                (part.both_want)(&first.table, &wanted.table).then_some(first.plugin)
            })
            .collect()
    }

    /// The pages of `held` that a plugin before it by name makes, each with the first that does.
    fn made_by_others(&self, held: &Held, newest: &[PluginChange]) -> Vec<PluginPageMaker> {
        let plugin = &held.confirmed.plugin;
        if held.parts().is_empty() {
            return Vec::new();
        }
        let maker = |place: &str| {
            let mut before = newest
                .iter()
                .filter(|other| !other.stopped && other.name < plugin.name);
            before.find(|other| {
                let other = self.held.get(&other.fingerprint);
                other.is_some_and(|other| other.makes(place))
            })
        };
        let pages = plugin.pages.iter().filter_map(|page| {
            Some(PluginPageMaker {
                page: page.page.clone(),
                plugin: maker(&page.leads_to)?.name.clone(),
            })
        });
        pages.collect()
    }

    fn row(
        &self,
        name: &str,
        known: &[PluginPart],
        changes: &[PluginChange],
        confirmation: Option<PluginConfirmation>,
    ) -> PluginRow {
        let newest = changes.iter().find(|newest| newest.name == name);
        let entry = self
            .found
            .as_ref()
            .and_then(|found| found.plugins.get(name));
        let in_force = newest.filter(|newest| !newest.stopped);
        let held = in_force.and_then(|newest| self.held.get(&newest.fingerprint));
        let now = entry.and_then(|entry| entry.read.as_ref().ok());
        // Never a mix: whoever can write the folder would name what runs.
        let (title, whole) = match held.filter(|held| !held.is_altered()) {
            Some(held) => {
                let title = held.read.as_ref().ok().map(|(title, _)| title);
                (title, Some(&held.confirmed.plugin))
            }
            None => (now.map(|now| &now.title), now.map(|now| &now.whole)),
        };
        let state = state(entry, newest);
        let parts = match held {
            Some(held) => held.parts(),
            None => now.map_or(&[][..], |now| &now.parts),
        };
        let behind = |name| {
            let part = known.iter().find(|part| part.name == name);
            held.zip(part)
                .map_or_else(Vec::new, |(held, part)| self.before(held, part, changes))
        };
        let last_run = |part| self.runs.get(&(name.to_owned(), part)).cloned();
        PluginRow {
            id: name.to_owned(),
            title: title.cloned(),
            changed: match (state, now, held) {
                // What was changed in the database says nothing of what was confirmed.
                (PluginState::Changed, Some(now), Some(held)) if !held.is_altered() => {
                    changed(&now.whole, &held.confirmed.plugin)
                }
                _ => Vec::new(),
            },
            state,
            problem: entry
                .and_then(|entry| entry.read.as_ref().err())
                .map(|why| printable(why)),
            folder: whole
                .map(|whole| whole.folder.clone())
                .or_else(|| Some(newest?.folder.clone())),
            leads_to: whole.and_then(|whole| whole.leads_to.clone()),
            beside_unused: entry.is_some_and(|entry| entry.beside),
            pages: whole.map_or_else(Vec::new, |whole| {
                whole.pages.iter().map(|page| page.page.clone()).collect()
            }),
            made_by_others: held.map_or_else(Vec::new, |held| self.made_by_others(held, changes)),
            parts: parts
                .iter()
                .map(|part| PluginPartRow {
                    name: part.name.to_owned(),
                    run: part.run.clone(),
                    time_limit_seconds: part.time_limit_seconds,
                    behind: behind(part.name),
                    last_run: last_run(part.name),
                })
                .collect(),
            confirmation,
            wont_run: held
                .and_then(|held: &Held| held.read.as_ref().err())
                .map(|why| printable(&why.to_string())),
        }
    }
}

impl Plugins {
    /// What is wrong with the folder of plugins and how many more wait, then each plugin that is
    /// listed, whose `newest` changes the store has, with what `confirmed` makes of one in force.
    pub(crate) fn rows<E>(
        &self,
        newest: &[PluginChange],
        confirmed: impl Fn(&PluginChange) -> Result<PluginConfirmation, E>,
    ) -> Result<(PluginsFields, Vec<PluginRow>), E> {
        let known = self.known();
        let found = known.found.as_ref();
        let names: BTreeSet<&String> = found
            .into_iter()
            .flat_map(|found| found.plugins.keys())
            // A stopped one whose folder is gone isn't listed, which only a reading tells.
            .chain(
                newest
                    .iter()
                    .filter(|newest| !newest.stopped || found.is_none())
                    .map(|newest| &newest.name),
            )
            .collect();
        let rows = names.into_iter().map(|name| {
            let in_force = newest
                .iter()
                .find(|newest| newest.name == *name && !newest.stopped);
            let confirmation = in_force.map(&confirmed).transpose()?;
            Ok(known.row(name, &self.world.parts, newest, confirmation))
        });
        let rows = rows.collect::<Result<_, E>>()?;
        let fields = PluginsFields {
            problems: found.map_or_else(Vec::new, |found| {
                found.problems.iter().map(|why| printable(why)).collect()
            }),
            more: found.map_or(0, |found| found.more.try_into().unwrap_or(u32::MAX)),
        };
        Ok((fields, rows))
    }
}

#[cfg(test)]
mod tests;
