//! `Control: <test>: <what you broke> -> <how it failed>`: a test falsify can't judge is kept only
//! once a commit on the branch records a control naming it.
//!
//! Known limits, against JavaScript's regexes, which the trailers were first read with, on lines no
//! real trailer has:
//! - Arrows are found without overlap, so in ` -> -> ` only the first is one.
//! - A line ends only at `\n` (or `\r\n`), where JavaScript's multiline `$` also ends one at a lone
//!   `\r`, U+2028 or U+2029.
//! - `fits_title` recurses once per ` › ` in a subject, so a trailer of many thousands of them could
//!   exhaust the stack.

use std::collections::BTreeSet;

use crate::new_tests::{TestRef, unparsed_in};

/// What a `Control:` trailer's text after `Control: ` names: the part before its last ` -> ` that
/// has something after it.
pub(crate) fn control_subject(rest: &str) -> Option<&str> {
    rest.rmatch_indices(" -> ").find_map(|(at, arrow)| {
        let (subject, how) = rest.split_at(at);
        (!subject.is_empty() && how.len() > arrow.len()).then_some(subject)
    })
}

/// What each `Control:` trailer in the branch's messages names (`control_subject`).
fn control_subjects(messages: &str) -> Vec<&str> {
    messages
        .lines()
        .filter_map(|line| line.strip_prefix("Control: "))
        .filter_map(control_subject)
        .collect()
}

fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Whether `subject` holds `name` as a whole path: neither a word character nor `::` on either
/// side of it.
pub(crate) fn holds_path(subject: &str, name: &str) -> bool {
    !name.is_empty()
        && subject.match_indices(name).any(|(at, _)| {
            let (before, rest) = subject.split_at(at);
            let after = rest.get(name.len()..).unwrap_or_default();
            let bounded_before = !before.ends_with(is_word) && !before.ends_with("::");
            let bounded_after = !after.starts_with(is_word) && !after.starts_with("::");
            bounded_before && bounded_after
        })
}

/// The Rust tests no `Control:` trailer names. A trailer names a test when the part before its
/// `->` holds the test's full path (`module::name`) as a whole word. The target isn't part of it,
/// so one trailer covers the same path added in two crates on one branch.
#[must_use]
pub fn uncontrolled_rust_tests<'a>(names: &[&'a str], messages: &str) -> Vec<&'a str> {
    let subjects = control_subjects(messages);
    names
        .iter()
        .copied()
        .filter(|name| !subjects.iter().any(|subject| holds_path(subject, name)))
        .collect()
}

/// Whether `rest` is a run of `describe` names, each ending ` › ` and holding no `: ` or ` › `,
/// then `title`, then `: ` or `:` at the end, or nothing.
fn fits_title(rest: &str, title: &str) -> bool {
    let ends = |after: &str| after.is_empty() || after == ":" || after.starts_with(": ");
    if rest.strip_prefix(title).is_some_and(ends) {
        return true;
    }
    // No `: ` may start in a describe's name, even one its ` › ` ends.
    rest.split_once(" › ").is_some_and(|(describe, more)| {
        !describe.is_empty()
            && !describe.contains(": ")
            && !describe.ends_with(':')
            && fits_title(more, title)
    })
}

/// The one test a `Control:` trailer's subject names, of the branch's new TypeScript tests. The
/// subject starts with a test's path and ` › `, then any `describe` names each ending ` › ` and
/// holding no `: `, then its exact title, ending at a `: ` or at the subject's end. Of the titles
/// that fit, it names the longest. A subject that starts with the path but fits no title names the
/// file's test whose title couldn't be read.
pub(crate) fn named_by<'a>(subject: &str, tests: &'a [TestRef]) -> Option<&'a TestRef> {
    let in_file: Vec<&TestRef> = tests
        .iter()
        .filter(|t| subject.starts_with(&format!("{} › ", t.file)))
        .collect();
    let fitting = in_file.iter().filter(|t| {
        t.title != unparsed_in(&t.file)
            && subject
                .strip_prefix(&format!("{} › ", t.file))
                .is_some_and(|rest| fits_title(rest, &t.title))
    });
    // Measured as TypeScript measures a string, so the same title wins a tie.
    let length = |t: &TestRef| t.title.encode_utf16().count();
    let mut longest: Option<&TestRef> = None;
    for t in fitting {
        if longest.is_none_or(|l| length(t) > length(l)) {
            longest = Some(t);
        }
    }
    longest.or_else(|| {
        in_file
            .into_iter()
            .find(|t| t.title == unparsed_in(&t.file))
    })
}

