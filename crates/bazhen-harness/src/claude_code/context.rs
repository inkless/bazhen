//! How full a session's context is, by its transcript, for an agent whose launcher leaves Bazhen no
//! status line to be told by. Claude Code writes the transcript beside the conversation, so its
//! newest answer may not be there yet: a reading may be one answer old.

use bazhen_protocol::agents::Usage;

use crate::js::Js;
use crate::text::count;
use crate::{Observed, ScanTranscript};

/// The most tokens a transcript is believed to say a context holds: far past any window, and few
/// enough that no sum or share of them overflows.
const TOKENS_MAX: u64 = 100_000_000;

/// The window of the models [`shortens_at_400k`] knows.
const WINDOW: u64 = 1_000_000;

/// The size Claude Code shortens their context at unless told another.
const SHORTENS_AT: u64 = 400_000;

/// What an answer's request put into the context.
const COUNTS: [&str; 3] = [
    "input_tokens",
    "cache_creation_input_tokens",
    "cache_read_input_tokens",
];

/// The last answer in a transcript's agent's own conversation.
struct Answer {
    tokens: u64,
    model: String,
}

/// What a line of a transcript says of how full the context is.
enum Line {
    Answer(Answer),
    /// The context was shortened here, so no answer before it says how full it is.
    Shortened,
    Nothing,
}

/// What the `transcript`, which `scan_back` reads from its last line back, says of how full its session's context
/// is: its share of the size `shortened_at`, or, with none, of the one Claude Code shortens its
/// model's at. How full it is of a model with neither known isn't said, only the tokens it holds.
pub(super) fn filled(
    scan_back: &ScanTranscript,
    transcript: &str,
    shortened_at: Option<u64>,
) -> Option<[Observed; 2]> {
    let mut last = None;
    scan_back(transcript, &mut |line| match read(line) {
        Line::Answer(answer) => {
            last = Some(answer);
            true
        }
        Line::Shortened => true,
        Line::Nothing => false,
    });
    let Answer { tokens, model } = last?;
    let known = shortens_at_400k(&model);
    let window = known.then_some(WINDOW);
    // Claude Code shortens at no more than the window, whatever it is told.
    let size = shortened_at
        .or(known.then_some(SHORTENS_AT))
        .map(|size| size.min(window.unwrap_or(size)))
        .filter(|size| *size > 0);
    let percent = |of: u64, more: u64| {
        let percent = (tokens * 100 + more) / of;
        u8::try_from(percent.min(100)).unwrap_or(100)
    };
    let usage = Usage {
        model: None,
        effort: None,
        context_used_percent: size.map(|size| f64::from(percent(size, size / 2))),
        context_used_tokens: Some(tokens),
        context_window_tokens: window,
        limits: None,
    };
    Some([
        Observed::Usage { usage, spent: None },
        Observed::Filled {
            tokens,
            window,
            share: size.map(|size| percent(size, 0)),
        },
    ])
}

fn read(line: &str) -> Line {
    // A tool's result may be long, and is no such line: it isn't parsed.
    if !line.contains("\"assistant\"") && !line.contains("\"compact_boundary\"") {
        return Line::Nothing;
    }
    let Some(entry) = Js::parse(line.as_bytes()) else {
        return Line::Nothing;
    };
    let word = |name| entry.field(name).and_then(Js::as_str);
    if word("type") == Some("system") && word("subtype") == Some("compact_boundary") {
        return Line::Shortened;
    }
    if word("type") != Some("assistant") || entry.field("isSidechain") == Some(&Js::Bool(true)) {
        return Line::Nothing;
    }
    answer(&entry).map_or(Line::Nothing, Line::Answer)
}

/// The answer an assistant's entry holds; none for one no model gave, as an API error's is, which
/// counts no tokens.
fn answer(entry: &Js) -> Option<Answer> {
    let message = entry.field("message")?;
    let usage = message.field("usage")?;
    let tokens = COUNTS
        .iter()
        .filter_map(|name| usage.field(name)?.as_number().and_then(count))
        .try_fold(0_u64, u64::checked_add)
        .filter(|tokens| (1..=TOKENS_MAX).contains(tokens))?;
    let model = message.field("model").and_then(Js::as_str);
    Some(Answer {
        tokens,
        model: model.unwrap_or_default().to_owned(),
    })
}

/// Whether Claude Code gives `model`, by its id, a window of a million tokens and shortens its
/// context near 400k unless told another size: the Fable models, Sonnet 5 and later, Haiku 5.5 and
/// later, and Opus 4.7 and later. By "Default auto-compact thresholds" in
/// <https://code.claude.com/docs/en/model-config>, read on 2026-12-28.
fn shortens_at_400k(model: &str) -> bool {
    let Some(name) = model.strip_prefix("claude-") else {
        return false;
    };
    let name = name.strip_suffix("[1m]").unwrap_or(name);
    let mut words = name.split('-');
    let family = words.next().unwrap_or_default();
    // A longer number is the day the model is of, not a version.
    let mut version = || {
        words
            .next()
            .filter(|word| word.len() <= 2)
            .and_then(|word| word.parse::<u8>().ok())
    };
    let Some(major) = version() else {
        return false;
    };
    let version = (major, version().unwrap_or(0));
    match family {
        "fable" => true,
        "sonnet" => version >= (5, 0),
        "haiku" => version >= (5, 5),
        "opus" => version >= (4, 7),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_the_models_claude_code_shortens_at_400k_by_family_and_version() {
        let at_or_above = [
            "claude-opus-4-7",
            "claude-opus-4-7-20260401",
            "claude-opus-4-8",
            "claude-opus-4-10",
            "claude-opus-5",
            "claude-opus-5-20260801",
            "claude-opus-5-6[1m]",
            "claude-opus-5-6-20261101[1m]",
            "claude-sonnet-5",
            "claude-sonnet-5-20260601",
            "claude-sonnet-5-6",
            "claude-haiku-5-5",
            "claude-haiku-5-5-20261001",
            "claude-haiku-6",
            "claude-fable-5",
            "claude-fable-5-2",
        ];
        let below = [
            "claude-opus-4-6",
            "claude-opus-4-6[1m]",
            "claude-opus-4-20250514",
            "claude-opus-4",
            "claude-sonnet-4-6",
            "claude-sonnet-4-6-20260217[1m]",
            "claude-sonnet-4-99",
            "claude-haiku-5",
            "claude-haiku-5-20260101",
            "claude-haiku-5-4",
            "claude-haiku-4-5",
        ];
        let unknown = [
            "",
            "claude",
            "claude-",
            "claude-opus",
            "claude-opus-latest",
            "claude-opus-next-9",
            "claude-3-5-sonnet-20241022",
            "claude-verse-9",
            "claude-fable",
            "my-gateway-opus",
            "opus-5-6",
            "Claude-Opus-5-6",
            "gpt-5.3-codex",
            "<synthetic>",
        ];
        let wrong = |models: &[&'static str], known: bool| -> Vec<&'static str> {
            let differs = |model: &&&str| shortens_at_400k(model) != known;
            models.iter().filter(differs).copied().collect()
        };
        assert_eq!(
            [
                wrong(&at_or_above, true),
                wrong(&below, false),
                wrong(&unknown, false)
            ],
            [Vec::<&str>::new(), vec![], vec![]]
        );
    }
}
