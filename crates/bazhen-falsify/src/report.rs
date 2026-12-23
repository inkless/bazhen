//! What vitest says of a run, as the server reads it (`scripts/falsify-read.ts`) with the
//! reporter's own readers (`scripts/falsify-reporter.ts`): each test's result, judged, and what a
//! run or a listing left; read here into each judged test's verdict.

use serde::{Deserialize, Deserializer, de};

use crate::guards::failed_on_own_assertion;

/// A judged test's verdict.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// It failed without the change: it depends on it.
    Killed,
    /// It passed without the change: it can't detect it.
    Survived,
    /// No verdict.
    Invalid,
    /// A web test with no verdict, passing at HEAD.
    Unjudged,
    /// It survived, and failed under each break its guards give it.
    Guarded,
    /// A Rust test a `Port:` commit added, passing unmutated.
    Ported,
    /// A base Rust test a `Moved:` trailer names, its source unchanged, passing unmutated.
    Moved,
    /// It had no verdict, and failed under each break its controls give it.
    Controlled,
}

impl Outcome {
    /// As falsify prints it.
    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            Self::Killed => "KILLED",
            Self::Survived => "SURVIVED",
            Self::Invalid => "INVALID",
            Self::Unjudged => "UNJUDGED",
            Self::Guarded => "GUARDED",
            Self::Ported => "PORTED",
            Self::Moved => "MOVED",
            Self::Controlled => "CONTROLLED",
        }
    }
}

/// A verdict the reader gives one result: `KILLED`, `SURVIVED` or `INVALID`, and no other.
fn result_outcome<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Outcome, D::Error> {
    match String::deserialize(deserializer)?.as_str() {
        "KILLED" => Ok(Outcome::Killed),
        "SURVIVED" => Ok(Outcome::Survived),
        "INVALID" => Ok(Outcome::Invalid),
        other => Err(de::Error::custom(format!("a result's outcome {other}"))),
    }
}

/// The status the reporter gives a collected test with no result: the JSON report's, for a test
/// still running.
pub const UNFINISHED: &str = "pending";

/// One test's result, as the reader judged it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Assertion {
    pub title: String,
    pub status: String,
    /// Its verdict by its own result: [`Outcome::Survived`], [`Outcome::Killed`] or
    /// [`Outcome::Invalid`].
    #[serde(deserialize_with = "result_outcome")]
    pub outcome: Outcome,
    /// The first line of its first failure message.
    pub failure_line: Option<String>,
    /// For each failure message from an `AssertionError`, the file of its stack's first frame
    /// outside node and `node_modules`.
    pub assertion_frames: Vec<Option<String>>,
    /// The line vitest places the call that made it at, when it places it.
    #[serde(default)]
    pub line: Option<u32>,
}

/// The lines, from 1, of a test call's `it`/`test` and of the `(` that takes its title, both
/// included: vitest places each result the call makes on one of them.
pub type Span = [u32; 2];

/// A test's results, one or more: each case of one written with `.each` or `.for`, or each
/// `describe.each` makes of it, or its one result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cases<'a>(Vec<&'a Assertion>);

impl Cases<'_> {
    /// Its verdict: KILLED when every case failed, INVALID when any has no pass or fail, and
    /// SURVIVED when any passed, as it then can't detect what that case covers.
    #[must_use]
    pub fn outcome(&self) -> Outcome {
        if self.0.iter().all(|a| a.outcome == Outcome::Killed) {
            Outcome::Killed
        } else if self.0.iter().any(|a| a.outcome == Outcome::Invalid) {
            Outcome::Invalid
        } else {
            Outcome::Survived
        }
    }

    /// Whether every case ran to an end.
    #[must_use]
    pub fn finished(&self) -> bool {
        self.0.iter().all(|a| a.status != UNFINISHED)
    }

    /// Whether every case passed.
    #[must_use]
    pub fn passed(&self) -> bool {
        self.0.iter().all(|a| a.status == "passed")
    }

    /// Whether every case failed on an assertion of its own, in `file`.
    #[must_use]
    pub fn on_own_assertions(&self, file: &str) -> bool {
        self.0
            .iter()
            .all(|a| failed_on_own_assertion(&a.assertion_frames, file))
    }

    /// The title of the first case that passed, of a test with more than one: the one to name
    /// when some failed.
    #[must_use]
    pub fn passing(&self) -> Option<&str> {
        if self.0.len() < 2 {
            return None;
        }
        self.0
            .iter()
            .find(|a| a.status == "passed")
            .map(|a| a.title.as_str())
    }

    /// The first line of the first failure message of the first case that gives the verdict its
    /// word: of one with no pass or fail when it is INVALID, else of one that didn't pass.
    #[must_use]
    pub fn failure_line(&self) -> Option<String> {
        let invalid = self.outcome() == Outcome::Invalid;
        self.0
            .iter()
            .find(|a| {
                if invalid {
                    a.outcome == Outcome::Invalid
                } else {
                    a.status != "passed"
                }
            })
            .and_then(|a| a.failure_line.clone())
    }
}

