//! `Guard:` and `Control:` lines: a commit naming new tests, with a break in its message that
//! falsify applies, and sees each test fail under on an assertion of its own. A guard is for a
//! test that passes on the base, a control for one falsify couldn't judge.

use std::collections::BTreeMap;

use crate::changes::{is_web_test, names_a_test};
use crate::controls::{control_subject, holds_path, named_by};
use crate::new_tests::TestRef;
use crate::report::Outcome;
use crate::verdicts::Judged;

/// The most commits with a guard's break falsify runs, each a vitest run of its own.
pub const MAX_GUARD_BREAKS: usize = 10;
/// The most commits with a control's break falsify runs.
pub const MAX_CONTROL_BREAKS: usize = 30;
/// The most commits, guards' and controls' together, whose break may rebuild a Rust binary: each
/// rebuild links it again, a release one with LTO.
pub const MAX_REBUILDING_BREAKS: usize = 5;

const GUARD_PREFIX: &str = "Guard: ";
const CONTROL_PREFIX: &str = "Control: ";
const FENCE_OPEN: &str = "```diff";
const FENCE_CLOSE: &str = "```";

/// A commit's breaks: the subjects of its `Guard:` lines and of its `Control:` lines, each up to
/// the line's last ` -> `, and the break they all share.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Break {
    pub commit: String,
    pub guards: Vec<String>,
    pub controls: Vec<String>,
    /// Every fenced block of its message, in order, as one patch; empty when it has none.
    pub patch: String,
}

/// Each commit's breaks, from `git log --format=%H%x00%B%x00`. A commit's break is every fenced
/// ```` ```diff ```` block of its message, in order (`closed_block`); one left open is no block,
/// and its lines are the message's again.
#[must_use]
pub fn breaks_of(log: &str) -> Vec<Break> {
    let fields: Vec<&str> = log.split('\0').collect();
    let mut breaks = Vec::new();
    for pair in fields.chunks(2) {
        let [commit, body] = pair else { continue };
        let commit = commit.trim();
        if commit.is_empty() {
            continue;
        }
        let (mut guards, mut controls) = (Vec::new(), Vec::new());
        let mut blocks: Vec<String> = Vec::new();
        let mut block: Option<Vec<&str>> = None;
        // As `/^Guard: (.+)$/` reads a line: `.` takes no line terminator.
        let mut take = |line: &str| {
            let after = |prefix: &str| {
                line.strip_prefix(prefix)
                    .filter(|s| !s.is_empty() && !s.contains(['\r', '\u{2028}', '\u{2029}']))
            };
            if let Some(subject) = after(GUARD_PREFIX) {
                guards.push(subject.to_owned());
            }
            if let Some(subject) = after(CONTROL_PREFIX).and_then(control_subject) {
                controls.push(subject.to_owned());
            }
        };
        for line in body.split('\n') {
            match block.as_mut() {
                None if line == FENCE_OPEN => block = Some(Vec::new()),
                None => take(line),
                Some(lines) if line == FENCE_CLOSE => {
                    blocks.extend(closed_block(lines));
                    block = None;
                }
                Some(lines) => lines.push(line),
            }
        }
        for line in block.unwrap_or_default() {
            take(line);
        }
        if guards.is_empty() && controls.is_empty() {
            continue;
        }
        let patch = if blocks.is_empty() {
            String::new()
        } else {
            format!("{}\n", blocks.join("\n"))
        };
        breaks.push(Break {
            commit: commit.to_owned(),
            guards,
            controls,
            patch,
        });
    }
    breaks
}

/// Which line names a test a break is for: a guard of a SURVIVED test, or a control of an INVALID
/// one.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum BreakKind {
    #[default]
    Guard,
    Control,
}

