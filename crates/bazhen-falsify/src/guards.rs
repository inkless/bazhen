//! `Guard:` lines: a commit naming new tests that pass on the base, with a break in its message
//! that falsify applies, and sees each test fail under on an assertion of its own.

use std::collections::BTreeMap;

use serde_json::Value;

use crate::Unreadable;
use crate::calls::Reader;
use crate::controls::named_by;
use crate::new_tests::TestRef;
use crate::report::{Outcome, failed_in_test};
use crate::verdicts::Judged;

/// The most commits with a break falsify runs, each a vitest run of its own.
pub const MAX_GUARD_BREAKS: usize = 10;

const GUARD_PREFIX: &str = "Guard: ";
const FENCE_OPEN: &str = "```diff";
const FENCE_CLOSE: &str = "```";

/// A commit's guards: the subjects of its `Guard:` lines, and the break they share.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Guard {
    pub commit: String,
    pub subjects: Vec<String>,
    /// Every fenced block of its message, in order, as one patch; empty when it has none.
    pub patch: String,
}

/// Each commit's guards, from `git log --format=%H%x00%B%x00`. A commit's break is every fenced
/// ```` ```diff ```` block of its message, in order (`closed_block`); one left open is no block,
/// and its lines are the message's again.
#[must_use]
pub fn guards_of(log: &str) -> Vec<Guard> {
    let fields: Vec<&str> = log.split('\0').collect();
    let mut guards = Vec::new();
    for pair in fields.chunks(2) {
        let [commit, body] = pair else { continue };
        let commit = commit.trim();
        if commit.is_empty() {
            continue;
        }
        let mut subjects = Vec::new();
        let mut blocks: Vec<String> = Vec::new();
        let mut block: Option<Vec<&str>> = None;
        // As `/^Guard: (.+)$/` reads a line: `.` takes no line terminator.
        let subject_of = |line: &str, subjects: &mut Vec<String>| {
            if let Some(subject) = line
                .strip_prefix(GUARD_PREFIX)
                .filter(|s| !s.is_empty() && !s.contains(['\r', '\u{2028}', '\u{2029}']))
            {
                subjects.push(subject.to_owned());
            }
        };
        for line in body.split('\n') {
            match block.as_mut() {
                None if line == FENCE_OPEN => block = Some(Vec::new()),
                None => subject_of(line, &mut subjects),
                Some(lines) if line == FENCE_CLOSE => {
                    blocks.extend(closed_block(lines));
                    block = None;
                }
                Some(lines) => lines.push(line),
            }
        }
        for line in block.unwrap_or_default() {
            subject_of(line, &mut subjects);
        }
        if subjects.is_empty() {
            continue;
        }
        let patch = if blocks.is_empty() {
            String::new()
        } else {
            format!("{}\n", blocks.join("\n"))
        };
        guards.push(Guard {
            commit: commit.to_owned(),
            subjects,
            patch,
        });
    }
    guards
}

/// The old and new line counts a hunk header `@@ -a[,b] +c[,d] @@` gives, each 1 when omitted. A
/// count too big for a `usize` is the largest one, as no hunk holds that many lines.
fn hunk_counts(line: &str) -> Option<(usize, usize)> {
    let rest = line.strip_prefix("@@ -")?;
    let (old, rest) = rest.split_once(" +")?;
    let (new, _) = rest.split_once(" @@")?;
    let count = |range: &str| -> Option<usize> {
        let (start, count) = range.split_once(',').unwrap_or((range, "1"));
        let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
        (digits(start) && digits(count)).then(|| count.parse().unwrap_or(usize::MAX))
    };
    Some((count(old)?, count(new)?))
}

