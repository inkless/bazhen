//! The parts of a plugin that are the work layer's: one says how the links on tasks stand, one makes
//! a page in the notebook. Here their tables in `plugin.toml` are checked; nothing runs them yet.

use bazhen_daemon::layer::PluginPart;
use toml::{Table, Value};

use crate::task_verbs::link::is_address;

pub(crate) const PARTS: [PluginPart; 2] = [
    PluginPart {
        name: "links",
        keys: &["every_minutes", "patterns"],
        check: links,
    },
    PluginPart {
        name: "page",
        keys: &[],
        check: |_| Ok(()),
    },
];

/// The most minutes between two readings of a plugin's links: a day.
const EVERY_MINUTES_MAX: i64 = 24 * 60;

fn links(table: &Table) -> Result<(), String> {
    let every = table.get("every_minutes");
    let fits = |every: &Value| {
        every
            .as_integer()
            .is_some_and(|minutes| (1..=EVERY_MINUTES_MAX).contains(&minutes))
    };
    if !every.is_none_or(fits) {
        return Err(format!(
            "its every_minutes is a whole number from 1 to {EVERY_MINUTES_MAX}"
        ));
    }
    let patterns = table.get("patterns").and_then(Value::as_array);
    if !patterns.is_some_and(|patterns| !patterns.is_empty() && patterns.iter().all(is_pattern)) {
        return Err(
            "its patterns is a list of the web addresses it reads, in which * is any text between \
             two slashes, such as \"https://github.com/*/*/pull/*\", with no ? or #"
                .to_owned(),
        );
    }
    Ok(())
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
