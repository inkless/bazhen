//! Text as falsify's TypeScript reads and prints it: JavaScript's whitespace, and lines of what a
//! test or command said made safe to print.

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

/// The terminal escapes node's `stripVTControlCharacters` removes, its pattern as written there.
static ESCAPES: LazyLock<Option<Regex>> = LazyLock::new(|| {
    let params = r"[-a-zA-Z0-9/#&.:=?%@~_]";
    Regex::new(&format!(
        r"[\x{{1b}}\x{{9b}}][\[\]()#;?]*(?:(?:(?:(?:;{params}+)*|[a-zA-Z0-9]+(?:;{params}*)*)?(?:\x{{07}}|\x{{1b}}\x{{5c}}|\x{{9c}}))|(?:(?:[0-9]{{1,4}}(?:;[0-9]{{0,4}})*)?[0-9A-PR-TZcf-ntqry=><~]))"
    ))
    .ok()
});

/// `text` without its terminal escapes; `None` only if the escapes' pattern didn't build.
fn without_escapes(text: &str) -> Option<String> {
    let escapes = ESCAPES.as_ref()?;
    let mut kept = String::with_capacity(text.len());
    let mut from = 0;
    for found in escapes.find_iter(text) {
        kept.push_str(text.get(from..found.start()).unwrap_or_default());
        from = found.end();
    }
    kept.push_str(text.get(from..).unwrap_or_default());
    Some(kept)
}

/// The lines of what a test or a command said, safe to print: terminal escapes dropped, and each
/// other control character a space, since one left in, a lone `\r` above all, could overwrite the
/// line in a terminal. A pattern that didn't build leaves the escapes' controls as spaces.
#[must_use]
pub fn printable_lines(text: &str) -> Vec<String> {
    let text = without_escapes(text).unwrap_or_else(|| text.to_owned());
    text.split('\n')
        .map(|line| {
            line.chars()
                .map(|c| if c.is_control() { ' ' } else { c })
                .collect()
        })
        .collect()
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
    fn drops_terminal_escapes_and_makes_every_other_control_a_space() {
        assert_eq!(
            [
                printable_lines("Error: \u{1b}[31mglobal setup failed\u{1b}[39m\r\nnext"),
                printable_lines("\u{1b}]8;;http://x\u{7}link\u{1b}]8;;\u{7} \u{9b}1;2m\tz"),
            ],
            [
                vec!["Error: global setup failed ".to_owned(), "next".to_owned()],
                vec!["link  z".to_owned()],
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