/// A fenced block's lines as `git apply` should read them. Git's message cleanup strips the space
/// a blank context line starts with. Inside a hunk `git apply` still reads the empty line as blank
/// context, but at the end of the block it can't tell one from the blank lines before the fence,
/// and a hunk short of its trailing context only matches at the end of a file. So the empty lines
/// the last hunk's header says it still lacks are context again, and the rest go.
#[must_use]
pub fn closed_block(lines: &[&str]) -> Vec<String> {
    let end = lines.len() - lines.iter().rev().take_while(|l| l.is_empty()).count();
    let kept = lines.get(..end).unwrap_or_default();
    let mut out: Vec<String> = kept.iter().map(|l| (*l).to_owned()).collect();
    let Some((start, (before, after))) = kept
        .iter()
        .enumerate()
        .rev()
        .find_map(|(i, l)| hunk_counts(l).map(|counts| (i, counts)))
    else {
        return out;
    };
    let (mut old, mut next) = (0, 0);
    for line in kept.iter().skip(start + 1) {
        if line.is_empty() || line.starts_with(' ') {
            old += 1;
            next += 1;
        } else if line.starts_with('-') {
            old += 1;
        } else if line.starts_with('+') {
            next += 1;
        }
    }
    let lacking = before
        .saturating_sub(old)
        .min(after.saturating_sub(next))
        .min(lines.len() - end);
    out.extend(std::iter::repeat_n(" ".to_owned(), lacking));
    out
}

/// Why a break may not change `path`, for a test whose related reverts are `related`; `None` when
/// it may. A break of anything but the change the test was judged against, or of what the test
/// feeds itself through, could fail it without the guarded code being touched.
#[must_use]
pub fn broken_path_refusal(path: &str, related: &[String]) -> Option<String> {
    let name = path.rsplit('/').next().unwrap_or(path);
    if path.starts_with("testing/")
        || path.contains("/testing/")
        || name.to_lowercase().contains("fixture")
    {
        return Some(format!("{path} is test support"));
    }
    (!related.iter().any(|r| r == path))
        .then(|| format!("{path} isn't source the branch changed that the test imports"))
}

/// Whether `git apply --summary` says a patch does more than modify files' text.
#[must_use]
pub fn reshapes(summary: &str) -> bool {
    !summary.trim().is_empty()
}

/// The paths `git apply --numstat -z` names, or `None` when one is binary or renamed.
#[must_use]
pub fn numstat_paths(numstat: &str) -> Option<Vec<String>> {
    let mut paths = Vec::new();
    for field in numstat.split('\0').filter(|f| !f.is_empty()) {
        let mut parts = field.splitn(3, '\t');
        let (added, removed, path) = (parts.next()?, parts.next()?, parts.next()?);
        let count = |s: &str| s == "-" || (!s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()));
        if !count(added) || !count(removed) || added == "-" || path.is_empty() {
            return None;
        }
        paths.push(path.to_owned());
    }
    Some(paths)
}