/// One test file's results, `name` its path, and the first line of why it failed to load.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Suite {
    pub name: String,
    pub message_line: Option<String>,
    pub tests: Vec<Assertion>,
}

/// A vitest JSON report, or what falsify's reporter recorded in its shape.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(transparent)]
pub struct Report {
    pub suites: Vec<Suite>,
}

/// A JSON file a command was to write: JSON, or that it is missing, can't be read (with the
/// error's code) or isn't JSON.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Written {
    Json,
    Missing,
    Unreadable(String),
    NotJson,
}

/// What one vitest run left: its report, whole when it is a vitest report, else what falsify's
/// reporter recorded of it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RunReport {
    pub written: Written,
    pub whole: Option<Report>,
    pub recorded: Report,
}

/// What a `vitest list --filesOnly --json=<file>` left: the test files it names by project, in
/// the order it first names each, or `None` when it isn't such a listing of the worktree.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Listing {
    pub written: Written,
    pub projects: Option<Vec<(String, Vec<String>)>>,
}

/// How a vitest run, or its listing, ended.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Ended {
    /// falsify stopped it at its cap.
    pub timed_out: bool,
    /// capped's line saying its memory cap ended the run.
    pub memory_cap: Option<String>,
    /// Why it couldn't start.
    pub error: Option<String>,
    /// The signal that ended it, by name.
    pub signal: Option<String>,
    /// Its exit code, when it exited.
    pub code: Option<i32>,
}

/// Why a vitest run, or its listing, left nothing falsify can use: how it ended when that wasn't
/// an exit of its own with code 0, else what is wrong with what it wrote. A run that times out
/// ends by falsify's signal, so its cap is named rather than that signal.
#[must_use]
pub fn no_output_reason(ended: &Ended, written: &Written, noun: &str, cap_ms: u64) -> String {
    if ended.timed_out {
        return format!(
            "it timed out after {} s, falsify's cap on one vitest run",
            crate::rust_half::seconds(cap_ms)
        );
    }
    if let Some(line) = &ended.memory_cap {
        return format!("its memory cap ended it ({line})");
    }
    if let Some(error) = &ended.error {
        return format!("it couldn't start: {error}");
    }
    if let Some(signal) = &ended.signal {
        return format!("it was stopped by {signal}");
    }
    match (ended.code, written) {
        (Some(code), _) if code != 0 => format!("it exited with code {code}"),
        (_, Written::Missing) => format!("it wrote no {noun}"),
        (_, Written::Unreadable(code)) => format!("its {noun} couldn't be read ({code})"),
        (_, Written::NotJson) => format!("its {noun} isn't JSON"),
        (_, Written::Json) => format!("its {noun} isn't a vitest {noun}"),
    }
}

impl Report {
    fn suite(&self, file: &str) -> Option<&Suite> {
        self.suites.iter().find(|s| s.name.ends_with(file))
    }

