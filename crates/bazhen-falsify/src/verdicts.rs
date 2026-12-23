//! What falsify says of a judged branch: each verdict on
//! stdout, then on stderr what the branch still needs, and the exit code that follows.

use std::collections::{BTreeMap, BTreeSet};

use crate::changes::is_web_test;
use crate::controls::{control_line, controlled};
use crate::guards::BreakKind;
use crate::new_tests::{IN_FILE, TestRef, unparsed_in};
use crate::renames::MOVED_OR_RENAMED;
use crate::report::Outcome;
use crate::rust_half::{self, Judgement, MAX_MUTANTS};

/// The line a guard is recorded by, which the advice to a surviving test names.
pub const GUARD_FORM: &str = "Guard: <file> › <title>: <what the break does>";

/// Why falsify matches a `Control:` line naming a test by the name alone, and runs no break of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ByName {
    /// The base's corpus can't be read, so HEAD's new cases count as one test whose title isn't
    /// known.
    UnreadCorpus,
}

impl ByName {
    /// Why, as the verdict line says it.
    #[must_use]
    pub fn why(&self) -> String {
        match self {
            Self::UnreadCorpus => "the base's corpus can't be read".to_owned(),
        }
    }

    /// What the advice to such tests that no line names starts with, before the lines to add.
    fn advice(&self) -> &'static str {
        match self {
            Self::UnreadCorpus => {
                "Falsify couldn't read the base's corpus, so it can't tell which cases are new, \
                 or run a break of them. Break the code by hand, confirm the new cases fail on \
                 their assertions, and record it in a commit message on the branch, naming the \
                 corpus's runner by its file:"
            }
        }
    }
}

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
    /// A Rust test, named by its full path rather than its file and title, and judged by the Rust
    /// half.
    pub rust: bool,
    /// A Rust test whose name keeps it from running alone, so it needs renaming.
    pub rename: bool,
    /// Why a control names it by name alone, when one does.
    pub by_name: Option<ByName>,
    /// It runs a Rust binary, which falsify builds at HEAD for its breaks.
    pub runs_binary: bool,
    /// The kind of line that named it for a break: a guard if it SURVIVED, a control if INVALID.
    pub break_kind: Option<BreakKind>,
    /// Why its breaks didn't make it GUARDED or CONTROLLED.
    pub unheld: Option<String>,
    /// The breaks a GUARDED or CONTROLLED test failed under, each by its commit, with what failed
    /// it.
    pub broken_by: Vec<(String, Option<String>)>,
    /// Why a web test reverting gave no verdict doesn't pass at HEAD.
    pub at_head: Option<String>,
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
            rename: false,
            by_name: None,
            runs_binary: false,
            break_kind: None,
            unheld: None,
            broken_by: Vec::new(),
            at_head: None,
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
                rename: v.rename,
                ..Self::new(
                    TestRef::new(&v.test.target, &v.test.path),
                    match v.outcome {
                        rust_half::Outcome::Killed => Outcome::Killed,
                        rust_half::Outcome::Ported => Outcome::Ported,
                        rust_half::Outcome::Moved => Outcome::Moved,
                        rust_half::Outcome::Controlled => Outcome::Controlled,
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

/// A corpus case whose one change is its path `from` renamed `to` throughout.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenamedCase {
    pub test: TestRef,
    pub from: String,
    pub to: String,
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
    /// The renamed cases the base's check passes, so they check what the base's case did.
    pub renamed: &'a [RenamedCase],
    pub rust: &'a Judgement,
    /// The Rust half's limit on one run, in ms.
    pub rust_timeout_ms: u64,
    /// The branch's commit messages, which hold its controls.
    pub messages: &'a str,
    /// Whether the branch changed any source falsify reverts.
    pub reverted: bool,
    /// The `Renamed:` line that would show a test is a base test moved or renamed, by test.
    pub renames: &'a BTreeMap<TestRef, String>,
    /// The tests `Guard:` lines name that didn't survive (`guard_errors`).
    pub unguarded: &'a [String],
    /// The `Guard:` and `Control:` lines that name no new test.
    pub strays: &'a [String],
    /// The tests `Control:` lines name that were judged without one (`unused_controls`).
    pub unused: &'a [String],
    /// The `Control:` lines of web tests, which ask for none.
    pub set_aside: &'a [String],
}

/// What falsify prints, on stdout and on stderr, and the code it exits with.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Told {
    pub out: Vec<String>,
    pub err: Vec<String>,
    pub code: u8,
}