/// Whether a test's call in `source`, under `title`, is written with `.fails`.
///
/// # Errors
///
/// The reader itself failed, or gave a call whose body isn't JSON.
pub fn is_fails_test(source: &str, title: &str, reader: &dyn Reader) -> Result<bool, Unreadable> {
    let Ok(calls) = reader.calls(source)? else {
        return Ok(false);
    };
    for call in calls.iter().filter(|c| c.title.as_deref() == Some(title)) {
        let body: Value = serde_json::from_str(&call.body).map_err(Unreadable::AnswerNotJson)?;
        let tokens: Vec<&str> = body.as_array().map_or_else(Vec::new, |items| {
            items.iter().filter_map(Value::as_str).collect()
        });
        let open = tokens.iter().position(|t| *t == "(").unwrap_or(0);
        if tokens.iter().take(open).any(|t| *t == "fails") {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Whether `after` holds code `before` doesn't: other tokens, comments and layout aside, or, for a
/// file that isn't TypeScript the reader can read, other text once whitespace is gone. A break
/// that changes neither leaves the code it claims to break as it was.
///
/// # Errors
///
/// The reader itself failed.
pub fn changes_code(before: &str, after: &str, reader: &dyn Reader) -> Result<bool, Unreadable> {
    if let (Ok(was), Ok(now)) = (reader.tokens(before)?, reader.tokens(after)?) {
        return Ok(was != now);
    }
    let bare = |s: &str| s.split_whitespace().collect::<String>();
    Ok(bare(before) != bare(after))
}

/// Whether a failure is an assertion of the test's own: an `AssertionError`, chai's or
/// `node:assert`'s, thrown where the test file's code is the first frame outside node and its
/// modules. A `TypeError`, a throw at load or a helper's throw isn't.
#[must_use]
pub fn failed_on_own_assertion(messages: &[String], file: &str) -> bool {
    messages.iter().any(|m| {
        m.trim_start()
            .strip_prefix("AssertionError")
            .is_some_and(|rest| {
                rest.chars()
                    .next()
                    .is_none_or(|c| !(c.is_ascii_alphanumeric() || c == '_'))
            })
            && failed_in_test(m, file)
    })
}

/// A guard's break, the tests it names, and why it can't run for each test it can't.
#[derive(Debug, Clone, Default)]
pub struct GuardPlan {
    pub commit: String,
    pub patch: String,
    pub tests: Vec<TestRef>,
    pub paths: Vec<String>,
    /// The first reason each test's guard can't run, by test: the one it is told.
    pub refusals: BTreeMap<TestRef, String>,
}

impl GuardPlan {
    /// The commit as falsify names it.
    #[must_use]
    pub fn short(&self) -> &str {
        self.commit.get(..12).unwrap_or(&self.commit)
    }

    /// Refuses `test`'s guard for `why`, unless an earlier reason was given.
    pub fn refuse(&mut self, test: &TestRef, why: String) {
        self.refusals.entry(test.clone()).or_insert(why);
    }

    /// Refuses every test's guard for `why`.
    pub fn refuse_all(&mut self, why: &str) {
        for t in self.tests.clone() {
            self.refuse(&t, why.to_owned());
        }
    }
}

/// The plans of `guards` for the tests their subjects name, of `targets`, and the `Guard:` lines
/// that name none.
#[must_use]
pub fn planned(guards: &[Guard], targets: &[TestRef]) -> (Vec<GuardPlan>, Vec<String>) {
    let mut strays = Vec::new();
    let mut plans = Vec::new();
    for guard in guards {
        let mut tests: Vec<TestRef> = Vec::new();
        for subject in &guard.subjects {
            match named_by(subject, targets) {
                None => strays.push(format!("{GUARD_PREFIX}{subject}")),
                Some(test) if !tests.contains(test) => tests.push(test.clone()),
                Some(_) => {}
            }
        }
        if !tests.is_empty() {
            plans.push(GuardPlan {
                commit: guard.commit.clone(),
                patch: guard.patch.clone(),
                tests,
                ..GuardPlan::default()
            });
        }
    }
    (plans, strays)
}

/// The `Guard:` lines that name no new TypeScript test, or a test that didn't survive, so its
/// guard shows nothing: each as written, or with the test it names and its verdict.
#[must_use]
pub fn guard_errors(plans: &[GuardPlan], strays: &[String], results: &[Judged]) -> Vec<String> {
    let mut errors: Vec<String> = strays
        .iter()
        .map(|line| format!("{line} (it names no new TypeScript test)"))
        .collect();
    let mut named: Vec<&TestRef> = Vec::new();
    for t in plans.iter().flat_map(|p| &p.tests) {
        if !named.contains(&t) {
            named.push(t);
        }
    }
    for t in named {
        let outcome = results.iter().find(|r| &r.test == t).map(|r| r.outcome);
        if matches!(outcome, Some(Outcome::Survived | Outcome::Guarded)) {
            continue;
        }
        let verdict = outcome.map_or("not judged", Outcome::word);
        errors.push(format!("{} › {} ({verdict})", t.file, t.title));
    }
    errors
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::new_tests::fake::{Fake, call};

    /// A commit's `git log --format=%H%x00%B%x00` record of `lines`.
    fn commit(hash: &str, lines: &[&str]) -> String {
        format!("{hash}\0{}\n\0", lines.join("\n"))
    }

    #[test]
    fn gives_a_commit_s_guard_subjects_the_break_its_fenced_diff_blocks_make_together() {
        let log = commit(
            "c1",
            &[
                "test: guard",
                "",
                FENCE_OPEN,
                "--- a/x.ts",
                "+++ b/x.ts",
                "@@ -1 +1 @@",
                "-a",
                "+b",
                FENCE_CLOSE,
                FENCE_OPEN,
                "--- a/y.ts",
                "+++ b/y.ts",
                "@@ -1 +1 @@",
                "-c",
                "+d",
                FENCE_CLOSE,
                "",
                "Guard: x.test.ts › one: swaps a",
                "Guard: x.test.ts › two: swaps a",
            ],
        );
        assert_eq!(
            guards_of(&log),
            [Guard {
                commit: "c1".to_owned(),
                subjects: vec![
                    "x.test.ts › one: swaps a".to_owned(),
                    "x.test.ts › two: swaps a".to_owned()
                ],
                patch:
                    "--- a/x.ts\n+++ b/x.ts\n@@ -1 +1 @@\n-a\n+b\n--- a/y.ts\n+++ b/y.ts\n@@ -1 \
                        +1 @@\n-c\n+d\n"
                        .to_owned(),
            }]
        );
    }

    #[test]
    fn ends_a_block_at_its_last_line_without_the_blank_lines_before_its_fence() {
        let log = commit(
            "c1",
            &[
                FENCE_OPEN,
                "--- a/x.ts",
                "+++ b/x.ts",
                "@@ -1,3 +1,3 @@",
                " a",
                "",
                "-b",
                "+c",
                "",
                "",
                FENCE_CLOSE,
                "Guard: x.test.ts › one",
            ],
        );
        assert_eq!(
            guards_of(&log).first().map(|g| g.patch.as_str()),
            Some("--- a/x.ts\n+++ b/x.ts\n@@ -1,3 +1,3 @@\n a\n\n-b\n+c\n")
        );
    }

    #[test]
    fn gives_a_guard_whose_commit_has_no_block_or_only_one_left_open_no_break() {
        let log = commit("c1", &["Guard: x.test.ts › one"])
            + &commit("c2", &[FENCE_OPEN, "--- a/x.ts", "Guard: x.test.ts › two"]);
        let seen: Vec<(String, String)> = guards_of(&log)
            .into_iter()
            .map(|g| (g.commit, g.patch))
            .collect();
        assert_eq!(
            seen,
            [
                ("c1".to_owned(), String::new()),
                ("c2".to_owned(), String::new())
            ]
        );
    }

    #[test]
    fn reads_no_guard_subject_that_holds_a_line_terminator() {
        let log = commit("c1", &["Guard: x.test.ts › one\r", "Guard: x\u{2028}y"]);
        assert_eq!(guards_of(&log), []);
    }

    #[test]
    fn reads_a_hunk_count_too_big_to_hold_as_the_largest() {
        assert_eq!(
            hunk_counts("@@ -1,99999999999999999999999 +1 @@"),
            Some((usize::MAX, 1))
        );
    }

    #[test]
    fn refuses_a_call_of_the_test_whose_body_isn_t_json() {
        let reader = Fake::default().with_calls("s", Ok(vec![call(Some("t"), "not json")]));
        assert!(matches!(
            is_fails_test("s", "t", &reader),
            Err(Unreadable::AnswerNotJson(_))
        ));
    }

    #[test]
    fn reads_no_guard_in_a_commit_without_a_guard_line_nor_one_a_block_holds() {
        let log = commit("c1", &[FENCE_OPEN, "Guard: x.test.ts › one", FENCE_CLOSE])
            + &commit(
                "c2",
                &[
                    "Control: x.test.ts › one: broke it -> failed",
                    " Guard: x.test.ts › one",
                ],
            );
        assert_eq!(guards_of(&log), []);
    }

    fn related() -> Vec<String> {
        [
            "packages/a/src/x.ts",
            "apps/d/src/store/fixture.ts",
            "packages/c/src/testing/fake.ts",
            "packages/p/src/api-Fixtures.ts",
        ]
        .map(str::to_owned)
        .to_vec()
    }

    #[test]
    fn lets_a_break_change_source_the_test_imports_that_the_branch_changed() {
        assert_eq!(broken_path_refusal("packages/a/src/x.ts", &related()), None);
    }

    #[test]
    fn refuses_test_support_even_when_the_test_imports_it_and_the_branch_changed_it() {
        let refused = [
            "apps/d/src/store/fixture.ts",
            "packages/c/src/testing/fake.ts",
            "packages/p/src/api-Fixtures.ts",
        ]
        .map(|path| broken_path_refusal(path, &related()));
        assert_eq!(
            refused,
            [
                Some("apps/d/src/store/fixture.ts is test support".to_owned()),
                Some("packages/c/src/testing/fake.ts is test support".to_owned()),
                Some("packages/p/src/api-Fixtures.ts is test support".to_owned()),
            ]
        );
    }

    #[test]
    fn refuses_a_file_the_test_isn_t_related_to() {
        assert_eq!(
            broken_path_refusal("packages/a/src/y.ts", &related()),
            Some(
                "packages/a/src/y.ts isn't source the branch changed that the test imports".into()
            )
        );
    }

    #[test]
    fn reads_the_paths_a_patch_modifies() {
        assert_eq!(
            numstat_paths("1\t1\ta.ts\u{0}2\t0\tb/c.ts\u{0}"),
            Some(vec!["a.ts".to_owned(), "b/c.ts".to_owned()])
        );
    }

    #[test]
    fn reads_no_paths_of_a_binary_or_a_renamed_file() {
        assert_eq!(
            [
                numstat_paths("-\t-\tlogo.png\u{0}"),
                numstat_paths("1\t1\t\u{0}a.ts\u{0}b.ts\u{0}"),
            ],
            [None, None]
        );
    }

    #[test]
    fn tells_a_test_written_with_fails_from_one_that_isn_t() -> Result<(), Unreadable> {
        let tokens = |head: &[&str]| {
            let mut all: Vec<&str> = head.to_vec();
            all.extend(["(", "\"t\"", ",", "(", ")", "=>", "{", "}", ")"]);
            serde_json::to_string(&all).unwrap_or_default()
        };
        let reader = Fake::default().with_calls(
            "s",
            Ok(vec![
                call(Some("inverted"), &tokens(&["it", ".", "fails"])),
                call(
                    Some("too"),
                    &tokens(&["test", ".", "concurrent", ".", "fails"]),
                ),
                call(Some("plain"), &tokens(&["it"])),
            ]),
        );
        let seen = ["inverted", "too", "plain"]
            .map(|title| is_fails_test("s", title, &reader))
            .into_iter()
            .collect::<Result<Vec<_>, _>>()?;
        assert_eq!(seen, [true, true, false]);
        Ok(())
    }

    #[test]
    fn compares_code_by_its_tokens_or_unreadable_text_without_whitespace() -> Result<(), Unreadable>
    {
        let mut reader = Fake::default();
        for (source, tokens) in [
            (
                "export const v = 2;\n",
                vec!["export", "const", "v", "=", "2", ";"],
            ),
            (
                "export const v = 2; // BROKEN\n",
                vec!["export", "const", "v", "=", "2", ";"],
            ),
            (
                "export const v = 3;\n",
                vec!["export", "const", "v", "=", "3", ";"],
            ),
        ] {
            reader.tokens.insert(
                source.to_owned(),
                Ok(tokens.into_iter().map(str::to_owned).collect()),
            );
        }
        for unreadable in ["\"a", "\"a ", "\"b"] {
            reader
                .tokens
                .insert(unreadable.to_owned(), Err("unterminated".to_owned()));
        }
        let pairs = [
            ("export const v = 2;\n", "export const v = 2; // BROKEN\n"),
            ("export const v = 2;\n", "export const v = 3;\n"),
            ("\"a", "\"a "),
            ("\"a", "\"b"),
        ];
        let seen = pairs
            .map(|(before, after)| changes_code(before, after, &reader))
            .into_iter()
            .collect::<Result<Vec<_>, _>>()?;
        assert_eq!(seen, [false, true, false, true]);
        Ok(())
    }

    const FILE: &str = "packages/a/src/x.test.ts";

    fn at(place: &str) -> String {
        format!("    at {place}:3:5")
    }

    #[test]
    fn takes_an_assertion_error_at_the_test_s_own_frame_for_its_own() {
        let own = at(&format!("/w/{FILE}"));
        assert_eq!(
            [
                failed_on_own_assertion(
                    &[format!("AssertionError: expected 1 to be 2\n{own}")],
                    FILE
                ),
                failed_on_own_assertion(
                    &[format!(
                        "AssertionError [ERR_ASSERTION]: false == true\n{own}"
                    )],
                    FILE
                ),
            ],
            [true, true]
        );
    }

    #[test]
    fn takes_neither_another_error_at_the_test_s_frame_nor_a_helper_s_assertion_for_its_own() {
        let own = at(&format!("/w/{FILE}"));
        assert_eq!(
            [
                failed_on_own_assertion(&[format!("TypeError: x is undefined\n{own}")], FILE),
                failed_on_own_assertion(
                    &[format!(
                        "AssertionError: expected 1 to be 2\n{}\n{own}",
                        at("/w/packages/a/src/helper.ts")
                    )],
                    FILE
                ),
                failed_on_own_assertion(&[], FILE),
            ],
            [false, false, false]
        );
    }

    fn judged(title: &str, outcome: Outcome) -> Judged {
        Judged::new(TestRef::new(FILE, title), outcome)
    }

    #[test]
    fn names_a_guard_that_names_no_new_test_and_a_named_test_that_didn_t_survive() {
        let plans = [GuardPlan {
            tests: vec![TestRef::new(FILE, "t"), TestRef::new(FILE, "u")],
            ..GuardPlan::default()
        }];
        assert_eq!(
            guard_errors(
                &plans,
                &["Guard: nothing".to_owned()],
                &[judged("t", Outcome::Killed), judged("u", Outcome::Guarded)]
            ),
            [
                "Guard: nothing (it names no new TypeScript test)".to_owned(),
                format!("{FILE} › t (KILLED)"),
            ]
        );
    }

    #[test]
    fn names_nothing_for_a_guard_of_a_surviving_test() {
        let plans = [GuardPlan {
            tests: vec![TestRef::new(FILE, "t")],
            ..GuardPlan::default()
        }];
        assert_eq!(
            guard_errors(&plans, &[], &[judged("t", Outcome::Survived)]),
            Vec::<String>::new()
        );
    }

    const HUNK: [&str; 2] = ["--- a/x.ts", "+++ b/x.ts"];

    fn with_hunk(rest: &[&str]) -> Vec<String> {
        HUNK.iter().chain(rest).map(|l| (*l).to_owned()).collect()
    }

    #[test]
    fn takes_back_as_blank_context_the_empty_lines_its_last_hunk_s_header_says_it_lacks() {
        let block: Vec<&str> = HUNK
            .into_iter()
            .chain(["@@ -1,2 +1,2 @@", "-a", "+b", "", ""])
            .collect();
        assert_eq!(
            closed_block(&block),
            with_hunk(&["@@ -1,2 +1,2 @@", "-a", "+b", " "])
        );
    }

    #[test]
    fn drops_the_empty_lines_after_a_hunk_its_header_says_is_whole() {
        let block: Vec<&str> = HUNK
            .into_iter()
            .chain(["@@ -1 +1 @@", "-a", "+b", ""])
            .collect();
        assert_eq!(
            closed_block(&block),
            with_hunk(&["@@ -1 +1 @@", "-a", "+b"])
        );
    }

    #[test]
    fn counts_the_empty_lines_inside_a_hunk_as_the_blank_context_they_are() {
        let block: Vec<&str> = HUNK
            .into_iter()
            .chain(["@@ -1,3 +1,3 @@", " a", "", "-b", "+c", ""])
            .collect();
        assert_eq!(
            closed_block(&block),
            with_hunk(&["@@ -1,3 +1,3 @@", " a", "", "-b", "+c"])
        );
    }

    #[test]
    fn drops_the_empty_lines_of_a_block_that_holds_no_hunk() {
        assert_eq!(
            closed_block(&[
                "diff --git a/x b/x",
                "old mode 100644",
                "new mode 100755",
                ""
            ]),
            ["diff --git a/x b/x", "old mode 100644", "new mode 100755"]
        );
    }
}