    /// The report's results of the test whose calls span `spans`: those it places on a line one
    /// of them covers. With none, or no spans, its one result under `title`, placed nowhere when it
    /// has spans; `None` when it has none or several, since several can't be told apart.
    #[must_use]
    pub fn cases(&self, file: &str, title: &str, spans: &[Span]) -> Option<Cases<'_>> {
        let suite = self.suite(file)?;
        let covered = |line: u32| spans.iter().any(|[from, to]| (*from..=*to).contains(&line));
        let placed: Vec<&Assertion> = suite
            .tests
            .iter()
            .filter(|a| a.line.is_some_and(covered))
            .collect();
        if !placed.is_empty() {
            return Some(Cases(placed));
        }
        let mut matches = suite
            .tests
            .iter()
            .filter(|a| a.title == title && (spans.is_empty() || a.line.is_none()));
        let one = matches.next()?;
        matches.next().is_none().then(|| Cases(vec![one]))
    }

    /// Whether the report has results of `file`, and every one passed.
    #[must_use]
    pub fn file_passed(&self, file: &str) -> bool {
        self.suite(file)
            .is_some_and(|s| !s.tests.is_empty() && s.tests.iter().all(|a| a.status == "passed"))
    }

    /// Whether the report has results of the test, and each ran to an end.
    #[must_use]
    pub fn finished(&self, file: &str, title: &str, spans: &[Span]) -> bool {
        self.cases(file, title, spans).is_some_and(|c| c.finished())
    }

    /// The test's verdict: its cases' ([`Cases::outcome`]), and INVALID for none.
    #[must_use]
    pub fn classify(&self, file: &str, title: &str, spans: &[Span]) -> Outcome {
        self.cases(file, title, spans)
            .map_or(Outcome::Invalid, |c| c.outcome())
    }

    /// The first line of what failed the test: its cases' first failure message's, or, where they
    /// have none, its file's, as a file that fails to load has. `None` when neither says anything.
    #[must_use]
    pub fn failure_line(&self, file: &str, title: &str, spans: &[Span]) -> Option<String> {
        self.cases(file, title, spans)
            .and_then(|c| c.failure_line())
            .or_else(|| self.suite(file).and_then(|s| s.message_line.clone()))
    }

    /// The results of the runs one after the other, the earlier's suites first.
    pub fn extend(&mut self, other: Self) {
        self.suites.extend(other.suites);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn result(title: &str, status: &str, outcome: Outcome, line: Option<&str>) -> Assertion {
        Assertion {
            title: title.to_owned(),
            status: status.to_owned(),
            outcome,
            failure_line: line.map(str::to_owned),
            assertion_frames: Vec::new(),
            line: None,
        }
    }

    /// A result vitest placed on `line`, failed on an assertion in `frame` when it has one.
    fn placed(title: &str, line: u32, outcome: Outcome, frame: Option<&str>) -> Assertion {
        let status = match outcome {
            Outcome::Survived => "passed",
            Outcome::Killed => "failed",
            _ => UNFINISHED,
        };
        Assertion {
            line: Some(line),
            assertion_frames: frame.map_or_default(|f| vec![Some(f.to_owned())]),
            ..result(title, status, outcome, frame.map(|_| "AssertionError: no"))
        }
    }

    #[test]
    fn judges_a_test_by_every_result_on_the_lines_its_calls_span_and_one_placed_nowhere_by_title() {
        let own = Some("/w/a.test.ts");
        let report = Report {
            suites: vec![Suite {
                name: "/w/a.test.ts".to_owned(),
                message_line: None,
                tests: vec![
                    placed("each 1", 3, Outcome::Killed, own),
                    placed("each 2", 4, Outcome::Killed, own),
                    placed("mixed 1", 6, Outcome::Killed, own),
                    placed("mixed 2", 6, Outcome::Survived, None),
                    placed("twice", 8, Outcome::Survived, None),
                    placed("twice", 9, Outcome::Survived, None),
                    placed("elsewhere 1", 11, Outcome::Killed, Some("/w/helper.ts")),
                    placed("elsewhere 2", 11, Outcome::Killed, own),
                    placed("running 1", 13, Outcome::Killed, own),
                    Assertion {
                        failure_line: Some("Error: Test timed out".to_owned()),
                        ..placed("running 2", 13, Outcome::Invalid, None)
                    },
                    placed("stray", 20, Outcome::Survived, None),
                    result("lone", "passed", Outcome::Survived, None),
                ],
            }],
        };
        let file = "a.test.ts";
        let tests: [(&str, &[Span]); 9] = [
            ("each %s", &[[3, 4]]),
            ("each 1", &[]),
            ("mixed %s", &[[5, 6]]),
            ("twice", &[[8, 8], [9, 9]]),
            ("twice", &[]),
            ("elsewhere %s", &[[11, 11]]),
            ("running %s", &[[13, 13]]),
            ("stray", &[[30, 30]]),
            ("lone", &[[40, 40]]),
        ];
        let seen = tests.map(|(title, spans)| {
            report.cases(file, title, spans).map(|c| {
                (
                    c.0.len(),
                    c.outcome(),
                    c.passed(),
                    c.finished(),
                    c.on_own_assertions(file),
                    c.passing().map(str::to_owned),
                    c.failure_line(),
                )
            })
        });
        let no = || Some("AssertionError: no".to_owned());
        let mixed = Some("mixed 2".to_owned());
        assert_eq!(
            seen,
            [
                Some((2, Outcome::Killed, false, true, true, None, no())),
                Some((1, Outcome::Killed, false, true, true, None, no())),
                Some((2, Outcome::Survived, false, true, false, mixed, no())),
                Some((
                    2,
                    Outcome::Survived,
                    true,
                    true,
                    false,
                    Some("twice".to_owned()),
                    None
                )),
                None,
                Some((2, Outcome::Killed, false, true, false, None, no())),
                Some((
                    2,
                    Outcome::Invalid,
                    false,
                    false,
                    false,
                    None,
                    Some("Error: Test timed out".to_owned())
                )),
                None,
                Some((1, Outcome::Survived, true, true, false, None, None)),
            ]
        );
    }

    fn found() -> Report {
        Report {
            suites: vec![
                Suite {
                    name: "/w/a.test.ts".to_owned(),
                    message_line: None,
                    tests: vec![
                        result("passes", "passed", Outcome::Survived, None),
                        result("fails", "failed", Outcome::Killed, Some("expected 1")),
                        result("twice", "passed", Outcome::Survived, None),
                        result("twice", "passed", Outcome::Survived, None),
                        result("running", UNFINISHED, Outcome::Invalid, None),
                    ],
                },
                Suite {
                    name: "/w/b.test.ts".to_owned(),
                    message_line: Some("SyntaxError: Unexpected token".to_owned()),
                    tests: vec![result("loads", "failed", Outcome::Killed, None)],
                },
            ],
        }
    }

    #[test]
    fn judges_a_test_by_its_one_result_and_one_with_none_or_several_invalid() {
        let found = found();
        let titles = ["passes", "fails", "twice", "absent", "running"];
        assert_eq!(
            (
                titles.map(|t| found.classify("a.test.ts", t, &[])),
                titles.map(|t| found.finished("a.test.ts", t, &[])),
                found.classify("c.test.ts", "passes", &[]),
            ),
            (
                [
                    Outcome::Survived,
                    Outcome::Killed,
                    Outcome::Invalid,
                    Outcome::Invalid,
                    Outcome::Invalid,
                ],
                [true, true, false, false, false],
                Outcome::Invalid,
            )
        );
    }

    #[test]
    fn gives_the_first_line_of_what_failed_a_test_or_else_its_file() {
        let found = found();
        assert_eq!(
            [
                found.failure_line("a.test.ts", "fails", &[]),
                found.failure_line("a.test.ts", "passes", &[]),
                found.failure_line("b.test.ts", "loads", &[]),
                found.failure_line("b.test.ts", "absent", &[]),
                found.failure_line("c.test.ts", "absent", &[]),
            ],
            [
                Some("expected 1".to_owned()),
                None,
                Some("SyntaxError: Unexpected token".to_owned()),
                Some("SyntaxError: Unexpected token".to_owned()),
                None,
            ]
        );
    }

    #[test]
    fn says_why_a_run_left_nothing_to_use_its_end_first() {
        let ended = |code| Ended {
            code: Some(code),
            ..Ended::default()
        };
        let json = Written::Json;
        let why = |e: &Ended, w: &Written| no_output_reason(e, w, "report", 300_000);
        assert_eq!(
            [
                why(
                    &Ended {
                        timed_out: true,
                        signal: Some("SIGTERM".into()),
                        ..Ended::default()
                    },
                    &json
                ),
                why(
                    &Ended {
                        memory_cap: Some(
                            "capped: stopped the run at the 8.0 GiB memory cap".into()
                        ),
                        code: Some(137),
                        ..Ended::default()
                    },
                    &json
                ),
                why(
                    &Ended {
                        error: Some("spawn pnpm ENOENT".into()),
                        ..Ended::default()
                    },
                    &json
                ),
                why(
                    &Ended {
                        signal: Some("SIGKILL".into()),
                        ..Ended::default()
                    },
                    &json
                ),
                why(&ended(1), &Written::Missing),
                why(&ended(0), &Written::Missing),
                why(&ended(0), &Written::Unreadable("EACCES".into())),
                why(&ended(0), &Written::NotJson),
                no_output_reason(&ended(0), &json, "listing", 1),
            ],
            [
                "it timed out after 300 s, falsify's cap on one vitest run",
                "its memory cap ended it (capped: stopped the run at the 8.0 GiB memory cap)",
                "it couldn't start: spawn pnpm ENOENT",
                "it was stopped by SIGKILL",
                "it exited with code 1",
                "it wrote no report",
                "its report couldn't be read (EACCES)",
                "its report isn't JSON",
                "its listing isn't a vitest listing",
            ]
        );
    }
}
