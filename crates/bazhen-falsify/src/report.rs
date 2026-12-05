//! What vitest says of a run: its JSON report, what falsify's reporter
//! (`scripts/falsify-reporter.ts`) recorded of a run that left none, and its file listing, read
//! into each judged test's verdict.

use std::collections::HashMap;
use std::io;
use std::path::Path;

use rustix::io::Errno;

use serde_json::Value;

use crate::text::{
    BadPattern, clipped, is_js_space, js_trim, lone_surrogates_replaced, printable_lines,
};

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
            Self::Controlled => "CONTROLLED",
        }
    }
}

/// The status the reporter gives a collected test with no result: the JSON report's, for a test
/// still running.
pub const UNFINISHED: &str = "pending";

/// One test's result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Assertion {
    pub title: String,
    pub status: String,
    pub failure_messages: Vec<String>,
}

/// One test file's results, `name` its path, and `message` why it failed to load.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Suite {
    pub name: String,
    pub message: Option<String>,
    pub tests: Vec<Assertion>,
}

/// A vitest JSON report, or what falsify's reporter recorded in its shape.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Report {
    pub suites: Vec<Suite>,
}

fn strings(value: Option<&Value>) -> Option<Vec<String>> {
    value?
        .as_array()?
        .iter()
        .map(|s| s.as_str().map(str::to_owned))
        .collect()
}

/// `value` as a vitest JSON report: `testResults`, each with a `name` and `assertionResults` of
/// a title, a status and failure messages. `None` for anything else.
#[must_use]
pub fn report_of(value: &Value) -> Option<Report> {
    let suites = value.get("testResults")?.as_array()?;
    let suites = suites
        .iter()
        .map(|suite| {
            let tests = suite.get("assertionResults")?.as_array()?;
            Some(Suite {
                name: suite.get("name")?.as_str()?.to_owned(),
                message: suite
                    .get("message")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
                tests: tests
                    .iter()
                    .map(|t| {
                        Some(Assertion {
                            title: t.get("title")?.as_str()?.to_owned(),
                            status: t.get("status")?.as_str()?.to_owned(),
                            failure_messages: strings(t.get("failureMessages"))?,
                        })
                    })
                    .collect::<Option<_>>()?,
            })
        })
        .collect::<Option<_>>()?;
    Some(Report { suites })
}

/// One line the reporter wrote.
enum Line {
    Collected {
        file: String,
        tests: Vec<(String, String)>,
    },
    Result {
        file: String,
        id: String,
        status: String,
        failure_messages: Vec<String>,
    },
    Ended {
        file: String,
        message: String,
    },
}

fn line_of(text: &str) -> Option<Line> {
    let value: Value = serde_json::from_str(&lone_surrogates_replaced(text)).ok()?;
    let text = |key: &str| value.get(key).and_then(Value::as_str).map(str::to_owned);
    let file = text("file")?;
    match value.get("kind").and_then(Value::as_str)? {
        "collected" => {
            let tests = value
                .get("tests")?
                .as_array()?
                .iter()
                .map(|t| {
                    let id = t.get("id")?.as_str()?.to_owned();
                    Some((id, t.get("title")?.as_str()?.to_owned()))
                })
                .collect::<Option<_>>()?;
            Some(Line::Collected { file, tests })
        }
        "result" => Some(Line::Result {
            file,
            id: text("id")?,
            status: text("status")?,
            failure_messages: strings(value.get("failureMessages"))?,
        }),
        "ended" => Some(Line::Ended {
            file,
            message: text("message")?,
        }),
        _ => None,
    }
}

