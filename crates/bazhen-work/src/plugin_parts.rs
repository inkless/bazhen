//! The parts of a plugin that are the work layer's: one says how the links on tasks stand, one makes
//! a page in the notebook. Here their tables in `plugin.toml` are checked and read. What runs the
//! first is [`crate::link_script`], and the second [`crate::made_page`].

use std::time::Duration;

use bazhen_daemon::layer::{PluginPart, among, fit};
use toml::{Table, Value};

use crate::task_verbs::link::is_address;

/// The part that says how links stand.
pub(crate) const LINKS: &str = "links";

pub(crate) const PARTS: [PluginPart; 2] = [
    PluginPart {
        name: LINKS,
        keys: &["every_minutes", "patterns"],
        check: |table| Links::of(table).map(drop),
        both_want: |one, other| {
            Links::of(one).is_ok_and(|one| Links::of(other).is_ok_and(|other| one.shares(&other)))
        },
        leads_to: None,
    },
    PluginPart {
        name: crate::made_page::PAGE,
        keys: &[],
        check: |_| Ok(()),
        both_want: |_, _| false,
        leads_to: Some(crate::made_page::leads_to),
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

    /// Whether there is an address that both it and `other` read.
    fn shares(&self, other: &Self) -> bool {
        let is_shared = |one| other.patterns.iter().any(|other| share(one, other));
        self.patterns.iter().any(|one| is_shared(one))
    }
}

/// Whether an address fits both `one` and `other`, two patterns.
fn share(one: &[String], other: &[String]) -> bool {
    meet(
        one,
        other,
        |part| part == "**",
        |one, other| {
            meet(
                one.as_bytes(),
                other.as_bytes(),
                |c| *c == b'*',
                PartialEq::eq,
            )
        },
    )
}

/// Whether something fits both `one` and `other`, in each of which what `is_any` fits any number of
/// items, and any other part an item that it and the part beside it `agree` on. Where both have one
/// that is any, all between fits: one's middle in the other's any, so only their starts and their ends
/// must agree, as far as the shorter goes.
fn meet<T>(
    one: &[T],
    other: &[T],
    is_any: impl Fn(&T) -> bool,
    agree: impl Fn(&T, &T) -> bool,
) -> bool {
    let has_any = |parts: &[T]| parts.iter().any(&is_any);
    match (has_any(one), has_any(other)) {
        (true, true) => {
            let fixed = |part: &&T| !is_any(part);
            let start = |parts| <[T]>::iter(parts).take_while(fixed);
            let end = |parts| <[T]>::iter(parts).rev().take_while(fixed);
            start(one)
                .zip(start(other))
                .all(|(one, other)| agree(one, other))
                && end(one)
                    .zip(end(other))
                    .all(|(one, other)| agree(one, other))
        }
        (true, false) => fit(one, other, is_any, agree),
        (false, _) => fit(other, one, is_any, agree),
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
