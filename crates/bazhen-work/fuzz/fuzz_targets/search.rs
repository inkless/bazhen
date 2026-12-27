#![no_main]

use bazhen_work::SEARCH_LINE_MAX_CHARS;
use bazhen_work::fuzzed::searched;
use libfuzzer_sys::fuzz_target;

// Any text at all, as a file of the notebook could hold: its first line is what is searched for, and
// the rest is read as a web page, as notes and as plain text. Reading it never panics, each line of
// its page says something, its headings are among them in order, and a line shown is no longer than it
// may be, but for the marks where it was cut.
fuzz_target!(|text: &str| {
    let (find, text) = text.split_once('\n').unwrap_or(("", text));
    for name in ["a.html", "a.md", "a.txt"] {
        let (page, line) = searched(name, text, find);
        assert!(page.lines.iter().all(|line| !line.is_empty() && line.trim_end() == line));
        assert!(page.headings.iter().all(|at| *at < page.lines.len()));
        assert!(page.headings.is_sorted());
        assert!(page.title.is_none_or(|title| !title.is_empty()));
        assert!(line.is_none_or(|line| line.chars().count() <= SEARCH_LINE_MAX_CHARS + 2));
    }
});