/// What a run's reporter lines say, as a vitest JSON report. Only lines ended by a newline count:
/// a run killed mid-write leaves its last one cut short. A collected test with no result is
/// [`UNFINISHED`], and every collected test is kept, so a title two tests share still matches
/// none. A result for a test no collected line names is dropped.
#[must_use]
pub fn partial_report(text: &str) -> Report {
    let mut suites: Vec<Suite> = Vec::new();
    let mut by_id: HashMap<String, (usize, usize)> = HashMap::new();
    let suite_of = |suites: &mut Vec<Suite>, file: &str| -> usize {
        if let Some(at) = suites.iter().position(|s| s.name == file) {
            return at;
        }
        suites.push(Suite {
            name: file.to_owned(),
            message: Some(String::new()),
            tests: Vec::new(),
        });
        suites.len() - 1
    };
    let complete = text
        .rfind('\n')
        .map_or("", |end| text.get(..=end).unwrap_or_default());
    for raw in complete.split('\n') {
        match line_of(raw) {
            Some(Line::Collected { file, tests }) => {
                let at = suite_of(&mut suites, &file);
                if let Some(suite) = suites.get_mut(at) {
                    for (id, title) in tests {
                        by_id.insert(id, (at, suite.tests.len()));
                        suite.tests.push(Assertion {
                            title,
                            status: UNFINISHED.to_owned(),
                            failure_messages: Vec::new(),
                        });
                    }
                }
            }
            Some(Line::Result {
                file,
                id,
                status,
                failure_messages,
            }) => {
                let Some(&(at, index)) = by_id.get(&id) else {
                    continue;
                };
                let Some(suite) = suites.get_mut(at).filter(|s| s.name == file) else {
                    continue;
                };
                if let Some(test) = suite.tests.get_mut(index) {
                    test.status = status;
                    test.failure_messages = failure_messages;
                }
            }
            Some(Line::Ended { file, message }) => {
                let at = suite_of(&mut suites, &file);
                if let Some(suite) = suites.get_mut(at) {
                    suite.message = Some(message);
                }
            }
            None => {}
        }
    }
    Report { suites }
}

/// A JSON file a command was to write: what it holds, or that it is missing, can't be read (with
/// the error's code) or isn't JSON.
#[derive(Debug, Clone, PartialEq)]
pub enum Written {
    Json(Value),
    Missing,
    Unreadable(String),
    NotJson,
}

/// What the JSON file at `path` holds. A file that isn't UTF-8 isn't JSON here, where node would
/// read it with U+FFFD in place of each bad byte; vitest writes UTF-8.
#[must_use]
pub fn read_written(path: &Path) -> Written {
    match std::fs::read(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Written::Missing,
        Err(error) => Written::Unreadable(error_code(&error)),
        Ok(bytes) => String::from_utf8(bytes).map_or(Written::NotJson, |text| written_of(&text)),
    }
}

/// An error reading a file, by its code as node names it (`EISDIR`); one reading a file
/// seldom gives, as Rust says it.
fn error_code(error: &io::Error) -> String {
    let codes = [
        (Errno::ISDIR, "EISDIR"),
        (Errno::ACCESS, "EACCES"),
        (Errno::PERM, "EPERM"),
        (Errno::NOTDIR, "ENOTDIR"),
        (Errno::NOENT, "ENOENT"),
        (Errno::LOOP, "ELOOP"),
        (Errno::NAMETOOLONG, "ENAMETOOLONG"),
        (Errno::IO, "EIO"),
        (Errno::MFILE, "EMFILE"),
        (Errno::NFILE, "ENFILE"),
        (Errno::NOMEM, "ENOMEM"),
    ];
    error
        .raw_os_error()
        .map(Errno::from_raw_os_error)
        .and_then(|errno| codes.iter().find(|(e, _)| *e == errno))
        .map_or_else(|| error.to_string(), |(_, code)| (*code).to_owned())
}

/// What the text of a JSON file holds, a lone surrogate JavaScript wrote read as U+FFFD
/// ([`lone_surrogates_replaced`]).
fn written_of(text: &str) -> Written {
    serde_json::from_str(&lone_surrogates_replaced(text)).map_or(Written::NotJson, Written::Json)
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
        (_, Written::Json(_)) => format!("its {noun} isn't a vitest {noun}"),
    }
}

