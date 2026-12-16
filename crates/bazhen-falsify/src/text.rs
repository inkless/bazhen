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

/// Unicode's bidirectional formatting characters, which have a log show the text around them in an
/// order unlike the order it was written in.
const BIDI_MARKS: [char; 12] = [
    '\u{61c}', '\u{200e}', '\u{200f}', '\u{202a}', '\u{202b}', '\u{202c}', '\u{202d}', '\u{202e}',
    '\u{2066}', '\u{2067}', '\u{2068}', '\u{2069}',
];

/// Whether `c` is left out of a line falsify prints: a control character, an `ESC` no escape ends
/// among them; a bidirectional mark; or Unicode's line and paragraph separators, which a log
/// viewer breaks the line at, so the text after one would read as a line of falsify's own.
fn unprintable(c: char) -> bool {
    c.is_control() || BIDI_MARKS.contains(&c) || matches!(c, '\u{2028}' | '\u{2029}')
}

/// The lines of what a test or a command said, safe to print: terminal escapes dropped, and each
/// other `unprintable` character a space, since one left in, a lone `\r` above all, could
/// overwrite the line in a terminal, start one the Actions runner reads, or show it out of order.
/// A workflow command it holds is escaped (`defused`). Lines end at `\n` alone, as falsify's
/// TypeScript splits them.
///
/// # Errors
///
/// The escapes' pattern didn't build.
pub fn printable_lines(text: &str) -> Result<Vec<String>, BadPattern> {
    Ok(without_escapes(text)?
        .split('\n')
        .map(|line| {
            defused(
                &line
                    .chars()
                    .map(|c| if unprintable(c) { ' ' } else { c })
                    .collect::<String>(),
            )
        })
        .collect())
}

/// `line` with each GitHub Actions workflow command it holds escaped with a `\`: a `::` the line
/// starts with after any spaces, as the runner reads that form, and the older `##[` wherever it
/// is, as the runner reads that one. Printed in a job's log, either would be acted on, as an
/// error to show or a setting to change, rather than shown.
fn defused(line: &str) -> String {
    let line = line.replace("##[", "#\\#[");
    let command = line.trim_start();
    if !command.starts_with("::") {
        return line;
    }
    let indent = line.get(..line.len() - command.len()).unwrap_or_default();
    format!("{indent}\\{command}")
}

/// `text` as [`printable_lines`] gives it, its lines joined again, or why it couldn't, should a
/// pattern of falsify's not build: for what a child said that falsify prints within a line of its
/// own.
#[must_use]
pub(crate) fn printable(text: &str) -> String {
    printable_lines(text).map_or_else(|bad| format!("({bad})"), |lines| lines.join("\n"))
}

/// The most of a line falsify prints, in characters as a reader sees them.
pub(crate) const PRINTED_LINE_MAX: usize = 300;

/// The most lines of a command's output falsify prints.
const TAIL_LINES: usize = 20;

/// The last lines of a command's output, printable, clipped and indented, or a note that it
/// printed nothing.
///
/// # Errors
///
/// A pattern didn't build.
pub fn indented_tail(text: &str) -> Result<String, BadPattern> {
    let lines: Vec<String> = printable_lines(text)?
        .iter()
        .map(|line| line.trim_end())
        .filter(|line| !line.is_empty())
        .map(clipped)
        .collect();
    if lines.is_empty() {
        return Ok("  (nothing)".to_owned());
    }
    let from = lines.len().saturating_sub(TAIL_LINES);
    Ok(lines
        .iter()
        .skip(from)
        .map(|line| format!("  {line}"))
        .collect::<Vec<_>>()
        .join("\n"))
}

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
        // Each input's escapes as node 26's stripVTControlCharacters drops them.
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
    fn escapes_a_leading_workflow_command_and_the_older_form_anywhere() -> Result<(), BadPattern> {
        assert_eq!(
            printable_lines(
                "::error file=a.rs::forged\n  ::add-mask::x\n\u{200e}\r::warning::x\n\
                 a ::warning::x\n\t##[group]x ##[error]y ###[z\n:one\n#[x"
            )?,
            [
                "\\::error file=a.rs::forged",
                "  \\::add-mask::x",
                "  \\::warning::x",
                "a ::warning::x",
                " #\\#[group]x #\\#[error]y ##\\#[z",
                ":one",
                "#[x"
            ]
        );
        Ok(())
    }

    #[test]
    fn makes_each_bidirectional_mark_and_unicode_line_break_a_space() -> Result<(), BadPattern> {
        assert_eq!(
            printable_lines(
                "ok\u{61c}x\u{200e}x\u{200f}x\u{202a}x\u{202b}x\u{202c}x\u{202d}x\u{202e}x\
                 \u{2066}x\u{2067}x\u{2068}x\u{2069}x\u{2028}x\u{2029}x\u{200b}"
            )?,
            [format!("ok{}\u{200b}", " x".repeat(14))]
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