/// What falsify says of `Guard:` and `Control:` lines that name no new test.
const STRAYS: &str =
    "These lines name no new test, so nothing checks them. Name each test as falsify prints it:";

/// What falsify says of `strays`, the lines that name no new test, if there are any.
#[must_use]
pub fn strays_error(strays: &[String]) -> Option<String> {
    (!strays.is_empty()).then(|| format!("\n{STRAYS}\n{}", indented(strays)))
}

/// What falsify says of the web tests' `Control:` lines, if there are any.
#[must_use]
pub fn set_aside_note(set_aside: &[String]) -> Option<String> {
    (!set_aside.is_empty()).then(|| {
        format!(
            "falsify: web tests need no Control: line, so these were ignored:\n{}",
            indented(set_aside)
        )
    })
}

/// Whether `t` needs no `Control:` line: a web test, unless its title can't be read, which leaves
/// its results untold from its file's others.
#[must_use]
pub fn needs_no_control(t: &TestRef) -> bool {
    is_web_test(&t.file) && t.title != unparsed_in(&t.file)
}

/// Why nothing shows that an UNJUDGED test can fail, if nothing does: falsify never saw it fail
/// against the base's source.
fn may_be_weak(r: &Judged, reverted: bool) -> Option<String> {
    if r.outcome != Outcome::Unjudged {
        None
    } else if r.unrelated {
        Some("passes without the change, and imports nothing it changed".to_owned())
    } else if !reverted {
        Some("the branch changes no source to revert".to_owned())
    } else if let Some(run) = &r.no_report {
        Some(format!(
            "unfinished without the change: no report from {run}"
        ))
    } else if r.failure.is_none() {
        Some("no pass or fail without the change".to_owned())
    } else {
        None
    }
}

/// How many web tests reverting gave no verdict, and those among them that may be weak.
fn unjudged_lines(found: &Found<'_>) -> Vec<String> {
    let unjudged: Vec<&Judged> = found
        .results
        .iter()
        .filter(|r| r.outcome == Outcome::Unjudged)
        .collect();
    if unjudged.is_empty() {
        return Vec::new();
    }
    let mut out = vec![format!(
        "falsify: {} web test{} not judged: reverting the change gave no verdict. Each passes at \
         HEAD.",
        unjudged.len(),
        if unjudged.len() == 1 {
            " was"
        } else {
            "s were"
        }
    )];
    let weak: Vec<String> = unjudged
        .iter()
        .filter(|r| may_be_weak(r, found.reverted).is_some())
        .map(|r| named(&r.test))
        .collect();
    if !weak.is_empty() {
        out.push(format!(
            "falsify: of those, nothing shows that these can fail. Break the code each names by \
             hand, and watch it fail:\n{}",
            indented(&weak)
        ));
    }
    out
}

/// What falsify says of the web tests reverting gave no verdict that don't pass at HEAD, if any.
fn web_failures(found: &Found<'_>) -> Option<String> {
    let lines: Vec<String> = found
        .results
        .iter()
        .filter(|r| r.outcome == Outcome::Invalid && needs_no_control(&r.test))
        .map(|r| named(&r.test))
        .collect();
    (!lines.is_empty()).then(|| {
        format!(
            "\nReverting the change gave these web tests no verdict, and they don't pass at HEAD. \
             Make each pass there; none needs a Control: line:\n{}",
            indented(&lines)
        )
    })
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
/// or a moved case doesn't match, a `Guard:` or `Control:` line names no test it may, or a run of
/// the Rust tests left processes running.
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
    told.err.extend(strays_error(found.strays));
    if !found.unused.is_empty() {
        told.out.push(format!(
            "falsify: these Control: lines name tests it judged without one, so their breaks \
             didn't run:\n{}",
            indented(found.unused)
        ));
    }
    told.out.extend(set_aside_note(found.set_aside));
    told.out.extend(unjudged_lines(found));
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
    let web_failures = web_failures(found);
    if web_failures.is_some() {
        told.code = 1;
    }
    told.err.extend(web_failures);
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
    if !needed.is_empty()
        || !found.unmoved.is_empty()
        || !found.unguarded.is_empty()
        || !found.strays.is_empty()
    {
        told.code = 1;
    }
    told.err.extend(needed);
    told
}

