//! The command line: words, and the options any verb may be given, each spelled exactly, long only.
//! Which verb takes which option is the verb's to check, so a misplaced one gets a message that
//! says where it belongs.

use std::ffi::OsString;

use clap::parser::ValueSource;
use clap::{Arg, ArgAction, ArgMatches, Command};

/// The options that take a value.
const VALUED: &[&str] = &[
    "title",
    "brief",
    "brief-file",
    "file",
    "parent",
    "as",
    "note",
    "task",
    "launch",
    "launcher",
    "dir",
    "name",
    "project",
    "home",
    "port",
    "timeout",
    "days",
    "after",
    "compact-window",
    "model",
    "effort",
    "permission-mode",
    "session",
    "search",
    "history",
    "detach-keys",
    "waits-on",
    "in",
    "from",
    "labels",
    "find",
    "option",
    "page",
    "on",
];

/// Those of them that may be given more than once, each time with a value of its own.
const REPEATED: [&str; 1] = ["option"];

/// The options that are on or off.
const SWITCHES: [&str; 20] = [
    "help",
    "all",
    "cascade",
    "json",
    "wait",
    "reply",
    "direct",
    "force",
    "confirm-busy",
    "fresh",
    "later",
    "now",
    "no-worktrees",
    "worktree",
    "no-worktree",
    "remove",
    "none",
    "login-env",
    "no-command",
    "yes",
];

/// What the command line said.
#[derive(Clone, PartialEq, Eq, Default)]
pub(crate) struct Parsed {
    /// The words that aren't options, in order.
    words: Vec<String>,
    /// Each option given, in the order it first came, with its value and its place.
    options: Vec<(&'static str, Option<String>, usize)>,
}

/// The words and an option's value can be a mail's text, a brief or a note: the words show only
/// how many there are, and each option its name, its value's length and its place.
impl std::fmt::Debug for Parsed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let options: Vec<(&str, Option<usize>, usize)> = self
            .options
            .iter()
            .map(|(name, value, at)| (*name, value.as_ref().map(String::len), *at))
            .collect();
        f.debug_struct("Parsed")
            .field("words", &self.words.len())
            .field("options", &options)
            .finish()
    }
}

/// A command line that doesn't parse; the message says why.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct BadLine(pub(crate) String);

/// The message is clap's, and clap quotes the argument it refused, which is text somebody typed:
/// it shows only how long it is.
impl std::fmt::Debug for BadLine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("BadLine").field(&self.0.len()).finish()
    }
}

fn command() -> Command {
    let mut command = Command::new("bazhen")
        .no_binary_name(true)
        .disable_help_flag(true)
        .disable_version_flag(true)
        .args_override_self(true)
        .arg(
            Arg::new("words")
                .num_args(0..)
                .action(ArgAction::Append)
                .value_parser(clap::value_parser!(String)),
        );
    for name in VALUED {
        command = command.arg(
            Arg::new(name)
                .long(name)
                .num_args(1)
                .action(if REPEATED.contains(name) {
                    ArgAction::Append
                } else {
                    ArgAction::Set
                })
                .value_parser(clap::value_parser!(String)),
        );
    }
    for name in SWITCHES {
        command = command.arg(Arg::new(name).long(name).action(ArgAction::SetTrue));
    }
    command
}

