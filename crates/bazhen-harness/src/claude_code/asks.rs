//! The questions of an `AskUserQuestion`, and the tool's input with their answers in it, which is how
//! a `PermissionRequest` hook answers them. The hooks' docs name no such form: the api tests ask the
//! real Claude Code whether it still takes it. One it doesn't take fails the call or answers
//! nothing, and the model is told so.

use std::collections::HashSet;

use bazhen_protocol::mail::HOOK_REPLY_MAX_BYTES;

use crate::asked::{self, Questions, Sent, has_only, is_chip};
use crate::js::Js;
use crate::{Given, ToolKey};

/// The largest input answered here: the reply holds all of it again, and the answers, which a
/// message's length bounds.
const INPUT_MAX_BYTES: usize = HOOK_REPLY_MAX_BYTES / 2;

/// What an `AskUserQuestion` asks. Only the TUI answers one that holds what the inbox doesn't show,
/// such as an option's preview, and two questions in the same words, as the answers go by those.
pub(super) fn questions(payload: &Js) -> Questions {
    let input = payload.field("tool_input");
    let asked = match input.and_then(|input| input.field("questions")) {
        Some(Js::Array(asked)) => asked.as_slice(),
        _ => &[],
    };
    let texts: Vec<_> = asked.iter().filter_map(text).collect();
    let sent = asked.iter().map(sent).collect();
    let mut seen = HashSet::new();
    let here = asked.iter().all(is_plain)
        && texts.iter().all(|text| seen.insert(*text))
        && input.is_some_and(|input| input.stringify().len() <= INPUT_MAX_BYTES);
    asked::questions(&texts, sent, here)
}

fn text(question: &Js) -> Option<&str> {
    question.field("question").and_then(Js::as_str)
}

fn options(question: &Js) -> Option<&[Js]> {
    match question.field("options") {
        Some(Js::Array(options)) => Some(options),
        _ => None,
    }
}

fn label(option: &Js) -> Option<&str> {
    option.field("label").and_then(Js::as_str)
}

fn sent(question: &Js) -> Option<Sent<'_>> {
    let many = match question.field("multiSelect") {
        None | Some(Js::Null) => false,
        Some(Js::Bool(many)) => *many,
        Some(_) => return None,
    };
    let option = |option| {
        let why = match Js::field(option, "description") {
            None | Some(Js::Null) => None,
            Some(why) => Some(why.as_str()?),
        };
        Some((label(option)?, why))
    };
    Some(Sent {
        question: text(question)?,
        options: options(question)?
            .iter()
            .map(option)
            .collect::<Option<_>>()?,
        many,
        picks_only: false,
    })
}

/// Whether the inbox shows all `question` holds, but for a header that is only a chip.
fn is_plain(question: &Js) -> bool {
    has_only(question, &["question", "header", "options", "multiSelect"])
        && is_chip(question.field("header"))
        && options(question).is_some_and(|options| {
            let mut options = options.iter();
            options.all(|option| has_only(option, &["label", "description"]))
        })
}

/// The input of the call under `key` with what the human has `given` for each of its questions, by
/// the question's text; none where they don't fit it.
pub(super) fn answered(key: &ToolKey, given: &[Given]) -> Option<Js> {
    let Js::Array(call) = Js::parse(key.key.as_bytes())? else {
        return None;
    };
    let [_, _, _, Js::Object(input)] = <[Js; 4]>::try_from(call).ok()? else {
        return None;
    };
    let mut input = Js::Object(input);
    let answers = {
        let Js::Array(asked) = input.field("questions")? else {
            return None;
        };
        if asked.len() != given.len() {
            return None;
        }
        let answer = |(question, given): (&Js, &Given)| {
            let labels = options(question)?.iter().map(label);
            let answer = given.as_text(&labels.collect::<Option<Vec<_>>>()?)?;
            Some((text(question)?.to_owned(), Js::String(answer)))
        };
        let answers = asked.iter().zip(given).map(answer);
        answers.collect::<Option<Vec<_>>>()?
    };
    if let Js::Object(entries) = &mut input {
        entries.retain(|(name, _)| name != "answers");
        entries.push(("answers".to_owned(), Js::Object(answers)));
    }
    Some(input)
}
