//! What falsify says of a judged branch, as `scripts/falsify.ts` says it: each verdict on
//! stdout, then on stderr what the branch still needs, and the exit code that follows.

use std::collections::{BTreeMap, BTreeSet};

use crate::controls::{control_line, controlled, uncontrolled_rust_tests};
use crate::new_tests::{IN_FILE, TestRef};
use crate::renames::MOVED_OR_RENAMED;
use crate::report::Outcome;
use crate::rust_half::{self, Judgement, MAX_MUTANTS};

/// The line a guard is recorded by, which the advice to a surviving test names.
pub const GUARD_FORM: &str = "Guard: <file> › <title>: <what the break does>";

/// A judged test's verdict, with what is printed beside it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Judged {
    pub test: TestRef,
    pub outcome: Outcome,
    /// It passed, and imports none of the reverted files.
    pub unrelated: bool,
    /// It failed while it reaches binaries the base doesn't build, these, as `<profile>/<name>`.
    pub unbuilt: Vec<String>,
    /// What the Rust half says beside a Rust test.
    pub note: Option<String>,
    /// The run that left no report for it.
    pub no_report: Option<String>,
    pub failure: Option<String>,
    /// A Rust test, controlled by its full path rather than its file and title.
    pub rust: bool,
    /// Why a guard naming a surviving test didn't make it GUARDED.
    pub guard: Option<String>,
    /// The breaks a GUARDED test failed under, each by its commit, with what failed it.
    pub guarded_by: Vec<(String, Option<String>)>,
}

impl Judged {
    #[must_use]
    pub fn new(test: TestRef, outcome: Outcome) -> Self {
        Self {
            test,
            outcome,
            unrelated: false,
            unbuilt: Vec::new(),
            note: None,
            no_report: None,
            failure: None,
            rust: false,
            guard: None,
            guarded_by: Vec::new(),
        }
    }

    /// The verdicts of the Rust half, each as its target and full path.
    #[must_use]
    pub fn of_rust(judgement: &Judgement) -> Vec<Self> {
        judgement
            .verdicts
            .iter()
            .map(|v| Self {
                note: Some(v.note.clone()),
                rust: true,
                ..Self::new(
                    TestRef::new(&v.test.target, &v.test.path),
                    match v.outcome {
                        rust_half::Outcome::Killed => Outcome::Killed,
                        rust_half::Outcome::Ported => Outcome::Ported,
                        rust_half::Outcome::Invalid => Outcome::Invalid,
                    },
                )
            })
            .collect()
    }
}

/// A new corpus case the branch moved out of a test it removed, which `from` names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MovedCase {
    pub test: TestRef,
    pub from: TestRef,
}

/// What falsify found of a branch, to say.
#[derive(Debug)]
pub struct Found<'a> {
    /// The base, as the commit it names.
    pub base: &'a str,
    /// Every verdict, the Rust half's first.
    pub results: &'a [Judged],
    pub moved: &'a [MovedCase],
    /// The moved cases the base's check doesn't pass, each with what failed it.
    pub unmoved: &'a [(MovedCase, Option<String>)],
    pub rust: &'a Judgement,
    /// The Rust half's limit on one run, in ms.
    pub rust_timeout_ms: u64,
    /// The branch's commit messages, which hold its controls.
    pub messages: &'a str,
    /// Whether the branch changed any source falsify reverts.
    pub reverted: bool,
    /// The `Renamed:` line that would show a test is a base test moved or renamed, by test.
    pub renames: &'a BTreeMap<TestRef, String>,
    /// The `Guard:` lines that name no new test, or one that didn't survive (`guard_errors`).
    pub unguarded: &'a [String],
}

/// What falsify prints, on stdout and on stderr, and the code it exits with.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Told {
    pub out: Vec<String>,
    pub err: Vec<String>,
    pub code: u8,
}

fn named(t: &TestRef) -> String {
    format!("{}{IN_FILE}{}", t.file, t.title)
}

