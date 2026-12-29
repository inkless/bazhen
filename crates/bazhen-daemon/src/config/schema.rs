//! The keys `config.toml` may hold, checked as the TypeScript daemon's `ConfigFile` checked them
//! with zod, and refused in its words. Every issue is found, in the order zod reports them: each
//! table's keys in the schema's order, a table's unknown keys after them. A key has one issue at
//! most, a list's its first bad item's.

use std::cell::RefCell;

use bazhen_core::text::{hidden, unprintable};
use bazhen_harness::one_answer_model;
use bazhen_protocol::agents::{COMPACT_WINDOW_TOKENS, HarnessId, NOTES_FOLDER_MAX_CHARS};
use bazhen_protocol::daemon::COMPUTER_NAME_MAX;
use bazhen_protocol::detach_keys::DetachKeys;
use bazhen_protocol::names::{
    COMPUTER_SHORT_NAME_MAX, ComputerName, LAUNCHER_NAME_RULE, LauncherName, MODEL_NAME_RULE,
    ModelName,
};
use bazhen_protocol::programs::{
    APPROVER, PROGRAM_NAME_MAX, PROGRAM_SECONDS_DEFAULT, PROGRAM_SECONDS_MAX, PROGRAMS_MAX,
    is_program_name,
};
use bazhen_protocol::remote::is_destination;
use bazhen_protocol::text::{is_origin, trim};
use toml::de::{DeTable, DeValue};
use toml::value::Datetime;

use super::launchers::launchers;
use super::{
    DENY_AFTER_MINUTES_MAX, EVERY_BROWSER_PAIRS, FileConfig, HOLDER_MAX_HISTORY_LINES, HTTPS_ONLY,
    LOOPBACK_ONLY, Listen, NOT_A_RUNTIME, NamedComputer, NamedComputers, NamedPlugin, NamedPlugins,
    NamedProgram, NamedPrograms, RemindAt, Shell, sizes,
};
use crate::keep::{Rule, When};
use crate::keys::{KEYS, read_keys};
use crate::programs::holds_hidden;

/// The largest integer JavaScript holds exactly, and so the furthest a TOML integer may go, in
/// either direction, as the TypeScript daemon read it.
const MAX_SAFE_INTEGER: i64 = 9_007_199_254_740_991;

/// Something wrong with a file: where, and the dotted path to it with what zod says of it.
#[derive(Debug)]
pub(super) struct Issue {
    /// The byte it starts at.
    pub(super) at: Option<usize>,
    /// The setting's path; none for the whole file, or for a key that isn't one.
    pub(super) setting: Option<String>,
    pub(super) message: String,
}

impl Issue {
    fn new(path: &str, message: &str) -> Self {
        let setting = Some(path).filter(|path| !path.is_empty());
        let path = setting.unwrap_or("(top level)");
        Self {
            at: None,
            setting: setting.map(str::to_owned),
            message: format!("{path}: {message}"),
        }
    }

    /// This issue, starting at `start` unless it already says where.
    fn or_at(self, start: usize) -> Self {
        Self {
            at: self.at.or(Some(start)),
            ..self
        }
    }
}

type Checked<T> = Result<T, Issue>;

fn issue<T>(path: &str, message: impl AsRef<str>) -> Checked<T> {
    Err(Issue::new(path, message.as_ref()))
}

fn child(path: &str, key: &str) -> String {
    if path.is_empty() {
        key.to_owned()
    } else {
        format!("{path}.{key}")
    }
}

/// A TOML number as JavaScript holds it, which doesn't tell an integer from a float.
#[derive(Debug, Clone, Copy)]
enum Number {
    Int(i64),
    Float(f64),
}

fn integer(value: &toml::de::DeInteger<'_>) -> Option<i64> {
    i64::from_str_radix(value.as_str(), value.radix())
        .ok()
        .filter(|n| (-MAX_SAFE_INTEGER..=MAX_SAFE_INTEGER).contains(n))
}

fn float(value: &toml::de::DeFloat<'_>) -> f64 {
    let text = value.as_str();
    let (negative, magnitude) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text.strip_prefix('+').unwrap_or(text)),
    };
    let magnitude = match magnitude {
        "nan" => f64::NAN,
        "inf" => f64::INFINITY,
        // Past f64's range a float is infinite, as JavaScript reads it.
        digits => digits.parse().unwrap_or(f64::NAN),
    };
    if negative { -magnitude } else { magnitude }
}

fn number(value: &DeValue<'_>) -> Option<Number> {
    match value {
        DeValue::Integer(n) => integer(n).map(Number::Int),
        DeValue::Float(f) => Some(Number::Float(float(f))),
        _ => None,
    }
}

fn leap_second(at: &Datetime) -> bool {
    at.time.is_some_and(|time| time.second == Some(60))
}