/// The words and options of `args`, the command line after `bazhen`.
pub(crate) fn parse(args: Vec<OsString>) -> Result<Parsed, BadLine> {
    let matches = command()
        .try_get_matches_from(args)
        .map_err(|e| BadLine(error_text(&e)))?;
    let words = matches
        .get_many::<String>("words")
        .into_iter()
        .flatten()
        .cloned()
        .collect();
    let mut options: Vec<(&'static str, Option<String>, usize)> = VALUED
        .iter()
        .chain(SWITCHES.iter())
        .flat_map(|&name| given(&matches, name))
        .collect();
    options.sort_by_key(|&(_, _, at)| at);
    Ok(Parsed { words, options })
}

/// Option `name` each time it was given.
fn given(matches: &ArgMatches, name: &'static str) -> Vec<(&'static str, Option<String>, usize)> {
    if matches.value_source(name) != Some(ValueSource::CommandLine) {
        return Vec::new();
    }
    let places = matches.indices_of(name).into_iter().flatten();
    if !VALUED.contains(&name) {
        return places.take(1).map(|at| (name, None, at)).collect();
    }
    let values = matches.get_many::<String>(name).into_iter().flatten();
    places
        .zip(values)
        .map(|(at, value)| (name, Some(value.clone()), at))
        .collect()
}

/// clap's error as one line, without its own usage or tips.
fn error_text(error: &clap::Error) -> String {
    let text = error.to_string();
    let first = text.lines().next().unwrap_or_default();
    let first = first.strip_prefix("error: ").unwrap_or(first);
    if first.contains("'--role'") {
        return format!("{first}: roles are presets now, so name one with --as");
    }
    first.to_owned()
}

impl Parsed {
    /// The command line `words` and `options` say, given as they are and never parsed, so a word
    /// that reads like an option stays a word. An option this parser doesn't know is left out.
    pub(crate) fn given_as(words: Vec<String>, options: Vec<(&str, Option<String>)>) -> Self {
        let options = options
            .into_iter()
            .enumerate()
            .filter_map(|(at, (name, value))| {
                let known = VALUED.iter().chain(SWITCHES.iter()).find(|&&n| n == name)?;
                Some((*known, value, at))
            })
            .collect();
        Self { words, options }
    }

    /// The word at `n`, counting from the verb.
    pub(crate) fn word(&self, n: usize) -> Option<&str> {
        self.words.get(n).map(String::as_str)
    }

    /// The words from `n` on.
    pub(crate) fn words_from(&self, n: usize) -> Vec<&str> {
        self.words.iter().skip(n).map(String::as_str).collect()
    }

    /// The value of option `name`, if given.
    pub(crate) fn value(&self, name: &str) -> Option<&str> {
        self.options
            .iter()
            .find(|(n, _, _)| *n == name)
            .and_then(|(_, v, _)| v.as_deref())
    }

    /// The values of option `name`, one for each time it was given.
    pub(crate) fn values(&self, name: &str) -> Vec<&str> {
        self.options
            .iter()
            .filter(|(n, _, _)| *n == name)
            .filter_map(|(_, v, _)| v.as_deref())
            .collect()
    }

    /// Whether option `name` was given.
    pub(crate) fn has(&self, name: &str) -> bool {
        self.options.iter().any(|(n, _, _)| *n == name)
    }

    /// The command line without its first `n` words, as a verb under a namespace reads it.
    pub(crate) fn skip(&self, n: usize) -> Self {
        Self {
            words: self.words.iter().skip(n).cloned().collect(),
            options: self.options.clone(),
        }
    }

    /// The options given, in the order they came.
    pub(crate) fn given(&self) -> impl Iterator<Item = &'static str> + '_ {
        self.options.iter().map(|&(n, _, _)| n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::redaction::hides_the_secret;

    fn parse_line(line: &[&str]) -> Result<Parsed, BadLine> {
        parse(line.iter().map(OsString::from).collect())
    }

    #[test]
    fn keeps_every_value_of_an_option_that_may_be_repeated_and_the_last_of_any_other() {
        let line = [
            "ask",
            "--option",
            "Yes: now",
            "--name",
            "a",
            "it",
            "--option=No",
            "--name",
            "b",
        ];
        let parsed = parse_line(&line).unwrap();
        assert_eq!(
            (
                parsed.values("option"),
                parsed.values("name"),
                parsed.words_from(0)
            ),
            (vec!["Yes: now", "No"], vec!["b"], vec!["ask", "it"])
        );
        assert!(parse_line(&["ask", "--option"]).is_err());
    }

    #[test]
    fn reads_options_anywhere_among_the_words_and_an_inline_value() {
        let p = parse_line(&[
            "agents",
            "send",
            "--wait",
            "a",
            "hi",
            "--timeout=10",
            "there",
        ])
        .unwrap();
        assert_eq!(p.words_from(0), ["agents", "send", "a", "hi", "there"]);
        assert_eq!(p.value("timeout"), Some("10"));
        assert!(p.has("wait"));
        assert_eq!(p.given().collect::<Vec<_>>(), ["wait", "timeout"]);
    }

    #[test]
    fn refuses_an_option_it_doesnt_know_a_prefix_and_a_short_one() {
        for line in [
            &["tasks", "list", "--everything"][..],
            &["tasks", "create", "--tit", "t"],
            &["status", "-h"],
            &["status", "--hel"],
            &["status", "--version"],
        ] {
            assert!(parse_line(line).is_err(), "{line:?}");
        }
        let error = parse_line(&["tasks", "list", "--everything"]).unwrap_err();
        assert!(error.0.contains("--everything"), "{}", error.0);
    }

    #[test]
    fn keeps_the_last_value_of_an_option_given_twice() {
        let p = parse_line(&["tasks", "--title", "a", "--title", "b"]).unwrap();
        assert_eq!(p.value("title"), Some("b"));
    }

    #[test]
    fn reads_everything_after_a_double_dash_as_words() {
        let p = parse_line(&["agents", "send", "a", "--", "--all", "-x"]).unwrap();
        assert_eq!(p.words_from(2), ["a", "--all", "-x"]);
        assert!(!p.has("all"));
    }

    #[test]
    fn a_command_line_shows_how_many_words_and_how_long_each_value_but_never_one() {
        let p = parse_line(&[
            "agents",
            "send",
            "a",
            "export TOKEN=s3cret",
            "--note",
            "s3cret",
            "--wait",
        ])
        .unwrap();
        hides_the_secret(
            &p,
            &["words: 4", "(\"note\", Some(6), ", "(\"wait\", None, "],
        );
    }

    #[test]
    fn a_refused_command_line_shows_how_long_its_message_is_but_never_the_text_it_quotes() {
        let error = parse_line(&["tasks", "list", "--s3cret"]).unwrap_err();
        assert!(error.0.contains("--s3cret"), "{}", error.0);
        hides_the_secret(&error, &[&format!("BadLine({})", error.0.len())]);
    }
}
