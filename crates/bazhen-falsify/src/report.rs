//! What vitest says of a run, as the server reads it (`scripts/falsify-read.ts`) with the
//! reporter's own readers (`scripts/falsify-reporter.ts`): each test's result, judged, and what a
//! run or a listing left; read here into each judged test's verdict.

use serde::{Deserialize, Deserializer, de};

/// A judged test's verdict.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// It failed without the change: it depends on it.
    Killed,
    /// It passed without the change: it can't detect it.
    Survived,
    /// No verdict.
    Invalid,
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

    /// The report's one result for the test, or `None` when it has none or several.
    #[must_use]
    pub fn result_of(&self, file: &str, title: &str) -> Option<&Assertion> {
        let suite = self.suite(file)?;
        let mut matches = suite.tests.iter().filter(|a| a.title == title);
        let one = matches.next()?;
        matches.next().is_none().then_some(one)
    }

    /// Whether the report has one result for the test, and the test ran to an end.
    #[must_use]
    pub fn finished(&self, file: &str, title: &str) -> bool {
        self.result_of(file, title)
            .is_some_and(|t| t.status != UNFINISHED)
    }

    /// The test's verdict: its result's, and INVALID for no one result.
    #[must_use]
    pub fn classify(&self, file: &str, title: &str) -> Outcome {
        self.result_of(file, title)
            .map_or(Outcome::Invalid, |t| t.outcome)
    }

    /// The first line of what failed the test: its first failure message's, or, where it has
    /// none, its file's, as a file that fails to load has. `None` when neither says anything.
    #[must_use]
    pub fn failure_line(&self, file: &str, title: &str) -> Option<String> {
        self.result_of(file, title)
            .and_then(|t| t.failure_line.clone())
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
        }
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
                titles.map(|t| found.classify("a.test.ts", t)),
                titles.map(|t| found.finished("a.test.ts", t)),
                found.classify("c.test.ts", "passes"),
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
                found.failure_line("a.test.ts", "fails"),
                found.failure_line("a.test.ts", "passes"),
                found.failure_line("b.test.ts", "loads"),
                found.failure_line("b.test.ts", "absent"),
                found.failure_line("c.test.ts", "absent"),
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