fn indented(lines: &[String]) -> String {
    lines
        .iter()
        .map(|l| format!("  {l}"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The renames hint for `tests`, if any of them has one.
fn renames_hint(tests: &[&TestRef], renames: &BTreeMap<TestRef, String>) -> Option<String> {
    let lines: Vec<String> = tests
        .iter()
        .filter_map(|t| renames.get(*t).cloned())
        .collect();
    (!lines.is_empty()).then(|| format!("{MOVED_OR_RENAMED}\n{}", indented(&lines)))
}

/// What falsify says of what it found, and its exit code: 1 when a test survived, needs a control
/// or a moved case doesn't match, or a run of the Rust tests left processes running.
#[must_use]
pub fn told(found: &Found<'_>) -> Told {
    let mut told = Told {
        out: verdict_lines(found),
        err: unmoved_error(found.unmoved).into_iter().collect(),
        code: 0,
    };
    if !found.unguarded.is_empty() {
        told.err.push(format!(
            "\nA guard is for a new test that passes without the change. These Guard: lines name \
             none:\n{}",
            indented(found.unguarded)
        ));
    }
    told.out
        .extend(mutant_lines(found.rust, found.rust_timeout_ms));
    if !found.rust.leaked.is_empty() {
        told.err.push(format!(
            "\nThese runs of the new Rust tests, with no mutant applied and no test ended at a time \
             limit, left processes running. A test must stop what it starts, even when it passes:\n{}",
            indented(&found.rust.leaked)
        ));
        told.code = 1;
        return told;
    }
    let survived: Vec<&TestRef> = found
        .results
        .iter()
        .filter(|r| r.outcome == Outcome::Survived)
        .map(|r| &r.test)
        .collect();
    if !survived.is_empty() {
        told.err.push(format!(
            "\nThese tests pass without the change, so they cannot detect it. Make each one assert \
             the behaviour the change introduces (bz-write-unit-test). To keep one that guards \
             behaviour the base already has, add a commit whose message holds a ```diff block \
             breaking the code it guards, and the line `{GUARD_FORM}`: falsify applies the break, \
             and the test must fail under it on an assertion of its own."
        ));
        told.err.extend(renames_hint(&survived, found.renames));
        told.code = 1;
        return told;
    }
    let needed = controls_needed(found);
    if !needed.is_empty() || !found.unmoved.is_empty() || !found.unguarded.is_empty() {
        told.code = 1;
    }
    told.err.extend(needed);
    told
}

/// Each verdict, and each moved case the base passes.
fn verdict_lines(found: &Found<'_>) -> Vec<String> {
    let base: String = found.base.chars().take(12).collect();
    let mut out = vec![format!(
        "falsify: new tests run against the source at {base}"
    )];
    for r in found.results {
        let note = r.note.clone().unwrap_or_else(|| {
            if let Some(run) = &r.no_report {
                format!(" (no report from {run})")
            } else if r.unrelated {
                " (passed; unrelated to the source change)".to_owned()
            } else if !r.unbuilt.is_empty() {
                let unbuilt: Vec<String> =
                    r.unbuilt.iter().map(|b| format!("target/{b}")).collect();
                format!(" (failed; the base builds no {})", unbuilt.join(", "))
            } else {
                String::new()
            }
        });
        let guard = r
            .guard
            .as_ref()
            .map_or_else(String::new, |g| format!(" (its guard doesn't hold: {g})"));
        out.push(format!(
            "  {:<8} {}{note}{guard}",
            r.outcome.word(),
            named(&r.test)
        ));
        if let Some(failure) = &r.failure {
            out.push(format!("           failed: {failure}"));
        }
        for (commit, failure) in &r.guarded_by {
            let failure = failure.as_deref().unwrap_or("(no message)");
            out.push(format!("           under the break in {commit}: {failure}"));
        }
    }
    for m in found
        .moved
        .iter()
        .filter(|m| !found.unmoved.iter().any(|(u, _)| u.test == m.test))
    {
        out.push(format!(
            "  MOVED    {} (from {}; the base passes it)",
            named(&m.test),
            named(&m.from)
        ));
    }
    out
}

/// What is wrong with the moved cases the base's check doesn't pass, if any is.
fn unmoved_error(unmoved: &[(MovedCase, Option<String>)]) -> Option<String> {
    let lines: Vec<String> = unmoved
        .iter()
        .map(|(m, failure)| {
            let failed = failure
                .as_ref()
                .map_or_else(String::new, |f| format!("\n           failed: {f}"));
            format!("  {} (from {}){failed}", named(&m.test), named(&m.from))
        })
        .collect();
    (!lines.is_empty()).then(|| {
        format!(
            "\nThese moved cases don't match their old tests at the base: the base's check doesn't \
             pass them, so each is not the test its from names. Make the case what that test \
             checked, or drop its from and judge it as a new case:\n{}",
            lines.join("\n")
        )
    })
}

/// How many of the Rust half's mutants ran, and each that gave no verdict.
fn mutant_lines(rust: &Judgement, timeout_ms: u64) -> Vec<String> {
    let mut out = Vec::new();
    if rust.total > 0 {
        out.push(format!(
            "falsify: {} of the change's {} Rust mutants run (at most {MAX_MUTANTS})",
            rust.ran, rust.total
        ));
    }
    let timeout = rust_half::seconds(timeout_ms);
    out.extend(
        rust.timed_out
            .iter()
            .map(|name| format!("  INVALID  mutant {name} (its run timed out after {timeout} s)")),
    );
    out.extend(rust.memory_killed.iter().map(|name| {
        format!("  INVALID  mutant {name} (a test process was killed at the memory cap)")
    }));
    out.extend(rust.unapplied.iter().map(|name| {
        format!("  INVALID  mutant {name} (its patch left the file unchanged; not run)")
    }));
    out
}

/// What the tests no mutant or revert judged still need: a control each, or a rename.
fn controls_needed(found: &Found<'_>) -> Vec<String> {
    let mut err = Vec::new();
    let rust_names: Vec<&str> = found
        .results
        .iter()
        .filter(|r| r.rust && !matches!(r.outcome, Outcome::Killed | Outcome::Ported))
        .map(|r| r.test.title.as_str())
        .collect();
    let uncontrolled_rust = uncontrolled_rust_tests(&rust_names, found.messages);
    if !uncontrolled_rust.is_empty() {
        let lines: Vec<String> = uncontrolled_rust
            .iter()
            .map(|name| format!("Control: {name}: <what you broke> -> <how it failed>"))
            .collect();
        err.push(format!(
            "\nNo mutant of the change showed these Rust tests can fail, so each needs a control \
             of its own. Break the code by hand, confirm the test fails on its assertion, and \
             record it in a commit message on the branch, naming the test by its full path:\n{}",
            indented(&lines)
        ));
    }
    let typescript: Vec<TestRef> = found
        .results
        .iter()
        .filter(|r| !r.rust)
        .map(|r| r.test.clone())
        .collect();
    let named_by_controls: BTreeSet<TestRef> = controlled(&typescript, found.messages);
    let uncontrolled: Vec<&TestRef> = found
        .results
        .iter()
        .filter(|r| {
            !r.rust && r.outcome == Outcome::Invalid && !named_by_controls.contains(&r.test)
        })
        .map(|r| &r.test)
        .collect();
    if uncontrolled.is_empty() {
        return err;
    }
    err.push(if found.reverted {
        "\nSome tests could not be judged by reverting (new symbols, tests unrelated to the \
         source change, binaries the base doesn't build, unparsed titles, load errors, \
         timeouts, or runs that left no report)."
            .to_owned()
    } else {
        "\nThis branch adds tests but no source change to revert.".to_owned()
    });
    let controls: Vec<String> = uncontrolled
        .iter()
        .filter(|t| !found.renames.contains_key(**t))
        .map(|t| control_line(t))
        .collect();
    if !controls.is_empty() {
        err.push(format!(
            "Each needs a control of its own. Break the code by hand, confirm the test fails \
             on its assertion, and record it in a commit message on the branch, naming the \
             test by its file and title:\n{}",
            indented(&controls)
        ));
    }
    err.extend(renames_hint(&uncontrolled, found.renames));
    err
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nextest::RustTest;
    use crate::rust_half::Verdict;

    fn t(file: &str, title: &str) -> TestRef {
        TestRef::new(file, title)
    }

    fn found<'a>(
        results: &'a [Judged],
        rust: &'a Judgement,
        renames: &'a BTreeMap<TestRef, String>,
        messages: &'a str,
    ) -> Found<'a> {
        Found {
            base: "0123456789abcdef",
            results,
            moved: &[],
            unmoved: &[],
            rust,
            rust_timeout_ms: 1500,
            messages,
            reverted: true,
            renames,
            unguarded: &[],
        }
    }

    #[test]
    fn says_the_breaks_a_guarded_test_failed_under_and_fails_a_branch_with_an_unguarded_line() {
        let results = [
            Judged {
                guarded_by: vec![
                    (
                        "0123456789ab".to_owned(),
                        Some("expected 2 to be 1".to_owned()),
                    ),
                    ("ba9876543210".to_owned(), None),
                ],
                ..Judged::new(t("a.test.ts", "guarded"), Outcome::Guarded)
            },
            Judged {
                failure: Some("expected 1".to_owned()),
                guard: Some("it passes under the break in 0123456789ab".to_owned()),
                ..Judged::new(t("a.test.ts", "killed"), Outcome::Killed)
            },
        ];
        let rust = Judgement::default();
        let renames = BTreeMap::new();
        let unguarded = ["a.test.ts › killed (KILLED)".to_owned()];
        let told = told(&Found {
            unguarded: &unguarded,
            ..found(&results, &rust, &renames, "")
        });
        assert_eq!(
            told.out,
            [
                "falsify: new tests run against the source at 0123456789ab",
                "  GUARDED  a.test.ts › guarded",
                "           under the break in 0123456789ab: expected 2 to be 1",
                "           under the break in ba9876543210: (no message)",
                "  KILLED   a.test.ts › killed (its guard doesn't hold: it passes under the break \
                 in 0123456789ab)",
                "           failed: expected 1",
            ]
        );
        assert_eq!(
            (told.err, told.code),
            (
                vec![
                    "\nA guard is for a new test that passes without the change. These Guard: \
                     lines name none:\n  a.test.ts › killed (KILLED)"
                        .to_owned()
                ],
                1
            )
        );
    }

    #[test]
    fn says_each_verdict_with_its_note_and_passes_a_branch_whose_every_test_is_killed_or_controlled()
     {
        let rust = Judgement {
            verdicts: vec![Verdict {
                test: RustTest {
                    target: "bazhen-x".to_owned(),
                    path: "m::tests::t".to_owned(),
                },
                outcome: rust_half::Outcome::Invalid,
                note: " (Rust: no mutant; needs a control)".to_owned(),
            }],
            timed_out: vec!["m.rs:1: replace a".to_owned()],
            ran: 2,
            total: 3,
            ..Judgement::default()
        };
        let mut results = Judged::of_rust(&rust);
        results.push(Judged {
            failure: Some("expected 1".to_owned()),
            ..Judged::new(t("a.test.ts", "kills"), Outcome::Killed)
        });
        results.push(Judged {
            no_report: Some("the unit run: it exited with code 1".to_owned()),
            ..Judged::new(t("a.test.ts", "stopped"), Outcome::Invalid)
        });
        results.push(Judged {
            unrelated: true,
            ..Judged::new(t("b.test.ts", "other"), Outcome::Invalid)
        });
        results.push(Judged {
            unbuilt: vec!["release/bazhen-new".to_owned(), "debug/x".to_owned()],
            failure: Some("spawn ENOENT".to_owned()),
            ..Judged::new(t("c.test.ts", "runs"), Outcome::Invalid)
        });
        let moved = [MovedCase {
            test: t("scripts/standards-corpus.test.ts", "case"),
            from: t("scripts/x.test.ts", "old"),
        }];
        let messages = "Control: m::tests::t: x -> y\n\
                        Control: a.test.ts › stopped: x -> y\n\
                        Control: b.test.ts › other: x -> y\n\
                        Control: c.test.ts › runs: x -> y\n";
        let renames = BTreeMap::new();
        let told = told(&Found {
            moved: &moved,
            ..found(&results, &rust, &renames, messages)
        });
        assert_eq!(
            told,
            Told {
                out: [
                    "falsify: new tests run against the source at 0123456789ab",
                    "  INVALID  bazhen-x › m::tests::t (Rust: no mutant; needs a control)",
                    "  KILLED   a.test.ts › kills",
                    "           failed: expected 1",
                    "  INVALID  a.test.ts › stopped (no report from the unit run: it exited with code 1)",
                    "  INVALID  b.test.ts › other (passed; unrelated to the source change)",
                    "  INVALID  c.test.ts › runs (failed; the base builds no target/release/bazhen-new, target/debug/x)",
                    "           failed: spawn ENOENT",
                    "  MOVED    scripts/standards-corpus.test.ts › case (from scripts/x.test.ts › old; the base passes it)",
                    "falsify: 2 of the change's 3 Rust mutants run (at most 100)",
                    "  INVALID  mutant m.rs:1: replace a (its run timed out after 1.5 s)",
                ]
                .map(str::to_owned)
                .to_vec(),
                err: vec![],
                code: 0,
            }
        );
    }

    #[test]
    fn fails_a_surviving_test_naming_the_rename_that_would_show_it_moved() {
        let results = [
            Judged::new(t("a.test.ts", "kept"), Outcome::Survived),
            Judged::new(t("a.test.ts", "plain"), Outcome::Survived),
        ];
        let renames: BTreeMap<TestRef, String> = [(
            t("a.test.ts", "kept"),
            "Renamed: o.test.ts › kept -> a.test.ts › kept".to_owned(),
        )]
        .into();
        let rust = Judgement::default();
        let told = told(&found(&results, &rust, &renames, ""));
        assert_eq!(
            (
                told.err.len(),
                told.err.last().map(String::as_str),
                told.code
            ),
            (
                2,
                Some(
                    format!("{MOVED_OR_RENAMED}\n  Renamed: o.test.ts › kept -> a.test.ts › kept")
                        .as_str()
                ),
                1
            )
        );
    }

    #[test]
    fn asks_a_control_of_each_uncontrolled_invalid_test_and_a_rename_of_one_that_moved() {
        let results = [
            Judged::new(t("a.test.ts", "new"), Outcome::Invalid),
            Judged::new(t("a.test.ts", "moved"), Outcome::Invalid),
            Judged {
                rust: true,
                ..Judged::new(t("bazhen-x", "m::tests::t"), Outcome::Invalid)
            },
        ];
        let renames: BTreeMap<TestRef, String> = [(
            t("a.test.ts", "moved"),
            "Renamed: o.test.ts › moved -> a.test.ts › moved".to_owned(),
        )]
        .into();
        let rust = Judgement::default();
        let unreverted = told(&Found {
            reverted: false,
            ..found(&results, &rust, &renames, "")
        });
        assert_eq!(
            (unreverted.err, unreverted.code),
            (
                vec![
                    "\nNo mutant of the change showed these Rust tests can fail, so each needs a \
                     control of its own. Break the code by hand, confirm the test fails on its \
                     assertion, and record it in a commit message on the branch, naming the test \
                     by its full path:\n  Control: m::tests::t: <what you broke> -> <how it failed>"
                        .to_owned(),
                    "\nThis branch adds tests but no source change to revert.".to_owned(),
                    "Each needs a control of its own. Break the code by hand, confirm the test \
                     fails on its assertion, and record it in a commit message on the branch, \
                     naming the test by its file and title:\n  Control: a.test.ts › new: <what \
                     you broke> -> <how it failed>"
                        .to_owned(),
                    format!(
                        "{MOVED_OR_RENAMED}\n  Renamed: o.test.ts › moved -> a.test.ts › moved"
                    ),
                ],
                1
            )
        );
    }

    #[test]
    fn fails_a_moved_case_the_base_does_not_pass_and_a_rust_run_that_left_processes() {
        let moved = [MovedCase {
            test: t("c.test.ts", "case"),
            from: t("o.test.ts", "old"),
        }];
        let unmoved = [(moved[0].clone(), Some("expected a finding".to_owned()))];
        let rust = Judgement::default();
        let leaky = Judgement {
            leaked: vec!["the run at HEAD: 1 process(es)".to_owned()],
            ..Judgement::default()
        };
        let renames = BTreeMap::new();
        let one = |rust: &Judgement| {
            told(&Found {
                moved: &moved,
                unmoved: &unmoved,
                ..found(&[], rust, &renames, "")
            })
        };
        let (plain, leaked) = (one(&rust), one(&leaky));
        assert_eq!(
            (
                plain.out.len(),
                plain.err,
                plain.code,
                leaked.err.last().cloned(),
                leaked.code
            ),
            (
                1,
                vec![
                    "\nThese moved cases don't match their old tests at the base: the base's \
                     check doesn't pass them, so each is not the test its from names. Make the \
                     case what that test checked, or drop its from and judge it as a new case:\n  \
                     c.test.ts › case (from o.test.ts › old)\n           failed: expected a finding"
                        .to_owned()
                ],
                1,
                Some(
                    "\nThese runs of the new Rust tests, with no mutant applied and no test ended \
                     at a time limit, left processes running. A test must stop what it starts, \
                     even when it passes:\n  the run at HEAD: 1 process(es)"
                        .to_owned()
                ),
                1
            )
        );
    }
}