/// The test files a `vitest list --filesOnly --json=<file>` listing names, by the project each
/// runs in, in the order the listing first names each project, relative to whichever of `roots`
/// (the worktree, and its real path) holds them. `None` for anything that isn't such a listing,
/// or names a file outside them.
#[must_use]
pub fn projects_of(listing: &Value, roots: &[&str]) -> Option<Vec<(String, Vec<String>)>> {
    let mut projects: Vec<(String, Vec<String>)> = Vec::new();
    for listed in listing.as_array()? {
        let file = listed.get("file")?.as_str()?;
        let project = listed.get("projectName")?.as_str()?;
        let relative = roots.iter().find_map(|root| {
            file.strip_prefix(root)
                .and_then(|rest| rest.strip_prefix('/'))
        })?;
        match projects.iter_mut().find(|(name, _)| name == project) {
            Some((_, files)) => files.push(relative.to_owned()),
            None => projects.push((project.to_owned(), vec![relative.to_owned()])),
        }
    }
    Some(projects)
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

    /// The test's verdict: SURVIVED when it passed, KILLED when it failed but for a timeout, and
    /// INVALID for a timeout, a skip, or no one result.
    #[must_use]
    pub fn classify(&self, file: &str, title: &str) -> Outcome {
        let Some(test) = self.result_of(file, title) else {
            return Outcome::Invalid;
        };
        if test.status == "passed" {
            return Outcome::Survived;
        }
        if test
            .failure_messages
            .iter()
            .any(|m| m.contains("Test timed out"))
        {
            return Outcome::Invalid;
        }
        if test.status == "failed" {
            Outcome::Killed
        } else {
            Outcome::Invalid
        }
    }

    /// The first line of what failed the test: its first failure message's, or, where it has
    /// none, its file's, as a file that fails to load has. `None` when neither says anything.
    ///
    /// # Errors
    ///
    /// The terminal escapes' pattern didn't build.
    pub fn failure_line(&self, file: &str, title: &str) -> Result<Option<String>, BadPattern> {
        let first = self
            .result_of(file, title)
            .and_then(|t| t.failure_messages.first());
        let loaded = self.suite(file).and_then(|s| s.message.as_ref());
        for message in [first, loaded] {
            let lines = printable_lines(message.map_or("", String::as_str))?;
            if let Some(line) = lines.iter().map(|l| js_trim(l)).find(|l| !l.is_empty()) {
                return Ok(Some(clipped(line)));
            }
        }
        Ok(None)
    }

    /// The results of the runs one after the other, the earlier's suites first.
    pub fn extend(&mut self, other: Self) {
        self.suites.extend(other.suites);
    }
}

/// The file a stack's line is at: `at name (path:line:col)`, `at path:line:col`, either maybe
/// `async`, the path maybe a file URL, kept as written. `None` for a line that isn't a frame or
/// has no place, as `at async Promise.all (index 0)`.
#[must_use]
pub fn frame_path(line: &str) -> Option<&str> {
    let frame = line
        .trim_start_matches(is_js_space)
        .strip_prefix("at ")?
        .trim_end_matches(is_js_space);
    if frame.is_empty() || frame.contains(['\r', '\u{2028}', '\u{2029}']) {
        return None;
    }
    let parenthesized = frame
        .strip_suffix(')')
        .and_then(|open| open.rsplit_once('('))
        .map(|(_, inside)| inside)
        .filter(|inside| !inside.contains(['(', ')']));
    let place = parenthesized.unwrap_or_else(|| frame.strip_prefix("async ").unwrap_or(frame));
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let (rest, col) = place.rsplit_once(':')?;
    let (path, line) = rest.rsplit_once(':')?;
    (digits(col) && digits(line) && !path.is_empty()).then_some(path)
}