/// What in `value` the TOML parser the TypeScript daemon used refused the whole file for, in its
/// words, after the byte it starts at: an integer JavaScript can't hold exactly, or a leap second,
/// which its `Date` can't.
fn unreadable(value: &toml::Spanned<DeValue<'_>>) -> Option<(usize, &'static str)> {
    let at = value.span().start;
    match value.get_ref() {
        DeValue::Integer(n) if integer(n).is_none() => {
            Some((at, "integer value cannot be represented losslessly"))
        }
        DeValue::Datetime(time) if leap_second(time) => Some((at, "invalid date")),
        DeValue::Array(items) => items.iter().find_map(unreadable),
        DeValue::Table(table) => table.values().find_map(unreadable),
        _ => None,
    }
}

/// Whether `err`, from parsing `text`, is only a day past its month's end, such as 2023-02-30,
/// which JavaScript's `Date`, and so the TOML parser the TypeScript daemon used, reads as a day of
/// the next month. Its value is read as a datetime all the same, refused wherever it stands.
pub(super) fn rolls_over(text: &str, err: &toml::de::Error) -> bool {
    let Some(raw) = err.span().and_then(|span| text.get(span)) else {
        return false;
    };
    let Some(((month, day), rest)) = raw
        .split_at_checked(10)
        .and_then(|(date, rest)| Some((date.split_at_checked(8)?, rest)))
    else {
        return false;
    };
    matches!(day, "29" | "30" | "31")
        && format!("{month}28{rest}")
            .parse::<Datetime>()
            .is_ok_and(|at| !leap_second(&at))
}

/// What zod says it received, for a value of the wrong type.
fn received(value: &DeValue<'_>) -> &'static str {
    match value {
        DeValue::String(_) => "string",
        DeValue::Integer(_) => "number",
        DeValue::Float(f) => received_number(float(f)),
        DeValue::Boolean(_) => "boolean",
        DeValue::Datetime(_) => "TomlDate",
        DeValue::Array(_) => "array",
        DeValue::Table(_) => "object",
    }
}

fn received_number(n: f64) -> &'static str {
    if n.is_nan() {
        "NaN"
    } else if n == f64::INFINITY {
        "Infinity"
    } else if n == f64::NEG_INFINITY {
        "-Infinity"
    } else {
        "number"
    }
}

fn expected(what: &str, value: &DeValue<'_>) -> String {
    format!(
        "Invalid input: expected {what}, received {}",
        received(value)
    )
}

/// `z.int().min(min).max(max)` of a number: a safe integer first, then the bounds.
fn bounded(n: Number, min: i64, max: Option<i64>) -> Result<i64, String> {
    let n = match n {
        Number::Int(n) => n,
        Number::Float(f) if !f.is_finite() => {
            return Err(format!(
                "Invalid input: expected number, received {}",
                received_number(f)
            ));
        }
        // Past 2^52 every float is whole, so these are whole numbers JavaScript can't hold exactly.
        Number::Float(f) if f > 9_007_199_254_740_991.0 => {
            return Err(format!("Too big: expected int to be <={MAX_SAFE_INTEGER}"));
        }
        Number::Float(f) if f < -9_007_199_254_740_991.0 => {
            return Err(format!(
                "Too small: expected int to be >=-{MAX_SAFE_INTEGER}"
            ));
        }
        // A whole number within ±2^53 prints as its digits, which read as an integer; a fraction
        // prints its point, which doesn't.
        Number::Float(f) => format!("{f}")
            .parse()
            .map_err(|_| "Invalid input: expected int, received number".to_owned())?,
    };
    if n < min {
        return Err(format!("Too small: expected number to be >={min}"));
    }
    match max {
        Some(max) if n > max => Err(format!("Too big: expected number to be <={max}")),
        _ => Ok(n),
    }
}

fn int<T: TryFrom<i64>>(value: &DeValue<'_>, path: &str, min: i64, max: Option<i64>) -> Checked<T> {
    let Some(n) = number(value) else {
        return issue(path, expected("number", value));
    };
    let n = bounded(n, min, max).or_else(|message| issue(path, message))?;
    T::try_from(n).or_else(|_| issue(path, format!("Too big: expected number to be <={n}")))
}

const PORT_MAX: i64 = 65_535;

fn port(value: &DeValue<'_>, path: &str) -> Checked<u16> {
    int(value, path, 1, Some(PORT_MAX))
}

/// A port as `BAZHEN_PORT` gives one, once `Number` has read it.
pub(super) fn port_number(n: f64) -> Result<u16, String> {
    let n = bounded(Number::Float(n), 1, Some(PORT_MAX))?;
    u16::try_from(n).map_err(|_| format!("Too big: expected number to be <={PORT_MAX}"))
}

fn boolean(value: &DeValue<'_>, path: &str) -> Checked<bool> {
    match value {
        DeValue::Boolean(b) => Ok(*b),
        _ => issue(path, expected("boolean", value)),
    }
}

/// A string, refused with what `refusal` says of it, if anything.
fn string(
    value: &DeValue<'_>,
    path: &str,
    refusal: impl Fn(&str) -> Option<String>,
) -> Checked<String> {
    let DeValue::String(text) = value else {
        return issue(path, expected("string", value));
    };
    match refusal(text) {
        Some(message) => issue(path, message),
        None => Ok(text.clone().into_owned()),
    }
}

