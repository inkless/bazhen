//! What a harness asks the human, as the inbox shows it and takes the answer. A question comes in a
//! form of the harness's own: one that isn't read whole is shown by its words alone, and answered
//! where it is asked.

use bazhen_core::mail::quote_labels;
use bazhen_core::text::{in_lines, one_line};
use bazhen_protocol::mail::{AnswerOption, AskedQuestion};
use bazhen_protocol::text::recommended;
use bazhen_protocol::views::NEED_QUESTION_MAX_BYTES;

use crate::js::Js;
use crate::text::{question, utf16_len};
use crate::{Given, Observed, ToolKey};

/// What a harness asks at once.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Questions {
    pub(crate) summary: String,
    /// The questions with the answers they offer; none where they can't be shown whole.
    pub(crate) asks: Vec<AskedQuestion>,
    /// Whether the inbox takes the answer, or only the harness's own screen.
    pub(crate) here: bool,
}

/// A summary quotes what is asked: it shows only how long it is.
impl std::fmt::Debug for Questions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Questions")
            .field("summary", &self.summary.len())
            .field("asks", &self.asks)
            .field("here", &self.here)
            .finish()
    }
}

impl Questions {
    /// What only the harness's own screen asks, and shows: the inbox has the `summary` alone.
    pub(crate) fn of_the_terminal(summary: &str) -> Self {
        Self {
            summary: question(summary),
            asks: Vec::new(),
            here: false,
        }
    }

    /// That they were asked under `key`.
    pub(crate) fn fact(self, key: ToolKey) -> Observed {
        Observed::QuestionAsked {
            key,
            summary: self.summary,
            asks: self.asks,
            here: self.here,
        }
    }
}

/// One question, as its harness wrote it.
pub(crate) struct Sent<'a> {
    pub(crate) question: &'a str,
    /// Each answer it offers, and what that means where it says.
    pub(crate) options: Vec<(&'a str, Option<&'a str>)>,
    pub(crate) many: bool,
    pub(crate) picks_only: bool,
}

/// The questions `texts` as the inbox has them. `sent` is all of what they offer, none for a form
/// that wasn't read whole, and `here` whether the inbox may answer them.
pub(crate) fn questions(texts: &[&str], sent: Option<Vec<Sent<'_>>>, here: bool) -> Questions {
    let asks = sent.and_then(shown).unwrap_or_default();
    let summary = match texts {
        [only] => in_lines(only),
        several => {
            let lines: Vec<_> = several.iter().map(|text| one_line(text)).collect();
            lines.join(" / ")
        }
    };
    Questions {
        summary: if summary.is_empty() {
            "The agent asks you a question".to_owned()
        } else {
            question(&summary)
        },
        here: here && !asks.is_empty(),
        asks,
    }
}

/// `sent` as the inbox shows it: none where two answers of one read the same, any has no words, or
/// it is more than a row holds.
fn shown(sent: Vec<Sent<'_>>) -> Option<Vec<AskedQuestion>> {
    let alone = sent.len() == 1;
    let asks = sent
        .into_iter()
        .map(|one| {
            let question = in_lines(one.question);
            let options: Vec<_> = one.options.into_iter().map(option).collect();
            let told_apart = options.iter().enumerate().all(|(at, option)| {
                let mut before = options.iter().take(at);
                !option.label.is_empty() && before.all(|other| other.label != option.label)
            });
            (told_apart && (alone || !question.is_empty())).then(|| AskedQuestion {
                question: (!alone).then_some(question),
                options,
                many: one.many,
                picks_only: one.picks_only,
            })
        })
        .collect::<Option<Vec<_>>>()?;
    let size = serde_json::to_vec(&asks).ok()?.len();
    (!asks.is_empty() && size <= NEED_QUESTION_MAX_BYTES).then_some(asks)
}

/// The longest label of a question that is a chip of a word or two, in UTF-16 units.
const CHIP_MAX: usize = 30;

/// Whether the inbox may leave out `label`, which a harness's own screen shows beside a question: it
/// names the subject in a word or two. The harnesses ask their models for no more, but take a label
/// of any length, and a long one could say what the question doesn't.
pub(crate) fn is_chip(label: Option<&Js>) -> bool {
    match label {
        None | Some(Js::Null) => true,
        Some(Js::String(label)) => utf16_len(label) <= CHIP_MAX,
        Some(_) => false,
    }
}

/// The harnesses tell their models to end what they recommend with a word for it.
fn option((label, why): (&str, Option<&str>)) -> AnswerOption {
    let label = one_line(label);
    let (rest, is_recommended) = recommended(&label);
    AnswerOption {
        label: rest.to_owned(),
        why: why.map(one_line).filter(|why| !why.is_empty()),
        recommended: is_recommended,
    }
}

/// Whether `value` is an object with no field but `known`: any other could say what the inbox
/// wouldn't show, or how it is to be answered.
pub(crate) fn has_only(value: &Js, known: &[&str]) -> bool {
    matches!(value, Js::Object(entries) if entries.iter().all(|(name, _)| known.contains(&name.as_str())))
}

impl Given {
    /// The human's own words, none where they gave none. A label of Bazhen's in them is quoted, as
    /// in mail, since the model reads them.
    pub(crate) fn own_words(&self) -> Option<String> {
        (!self.words.trim().is_empty()).then(|| quote_labels(&self.words))
    }

    /// The answer as one text: what of `labels` was picked, then the human's own words below it.
    pub(crate) fn as_text(&self, labels: &[&str]) -> Option<String> {
        let picked: Option<Vec<_>> = self
            .picks
            .iter()
            .map(|&at| labels.get(at).copied())
            .collect();
        let picked = Some(picked?.join(", ")).filter(|picked| !picked.is_empty());
        let parts: Vec<_> = picked.into_iter().chain(self.own_words()).collect();
        Some(parts.join("\n\n"))
    }
}