/// Each verdict, and each moved or renamed case the base passes.
fn verdict_lines(found: &Found<'_>) -> Vec<String> {
    let base: String = found.base.chars().take(12).collect();
    let mut out = vec![format!(
        "falsify: new tests run against the source at {base}"
    )];
    if let Some(fallback) = &found.rust.base {
        out.extend(fallback.listed.iter().map(|listed| {
            format!(
                "falsify: {} doesn't compile at {base}, so its Rust tests were listed at {}, and \
                 each new since then is judged",
                listed.target,
                listed.at.get(..12).unwrap_or(&listed.at),
            )
        }));
    }
    let named_by_controls = controlled(&typescript_tests(found), found.messages);
    for r in found.results {
        let by_name = match &r.by_name {
            Some(by_name) if r.outcome == Outcome::Invalid => {
                let state = if named_by_controls.contains(&r.test) {
                    "controlled by name"
                } else {
                    "needs a control"
                };
                format!(" ({state}: {})", by_name.why())
            }
            _ => String::new(),
        };
        let note = r.note.clone().unwrap_or_else(|| {
            if let Some(why) = may_be_weak(r, found.reverted) {
                format!(" ({why})")
            } else if let Some(run) = &r.no_report {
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
        let unheld = r.unheld.as_ref().map_or_else(String::new, |why| {
            let kind = r.break_kind.unwrap_or_default().word();
            format!(" (its {kind} doesn't hold: {why})")
        });
        let at_head = (r.at_head.as_ref())
            .map_or_else(String::new, |why| format!(" (doesn't pass at HEAD: {why})"));
        out.push(format!(
            "  {:<8} {}{note}{by_name}{unheld}{at_head}",
            r.outcome.word(),
            named(&r.test)
        ));
        if let Some(failure) = &r.failure {
            out.push(format!("           failed: {failure}"));
        }
        for (commit, failure) in &r.broken_by {
            let failure = failure.as_deref().unwrap_or("(no message)");
            out.push(format!("           under the break in {commit}: {failure}"));
        }
    }
    out.extend(found.rust.skipped.iter().map(|t| {
        format!(
            "  SKIPPED  {} (Rust: nextest's default filter leaves it out, so falsify doesn't \
             run it)",
            named(&TestRef::new(&t.target, &t.path))
        )
    }));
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
    for r in found.renamed {
        out.push(format!(
            "  RENAMED  {} (its path {} is {}; the base passes it)",
            named(&r.test),
            r.from,
            r.to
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

/// The branch's new TypeScript tests, as judged.
fn typescript_tests(found: &Found<'_>) -> Vec<TestRef> {
    found
        .results
        .iter()
        .filter(|r| !r.rust)
        .map(|r| r.test.clone())
        .collect()
}

/// What the Rust tests neither a mutant nor a control's break judged still need: a control each,
/// or a rename for one whose name keeps it from running alone.
fn rust_controls_needed(found: &Found<'_>) -> Vec<String> {
    let mut err = Vec::new();
    let rust_invalid = |rename: bool| -> Vec<&Judged> {
        found
            .results
            .iter()
            .filter(|r| r.rust && r.rename == rename && r.outcome == Outcome::Invalid)
            .collect()
    };
    let uncontrolled_rust = rust_invalid(false);
    if !uncontrolled_rust.is_empty() {
        let lines: Vec<String> = uncontrolled_rust
            .iter()
            .map(|r| {
                format!(
                    "Control: {}: <what you broke> -> <how it failed>",
                    r.test.title
                )
            })
            .collect();
        err.push(format!(
            "\nNo mutant of the change showed these Rust tests can fail, and no control's break \
             held for them, so each needs a control of its own: a commit on the branch whose \
             message holds a ```diff block breaking code the test's crate compiles outside its \
             tests, or a script at the top of scripts/ that code names, and a line naming the \
             test by its full path. Falsify applies the break, and the test must pass at HEAD, \
             fail twice under it on an assertion of its own, and pass again once it is undone:\n{}",
            indented(&lines)
        ));
    }
    let to_rename = rust_invalid(true);
    if !to_rename.is_empty() {
        let lines: Vec<String> = to_rename.iter().map(|r| named(&r.test)).collect();
        err.push(format!(
            "\nThese Rust tests' names keep them from running alone, so neither a mutant nor a \
             control can judge them. Rename each, to a name no other test in its crate has, the \
             base's included, made of letters, digits and _:\n{}",
            indented(&lines)
        ));
    }
    err
}

/// What the tests no mutant or revert judged still need: a control each, or a rename.
fn controls_needed(found: &Found<'_>) -> Vec<String> {
    let mut err = rust_controls_needed(found);
    // A test matched by name (`ByName`) is controlled by a line naming it; every other INVALID one
    // needs a control whose break held, which would have made it CONTROLLED.
    let named_by_controls: BTreeSet<TestRef> = controlled(&typescript_tests(found), found.messages);
    let invalid = |by_name: bool| -> Vec<&Judged> {
        found
            .results
            .iter()
            .filter(|r| !r.rust && r.by_name.is_some() == by_name && r.outcome == Outcome::Invalid)
            .filter(|r| !needs_no_control(&r.test))
            .filter(|r| !by_name || !named_by_controls.contains(&r.test))
            .collect()
    };
    let (by_name, unchecked) = (invalid(true), invalid(false));
    let uncontrolled: Vec<&TestRef> = by_name.iter().chain(&unchecked).map(|r| &r.test).collect();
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
    let unmoved = |tests: &[&Judged]| -> Vec<TestRef> {
        tests
            .iter()
            .filter(|r| !found.renames.contains_key(&r.test))
            .map(|r| r.test.clone())
            .collect()
    };
    let (unreadable, readable): (Vec<&Judged>, Vec<&Judged>) = unchecked
        .iter()
        .copied()
        .partition(|r| r.test.title == unparsed_in(&r.test.file));
    let (binary, breakable): (Vec<&Judged>, Vec<&Judged>) =
        readable.into_iter().partition(|r| r.runs_binary);
    let (unreadable, binary, breakable) =
        (unmoved(&unreadable), unmoved(&binary), unmoved(&breakable));
    let lines = |tests: &[TestRef]| -> Vec<String> { tests.iter().map(control_line).collect() };
    if !breakable.is_empty() {
        err.push(format!(
            "Each needs a control of its own: a commit on the branch whose message holds a \
             ```diff block breaking the source the test imports, and a line naming the test by \
             its file and title. Falsify applies the break, and the test must pass at HEAD and \
             fail under it on an assertion of its own. A test written with .each or .for is \
             named by its title as written, placeholders and all, not by one case's title, and \
             every case must pass at HEAD and fail under the break:\n{}",
            indented(&lines(&breakable))
        ));
    }
    if !binary.is_empty() {
        err.push(format!(
            "These run a Rust binary. Each needs a control of its own: a commit on the branch \
             whose message holds a ```diff block breaking the source the test imports, or the \
             Rust a binary it names is built from, and a line naming the test by its file and \
             title. Falsify builds HEAD's binaries, and rebuilds those the break changes; the \
             test must pass at HEAD and fail under the break on an assertion of its own:\n{}",
            indented(&lines(&binary))
        ));
    }
    if !unreadable.is_empty() {
        let files: Vec<String> = unreadable.iter().map(|t| t.file.clone()).collect();
        err.push(format!(
            "Falsify couldn't read the titles of new tests in these files, so it can't check a \
             control of them. Give each test a literal title:\n{}",
            indented(&files)
        ));
    }
    // The base's unread corpus is the one way a test comes to be matched by name.
    let corpus = unmoved(&by_name);
    if !corpus.is_empty() {
        err.push(format!(
            "{}\n{}",
            ByName::UnreadCorpus.advice(),
            indented(&lines(&corpus))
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
            renamed: &[],
            rust,
            rust_timeout_ms: 1500,
            messages,
            reverted: true,
            renames,
            unguarded: &[],
            strays: &[],
            unused: &[],
            set_aside: &[],
        }
    }

    #[test]
    fn says_the_breaks_a_guarded_test_failed_under_and_fails_a_branch_with_an_unguarded_line() {
        let results = [
            Judged {
                broken_by: vec![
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
                break_kind: Some(BreakKind::Guard),
                unheld: Some("it passes under the break in 0123456789ab".to_owned()),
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
                outcome: rust_half::Outcome::Controlled,
                note: " (by the break in 0123456789ab)".to_owned(),
                rename: false,
            }],
            timed_out: vec!["m.rs:1: replace a".to_owned()],
            ran: 2,
            total: 3,
            skipped: vec![RustTest {
                target: "bazhen-x".to_owned(),
                path: "m::left_out".to_owned(),
            }],
            ..Judgement::default()
        };
        let mut results = Judged::of_rust(&rust);
        results.push(Judged {
            failure: Some("expected 1".to_owned()),
            ..Judged::new(t("a.test.ts", "kills"), Outcome::Killed)
        });
        // Each is matched by name, so a line naming it controls it.
        results.push(Judged {
            no_report: Some("the unit run: it exited with code 1".to_owned()),
            by_name: Some(ByName::UnreadCorpus),
            ..Judged::new(t("a.test.ts", "stopped"), Outcome::Invalid)
        });
        results.push(Judged {
            unrelated: true,
            by_name: Some(ByName::UnreadCorpus),
            ..Judged::new(t("b.test.ts", "other"), Outcome::Invalid)
        });
        results.push(Judged {
            unbuilt: vec!["release/bazhen-new".to_owned(), "debug/x".to_owned()],
            failure: Some("spawn ENOENT".to_owned()),
            by_name: Some(ByName::UnreadCorpus),
            ..Judged::new(t("c.test.ts", "runs"), Outcome::Invalid)
        });
        let moved = [MovedCase {
            test: t("scripts/standards-corpus.test.ts", "case"),
            from: t("scripts/x.test.ts", "old"),
        }];
        let renamed_case = [RenamedCase {
            test: t("scripts/standards-corpus.test.ts", "page"),
            from: "site/old".to_owned(),
            to: "site/new".to_owned(),
        }];
        let messages = "Control: a.test.ts › stopped: x -> y\n\
                        Control: b.test.ts › other: x -> y\n\
                        Control: c.test.ts › runs: x -> y\n";
        let renames = BTreeMap::new();
        let told = told(&Found {
            moved: &moved,
            renamed: &renamed_case,
            ..found(&results, &rust, &renames, messages)
        });
        assert_eq!(
            told,
            Told {
                out: [
                    "falsify: new tests run against the source at 0123456789ab",
                    "  CONTROLLED bazhen-x › m::tests::t (by the break in 0123456789ab)",
                    "  KILLED   a.test.ts › kills",
                    "           failed: expected 1",
                    "  INVALID  a.test.ts › stopped (no report from the unit run: it exited with code 1) (controlled by name: the base's corpus can't be read)",
                    "  INVALID  b.test.ts › other (passed; unrelated to the source change) (controlled by name: the base's corpus can't be read)",
                    "  INVALID  c.test.ts › runs (failed; the base builds no target/release/bazhen-new, target/debug/x) (controlled by name: the base's corpus can't be read)",
                    "           failed: spawn ENOENT",
                    "  SKIPPED  bazhen-x › m::left_out (Rust: nextest's default filter leaves it out, so falsify doesn't run it)",
                    "  MOVED    scripts/standards-corpus.test.ts › case (from scripts/x.test.ts › old; the base passes it)",
                    "  RENAMED  scripts/standards-corpus.test.ts › page (its path site/old is site/new; the base passes it)",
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
    fn says_under_its_header_where_the_rust_tests_were_listed_when_the_base_doesnt_list() {
        let rust = Judgement {
            verdicts: vec![Verdict {
                test: RustTest {
                    target: "bazhen-x".to_owned(),
                    path: "tests::fixes_it".to_owned(),
                },
                outcome: rust_half::Outcome::Killed,
                note: String::new(),
                rename: false,
            }],
            base: Some(rust_half::Fallback {
                listed: vec![rust_half::ListedAt {
                    target: "`bazhen-x` (test \"census\")".to_owned(),
                    at: "fedcba9876543210".to_owned(),
                    back: 1,
                }],
            }),
            ..Judgement::default()
        };
        let results = Judged::of_rust(&rust);
        let renames = BTreeMap::new();
        let told = told(&found(&results, &rust, &renames, ""));
        assert_eq!(
            told.out.get(..3),
            Some(
                &[
                    "falsify: new tests run against the source at 0123456789ab",
                    "falsify: `bazhen-x` (test \"census\") doesn't compile at 0123456789ab, so \
                     its Rust tests were listed at fedcba987654, and each new since then is judged",
                    "  KILLED   bazhen-x › tests::fixes_it",
                ]
                .map(str::to_owned)[..]
            ),
            "{:?}",
            told.out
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

    const WEB: &str = "apps/web/src/a.test.ts";

    #[test]
    fn passes_unjudged_web_tests_naming_those_nothing_shows_can_fail() {
        let results = [
            Judged {
                failure: Some("Cannot find module './a.ts'".to_owned()),
                ..Judged::new(t(WEB, "new"), Outcome::Unjudged)
            },
            Judged {
                unrelated: true,
                ..Judged::new(t(WEB, "passed"), Outcome::Unjudged)
            },
            Judged {
                no_report: Some("the unit run: it was stopped".to_owned()),
                ..Judged::new(t(WEB, "unfinished"), Outcome::Unjudged)
            },
            Judged::new(t(WEB, "skipped"), Outcome::Unjudged),
        ];
        let rust = Judgement::default();
        let renames = BTreeMap::new();
        let set_aside = [format!("Control: {WEB} › gone: x")];
        let by_reverting = told(&Found {
            set_aside: &set_aside,
            ..found(&results, &rust, &renames, "")
        });
        assert_eq!(
            by_reverting,
            Told {
                out: vec![
                    "falsify: new tests run against the source at 0123456789ab".to_owned(),
                    format!("  UNJUDGED {WEB} › new"),
                    "           failed: Cannot find module './a.ts'".to_owned(),
                    format!(
                        "  UNJUDGED {WEB} › passed (passes without the change, and imports \
                         nothing it changed)"
                    ),
                    format!(
                        "  UNJUDGED {WEB} › unfinished (unfinished without the change: no \
                         report from the unit run: it was stopped)"
                    ),
                    format!("  UNJUDGED {WEB} › skipped (no pass or fail without the change)"),
                    format!(
                        "falsify: web tests need no Control: line, so these were \
                         ignored:\n  Control: {WEB} › gone: x"
                    ),
                    "falsify: 4 web tests were not judged: reverting the change gave no verdict. \
                     Each passes at HEAD."
                        .to_owned(),
                    format!(
                        "falsify: of those, nothing shows that these can fail. Break the code \
                         each names by hand, and watch it fail:\n  {WEB} › passed\n  {WEB} › \
                         unfinished\n  {WEB} › skipped"
                    ),
                ],
                err: vec![],
                code: 0,
            }
        );
        let unreverted = told(&Found {
            reverted: false,
            ..found(&results[..1], &rust, &renames, "")
        });
        assert_eq!(
            (
                unreverted.out.get(1),
                unreverted.out.last(),
                unreverted.code
            ),
            (
                Some(&format!(
                    "  UNJUDGED {WEB} › new (the branch changes no source to revert)"
                )),
                Some(&format!(
                    "falsify: of those, nothing shows that these can fail. Break the code each \
                     names by hand, and watch it fail:\n  {WEB} › new"
                )),
                0
            )
        );
    }

    #[test]
    fn asks_a_literal_title_of_a_web_test_whose_title_it_can_t_read() {
        let results = [Judged::new(t(WEB, &unparsed_in(WEB)), Outcome::Invalid)];
        let rust = Judgement::default();
        let renames = BTreeMap::new();
        let told = told(&found(&results, &rust, &renames, ""));
        assert_eq!(
            (told.err.get(1..), told.code),
            (
                Some(
                    &[format!(
                        "Falsify couldn't read the titles of new tests in these files, so it \
                         can't check a control of them. Give each test a literal title:\n  {WEB}"
                    )][..]
                ),
                1
            )
        );
    }

    #[test]
    fn fails_a_web_test_that_doesn_t_pass_at_head_asking_no_control_of_it() {
        let results = [Judged {
            at_head: Some("expected 1 to be 2".to_owned()),
            ..Judged::new(t(WEB, "broken"), Outcome::Invalid)
        }];
        let rust = Judgement::default();
        let renames = BTreeMap::new();
        assert_eq!(
            told(&found(&results, &rust, &renames, "")),
            Told {
                out: vec![
                    "falsify: new tests run against the source at 0123456789ab".to_owned(),
                    format!("  INVALID  {WEB} › broken (doesn't pass at HEAD: expected 1 to be 2)"),
                ],
                err: vec![format!(
                    "\nReverting the change gave these web tests no verdict, and they don't pass \
                     at HEAD. Make each pass there; none needs a Control: line:\n  {WEB} › broken"
                )],
                code: 1,
            }
        );
    }

    #[test]
    fn asks_a_control_of_each_uncontrolled_test_as_falsify_can_check_it_and_a_rename_of_one_that_moved()
     {
        let unparsed = unparsed_in("b.test.ts");
        let results = [
            Judged::new(t("a.test.ts", "new"), Outcome::Invalid),
            Judged::new(t("a.test.ts", "moved"), Outcome::Invalid),
            Judged::new(t("b.test.ts", &unparsed), Outcome::Invalid),
            Judged {
                runs_binary: true,
                ..Judged::new(t("c.test.ts", "runs"), Outcome::Invalid)
            },
            Judged {
                runs_binary: true,
                ..Judged::new(t("c.test.ts", "named"), Outcome::Invalid)
            },
            Judged {
                rust: true,
                ..Judged::new(t("bazhen-x", "m::tests::t"), Outcome::Invalid)
            },
            Judged {
                rust: true,
                rename: true,
                ..Judged::new(t("bazhen-x", "tests::shared"), Outcome::Invalid)
            },
            Judged {
                rust: true,
                ..Judged::new(t("bazhen-x", "tests::held"), Outcome::Controlled)
            },
        ];
        let renames: BTreeMap<TestRef, String> = [(
            t("a.test.ts", "moved"),
            "Renamed: o.test.ts › moved -> a.test.ts › moved".to_owned(),
        )]
        .into();
        let rust = Judgement::default();
        // A line naming a test whose break falsify runs, one that runs a binary or a Rust test
        // too, doesn't control it.
        let messages = "Control: c.test.ts › named: x -> y\nControl: a.test.ts › new: x -> y\n\
                        Control: m::tests::t: x -> y\n";
        let unreverted = told(&Found {
            reverted: false,
            ..found(&results, &rust, &renames, messages)
        });
        assert_eq!(
            (unreverted.err, unreverted.code),
            (
                vec![
                    "\nNo mutant of the change showed these Rust tests can fail, and no control's \
                     break held for them, so each needs a control of its own: a commit on the \
                     branch whose message holds a ```diff block breaking code the test's crate \
                     compiles outside its tests, or a script at the top of scripts/ that code \
                     names, and a line naming the test by its full path. Falsify applies the \
                     break, and the test must pass at HEAD, fail twice under it on an assertion of \
                     its own, and pass again once it is undone:\n  Control: m::tests::t: <what \
                     you broke> -> <how it failed>"
                        .to_owned(),
                    "\nThese Rust tests' names keep them from running alone, so neither a mutant \
                     nor a control can judge them. Rename each, to a name no other test in its \
                     crate has, the base's included, made of letters, digits and _:\n  bazhen-x \
                     › tests::shared"
                        .to_owned(),
                    "\nThis branch adds tests but no source change to revert.".to_owned(),
                    "Each needs a control of its own: a commit on the branch whose message holds a \
                     ```diff block breaking the source the test imports, and a line naming the \
                     test by its file and title. Falsify applies the break, and the test must pass \
                     at HEAD and fail under it on an assertion of its own. A test written with \
                     .each or .for is named by its title as written, placeholders and all, not by \
                     one case's title, and every case must pass at HEAD and fail under the \
                     break:\n  Control: a.test.ts › new: <what you broke> -> <how it failed>"
                        .to_owned(),
                    "These run a Rust binary. Each needs a control of its own: a commit on the \
                     branch whose message holds a ```diff block breaking the source the test \
                     imports, or the Rust a binary it names is built from, and a line naming the \
                     test by its file and title. Falsify builds HEAD's binaries, and rebuilds \
                     those the break changes; the test must pass at HEAD and fail under the break \
                     on an assertion of its own:\n  Control: c.test.ts › runs: <what you broke> \
                     -> <how it failed>\n  Control: c.test.ts › named: <what you broke> -> <how \
                     it failed>"
                        .to_owned(),
                    "Falsify couldn't read the titles of new tests in these files, so it can't \
                     check a control of them. Give each test a literal title:\n  b.test.ts"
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
    fn asks_a_break_of_a_test_written_with_each_and_a_line_alone_of_the_corpus_it_can_t_read() {
        let unread = unparsed_in("scripts/standards-corpus.test.ts");
        let results = [
            Judged::new(t("a.test.ts", "each %s"), Outcome::Invalid),
            Judged {
                by_name: Some(ByName::UnreadCorpus),
                ..Judged::new(
                    t("scripts/standards-corpus.test.ts", &unread),
                    Outcome::Invalid,
                )
            },
            Judged {
                by_name: Some(ByName::UnreadCorpus),
                ..Judged::new(t("a.test.ts", "killed"), Outcome::Killed)
            },
        ];
        let rust = Judgement::default();
        let renames = BTreeMap::new();
        let told = told(&found(&results, &rust, &renames, ""));
        assert_eq!(
            (told.out, told.err, told.code),
            (
                [
                    "falsify: new tests run against the source at 0123456789ab",
                    "  INVALID  a.test.ts › each %s",
                    "  INVALID  scripts/standards-corpus.test.ts › <unparsed test in \
                     scripts/standards-corpus.test.ts> (needs a control: the base's corpus \
                     can't be read)",
                    "  KILLED   a.test.ts › killed",
                ]
                .map(str::to_owned)
                .to_vec(),
                vec![
                    "\nSome tests could not be judged by reverting (new symbols, tests unrelated to \
                     the source change, binaries the base doesn't build, unparsed titles, load \
                     errors, timeouts, or runs that left no report)."
                        .to_owned(),
                    "Each needs a control of its own: a commit on the branch whose message holds a \
                     ```diff block breaking the source the test imports, and a line naming the \
                     test by its file and title. Falsify applies the break, and the test must \
                     pass at HEAD and fail under it on an assertion of its own. A test written \
                     with .each or .for is named by its title as written, placeholders and all, \
                     not by one case's title, and every case must pass at HEAD and fail under the \
                     break:\n  Control: a.test.ts › each %s: <what you broke> -> <how it failed>"
                        .to_owned(),
                    "Falsify couldn't read the base's corpus, so it can't tell which cases are \
                     new, or run a break of them. Break the code by hand, confirm the new cases \
                     fail on their assertions, and record it in a commit message on the branch, \
                     naming the corpus's runner by its file:\n  Control: \
                     scripts/standards-corpus.test.ts › <the test's title>: <what you broke> -> \
                     <how it failed>"
                        .to_owned(),
                ],
                1
            )
        );
    }

    #[test]
    fn says_a_controlled_test_s_breaks_and_why_a_test_s_control_doesn_t_hold() {
        let results = [
            Judged {
                break_kind: Some(BreakKind::Control),
                broken_by: vec![(
                    "0123456789ab".to_owned(),
                    Some("expected 2 to be 1".to_owned()),
                )],
                ..Judged::new(t("a.test.ts", "controlled"), Outcome::Controlled)
            },
            Judged {
                break_kind: Some(BreakKind::Control),
                unheld: Some("it passes under the break in 0123456789ab".to_owned()),
                ..Judged::new(t("a.test.ts", "unheld"), Outcome::Invalid)
            },
        ];
        let rust = Judgement::default();
        let renames = BTreeMap::new();
        let told = told(&found(&results, &rust, &renames, ""));
        assert_eq!(
            (told.out, told.code),
            (
                [
                    "falsify: new tests run against the source at 0123456789ab",
                    "  CONTROLLED a.test.ts › controlled",
                    "           under the break in 0123456789ab: expected 2 to be 1",
                    "  INVALID  a.test.ts › unheld (its control doesn't hold: it passes under the \
                     break in 0123456789ab)",
                ]
                .map(str::to_owned)
                .to_vec(),
                1
            )
        );
    }

    #[test]
    fn fails_a_branch_with_a_line_naming_no_new_test_and_says_its_unused_controls_without_failing()
    {
        let results = [Judged::new(t("a.test.ts", "kills"), Outcome::Killed)];
        let rust = Judgement::default();
        let renames = BTreeMap::new();
        let strays = ["Control: a.test.ts › gone: x".to_owned()];
        let unused = ["a.test.ts › kills (KILLED)".to_owned()];
        let unused_only = told(&Found {
            unused: &unused,
            ..found(&results, &rust, &renames, "")
        });
        let stray = told(&Found {
            strays: &strays,
            ..found(&results, &rust, &renames, "")
        });
        assert_eq!(
            (
                unused_only.out.last().cloned(),
                unused_only.code,
                stray.err,
                stray.code
            ),
            (
                Some(
                    "falsify: these Control: lines name tests it judged without one, so their \
                     breaks didn't run:\n  a.test.ts › kills (KILLED)"
                        .to_owned()
                ),
                0,
                vec![
                    "\nThese lines name no new test, so nothing checks them. Name each test as \
                     falsify prints it:\n  Control: a.test.ts › gone: x"
                        .to_owned()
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