fn list<T>(
    value: &DeValue<'_>,
    path: &str,
    item: impl Fn(&DeValue<'_>, &str) -> Checked<T>,
) -> Checked<Vec<T>> {
    let DeValue::Array(items) = value else {
        return issue(path, expected("array", value));
    };
    items
        .iter()
        .enumerate()
        .map(|(i, v)| {
            item(v.get_ref(), &child(path, &i.to_string()))
                .map_err(|issue| issue.or_at(v.span().start))
        })
        .collect()
}

/// One of `options`, by its name.
fn one_of<T: Copy>(text: Option<&str>, options: &[(&str, T)]) -> Result<T, String> {
    options
        .iter()
        .find(|(name, _)| Some(*name) == text)
        .map(|&(_, option)| option)
        .ok_or_else(|| {
            let names: Vec<String> = options.iter().map(|(n, _)| format!("\"{n}\"")).collect();
            format!("Invalid option: expected one of {}", names.join("|"))
        })
}

fn default_runtime(value: &DeValue<'_>, path: &str) -> Checked<()> {
    match value {
        DeValue::String(text) if text == "tmux" => issue(path, NOT_A_RUNTIME),
        _ => choice(value, path, &RUNTIMES),
    }
}

/// A name as `parse` takes it, or `rule`.
fn named<T>(
    value: &DeValue<'_>,
    path: &str,
    parse: fn(&str) -> Option<T>,
    rule: &str,
) -> Checked<T> {
    let name = string(value, path, |_| None)?;
    parse(&name).map_or_else(|| issue(path, rule), Ok)
}

fn choice<T: Copy>(value: &DeValue<'_>, path: &str, options: &[(&str, T)]) -> Checked<T> {
    let text = match value {
        DeValue::String(text) => Some(text.as_ref()),
        _ => None,
    };
    one_of(text, options).or_else(|message| issue(path, message))
}

const SHELLS: [(&str, Shell); 2] = [("direct", Shell::Direct), ("login", Shell::Login)];
const LISTENS: [(&str, Listen); 2] = [("loopback", Listen::Loopback), ("lan", Listen::Lan)];
/// Keys the TypeScript daemon's LAN listener took, refused here by name rather than as unknown.
const LAN_LISTENER_KEYS: [&str; 2] = ["lan_port", "lan_allow"];
/// `runtime.default`'s one value: the key is kept so a config naming the holder still reads.
const RUNTIMES: [(&str, ()); 1] = [("holder", ())];
const WHENS: [(&str, When); 2] = [("changed", When::Changed), ("daily", When::Daily)];

/// `BAZHEN_AGENTS_SHELL`.
pub(super) fn shell(raw: &str) -> Result<Shell, String> {
    one_of(Some(raw), &SHELLS)
}

/// `BAZHEN_WEB_LISTEN`.
pub(super) fn listen(raw: &str) -> Result<Listen, String> {
    one_of(Some(raw), &LISTENS)
}

/// A variable's name, or a prefix of one ending in `*`.
fn is_env_rule(rule: &str) -> bool {
    let name = rule.strip_suffix('*').unwrap_or(rule);
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn env_rules(value: &DeValue<'_>, path: &str) -> Checked<Vec<String>> {
    list(value, path, |v, p| {
        string(v, p, |rule| {
            (!is_env_rule(rule))
                .then(|| "must be a variable name, or a prefix ending in *".to_owned())
        })
    })
}

fn origins(value: &DeValue<'_>, path: &str) -> Checked<Vec<String>> {
    list(value, path, |v, p| {
        string(v, p, |origin| {
            (!is_origin(origin))
                .then(|| "must be an origin, such as https://bazhen.example.com".to_owned())
        })
    })
}

fn memory_max(value: &DeValue<'_>, path: &str) -> Checked<String> {
    string(value, path, |v| {
        sizes::memory_max_refusal(v).map(|why| format!("{v} {why}"))
    })
}

fn swap_max(value: &DeValue<'_>, path: &str) -> Checked<String> {
    string(value, path, |v| {
        sizes::swap_max_refusal(v).map(|why| format!("{v} {why}"))
    })
}

/// A count of tokens: digits, with `k` for thousands.
fn token_count(value: &DeValue<'_>, path: &str) -> Checked<u64> {
    let text = string(value, path, |_| None)?;
    tokens(&text).map_or_else(
        || {
            let why = "must be a number of tokens above 0, such as 260k";
            issue(path, format!("{text} {why}"))
        },
        Ok,
    )
}

/// The tokens `text` counts, none when it isn't a count above 0.
fn tokens(text: &str) -> Option<u64> {
    let (count, unit) = text
        .strip_suffix('k')
        .map_or((text, 1), |count| (count, 1000));
    digits(count)?
        .checked_mul(unit)
        .filter(|&tokens| tokens > 0)
}

/// The number `text` is, in digits alone.
fn digits(text: &str) -> Option<u64> {
    let all = text.bytes().all(|b| b.is_ascii_digit());
    all.then(|| text.parse().ok()).flatten()
}

/// When an agent's memory is nearly full: a count of tokens, or a share.
fn remind_at(value: &DeValue<'_>, path: &str) -> Checked<RemindAt> {
    let text = string(value, path, |_| None)?;
    let read = match text.strip_suffix('%') {
        Some(share) => digits(share)
            .and_then(|percent| u8::try_from(percent).ok())
            .filter(|percent| (1..=99).contains(percent))
            .map(RemindAt::Percent),
        None => tokens(&text).map(RemindAt::Tokens),
    };
    read.map_or_else(
        || {
            let why = "must be a share from 1% to 99%, or a number of tokens above 0, such as 260k";
            issue(path, format!("{text} {why}"))
        },
        Ok,
    )
}

/// A size a launch may have its harness compact at.
fn compact_window(value: &DeValue<'_>, path: &str) -> Checked<u32> {
    let tokens = token_count(value, path)?;
    u32::try_from(tokens)
        .ok()
        .filter(|tokens| COMPACT_WINDOW_TOKENS.contains(tokens))
        .map_or_else(
            || {
                let (least, most) = (COMPACT_WINDOW_TOKENS.start(), COMPACT_WINDOW_TOKENS.end());
                let why = format!("must be from {least} to {most} tokens, not {tokens}");
                issue(path, why)
            },
            Ok,
        )
}

/// Reads the `[memory]` table into `out`, refusing a `remind_at` in tokens that an agent's memory is
/// shortened before it reaches.
fn memory_table(memory: &Table<'_, '_>, out: &mut FileConfig) {
    out.remind_at = memory.field("remind_at", remind_at);
    out.shorten_at = memory.field("shorten_at", compact_window);
    memory.strict(&["remind_at", "shorten_at"]);
    if let (Some(RemindAt::Tokens(remind)), Some(shorten)) = (out.remind_at, out.shorten_at)
        && remind >= u64::from(shorten)
    {
        let why = "or no agent is ever reminded that its memory is nearly full";
        let sizes = format!("{remind} tokens must be below memory.shorten_at, {shorten}");
        memory.refuse("remind_at", &format!("{sizes}, {why}"));
    }
}

/// The `[[keep]]` list: which files' old versions are kept, no two of its rules in one place.
fn keep_rules(value: &DeValue<'_>, path: &str) -> Checked<Vec<Rule>> {
    let DeValue::Array(items) = value else {
        return issue(path, expected("array", value));
    };
    let mut rules: Vec<Rule> = Vec::new();
    for (i, item) in items.iter().enumerate() {
        let at = child(path, &i.to_string());
        let rule = keep_rule(item.get_ref(), &at, &rules);
        rules.push(rule.map_err(|issue| issue.or_at(item.span().start))?);
    }
    Ok(rules)
}

/// One rule of the list, `others` the ones before it.
fn keep_rule(value: &DeValue<'_>, path: &str, others: &[Rule]) -> Checked<Rule> {
    let DeValue::Table(entries) = value else {
        return issue(path, expected("object", value));
    };
    let issues = RefCell::default();
    let table = Table {
        entries,
        path: path.to_owned(),
        issues: &issues,
    };
    let text = |key| {
        let read = table.field(key, |v, p| string(v, p, |_| None));
        if !entries.contains_key(key) {
            table.add(Issue::new(&child(path, key), "must be given"));
        }
        read.unwrap_or_default()
    };
    let (files, to) = (text("files"), text("to"));
    let when = table.field("when", |v, p| choice(v, p, &WHENS));
    table.strict(&["files", "to", "when"]);
    let rule = Rule::new(&files, &to, when.unwrap_or(When::Changed));
    match &rule {
        Err((key, why)) => table.refuse(key, why),
        Ok(rule) if others.iter().any(|other| rule.meets(other)) => {
            table.refuse("to", "must differ from every other rule's");
        }
        Ok(_) => {}
    }
    match (issues.into_inner().into_iter().next(), rule) {
        (None, Ok(rule)) => Ok(rule),
        (Some(first), _) => Err(first),
        (None, Err((key, why))) => issue(&child(path, key), why),
    }
}

/// Keys `bazhen terminals attach` detaches on, which it reads from the file itself.
fn detach_keys(value: &DeValue<'_>, path: &str) -> Checked<String> {
    string(value, path, |text| {
        DetachKeys::parse(text).err().map(|why| why.to_string())
    })
}

fn absolute(value: &DeValue<'_>, path: &str) -> Checked<String> {
    string(value, path, |text| {
        (!text.starts_with('/')).then(|| "Invalid string: must start with \"/\"".to_owned())
    })
}

/// What the person calls this computer, which a page's title and other computers show.
fn computer_name(value: &DeValue<'_>, path: &str) -> Checked<String> {
    string(value, path, |name| {
        if !(1..=COMPUTER_NAME_MAX).contains(&name.chars().count()) || trim(name).is_empty() {
            return Some(format!("a name is 1 to {COMPUTER_NAME_MAX} characters"));
        }
        name.chars().find(|c| unprintable(*c)).map(holds_hidden)
    })
}

pub(super) const PROGRAMS: &str = "programs";

/// The longest path a program's or a plugin's entry may name, in bytes.
const PROGRAM_FILE_MAX: usize = 1024;

/// `[programs]`, whatever it holds: an entry that can't be used is kept with why.
fn programs(value: &DeValue<'_>) -> NamedPrograms {
    let DeValue::Table(entries) = value else {
        return NamedPrograms {
            problem: Some("programs is a table: write [programs.<name>]".to_owned()),
            ..NamedPrograms::default()
        };
    };
    let mut named: std::collections::BTreeMap<_, _> = entries
        .iter()
        .filter(|(name, _)| is_program_name(name.get_ref()))
        .map(|(name, entry)| {
            (
                name.get_ref().to_string(),
                program(name.get_ref(), entry.get_ref()),
            )
        })
        .collect();
    let misnamed = entries.len() - named.len();
    let problems: Vec<String> = [
        (misnamed > 0).then(|| misnamed_of(misnamed)),
        (named.len() > PROGRAMS_MAX).then(|| {
            format!(
                "it names {} programs, and only the first {PROGRAMS_MAX} by name are read",
                named.len()
            )
        }),
    ]
    .into_iter()
    .flatten()
    .collect();
    let problem = (!problems.is_empty()).then(|| problems.join("; "));
    while named.len() > PROGRAMS_MAX {
        named.pop_last();
    }
    NamedPrograms { named, problem }
}

fn program(name: &str, entry: &DeValue<'_>) -> Result<NamedProgram, String> {
    if name == APPROVER {
        return Err(
            "it does nothing now: the automatic approver goes by the rules in \
                    prompts/approver.md"
                .to_owned(),
        );
    }
    let DeValue::Table(entry) = entry else {
        return Err("it is a table, with file and time_limit_seconds".to_owned());
    };
    if entry
        .keys()
        .any(|key| !["file", "time_limit_seconds"].contains(&key.get_ref().as_ref()))
    {
        return Err("it takes file and time_limit_seconds alone".to_owned());
    }
    let file = users_path("file", entry.get("file").map(toml::Spanned::get_ref))?;
    let time_limit_seconds = match entry.get("time_limit_seconds").map(toml::Spanned::get_ref) {
        None => PROGRAM_SECONDS_DEFAULT,
        Some(value) => number(value)
            .and_then(|n| bounded(n, 1, Some(i64::from(PROGRAM_SECONDS_MAX))).ok())
            .and_then(|n| u32::try_from(n).ok())
            .ok_or_else(|| {
                format!("its time_limit_seconds is a whole number from 1 to {PROGRAM_SECONDS_MAX}")
            })?,
    };
    Ok(NamedProgram {
        file,
        time_limit_seconds,
    })
}

/// The path `value` names, absolute or under the user's home as `~/`, or why `key` can't be it.
fn users_path(key: &str, value: Option<&DeValue<'_>>) -> Result<String, String> {
    match value {
        Some(DeValue::String(path))
            if (path.starts_with('/') || path.starts_with("~/"))
                && path.len() <= PROGRAM_FILE_MAX
                && std::path::Path::new(path.as_ref()).file_name().is_some() =>
        {
            match path.chars().find(|&c| hidden(c)) {
                Some(c) => Err(format!("its {key} {}", holds_hidden(c))),
                None => Ok(path.to_string()),
            }
        }
        _ => Err(format!("its {key} is a path that starts with / or ~/")),
    }
}

pub(super) const PLUGINS: &str = crate::plugins::FOLDER;

/// `[plugins]`, whatever it holds: an entry that can't be used is kept with why.
fn plugins(value: &DeValue<'_>) -> NamedPlugins {
    let DeValue::Table(entries) = value else {
        return NamedPlugins {
            problem: Some("plugins is a table: write [plugins.<name>]".to_owned()),
            ..NamedPlugins::default()
        };
    };
    let named: std::collections::BTreeMap<_, _> = entries
        .iter()
        .filter(|(name, _)| is_program_name(name.get_ref()))
        .map(|(name, entry)| (name.get_ref().to_string(), plugin(entry.get_ref())))
        .collect();
    let misnamed = entries.len() - named.len();
    let problem = (misnamed > 0).then(|| misnamed_of(misnamed));
    NamedPlugins { named, problem }
}

fn plugin(entry: &DeValue<'_>) -> Result<NamedPlugin, String> {
    let DeValue::Table(entry) = entry else {
        return Err("it is a table, with folder and pages".to_owned());
    };
    if entry
        .keys()
        .any(|key| !["folder", "pages"].contains(&key.get_ref().as_ref()))
    {
        return Err("it takes folder and pages alone".to_owned());
    }
    let folder = entry.get("folder").map(toml::Spanned::get_ref);
    let folder = folder.map(|folder| users_path("folder", Some(folder)));
    let pages = match entry.get("pages").map(toml::Spanned::get_ref) {
        None => Vec::new(),
        Some(DeValue::Array(pages)) => pages
            .iter()
            .map(|page| page_path(page.get_ref()))
            .collect::<Result<_, _>>()?,
        Some(_) => return Err(PAGES_RULE.to_owned()),
    };
    Ok(NamedPlugin {
        folder: folder.transpose()?,
        pages,
    })
}

const PAGES_RULE: &str =
    "its pages is a list of files it makes, each a project and a path in it, in quotes";

/// One of a plugin's pages. Whether its project is there is known once the plugin is offered.
fn page_path(page: &DeValue<'_>) -> Result<String, String> {
    let DeValue::String(page) = page else {
        return Err(PAGES_RULE.to_owned());
    };
    if let Some(c) = page.chars().find(|&c| hidden(c)) {
        return Err(format!("one of its pages {}", holds_hidden(c)));
    }
    if !(1..=NOTES_FOLDER_MAX_CHARS).contains(&page.chars().count()) {
        return Err(format!(
            "each of its pages is 1 to {NOTES_FOLDER_MAX_CHARS} characters"
        ));
    }
    Ok(page.to_string())
}

/// What is wrong with a table that has `misnamed` names no program or plugin can have.
fn misnamed_of(misnamed: usize) -> String {
    format!(
        "{misnamed} of its names can't be used: a name is 1 to {PROGRAM_NAME_MAX} of a-z, 0-9 and -"
    )
}

pub(super) const COMPUTERS: &str = "computers";

/// The most other computers the file may name.
const COMPUTERS_MAX: usize = 16;

/// `[computers]`, whatever it holds: an entry that can't be used is kept with why.
fn computers(value: &DeValue<'_>) -> NamedComputers {
    let DeValue::Table(entries) = value else {
        return NamedComputers {
            problem: Some("computers is a table: write [computers.<name>]".to_owned()),
            ..NamedComputers::default()
        };
    };
    let all: Vec<ComputerName> = entries
        .keys()
        .filter_map(|name| ComputerName::parse(name.get_ref()).ok())
        .collect();
    let mut named: std::collections::BTreeMap<_, _> = entries
        .iter()
        .filter_map(|(name, entry)| {
            let name = ComputerName::parse(name.get_ref()).ok()?;
            let written = name.as_str().to_owned();
            let entry = if all.iter().filter(|other| other.is(&name)).count() > 1 {
                Err("another entry has this name, and capitals don't tell two apart".to_owned())
            } else {
                computer(name, entry.get_ref())
            };
            Some((written, entry))
        })
        .collect();
    let misnamed = entries.len() - named.len();
    let problems: Vec<String> = [
        (misnamed > 0).then(|| format!(
            "{misnamed} of its names can't be used: a name is 1 to {COMPUTER_SHORT_NAME_MAX} letters, \
             digits, - or _, starting with a letter or digit"
        )),
        (named.len() > COMPUTERS_MAX).then(|| format!(
            "it names {} computers, and only the first {COMPUTERS_MAX} by name are read",
            named.len()
        )),
    ]
    .into_iter()
    .flatten()
    .collect();
    let problem = (!problems.is_empty()).then(|| problems.join("; "));
    while named.len() > COMPUTERS_MAX {
        named.pop_last();
    }
    NamedComputers { named, problem }
}

fn computer(name: ComputerName, entry: &DeValue<'_>) -> Result<NamedComputer, String> {
    let DeValue::Table(entry) = entry else {
        return Err("it is a table, with ssh".to_owned());
    };
    if entry.keys().any(|key| key.get_ref() != "ssh") {
        return Err("it takes ssh alone".to_owned());
    }
    match entry.get("ssh").map(toml::Spanned::get_ref) {
        Some(DeValue::String(ssh)) if is_destination(ssh) => Ok(NamedComputer {
            name,
            ssh: ssh.to_string(),
        }),
        _ => Err(
            "its ssh is what you type after ssh: a name from your ssh config, host, user@host or \
             ssh://user@host:port, with no options"
                .to_owned(),
        ),
    }
}

/// A key JavaScript lists before the rest, in numeric order: an array index.
fn array_index(key: &str) -> Option<u64> {
    let canonical =
        key.bytes().all(|b| b.is_ascii_digit()) && (key == "0" || !key.starts_with('0'));
    key.parse::<u64>()
        .ok()
        .filter(|&i| canonical && i < u64::from(u32::MAX))
}

/// A table of the file, at `path`, which adds what is wrong with it to `issues`.
struct Table<'a, 'i> {
    entries: &'a DeTable<'i>,
    path: String,
    issues: &'a RefCell<Vec<Issue>>,
}

impl<'a, 'i> Table<'a, 'i> {
    fn add(&self, issue: Issue) {
        self.issues.borrow_mut().push(issue);
    }

    /// Refuses `key`, if the table holds it, with `message`.
    fn refuse(&self, key: &str, message: &str) {
        if let Some((at, _)) = self.entries.get_key_value(key) {
            self.add(Issue::new(&child(&self.path, key), message).or_at(at.span().start));
        }
    }

    /// The value at `key` as `parse` reads it, or `None` when there is none or it is refused.
    fn field<T>(&self, key: &str, parse: impl Fn(&DeValue<'_>, &str) -> Checked<T>) -> Option<T> {
        let (at, value) = self.entries.get_key_value(key)?;
        parse(value.get_ref(), &child(&self.path, key))
            .map_err(|issue| self.add(issue.or_at(at.span().start)))
            .ok()
    }

    /// The table at `key`, or `None` when there is none or it is something else.
    fn table(&self, key: &str) -> Option<Table<'a, 'i>> {
        let (at, value) = self.entries.get_key_value(key)?;
        let path = child(&self.path, key);
        let DeValue::Table(entries) = value.get_ref() else {
            let message = expected("object", value.get_ref());
            self.add(Issue::new(&path, &message).or_at(at.span().start));
            return None;
        };
        Some(Table {
            entries,
            path,
            issues: self.issues,
        })
    }

    /// Refuses the keys not in `known`, all at once, in the order JavaScript lists them.
    fn strict(&self, known: &[&str]) {
        let mut unknown: Vec<_> = self
            .entries
            .keys()
            .filter(|key| !known.contains(&key.get_ref().as_ref()))
            .collect();
        unknown.sort_by_key(|key| match array_index(key.get_ref()) {
            Some(index) => (0, index),
            None => (1, u64::try_from(key.span().start).unwrap_or(u64::MAX)),
        });
        let Some(first) = unknown.first() else {
            return;
        };
        let names: Vec<String> = unknown
            .iter()
            .map(|key| format!("\"{}\"", key.get_ref()))
            .collect();
        let s = if names.len() > 1 { "s" } else { "" };
        let mut message = format!("Unrecognized key{s}: {}", names.join(", "));
        let limits: Vec<&str> = names
            .iter()
            .map(String::as_str)
            .filter(|name| self.path == "agents" && FORMER_LIMITS.contains(name))
            .collect();
        if !limits.is_empty() {
            message.push_str(". Bazhen no longer limits what agents start, so delete ");
            message.push_str(&limits.join(", "));
        }
        let issue = Issue::new(&self.path, &message).or_at(first.span().start);
        self.add(Issue {
            setting: None,
            ..issue
        });
    }
}

/// Keys of `[agents]` that limited what agents start, quoted as a message has them.
const FORMER_LIMITS: [&str; 2] = ["\"max_launched\"", "\"max_launch_depth\""];

/// Read apart from the rest: nothing it holds stops the daemon.
pub(super) const LAUNCHERS: &str = "launchers";

/// What `root`, a parsed file, says, and everything wrong with it. A value refused is left out, so
/// what it says holds only when nothing is wrong.
pub(super) fn file_config(root: &DeTable<'_>) -> (FileConfig, Vec<Issue>) {
    let mut strict = root.iter().filter(|(key, _)| {
        ![PROGRAMS, PLUGINS, COMPUTERS, LAUNCHERS, KEYS].contains(&key.get_ref().as_ref())
    });
    // The parser refused the whole file for one, so nothing else was said of it.
    if let Some((at, why)) = strict.find_map(|(_, value)| unreadable(value)) {
        let issue = Issue {
            at: Some(at),
            setting: None,
            message: format!("Invalid TOML document: {why}"),
        };
        return (FileConfig::default(), vec![issue]);
    }
    let issues = RefCell::default();
    let mut config = read(&Table {
        entries: root,
        path: String::new(),
        issues: &issues,
    });
    config.keys = root
        .get_key_value(KEYS)
        .map_or_default(|(at, value)| read_keys(value.get_ref(), at.span().start));
    (config, issues.into_inner())
}

/// Reads the `[agents]` table into `out`.
fn agents_table(agents: &Table<'_, '_>, out: &mut FileConfig) {
    out.shell = agents.field("shell", |v, p| choice(v, p, &SHELLS));
    out.start_deadline_seconds = agents.field("start_deadline_seconds", |v, p| int(v, p, 1, None));
    if let Some(env) = agents.table("env") {
        out.env_deny = env.field("deny", env_rules);
        out.env_passthrough = env.field("passthrough", env_rules);
        env.strict(&["deny", "passthrough"]);
    }
    agents.strict(&["shell", "start_deadline_seconds", "env"]);
}

/// Reads the `[approver]` table into `out`.
fn approver_table(approver: &Table<'_, '_>, out: &mut FileConfig) {
    out.approver.harness = approver.field("harness", |v, p| {
        let asked = HarnessId::ALL
            .into_iter()
            .filter(|id| one_answer_model(*id).is_some());
        choice(v, p, &asked.map(|id| (id.as_str(), id)).collect::<Vec<_>>())
    });
    out.approver.model = approver.field("model", |v, p| {
        named(v, p, ModelName::parse, MODEL_NAME_RULE)
    });
    out.approver.launcher = approver.field("launcher", |v, p| {
        named(v, p, LauncherName::parse, LAUNCHER_NAME_RULE)
    });
    approver.strict(&["harness", "model", "launcher"]);
}

/// Reads the `[web]` table into `out`.
fn web_table(web: &Table<'_, '_>, out: &mut FileConfig) {
    out.external_origins = web.field("external_origins", origins);
    out.listen = web.field("listen", |v, p| choice(v, p, &LISTENS));
    for key in LAN_LISTENER_KEYS {
        web.refuse(key, LOOPBACK_ONLY);
    }
    web.refuse("allow_insecure_origins", HTTPS_ONLY);
    web.refuse(
        "pairing",
        &format!("{EVERY_BROWSER_PAIRS} Delete this line."),
    );
    let [lan_port, lan_allow] = LAN_LISTENER_KEYS;
    web.strict(&[
        lan_port,
        lan_allow,
        "external_origins",
        "allow_insecure_origins",
        "pairing",
        "listen",
    ]);
}

/// Reads the `[permissions]` table into `out`.
fn permissions_table(permissions: &Table<'_, '_>, out: &mut FileConfig) {
    out.deny_after_minutes = permissions.field("deny_after_minutes", |v, p| {
        int(v, p, 1, Some(i64::from(DENY_AFTER_MINUTES_MAX)))
    });
    permissions.strict(&["deny_after_minutes"]);
}

/// Reads into `out` the tables in which a mistake stops no daemon, but `[keys]`.
fn named_tables(top: &Table<'_, '_>, out: &mut FileConfig) {
    out.programs = top
        .entries
        .get(PROGRAMS)
        .map_or_default(|v| programs(v.get_ref()));
    out.plugins = top
        .entries
        .get(PLUGINS)
        .map_or_default(|v| plugins(v.get_ref()));
    out.computers = top
        .entries
        .get(COMPUTERS)
        .map_or_default(|v| computers(v.get_ref()));
    out.launchers = top
        .entries
        .get(LAUNCHERS)
        .map_or_default(|v| launchers(v.get_ref()));
}

fn read(top: &Table<'_, '_>) -> FileConfig {
    top.refuse(
        "bank",
        "the bank is now the notebook: write [notebook] path instead",
    );
    let mut out = FileConfig::default();
    if let Some(daemon) = top.table("daemon") {
        out.port = daemon.field("port", port);
        daemon.strict(&["port"]);
    }
    if let Some(notebook) = top.table("notebook") {
        out.notebook = notebook.field("path", absolute);
        notebook.strict(&["path"]);
    }
    if let Some(notifications) = top.table("notifications") {
        out.desktop_notifications = notifications.field("desktop", boolean);
        notifications.strict(&["desktop"]);
    }
    if let Some(computer) = top.table("computer") {
        out.computer_name = computer.field("name", computer_name);
        computer.strict(&["name"]);
    }
    if let Some(shells) = top.table("shells") {
        out.retype_last_command = shells.field("retype_last_command", boolean);
        shells.strict(&["retype_last_command"]);
    }
    if let Some(memory) = top.table("memory") {
        memory_table(&memory, &mut out);
    }
    out.keep = top.field("keep", keep_rules);
    if let Some(agents) = top.table("agents") {
        agents_table(&agents, &mut out);
    }
    if let Some(terminals) = top.table("terminals") {
        out.max_open = terminals.field("max_open", |v, p| int(v, p, 1, None));
        out.memory_max = terminals.field("memory_max", memory_max);
        out.total_memory_max = terminals.field("total_memory_max", memory_max);
        out.swap_max = terminals.field("swap_max", swap_max);
        out.history_lines = terminals.field("history_lines", |v, p| {
            int(v, p, 0, Some(i64::from(HOLDER_MAX_HISTORY_LINES)))
        });
        terminals.strict(&[
            "max_open",
            "memory_max",
            "total_memory_max",
            "swap_max",
            "history_lines",
        ]);
    }
    if let Some(attach) = top.table("attach") {
        attach.field("detach_keys", detach_keys);
        attach.strict(&["detach_keys"]);
    }
    if let Some(runtime) = top.table("runtime") {
        runtime.field("default", default_runtime);
        runtime.strict(&["default"]);
    }
    if let Some(web) = top.table("web") {
        web_table(&web, &mut out);
    }
    if let Some(approver) = top.table("approver") {
        approver_table(&approver, &mut out);
    }
    if let Some(permissions) = top.table("permissions") {
        permissions_table(&permissions, &mut out);
    }
    named_tables(top, &mut out);
    top.strict(&[
        "bank",
        "daemon",
        "notebook",
        "notifications",
        "computer",
        "shells",
        "memory",
        "keep",
        "agents",
        "terminals",
        "attach",
        "runtime",
        "web",
        "approver",
        "permissions",
        PROGRAMS,
        PLUGINS,
        COMPUTERS,
        LAUNCHERS,
        KEYS,
    ]);
    out
}
