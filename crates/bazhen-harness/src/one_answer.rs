//! One question put to a harness with no terminal, by rules given for it alone, which can do nothing
//! but answer. Each harness has its own way to be kept to that.

use std::ffi::OsString;
use std::path::Path;

use crate::{HarnessId, Launcher, Output, claude_code, codex, own_program};

/// A command to run before the question, and what its environment holds beside the usual.
#[derive(Debug, PartialEq, Eq)]
pub struct Listing {
    pub argv: Vec<String>,
    pub env: Vec<(&'static str, OsString)>,
}

/// What a person calls it.
#[must_use]
pub const fn one_answer_name(harness: HarnessId) -> &'static str {
    own_program(harness).name
}

/// The program that is asked where no launcher is named.
#[must_use]
pub const fn one_answer_program(harness: HarnessId) -> &'static str {
    own_program(harness).program
}

/// The model asked where none is named; none for a harness that can't be kept to answering, which
/// is never asked.
#[must_use]
pub const fn one_answer_model(harness: HarnessId) -> Option<&'static str> {
    match harness {
        HarnessId::ClaudeCode => Some("sonnet"),
        HarnessId::Codex => Some("gpt-6-luna"),
        HarnessId::Opencode => None,
    }
}

/// Why `harness` is never asked.
fn never_asked(harness: HarnessId) -> String {
    format!(
        "{} can't be kept to answering alone",
        one_answer_name(harness)
    )
}

/// The command to run before the question, whose output [`one_answer_argv`] is given; none for a
/// harness that needs none. `empty` is a folder that holds nothing of the user's.
#[must_use]
pub fn one_answer_listing(
    harness: HarnessId,
    launcher: Option<&Launcher>,
    empty: &Path,
) -> Option<Listing> {
    match harness {
        HarnessId::ClaudeCode | HarnessId::Opencode => None,
        HarnessId::Codex => Some(codex::one_answer::listing(
            started(harness, launcher),
            empty,
        )),
    }
}

/// The command that asks `model`, by `rules`, the question on its stdin: through `launcher`, or else
/// the harness's program on the `PATH`. `listed` is how [`one_answer_listing`]'s command ended.
///
/// # Errors
///
/// Why the harness can't be kept to answering, so that it isn't asked.
pub fn one_answer_argv(
    harness: HarnessId,
    launcher: Option<&Launcher>,
    rules: &str,
    model: &str,
    listed: Option<&Output>,
) -> Result<Vec<String>, String> {
    let started = started(harness, launcher);
    match harness {
        HarnessId::ClaudeCode => Ok(claude_code::one_answer::argv(started, rules, model)),
        HarnessId::Codex => codex::one_answer::argv(started, rules, model, listed),
        HarnessId::Opencode => Err(never_asked(harness)),
    }
}

/// The answer a run that ended as `ran` gives.
///
/// # Errors
///
/// How the run failed, or what it did beside answering.
pub fn read_one_answer(harness: HarnessId, ran: &Output) -> Result<String, String> {
    match harness {
        HarnessId::ClaudeCode => claude_code::one_answer::read(ran),
        HarnessId::Codex => codex::one_answer::read(ran),
        HarnessId::Opencode => Err(never_asked(harness)),
    }
}

/// `question`, a JSON text, as the run is given it on its stdin: the same, but that no `@` in it
/// names a file, whose text a harness could put beside the question.
#[must_use]
pub fn one_answer_question(question: &str) -> String {
    question.replace('@', r"\u0040")
}

fn started(harness: HarnessId, launcher: Option<&Launcher>) -> Vec<String> {
    launcher.map_or_else(
        || vec![one_answer_program(harness).to_owned()],
        |own| own.command.clone(),
    )
}

/// Refuses a run that didn't end well by itself, by the first line of its stderr that says it is an
/// error, or else the first: Codex's warnings come before it.
pub(crate) fn ended_well(harness: HarnessId, ran: &Output) -> Result<(), String> {
    let name = one_answer_name(harness);
    match ran.code {
        Some(0) => Ok(()),
        Some(code) => {
            let mut lines = ran.stderr.trim().lines();
            let error = lines.clone().find(|line| line.starts_with("Error"));
            let why = error.or_else(|| lines.next());
            let why = why.unwrap_or("it said nothing");
            Err(format!("{name} exited with {code}: {why}"))
        }
        None => Err(format!("a signal ended {name}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::js::Js;

    #[test]
    fn names_no_file_to_the_harness_and_asks_the_same() {
        let asked = r#"{"command":"cat a # @/etc/hosts","path":"/x/@y"}"#;
        let given = one_answer_question(asked);
        assert!(!given.contains('@'), "{given}");
        let read = |text: &str| Js::parse(text.as_bytes()).unwrap().stringify();
        assert_eq!(read(&given), read(asked));
    }
}
