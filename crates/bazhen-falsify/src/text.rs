//! Lines of what a command said, made safe to print.

use std::sync::LazyLock;

use regex_automata::meta::Regex;
use unicode_segmentation::UnicodeSegmentation as _;

/// A pattern of falsify's own that didn't build, with why. A test builds each, so none ships
/// broken; a caller still fails on one rather than read it as matching nothing.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("a pattern of falsify's didn't build: {0}")]
pub struct BadPattern(pub String);

/// `source` built, or why it didn't.
pub(crate) fn pattern(source: &str) -> Result<Regex, BadPattern> {
    Regex::new(source).map_err(|error| BadPattern(error.to_string()))
}

/// The terminal escapes node 26's `stripVTControlCharacters` removes, its pattern as written there:
/// an OSC up to its terminator, or a CSI. `\d` is `[0-9]`, as in JavaScript.
const ESCAPES_PATTERN: &str = r"(?:\x{1b}\](?s:.)*?(?:\x{07}|\x{1b}\x{5c}|\x{9c}))|[\x{1b}\x{9b}][\[\]()#;?]*(?:[0-9]{1,4}(?:[;:][0-9]{0,4})*)?[0-9A-PR-TZcf-nq-uy=><~]";

static ESCAPES: LazyLock<Result<Regex, BadPattern>> = LazyLock::new(|| pattern(ESCAPES_PATTERN));

/// `text` without its terminal escapes.
fn without_escapes(text: &str) -> Result<String, BadPattern> {
    let escapes = ESCAPES.as_ref().map_err(Clone::clone)?;
    let mut kept = String::with_capacity(text.len());
    let mut from = 0;
    for found in escapes.find_iter(text) {
        kept.push_str(text.get(from..found.start()).unwrap_or_default());
        from = found.end();
    }
    kept.push_str(text.get(from..).unwrap_or_default());
    Ok(kept)
}

/// The lines of what a test or a command said, safe to print: terminal escapes dropped, and each
/// other control character a space, since one left in, a lone `\r` above all, could overwrite the
/// line in a terminal. Lines end at `\n` alone, as falsify's TypeScript splits them.
///
/// # Errors
///
/// The escapes' pattern didn't build.
pub fn printable_lines(text: &str) -> Result<Vec<String>, BadPattern> {
    Ok(without_escapes(text)?
        .split('\n')
        .map(|line| {
            line.chars()
                .map(|c| if c.is_control() { ' ' } else { c })
                .collect()
        })
        .collect())
}

/// The most of a line falsify prints, in characters as a reader sees them.
const PRINTED_LINE_MAX: usize = 300;

/// The line cut short between graphemes, so a character is never cut in two.
#[must_use]
pub fn clipped(line: &str) -> String {
    let chars: Vec<&str> = line.graphemes(true).collect();
    if chars.len() > PRINTED_LINE_MAX {
        let kept = chars.get(..PRINTED_LINE_MAX - 1).unwrap_or_default();
        format!("{}…", kept.concat())
    } else {
        line.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drops_terminal_escapes_and_makes_every_other_control_a_space() -> Result<(), BadPattern> {
        // Each input's escapes as node 26.13's stripVTControlCharacters drops them.
        assert_eq!(
            [
                printable_lines("Error: \u{1b}[31mglobal setup failed\u{1b}[39m\r\nnext")?,
                printable_lines("\u{1b}]8;;http://x\u{7}link\u{1b}]8;;\u{7} \u{9b}1;2m\tz")?,
                printable_lines("A\u{1b}]0;my title\u{7}B")?,
                printable_lines("A\u{1b}[4:3mB")?,
                printable_lines("A\u{1b}]unterminated B")?,
                printable_lines("A\u{1b}[?25lB\u{9b}0mC\u{1b}[\u{664}m")?,
            ],
            [
                vec!["Error: global setup failed ".to_owned(), "next".to_owned()],
                vec!["link  z".to_owned()],
                vec!["AB".to_owned()],
                vec!["AB".to_owned()],
                vec!["Anterminated B".to_owned()],
                vec!["ABC [\u{664}m".to_owned()],
            ]
        );
        Ok(())
    }

    #[test]
    fn clips_a_long_line_between_graphemes() {
        let flags = "🇫🇷".repeat(301);
        let clipped_flags = clipped(&flags);
        assert_eq!(
            (
                clipped(&"a".repeat(300)).chars().count(),
                clipped(&"a".repeat(301)),
                clipped_flags
                    .strip_suffix('…')
                    .map(|kept| kept == "🇫🇷".repeat(299)),
            ),
            (300, format!("{}…", "a".repeat(299)), Some(true))
        );
    }
}
