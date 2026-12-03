//! Text as falsify's TypeScript reads and prints it: JavaScript's whitespace, and lines of what a
//! test or command said made safe to print.

use std::borrow::Cow;
use std::sync::LazyLock;

use regex_automata::meta::Regex;
use unicode_segmentation::UnicodeSegmentation as _;

/// Whether `c` is whitespace to JavaScript's `\s` and `trim`.
#[must_use]
pub fn is_js_space(c: char) -> bool {
    matches!(
        c,
        '\t' | '\n' | '\u{b}' | '\u{c}' | '\r' | ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'
            ..='\u{200a}'
                | '\u{2028}'
                | '\u{2029}'
                | '\u{202f}'
                | '\u{205f}'
                | '\u{3000}'
                | '\u{feff}'
    )
}

/// `text.trim()`, as JavaScript trims.
#[must_use]
pub fn js_trim(text: &str) -> &str {
    text.trim_matches(is_js_space)
}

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

/// Whether `unit` is a low surrogate, the second half of a UTF-16 pair.
fn is_low(unit: u16) -> bool {
    (0xDC00..=0xDFFF).contains(&unit)
}

/// `json` with each `\u` escape of a lone surrogate made `\ufffd`. JavaScript's `JSON.stringify`
/// writes a string holding one, as a test title or a failure message may, with such an escape,
/// which `serde_json` refuses. JavaScript keeps the lone surrogate; falsify reads U+FFFD in its
/// place, so two titles differing only in one read alike.
#[must_use]
pub fn lone_surrogates_replaced(json: &str) -> Cow<'_, str> {
    if !json.contains("\\u") {
        return Cow::Borrowed(json);
    }
    let unit = |at: usize| -> Option<u16> {
        let hex = json.get(at..at + 6)?.strip_prefix("\\u")?;
        hex.bytes()
            .all(|b| b.is_ascii_hexdigit())
            .then(|| u16::from_str_radix(hex, 16).ok())?
    };
    let mut out = String::with_capacity(json.len());
    let mut from = 0;
    while let Some(found) = json.get(from..).and_then(|rest| rest.find('\\')) {
        let at = from + found;
        out.push_str(json.get(from..at).unwrap_or_default());
        let escape = match unit(at) {
            Some(0xD800..=0xDBFF) if unit(at + 6).is_some_and(is_low) => 12,
            Some(0xD800..=0xDFFF) => {
                out.push_str("\\ufffd");
                from = at + 6;
                continue;
            }
            // Any other escape: the backslash and the character it escapes.
            _ => {
                1 + json
                    .get(at + 1..)
                    .and_then(|rest| rest.chars().next())
                    .map_or(0, char::len_utf8)
            }
        };
        out.push_str(json.get(at..at + escape).unwrap_or_default());
        from = at + escape;
    }
    out.push_str(json.get(from..).unwrap_or_default());
    Cow::Owned(out)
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
    fn trims_what_javascript_trims_and_nothing_else() {
        assert_eq!(
            [
                js_trim("\u{feff} a \u{3000}"),
                js_trim("\u{85}a\u{85}"),
                js_trim("\t\r\n a b \u{2028}"),
            ],
            ["a", "\u{85}a\u{85}", "a b"]
        );
    }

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
    fn makes_each_lone_surrogate_escape_a_replacement_and_keeps_every_other_escape() {
        assert_eq!(
            [
                lone_surrogates_replaced(r#"["\ud800","\udc00x","\ud83d\ude00"]"#),
                lone_surrogates_replaced(r#"["\\ud800","\u00e9\n\"","\ud800\u0041","é\"]"#),
                lone_surrogates_replaced(r#"["\ud800"#),
            ],
            [
                r#"["\ufffd","\ufffdx","\ud83d\ude00"]"#,
                r#"["\\ud800","\u00e9\n\"","\ufffd\u0041","é\"]"#,
                r#"["\ufffd"#,
            ]
        );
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