/// Of `tests`, the branch's new TypeScript tests, those a `Control:` trailer names. Each trailer
/// names at most one test (`named_by`).
#[must_use]
pub fn controlled(tests: &[TestRef], messages: &str) -> BTreeSet<TestRef> {
    control_subjects(messages)
        .into_iter()
        .filter_map(|subject| named_by(subject, tests).cloned())
        .collect()
}

/// The trailer line a test no control names needs, to fill in.
#[must_use]
pub fn control_line(t: &TestRef) -> String {
    let title = if t.title == unparsed_in(&t.file) {
        "<the test's title>"
    } else {
        &t.title
    };
    format!(
        "Control: {} › {title}: <what you broke> -> <how it failed>",
        t.file
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_a_rust_test_as_controlled_only_by_its_whole_path_before_the_arrow() {
        let messages = "Control: tests::caps: return 1 -> panicked\n\
                        Control: a::tests::b_extra -> x\n\
                        Control: other::c::d: break -> mod::d::e\n\
                        Control: nothing here";
        assert_eq!(
            uncontrolled_rust_tests(
                &["tests::caps", "caps", "tests::b", "c::d", "d::e", "e"],
                messages
            ),
            ["caps", "tests::b", "c::d", "d::e", "e"]
        );
    }

    #[test]
    fn finds_a_test_s_full_path_in_a_subject_as_a_whole_word_only() {
        assert_eq!(
            [
                "tests::one: x",
                "a::tests::one: x",
                "tests::one_more: x",
                "one: x"
            ]
            .map(|subject| holds_path(subject, "tests::one")),
            [true, false, false, false]
        );
    }

    fn t(file: &str, title: &str) -> TestRef {
        TestRef::new(file, title)
    }

    #[test]
    fn names_with_a_trailer_the_longest_title_that_fits_after_any_describes() {
        let tests = [
            t("a.test.ts", "caps"),
            t("a.test.ts", "caps: twice"),
            t("a.test.ts", "with › arrow"),
            t("b.test.ts", "caps"),
            t("b.test.ts", "caps it"),
            t("c.test.ts", &unparsed_in("c.test.ts")),
        ];
        let named = |messages: &str| controlled(&tests, messages).into_iter().collect::<Vec<_>>();
        assert_eq!(
            [
                named("Control: a.test.ts › caps: twice: broke -> failed"),
                named("Control: a.test.ts › outer › inner › caps: broke -> failed"),
                named("Control: a.test.ts › a: b › caps: broke -> failed"),
                named("Control: a.test.ts › with › arrow: broke -> failed"),
                named("Control: b.test.ts › caps it -> failed"),
                named("Control: c.test.ts › anything: broke -> failed"),
                named("Control: b.test.ts › nothing: broke -> failed"),
                named("Control: d.test.ts › caps: broke -> failed"),
                named("Control: a.test.ts › caps: broke"),
                named("Control: a.test.ts › a: › caps: broke -> failed"),
                named("Control: a.test.ts › caps: x -> y -> "),
            ],
            [
                vec![t("a.test.ts", "caps: twice")],
                vec![t("a.test.ts", "caps")],
                vec![],
                vec![t("a.test.ts", "with › arrow")],
                vec![t("b.test.ts", "caps it")],
                vec![t("c.test.ts", &unparsed_in("c.test.ts"))],
                vec![],
                vec![],
                vec![],
                vec![],
                vec![t("a.test.ts", "caps")],
            ]
        );
    }

    #[test]
    fn asks_a_control_by_file_and_title_or_by_file_for_one_it_couldn_t_read() {
        assert_eq!(
            [
                control_line(&t("a.test.ts", "caps")),
                control_line(&t("a.test.ts", &unparsed_in("a.test.ts"))),
            ],
            [
                "Control: a.test.ts › caps: <what you broke> -> <how it failed>",
                "Control: a.test.ts › <the test's title>: <what you broke> -> <how it failed>",
            ]
        );
    }
}