/// Whether a failure message failed in the test file itself: the first frame of its stack outside
/// node and `node_modules` is `file`'s, as an `expect` in the test's body is. A throw from a
/// helper, as a daemon that never started or a wait that gave up, isn't.
#[must_use]
pub fn failed_in_test(message: &str, file: &str) -> bool {
    message
        .split('\n')
        .filter_map(frame_path)
        .find(|path| !path.starts_with("node:") && !path.contains("/node_modules/"))
        .is_some_and(|own| own == file || own.ends_with(&format!("/{file}")))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn names_a_report_it_can_t_read_by_its_error_s_code_as_node_does() -> io::Result<()> {
        let dir = std::env::temp_dir().join(format!("bz-falsify-report-{}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        let read = read_written(&dir);
        std::fs::remove_dir(&dir)?;
        assert_eq!(
            (
                read,
                error_code(&io::Error::from_raw_os_error(13)),
                error_code(&io::Error::other("odd")),
            ),
            (
                Written::Unreadable("EISDIR".to_owned()),
                "EACCES".to_owned(),
                "odd".to_owned(),
            )
        );
        Ok(())
    }

    fn report(value: &Value) -> Report {
        report_of(value).unwrap_or_default()
    }

    fn suite(name: &str, tests: &[(&str, &str, &[&str])]) -> Value {
        json!({
            "name": name,
            "assertionResults": tests
                .iter()
                .map(|(title, status, failures)| json!({
                    "title": title, "status": status, "failureMessages": failures,
                }))
                .collect::<Vec<_>>(),
        })
    }

    #[test]
    fn classifies_a_pass_as_survived_a_fail_as_killed_and_anything_else_as_invalid() {
        let found = report(&json!({ "testResults": [suite("/w/a.test.ts", &[
            ("passes", "passed", &[]),
            ("fails", "failed", &["AssertionError: x"]),
            ("times out", "failed", &["Error: Test timed out in 5000ms."]),
            ("skipped", "skipped", &[]),
            ("twice", "passed", &[]),
            ("twice", "passed", &[]),
            ("running", UNFINISHED, &[]),
        ])]}));
        let titles = [
            "passes",
            "fails",
            "times out",
            "skipped",
            "twice",
            "absent",
            "running",
        ];
        assert_eq!(
            (
                titles.map(|t| found.classify("a.test.ts", t)),
                titles.map(|t| found.finished("a.test.ts", t)),
                found.classify("b.test.ts", "passes"),
            ),
            (
                [
                    Outcome::Survived,
                    Outcome::Killed,
                    Outcome::Invalid,
                    Outcome::Invalid,
                    Outcome::Invalid,
                    Outcome::Invalid,
                    Outcome::Invalid,
                ],
                [true, true, true, true, false, false, false],
                Outcome::Invalid,
            )
        );
    }

    #[test]
    fn reads_only_a_report_of_suites_and_their_results() {
        let not = [
            json!([]),
            json!({}),
            json!({ "testResults": {} }),
            json!({ "testResults": [{ "name": "a" }] }),
            json!({ "testResults": [{ "name": 1, "assertionResults": [] }] }),
            json!({ "testResults": [suite("a", &[("t", "passed", &[])])
                .as_object()
                .map(|s| { let mut s = s.clone(); s.insert("assertionResults".into(), json!([{ "title": "t", "status": "passed" }])); s })] }),
        ];
        assert_eq!(
            (
                not.iter().filter(|v| report_of(v).is_some()).count(),
                report_of(&json!({ "testResults": [] })),
            ),
            (0, Some(Report::default()))
        );
    }

    #[test]
    fn reads_a_lone_surrogate_javascript_wrote_as_a_replacement_character() {
        let written = |text: &str| match written_of(text) {
            Written::Json(value) => report_of(&value),
            _ => None,
        };
        let title = |found: Option<Report>| {
            found.and_then(|r| {
                r.suites
                    .first()
                    .and_then(|s| s.tests.first())
                    .map(|t| (t.title.clone(), t.failure_messages.clone()))
            })
        };
        let line = concat!(
            r#"{"kind":"collected","file":"/w/a.test.ts","tests":[{"id":"1","title":"t\ud800"}]}"#,
            "\n",
            r#"{"kind":"result","file":"/w/a.test.ts","id":"1","status":"failed","failureMessages":["\udc00 no"]}"#,
            "\n",
        );
        assert_eq!(
            [
                title(written(
                    r#"{"testResults":[{"name":"/w/a.test.ts","assertionResults":[{"title":"t\ud800","status":"failed","failureMessages":["\udc00 no"]}]}]}"#
                )),
                title(Some(partial_report(line))),
            ],
            [
                Some(("t\u{fffd}".to_owned(), vec!["\u{fffd} no".to_owned()])),
                Some(("t\u{fffd}".to_owned(), vec!["\u{fffd} no".to_owned()])),
            ]
        );
    }

    #[test]
    fn gives_the_first_line_of_what_failed_a_test_or_its_file() -> Result<(), BadPattern> {
        let found = report(&json!({ "testResults": [
            suite("/w/a.test.ts", &[
                ("fails", "failed", &["\n  \u{1b}[31mAssertionError: expected 1 to be 2\u{1b}[39m\r\n    at a.test.ts:3:5"]),
                ("bare", "failed", &[]),
            ]),
            { "name": "/w/b.test.ts", "message": "\nSyntaxError: Unexpected token\nmore", "assertionResults": [] },
        ]}));
        assert_eq!(
            [
                found.failure_line("a.test.ts", "fails")?,
                found.failure_line("a.test.ts", "bare")?,
                found.failure_line("b.test.ts", "loads")?,
                found.failure_line("c.test.ts", "absent")?,
            ],
            [
                Some("AssertionError: expected 1 to be 2".to_owned()),
                None,
                Some("SyntaxError: Unexpected token".to_owned()),
                None,
            ]
        );
        Ok(())
    }

    #[test]
    fn reads_what_the_reporter_recorded_of_a_stopped_run_as_a_report() {
        let file = "/w/a.test.ts";
        let lines = [
            json!({ "kind": "collected", "file": file, "tests": [
                { "id": "c", "title": "caps" }, { "id": "h", "title": "hangs" }, { "id": "d", "title": "done" },
            ]}),
            json!({ "kind": "result", "file": file, "id": "c", "status": "failed", "failureMessages": ["AssertionError: no"] }),
            json!({ "kind": "result", "file": "/w/other.test.ts", "id": "d", "status": "passed", "failureMessages": [] }),
            json!({ "kind": "result", "file": file, "id": "unknown", "status": "passed", "failureMessages": [] }),
            json!({ "kind": "ended", "file": "/w/b.test.ts", "message": "failed to load" }),
        ];
        let mut text = String::new();
        for line in &lines {
            text.push_str(&line.to_string());
            text.push('\n');
        }
        text.push_str("not json\n");
        text.push_str(r#"{"kind":"result","file":"/w/a.test.ts","id":"h","status":"pass"#);
        let found = partial_report(&text);
        assert_eq!(
            found,
            Report {
                suites: vec![
                    Suite {
                        name: file.to_owned(),
                        message: Some(String::new()),
                        tests: vec![
                            Assertion {
                                title: "caps".to_owned(),
                                status: "failed".to_owned(),
                                failure_messages: vec!["AssertionError: no".to_owned()],
                            },
                            Assertion {
                                title: "hangs".to_owned(),
                                status: UNFINISHED.to_owned(),
                                failure_messages: vec![],
                            },
                            Assertion {
                                title: "done".to_owned(),
                                status: UNFINISHED.to_owned(),
                                failure_messages: vec![],
                            },
                        ],
                    },
                    Suite {
                        name: "/w/b.test.ts".to_owned(),
                        message: Some("failed to load".to_owned()),
                        tests: vec![],
                    },
                ],
            }
        );
    }

    #[test]
    fn says_why_a_run_left_nothing_to_use_its_end_first() {
        let ended = |code| Ended {
            code: Some(code),
            ..Ended::default()
        };
        let json = Written::Json(json!({}));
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

    #[test]
    fn names_each_project_s_files_from_the_worktree_and_refuses_any_other() {
        let listing = json!([
            { "file": "/w/a.test.ts", "projectName": "unit" },
            { "file": "/real/w/tests/api/b.test.ts", "projectName": "api" },
            { "file": "/w/c.test.ts", "projectName": "unit" },
        ]);
        let roots = ["/w", "/real/w"];
        assert_eq!(
            [
                projects_of(&listing, &roots),
                projects_of(
                    &json!([{ "file": "/x/a.test.ts", "projectName": "unit" }]),
                    &roots
                ),
                projects_of(&json!([{ "file": "/w/a.test.ts" }]), &roots),
                projects_of(&json!({}), &roots),
                projects_of(
                    &json!([{ "file": "/wx/a.test.ts", "projectName": "unit" }]),
                    &roots
                ),
            ],
            [
                Some(vec![
                    (
                        "unit".to_owned(),
                        vec!["a.test.ts".to_owned(), "c.test.ts".to_owned()]
                    ),
                    ("api".to_owned(), vec!["tests/api/b.test.ts".to_owned()]),
                ]),
                None,
                None,
                None,
                None,
            ]
        );
    }

    #[test]
    fn finds_the_file_of_a_stack_s_first_frame_outside_node() {
        assert_eq!(
            [
                frame_path("    at Object.<anonymous> (/w/a.test.ts:3:5)"),
                frame_path("    at async /w/b.test.ts:10:1"),
                frame_path("    at file:///w/c.test.ts:1:2"),
                frame_path("    at async Promise.all (index 0)"),
                frame_path("AssertionError: x"),
                frame_path("    at f (/w/d (copy).test.ts:1:2)"),
            ],
            [
                Some("/w/a.test.ts"),
                Some("/w/b.test.ts"),
                Some("file:///w/c.test.ts"),
                None,
                None,
                None,
            ]
        );
        let message = |first: &str| {
            format!(
                "AssertionError: x\n    at node:internal/x:1:1\n    at /w/node_modules/vitest/x.js:1:1\n{first}\n    at /w/a.test.ts:9:9"
            )
        };
        assert_eq!(
            [
                failed_in_test(&message("    at /w/a.test.ts:3:5"), "a.test.ts"),
                failed_in_test(&message("    at /w/helper.ts:3:5"), "a.test.ts"),
                failed_in_test(&message("    at /w/xa.test.ts:3:5"), "a.test.ts"),
                failed_in_test("AssertionError: x", "a.test.ts"),
            ],
            [true, false, false, false]
        );
    }
}
