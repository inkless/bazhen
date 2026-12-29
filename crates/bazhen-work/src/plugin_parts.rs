//! The parts of a plugin that are the work layer's: one says how the links on tasks stand, one makes
//! a page in the notebook. Here their tables in `plugin.toml` are checked and read. What runs the
//! first is [`crate::link_script`]; nothing runs the second yet.

use std::time::Duration;

use bazhen_daemon::layer::{PluginPart, among};
use toml::{Table, Value};

use crate::task_verbs::link::is_address;

/// The part that says how links stand.
pub(crate) const LINKS: &str = "links";

pub(crate) const PARTS: [PluginPart; 2] = [
    PluginPart {
        name: LINKS,
        keys: &["every_minutes", "patterns"],
        check: |table| Links::of(table).map(drop),
    },
    PluginPart {
        name: "page",
        keys: &[],
        check: |_| Ok(()),
    },
];

/// The most minutes between two readings of a plugin's links: a day.
const EVERY_MINUTES_MAX: i64 = 24 * 60;

/// How often a plugin's links are read where it doesn't say, and how soon a run that failed is tried
/// again at the latest.
pub(crate) const EVERY: Duration = Duration::from_mins(5);

/// What the `[links]` of a `plugin.toml` says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Links {
    /// How often all its links are read.
    pub(crate) every: Duration,
    /// The web addresses it reads, each by its parts between slashes.
    patterns: Vec<Vec<String>>,
}

impl Links {
    /// What `table`, a `[links]`, says.
    ///
    /// # Errors
    ///
    /// Why it can't be used, in words for who wrote it.
    pub(crate) fn of(table: &Table) -> Result<Self, String> {
        let minutes = |every: &Value| {
            every
                .as_integer()
                .filter(|minutes| (1..=EVERY_MINUTES_MAX).contains(minutes))
                .and_then(|minutes| u64::try_from(minutes).ok())
                .map(Duration::from_mins)
        };
        let every = table.get("every_minutes").map_or(Some(EVERY), minutes);
        let every = every.ok_or_else(|| {
            format!("its every_minutes is a whole number from 1 to {EVERY_MINUTES_MAX}")
        })?;
        let patterns = table.get("patterns").and_then(Value::as_array);
        let patterns =
            patterns.filter(|patterns| !patterns.is_empty() && patterns.iter().all(is_pattern));
        let patterns = patterns.ok_or_else(|| {
            "its patterns is a list of the web addresses it reads, in which * is any text between \
             two slashes, such as \"https://github.com/*/*/pull/*\", with no ? or #"
                .to_owned()
        })?;
        let texts = patterns.iter().filter_map(Value::as_str);
        Ok(Self {
            every,
            patterns: texts
                .map(|text| text.split('/').map(str::to_owned).collect())
                .collect(),
        })
    }

    /// Whether it reads the link to `address`, of which what follows `?` or `#` isn't looked at.
    pub(crate) fn wants(&self, address: &str) -> bool {
        let place = address.split(['?', '#']).next().unwrap_or_default();
        let place: Vec<&str> = place.split('/').collect();
        self.patterns.iter().any(|pattern| among(pattern, &place))
    }
}

/// Whether `pattern` is one a link's address can fit: what follows `?` or `#` in an address isn't
/// looked at.
fn is_pattern(pattern: &Value) -> bool {
    pattern
        .as_str()
        .is_some_and(|pattern| is_address(pattern) && !pattern.contains(['?', '#']))
}

#[cfg(test)]
mod tests;
