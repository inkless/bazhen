//! `plugin.toml`: what a plugin is called and which parts it has, checked against the parts this
//! Bazhen knows. The number of the rules it was written for is looked at before all else, so an old
//! plugin is told of its number and not of a key that has gone.

use ::toml::{Table, Value};
use bazhen_core::text::hidden;
use bazhen_protocol::programs::{PROGRAM_NAME_MAX, PROGRAM_SECONDS_DEFAULT, PROGRAM_SECONDS_MAX};
use bazhen_protocol::text::trim;

use crate::layer::PluginPart;
use crate::programs::holds_hidden;

/// The number of the rules this Bazhen takes.
const API: &str = "0.1";

/// The longest number of rules a refusal repeats.
const API_SHOWN_MAX: usize = 16;

/// What a plugin's `plugin.toml` says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Contents {
    pub title: String,
    /// One or more, in the order of the parts this Bazhen knows.
    pub parts: Vec<Part>,
}

/// One thing a plugin does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    pub name: &'static str,
    /// The path in the plugin's folder of the program it runs.
    pub run: String,
    pub time_limit_seconds: u32,
}

/// What `text`, a `plugin.toml`, says, whose parts are among `known`.
///
/// # Errors
///
/// Why it can't be used, in words for who wrote it.
pub fn parse(text: &str, known: &[PluginPart]) -> Result<Contents, String> {
    let table: Table = text.parse().map_err(|err: ::toml::de::Error| {
        let line = err
            .span()
            .map_or(1, |span| crate::config::line(text, span.start));
        format!("line {line} isn't TOML: {}", err.message())
    })?;
    api(table.get("api"))?;
    let title = title(table.get("title"))?;
    let is_part = |key: &str| known.iter().any(|part| part.name == key);
    only(&table, "it", |key| {
        key == "api" || key == "title" || is_part(key)
    })?;
    let parts: Vec<Part> = known
        .iter()
        .filter_map(|part| Some(part_of(part, table.get(part.name)?)))
        .collect::<Result<_, _>>()?;
    if parts.is_empty() {
        let names: Vec<_> = known
            .iter()
            .map(|part| format!("[{}]", part.name))
            .collect();
        return Err(format!(
            "it has no part: it needs one of {}",
            names.join(", ")
        ));
    }
    Ok(Contents { title, parts })
}

fn api(value: Option<&Value>) -> Result<(), String> {
    match value {
        None => Err(format!("it has no api: write api = \"{API}\"")),
        Some(Value::String(api)) if api == API => Ok(()),
        Some(Value::String(api))
            if (1..=API_SHOWN_MAX).contains(&api.len())
                && api.bytes().all(|b| b.is_ascii_digit() || b == b'.') =>
        {
            Err(format!(
                "its plugin.toml is for api {api} and this Bazhen takes {API}: see bazhen docs plugins"
            ))
        }
        Some(Value::Integer(_) | Value::Float(_)) => Err(format!(
            "its api has no quotes, so 0.10 would be read as 0.1: write api = \"{API}\""
        )),
        Some(_) => Err(format!(
            "its api is a number in quotes: write api = \"{API}\""
        )),
    }
}

fn title(value: Option<&Value>) -> Result<String, String> {
    let Some(value) = value else {
        return Err("it has no title".to_owned());
    };
    let rule = || format!("its title is 1 to {PROGRAM_NAME_MAX} characters in quotes");
    let title = value.as_str().ok_or_else(rule)?;
    if let Some(c) = title.chars().find(|&c| hidden(c)) {
        return Err(format!("its title {}", holds_hidden(c)));
    }
    if trim(title).is_empty() || title.chars().count() > PROGRAM_NAME_MAX {
        return Err(rule());
    }
    Ok(title.to_owned())
}

/// Refuses the first key of `table`, which is called `what`, that `knows` doesn't.
fn only(table: &Table, what: &str, knows: impl Fn(&str) -> bool) -> Result<(), String> {
    match table.keys().find(|key| !knows(key)) {
        None => Ok(()),
        Some(key) => Err(match key.chars().find(|&c| hidden(c)) {
            Some(c) => format!("{what} has a key that {}", holds_hidden(c)),
            None => format!("{what} has \"{key}\", which this Bazhen doesn't know"),
        }),
    }
}

fn part_of(part: &PluginPart, value: &Value) -> Result<Part, String> {
    let name = part.name;
    let Some(table) = value.as_table() else {
        return Err(format!("{name} is a table: write [{name}]"));
    };
    only(table, &format!("[{name}]"), |key| {
        key == "run" || key == "time_limit_seconds" || part.keys.contains(&key)
    })?;
    let run = table.get("run").and_then(Value::as_str);
    let run = run.ok_or_else(|| {
        format!("[{name}] has no run: write run = \"\", with a file of the folder in the quotes")
    })?;
    if let Some(c) = run.chars().find(|&c| hidden(c)) {
        return Err(format!("the run of [{name}] {}", holds_hidden(c)));
    }
    let time_limit_seconds = match table.get("time_limit_seconds") {
        None => PROGRAM_SECONDS_DEFAULT,
        Some(value) => value
            .as_integer()
            .and_then(|seconds| u32::try_from(seconds).ok())
            .filter(|seconds| (1..=PROGRAM_SECONDS_MAX).contains(seconds))
            .ok_or_else(|| {
                format!(
                    "the time_limit_seconds of [{name}] is a whole number from 1 to \
                     {PROGRAM_SECONDS_MAX}"
                )
            })?,
    };
    (part.check)(table).map_err(|why| format!("[{name}]: {why}"))?;
    Ok(Part {
        name,
        run: run.to_owned(),
        time_limit_seconds,
    })
}

#[cfg(test)]
pub(in crate::plugins) mod tests;