impl BreakKind {
    /// As falsify names it.
    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            Self::Guard => "guard",
            Self::Control => "control",
        }
    }

    /// The most commits carrying a break of this kind that falsify runs.
    #[must_use]
    pub fn cap(self) -> usize {
        match self {
            Self::Guard => MAX_GUARD_BREAKS,
            Self::Control => MAX_CONTROL_BREAKS,
        }
    }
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

/// What a break's refusal says of a patch `git apply` wouldn't take, from what git said (`said`,
/// its stderr): that, one line, and that a commit's blocks apply as one patch, so one that fails
/// refuses the commit's every break. Git's message cleanup is the last cause named.
#[must_use]
pub fn unapplied(said: &str) -> String {
    let said = said
        .lines()
        .map(|l| {
            let l = l.trim();
            ["error: ", "fatal: ", "warning: "]
                .iter()
                .find_map(|p| l.strip_prefix(p))
                .unwrap_or(l)
        })
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join("; ");
    let said = if said.is_empty() {
        String::new()
    } else {
        format!(": {said}")
    };
    format!(
        "doesn't apply to HEAD{said}. All of a commit's ```diff blocks apply as one patch, so a \
         block that fails refuses them all, and hunks of two blocks that overlap conflict. If \
         git's message cleanup collapsed its blank lines, commit it with --cleanup=verbatim"
    )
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

/// Why a break may not change `path`, for `test`, whose breakable files are `related`; `None`
/// when it may. A guard's are the reverted source the test imports directly, a control's any
/// source it imports directly and any script it imports by a relative path. A break of anything
/// else, of a test, or of what the test feeds itself through, could fail it without the code it
/// names being touched.
#[must_use]
pub fn broken_path_refusal(
    path: &str,
    test: &str,
    related: &[String],
    kind: BreakKind,
) -> Option<String> {
    if is_test_support(path, test) {
        return Some(format!("{path} is test support"));
    }
    if names_a_test(path) {
        return Some(format!("{path} is a test file"));
    }
    (!related.iter().any(|r| r == path)).then(|| match kind {
        BreakKind::Guard => format!("{path} isn't source the branch changed that the test imports"),
        BreakKind::Control => format!("{path} isn't source the test imports"),
    })
}

/// Whether `path` is what `test` is fed through: a file in a folder named `testing`, any file or
/// folder whose name holds `fixture`, or a file in a folder named `support` but the test's own,
/// where a test of the support itself lives.
fn is_test_support(path: &str, test: &str) -> bool {
    let (folder, _) = path.rsplit_once('/').unwrap_or_default();
    let folders: Vec<&str> = folder.split('/').collect();
    let own_folder = test.rsplit_once('/').map(|(f, _)| f);
    folders.contains(&"testing")
        || path
            .to_lowercase()
            .split('/')
            .any(|s| s.contains("fixture"))
        || (folders.contains(&"support") && own_folder != Some(folder))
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

/// Whether a failure is an assertion of the test's own: an `AssertionError`, chai's or
/// `node:assert`'s, thrown where the test file's code is the first frame outside node and its
/// modules. `frames` holds, for each of the test's `AssertionError`s, that frame's file, as the
/// reader found it. A `TypeError`, a throw at load or a helper's throw isn't.
#[must_use]
pub fn failed_on_own_assertion(frames: &[Option<String>], file: &str) -> bool {
    frames
        .iter()
        .flatten()
        .any(|own| own == file || own.ends_with(&format!("/{file}")))
}

/// A commit's break, the tests its lines name, and why it can't run for each test it can't.
#[derive(Debug, Clone, Default)]
pub struct BreakPlan {
    pub commit: String,
    pub kind: BreakKind,
    pub patch: String,
    pub tests: Vec<TestRef>,
    pub paths: Vec<String>,
    /// The first reason each test's break can't run, by test: the one it is told.
    pub refusals: BTreeMap<TestRef, String>,
}

impl BreakPlan {
    /// Whether the break may rebuild a Rust binary, as falsify can tell before it builds one: it
    /// changes a file under `crates/`, and names a test that `reaches_binary`.
    pub fn may_rebuild(&self, reaches_binary: &dyn Fn(&TestRef) -> bool) -> bool {
        !self.patch.is_empty()
            && self.paths.iter().any(|p| p.starts_with("crates/"))
            && self.tests.iter().any(reaches_binary)
    }

    /// The commit as falsify names it.
    #[must_use]
    pub fn short(&self) -> &str {
        self.commit.get(..12).unwrap_or(&self.commit)
    }

    /// Refuses `test`'s break for `why`, unless an earlier reason was given.
    pub fn refuse(&mut self, test: &TestRef, why: String) {
        self.refusals.entry(test.clone()).or_insert(why);
    }

    /// Refuses every test's break for `why`.
    pub fn refuse_all(&mut self, why: &str) {
        for t in self.tests.clone() {
            self.refuse(&t, why.to_owned());
        }
    }
}

/// What the branch's breaks name, before any is checked.
#[derive(Debug, Default)]
pub struct Planned {
    /// A plan for each commit whose lines name new TypeScript tests.
    pub plans: Vec<BreakPlan>,
    /// The `Guard:` lines that name no new TypeScript test.
    strays: Vec<String>,
    /// The `Control:` subjects that name no new TypeScript test, which may name a Rust one.
    pub unmatched: Vec<String>,
    /// The commits that carry both `Guard:` and `Control:` lines.
    pub mixed: Vec<String>,
    /// The `Control:` lines of web tests, which need none: nothing else here counts them.
    pub set_aside: Vec<String>,
}

impl Planned {
    /// The `Guard:` lines that name no new TypeScript test.
    #[must_use]
    pub fn guard_strays(&self) -> &[String] {
        &self.strays
    }

    /// The lines that name no new test: each `Guard:` line that names no new TypeScript test, and
    /// each `Control:` line that names neither one nor a Rust test of `rust_paths`.
    #[must_use]
    pub fn strays(&self, rust_paths: &[&str]) -> Vec<String> {
        let controls = self
            .unmatched
            .iter()
            .filter(|subject| !rust_paths.iter().any(|path| holds_path(subject, path)))
            .map(|subject| format!("{CONTROL_PREFIX}{subject}"));
        self.strays.iter().cloned().chain(controls).collect()
    }
}

/// The plans of `breaks` for the tests their lines name, of `targets`. A commit's break is its
/// guards' when it has any, else its controls'. A web test's `Control:` line is set aside first,
/// so it can't be one that names no new test, or make its commit mixed.
#[must_use]
pub fn planned(breaks: &[Break], targets: &[TestRef]) -> Planned {
    let mut planned = Planned::default();
    for b in breaks {
        let (web, controls): (Vec<&String>, Vec<&String>) =
            b.controls.iter().partition(|subject| is_web_test(subject));
        planned.set_aside.extend(
            web.iter()
                .map(|subject| format!("{CONTROL_PREFIX}{subject}")),
        );
        if !b.guards.is_empty() && !controls.is_empty() {
            planned.mixed.push(b.commit.clone());
        }
        let (kind, subjects) = if b.guards.is_empty() {
            (BreakKind::Control, controls)
        } else {
            (BreakKind::Guard, b.guards.iter().collect())
        };
        let mut tests: Vec<TestRef> = Vec::new();
        for subject in subjects {
            match (named_by(subject, targets), kind) {
                (None, BreakKind::Guard) => planned.strays.push(format!("{GUARD_PREFIX}{subject}")),
                (None, BreakKind::Control) => planned.unmatched.push(subject.clone()),
                (Some(test), _) if !tests.contains(test) => tests.push(test.clone()),
                (Some(_), _) => {}
            }
        }
        if !tests.is_empty() {
            planned.plans.push(BreakPlan {
                commit: b.commit.clone(),
                kind,
                patch: b.patch.clone(),
                tests,
                ..BreakPlan::default()
            });
        }
    }
    planned
}

/// Each test the plans of `kind` name, once, with its verdict, or `None` for one not judged.
fn named_of(
    plans: &[BreakPlan],
    kind: BreakKind,
    results: &[Judged],
) -> Vec<(TestRef, Option<Outcome>)> {
    let mut named: Vec<&TestRef> = Vec::new();
    for t in plans
        .iter()
        .filter(|p| p.kind == kind)
        .flat_map(|p| &p.tests)
    {
        if !named.contains(&t) {
            named.push(t);
        }
    }
    named
        .into_iter()
        .map(|t| {
            (
                t.clone(),
                results.iter().find(|r| &r.test == t).map(|r| r.outcome),
            )
        })
        .collect()
}

/// The tests `Guard:` lines name that didn't survive, so their guards show nothing, each with its
/// verdict.
#[must_use]
pub fn guard_errors(plans: &[BreakPlan], results: &[Judged]) -> Vec<String> {
    named_of(plans, BreakKind::Guard, results)
        .into_iter()
        .filter(|(_, outcome)| !matches!(outcome, Some(Outcome::Survived | Outcome::Guarded)))
        .map(|(t, outcome)| {
            let verdict = outcome.map_or("not judged", Outcome::word);
            format!("{} › {} ({verdict})", t.file, t.title)
        })
        .collect()
}

/// The tests `Control:` lines name that were judged without one (KILLED, SURVIVED or GUARDED),
/// each with its verdict. A branch that changes falsify may need such a line for the base's
/// falsify.
#[must_use]
pub fn unused_controls(plans: &[BreakPlan], results: &[Judged]) -> Vec<String> {
    named_of(plans, BreakKind::Control, results)
        .into_iter()
        .filter_map(|(t, outcome)| match outcome {
            Some(o @ (Outcome::Killed | Outcome::Survived | Outcome::Guarded)) => {
                Some(format!("{} › {} ({})", t.file, t.title, o.word()))
            }
            _ => None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A commit's `git log --format=%H%x00%B%x00` record of `lines`.
    fn commit(hash: &str, lines: &[&str]) -> String {
        format!("{hash}\0{}\n\0", lines.join("\n"))
    }

    #[test]
    fn says_what_git_said_on_one_line_and_that_a_commit_s_blocks_apply_as_one_patch() {
        let said = "error: patch failed: x.ts:3\nerror: x.ts: patch does not apply\nwarning: odd";
        assert_eq!(
            unapplied(said),
            "doesn't apply to HEAD: patch failed: x.ts:3; x.ts: patch does not apply; odd. All of a \
             commit's ```diff blocks apply as one patch, so a block that fails refuses them \
             all, and hunks of two blocks that overlap conflict. If git's message cleanup \
             collapsed its blank lines, commit it with --cleanup=verbatim"
        );
    }

    #[test]
    fn leaves_out_the_colon_when_git_said_nothing() {
        assert!(unapplied("  \n").starts_with("doesn't apply to HEAD. All of"));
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
            breaks_of(&log),
            [Break {
                commit: "c1".to_owned(),
                guards: vec![
                    "x.test.ts › one: swaps a".to_owned(),
                    "x.test.ts › two: swaps a".to_owned()
                ],
                controls: vec![],
                patch:
                    "--- a/x.ts\n+++ b/x.ts\n@@ -1 +1 @@\n-a\n+b\n--- a/y.ts\n+++ b/y.ts\n@@ -1 \
                        +1 @@\n-c\n+d\n"
                        .to_owned(),
            }]
        );
    }

    #[test]
    fn gives_a_commit_s_control_subjects_each_up_to_its_last_arrow_the_break_they_share() {
        let log = commit(
            "c1",
            &[
                FENCE_OPEN,
                "--- a/x.ts",
                "+++ b/x.ts",
                "@@ -1 +1 @@",
                "-a",
                "+b",
                FENCE_CLOSE,
                "Control: x.test.ts › maps a -> b: swaps a -> expected a, got b",
                "Control: tests::one: swaps a -> left 1, right 2",
                "Control: x.test.ts › no arrow",
            ],
        );
        assert_eq!(
            breaks_of(&log),
            [Break {
                commit: "c1".to_owned(),
                guards: vec![],
                controls: vec![
                    "x.test.ts › maps a -> b: swaps a".to_owned(),
                    "tests::one: swaps a".to_owned()
                ],
                patch: "--- a/x.ts\n+++ b/x.ts\n@@ -1 +1 @@\n-a\n+b\n".to_owned(),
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
            breaks_of(&log).first().map(|b| b.patch.as_str()),
            Some("--- a/x.ts\n+++ b/x.ts\n@@ -1,3 +1,3 @@\n a\n\n-b\n+c\n")
        );
    }

    #[test]
    fn gives_a_line_whose_commit_has_no_block_or_only_one_left_open_no_break() {
        let log = commit("c1", &["Guard: x.test.ts › one"])
            + &commit(
                "c2",
                &[FENCE_OPEN, "--- a/x.ts", "Control: x.test.ts › two: x -> y"],
            );
        let seen: Vec<(String, String, Vec<String>)> = breaks_of(&log)
            .into_iter()
            .map(|b| (b.commit, b.patch, b.controls))
            .collect();
        assert_eq!(
            seen,
            [
                ("c1".to_owned(), String::new(), vec![]),
                (
                    "c2".to_owned(),
                    String::new(),
                    vec!["x.test.ts › two: x".to_owned()]
                )
            ]
        );
    }

    #[test]
    fn reads_no_subject_that_holds_a_line_terminator() {
        let log = commit(
            "c1",
            &[
                "Guard: x.test.ts › one\r",
                "Guard: x\u{2028}y",
                "Control: x.test.ts › one: x -> y\r",
            ],
        );
        assert_eq!(breaks_of(&log), []);
    }

    #[test]
    fn reads_a_hunk_count_too_big_to_hold_as_the_largest() {
        assert_eq!(
            hunk_counts("@@ -1,99999999999999999999999 +1 @@"),
            Some((usize::MAX, 1))
        );
    }

    #[test]
    fn reads_nothing_in_a_commit_without_a_guard_or_control_line_nor_one_a_block_holds() {
        let log = commit(
            "c1",
            &[
                FENCE_OPEN,
                "Guard: x.test.ts › one",
                "Control: x.test.ts › one: x -> y",
                FENCE_CLOSE,
            ],
        ) + &commit(
            "c2",
            &[
                " Control: x.test.ts › one: broke it -> failed",
                " Guard: x.test.ts › one",
            ],
        );
        assert_eq!(breaks_of(&log), []);
    }

    /// The test the breaks below are for.
    const TEST: &str = "packages/a/src/x.test.ts";

    fn related() -> Vec<String> {
        [
            "packages/a/src/x.ts",
            "apps/d/src/store/fixture.ts",
            "packages/c/src/testing/fake.ts",
            "packages/p/src/api-Fixtures.ts",
            "scripts/reporter.fixtures/run.mjs",
            "tests/support/run.ts",
            "suite/support/page.ts",
        ]
        .map(str::to_owned)
        .to_vec()
    }

    #[test]
    fn lets_a_break_change_source_the_test_imports_that_the_branch_changed() {
        assert_eq!(
            broken_path_refusal("packages/a/src/x.ts", TEST, &related(), BreakKind::Guard),
            None
        );
    }

    #[test]
    fn refuses_test_support_even_when_the_test_imports_it_and_the_branch_changed_it() {
        let refused = [
            "apps/d/src/store/fixture.ts",
            "packages/c/src/testing/fake.ts",
            "packages/p/src/api-Fixtures.ts",
            "scripts/reporter.fixtures/run.mjs",
            "tests/support/run.ts",
            "suite/support/page.ts",
        ]
        .map(|path| broken_path_refusal(path, TEST, &related(), BreakKind::Control));
        assert_eq!(
            refused,
            [
                "apps/d/src/store/fixture.ts",
                "packages/c/src/testing/fake.ts",
                "packages/p/src/api-Fixtures.ts",
                "scripts/reporter.fixtures/run.mjs",
                "tests/support/run.ts",
                "suite/support/page.ts",
            ]
            .map(|path| Some(format!("{path} is test support")))
        );
    }

    #[test]
    fn lets_a_test_of_support_break_the_support_beside_it_and_no_other() {
        let of_support = "tests/support/run.medium.test.ts";
        assert_eq!(
            ["tests/support/run.ts", "suite/support/page.ts"].map(|path| broken_path_refusal(
                path,
                of_support,
                &related(),
                BreakKind::Control
            )),
            [
                None,
                Some("suite/support/page.ts is test support".to_owned())
            ]
        );
    }

    #[test]
    fn refuses_a_test_file_even_one_it_is_given_as_related() {
        let tests = [
            "packages/a/src/y.test.ts",
            "scripts/y.test.mjs",
            "suite/y.spec.ts",
        ];
        let related = tests.map(str::to_owned).to_vec();
        assert_eq!(
            tests.map(|test| [BreakKind::Guard, BreakKind::Control]
                .map(|kind| broken_path_refusal(test, TEST, &related, kind))),
            tests.map(|test| [0, 1].map(|_| Some(format!("{test} is a test file"))))
        );
    }

    #[test]
    fn refuses_a_file_the_test_isn_t_related_to_saying_what_a_guard_s_or_a_control_s_may_be() {
        assert_eq!(
            [BreakKind::Guard, BreakKind::Control].map(|kind| broken_path_refusal(
                "packages/a/src/y.ts",
                TEST,
                &related(),
                kind
            )),
            [
                Some(
                    "packages/a/src/y.ts isn't source the branch changed that the test imports"
                        .to_owned()
                ),
                Some("packages/a/src/y.ts isn't source the test imports".to_owned())
            ]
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

    const FILE: &str = "packages/a/src/x.test.ts";

    #[test]
    fn takes_an_assertion_at_the_test_file_s_own_frame_and_no_other_for_its_own() {
        let own = |frames: &[Option<&str>]| {
            let frames: Vec<Option<String>> = frames.iter().map(|f| f.map(str::to_owned)).collect();
            failed_on_own_assertion(&frames, FILE)
        };
        assert_eq!(
            [
                own(&[Some(&format!("/w/{FILE}"))]),
                own(&[None, Some(&format!("file:///w/{FILE}"))]),
                own(&[Some(FILE)]),
                own(&[Some("/w/packages/a/src/helper.ts")]),
                own(&[Some(&format!("/w/x{FILE}"))]),
                own(&[None]),
                own(&[]),
            ],
            [true, true, true, false, false, false, false]
        );
    }

    #[test]
    fn sets_a_web_test_s_control_lines_aside_leaving_the_rest_of_their_commits() {
        let brk = |commit: &str, guards: &[&str], controls: &[&str]| Break {
            commit: commit.to_owned(),
            guards: guards.iter().map(|g| (*g).to_owned()).collect(),
            controls: controls.iter().map(|c| (*c).to_owned()).collect(),
            patch: "P".to_owned(),
        };
        let (web, script) = ("apps/web/src/x.test.ts", "scripts/x.test.ts");
        let targets = [TestRef::new(web, "new"), TestRef::new(script, "new")];
        let (web_new, script_new) = (format!("{web} › new"), format!("{script} › new"));
        let gone = format!("{web} › gone: x");
        let planned = planned(
            &[
                brk("only-web", &[], &[&web_new, &gone]),
                brk("guarded", &[&web_new], &[&web_new]),
                brk("both", &[], &[&web_new, &script_new]),
            ],
            &targets,
        );
        let plans: Vec<(&str, BreakKind, &[TestRef])> = planned
            .plans
            .iter()
            .map(|p| (p.commit.as_str(), p.kind, p.tests.as_slice()))
            .collect();
        assert_eq!(
            plans,
            [
                ("guarded", BreakKind::Guard, &targets[..1]),
                ("both", BreakKind::Control, &targets[1..]),
            ]
        );
        assert_eq!(
            (planned.strays(&[]), planned.mixed.len()),
            (Vec::<String>::new(), 0)
        );
        let line = format!("Control: {web_new}");
        assert_eq!(
            planned.set_aside,
            [line.clone(), format!("Control: {gone}"), line.clone(), line]
        );
    }

    fn judged(title: &str, outcome: Outcome) -> Judged {
        Judged::new(TestRef::new(FILE, title), outcome)
    }

    fn plan(kind: BreakKind, titles: &[&str]) -> BreakPlan {
        BreakPlan {
            kind,
            tests: titles
                .iter()
                .map(|title| TestRef::new(FILE, title))
                .collect(),
            ..BreakPlan::default()
        }
    }

    #[test]
    fn takes_a_break_to_rebuild_only_when_it_changes_a_crate_for_a_test_that_reaches_a_binary() {
        let with = |patch: &str, paths: &[&str], titles: &[&str]| BreakPlan {
            patch: patch.to_owned(),
            paths: paths.iter().map(|p| (*p).to_owned()).collect(),
            ..plan(BreakKind::Control, titles)
        };
        let plans = [
            with(
                "x",
                &["packages/a/src/x.ts", "crates/b/src/main.rs"],
                &["t", "cli"],
            ),
            with("x", &["packages/a/src/x.ts"], &["cli"]),
            with("x", &["crates/b/src/main.rs"], &["t"]),
            with("", &["crates/b/src/main.rs"], &["cli"]),
        ];
        let reaches = |t: &TestRef| t.title == "cli";
        assert_eq!(
            plans.map(|p| p.may_rebuild(&reaches)),
            [true, false, false, false]
        );
    }

    #[test]
    fn names_each_test_a_guard_names_that_didn_t_survive_once_with_its_verdict() {
        let plans = [
            plan(BreakKind::Guard, &["t", "u"]),
            plan(BreakKind::Guard, &["t"]),
            plan(BreakKind::Control, &["v"]),
        ];
        assert_eq!(
            guard_errors(
                &plans,
                &[
                    judged("t", Outcome::Killed),
                    judged("u", Outcome::Guarded),
                    judged("v", Outcome::Killed)
                ]
            ),
            [format!("{FILE} › t (KILLED)")]
        );
    }

    #[test]
    fn names_nothing_for_a_guard_of_a_surviving_test() {
        assert_eq!(
            guard_errors(
                &[plan(BreakKind::Guard, &["t"])],
                &[judged("t", Outcome::Survived)]
            ),
            Vec::<String>::new()
        );
    }

    #[test]
    fn names_each_test_a_control_names_that_was_judged_without_one_once_with_its_verdict() {
        let outcomes = [
            Outcome::Killed,
            Outcome::Survived,
            Outcome::Guarded,
            Outcome::Invalid,
            Outcome::Controlled,
        ];
        let titles = ["t0", "t1", "t2", "t3", "t4"];
        let results: Vec<Judged> = titles
            .iter()
            .zip(outcomes)
            .map(|(title, outcome)| judged(title, outcome))
            .collect();
        let plans = [
            plan(BreakKind::Control, &titles),
            plan(BreakKind::Control, &["t0", "t"]),
            plan(BreakKind::Guard, &["t1"]),
        ];
        assert_eq!(
            unused_controls(&plans, &results),
            [
                format!("{FILE} › t0 (KILLED)"),
                format!("{FILE} › t1 (SURVIVED)"),
                format!("{FILE} › t2 (GUARDED)"),
            ]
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
