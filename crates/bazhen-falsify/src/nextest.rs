//! What falsify reads from nextest: the tests a tree has, which of them a branch adds, and each
//! test's result in a run.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use serde_json::{Map, Value};

use crate::Unreadable;

/// A Rust test: its target (a crate's library and binaries share one, its name; an integration
/// test's is `crate::file`) and its full path.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct RustTest {
    pub target: String,
    pub path: String,
}

impl RustTest {
    /// `<target> <path>`, as results name a test.
    #[must_use]
    pub fn key(&self) -> String {
        format!("{} {}", self.target, self.path)
    }
}

fn suites(report: &Value) -> Result<&Map<String, Value>, Unreadable> {
    report
        .get("rust-suites")
        .and_then(Value::as_object)
        .ok_or_else(|| Unreadable::NotListReport("no rust-suites".to_owned()))
}

/// The target a binary's tests are named by: its id less any `::bin/<name>`.
fn target_of(binary: &str) -> &str {
    binary
        .find("::bin/")
        .map_or(binary, |at| binary.get(..at).unwrap_or(binary))
}

/// Each test in a `cargo nextest list --message-format json` report, as `<target> <path>`.
///
/// # Errors
///
/// Anything that isn't such a report, so a list that went wrong is never read as empty.
pub fn rust_test_ids(report: &Value) -> Result<Vec<String>, Unreadable> {
    Ok(testcases(report)?.into_iter().map(|(id, _)| id).collect())
}

/// Each test in a list report as `<target> <path>`, with what the report says of it.
fn testcases(report: &Value) -> Result<Vec<(String, &Value)>, Unreadable> {
    let mut found = Vec::new();
    for (binary, suite) in suites(report)? {
        let cases = suite
            .get("testcases")
            .and_then(Value::as_object)
            .ok_or_else(|| Unreadable::NotListReport(format!("{binary} has no testcases")))?;
        let target = target_of(binary);
        found.extend(
            cases
                .iter()
                .map(|(name, case)| (format!("{target} {name}"), case)),
        );
    }
    Ok(found)
}

/// Each test of a list report, as `<target> <path>`, that the profile's default filter leaves
/// out, so no run of that profile runs it. The report is a listing with `--run-ignored all`, as
/// falsify's runs have it: without it an ignored test the filter leaves out is said to be left out
/// as ignored, which is a reason nextest gives ahead of the filter.
///
/// # Errors
///
/// A report that isn't a list report, or a test it says nothing falsify reads of whether it
/// runs: no `filter-match`, or one that leaves the test out for any reason but the default filter.
pub fn left_out_ids(report: &Value) -> Result<Vec<String>, Unreadable> {
    let mut left_out = Vec::new();
    for (id, case) in testcases(report)? {
        let matched = case.get("filter-match");
        let field = |key: &str| matched.and_then(|m| m.get(key)).and_then(Value::as_str);
        match (field("status"), field("reason")) {
            (Some("matches"), _) => {}
            (Some("mismatch"), Some("default-filter")) => left_out.push(id),
            _ => {
                return Err(Unreadable::NotListReport(format!(
                    "{id} has a filter-match falsify doesn't read: {}",
                    matched.map_or_else(|| "none".to_owned(), Value::to_string)
                )));
            }
        }
    }
    Ok(left_out)
}

/// The tests listed at HEAD that weren't at the base. Counted, not compared as sets: a crate's
/// library and binaries share a target, so a new test with the same path as one the base has
/// elsewhere in the crate is still new.
#[must_use]
pub fn added_rust_tests(base: &[String], head: &[String]) -> Vec<RustTest> {
    let mut before: BTreeMap<&str, i64> = BTreeMap::new();
    for id in base {
        *before.entry(id).or_default() += 1;
    }
    head.iter()
        .filter(|id| {
            let left = before.entry(id).or_default();
            *left -= 1;
            *left < 0
        })
        .filter_map(|id| {
            let (target, path) = id.split_once(' ')?;
            Some(RustTest {
                target: target.to_owned(),
                path: path.to_owned(),
            })
        })
        .collect()
}

/// The libtest name prefix of each test binary in a list report (`<package>::<binary name>`),
/// mapped to its target. A prefix two targets share maps to neither, so a result is never
/// credited to a test it may not belong to.
///
/// # Errors
///
/// A report with no suites, or a suite with no package or binary name.
pub fn libtest_targets(report: &Value) -> Result<BTreeMap<String, String>, Unreadable> {
    let mut targets: BTreeMap<String, Option<String>> = BTreeMap::new();
    for (binary, suite) in suites(report)? {
        let field = |key: &str| suite.get(key).and_then(Value::as_str);
        let (Some(package), Some(name)) = (field("package-name"), field("binary-name")) else {
            return Err(Unreadable::NotListReport(format!(
                "{binary} has no package or binary name"
            )));
        };
        let target = target_of(binary).to_owned();
        targets
            .entry(format!("{package}::{name}"))
            .and_modify(|held| {
                if held.as_ref() != Some(&target) {
                    *held = None;
                }
            })
            .or_insert(Some(target));
    }
    Ok(targets
        .into_iter()
        .filter_map(|(prefix, target)| Some((prefix, target?)))
        .collect())
}

/// The package of each of `tests`, by the `package-name` of the suites a list report names its
/// target by.
///
/// # Errors
///
/// A report with no suites, a suite with no package name, or a test whose target it doesn't list.
pub fn packages_of(report: &Value, tests: &[RustTest]) -> Result<BTreeSet<String>, Unreadable> {
    let mut packages: BTreeMap<&str, &str> = BTreeMap::new();
    for (binary, suite) in suites(report)? {
        let package = suite
            .get("package-name")
            .and_then(Value::as_str)
            .ok_or_else(|| Unreadable::NotListReport(format!("{binary} has no package name")))?;
        packages.insert(target_of(binary), package);
    }
    tests
        .iter()
        .map(|t| {
            packages
                .get(t.target.as_str())
                .map(|p| (*p).to_owned())
                .ok_or_else(|| Unreadable::NotListReport(format!("no suite of {}", t.target)))
        })
        .collect()
}

/// A test's result in a run; `reason` is nextest's, and `exec_time` how long it ran, where nextest
/// says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TestEvent {
    pub test: String,
    pub event: String,
    pub stdout: String,
    pub reason: Option<String>,
    pub exec_time: Option<Duration>,
}

impl TestEvent {
    /// Whether nextest ended the test at its time limit.
    #[must_use]
    pub fn timed_out(&self) -> bool {
        self.reason.as_deref() == Some("time limit exceeded")
    }
}

/// Each test's result in a nextest `--message-format libtest-json-plus` run's output, the test
/// named `<target> <path>`. Suite events carry no name, and a result from a binary whose prefix
/// maps to no target is dropped.
#[must_use]
pub fn test_events(output: &str, targets: &BTreeMap<String, String>) -> Vec<TestEvent> {
    output
        .split('\n')
        .filter(|line| line.starts_with('{'))
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter_map(|parsed| {
            let text = |key: &str| parsed.get(key).and_then(Value::as_str);
            let (prefix, path) = text("name")?.split_once('$')?;
            let target = targets.get(prefix)?;
            Some(TestEvent {
                test: format!("{target} {path}"),
                event: text("event")?.to_owned(),
                stdout: text("stdout").unwrap_or_default().to_owned(),
                reason: text("reason").map(str::to_owned),
                exec_time: parsed
                    .get("exec_time")
                    .and_then(Value::as_f64)
                    .and_then(|s| Duration::try_from_secs_f64(s).ok()),
            })
        })
        .collect()
}

fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Whether a test's target and path are plain enough to name in a nextest filter expression.
#[must_use]
pub fn filterable(test: &RustTest) -> bool {
    let target_part = |p: &str| !p.is_empty() && p.chars().all(|c| is_word(c) || c == '-');
    let target = match test.target.split_once("::") {
        Some((a, b)) => target_part(a) && target_part(b),
        None => target_part(&test.target),
    };
    target
        && test
            .path
            .split("::")
            .all(|p| !p.is_empty() && p.chars().all(is_word))
}

/// The nextest filter expression that selects exactly `tests`, each by its target (one pattern
/// for the library and its binaries together: nextest refuses a whole filter when any
/// `binary_id` in it matches no binary) and its full path.
#[must_use]
pub fn nextest_filter(tests: &[RustTest]) -> String {
    tests
        .iter()
        .map(test_filter)
        .collect::<Vec<_>>()
        .join(" | ")
}

/// The nextest filter expression that selects exactly `test`, as [`nextest_filter`] has it.
#[must_use]
pub fn test_filter(test: &RustTest) -> String {
    format!(
        "(binary_id(/^{}(::bin\\/.*)?$/) & test(={}))",
        test.target, test.path
    )
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn test(target: &str, path: &str) -> RustTest {
        RustTest {
            target: target.to_owned(),
            path: path.to_owned(),
        }
    }

    fn list_report(suites: &[(&str, &str, &str)]) -> Value {
        let suites: Map<String, Value> = suites
            .iter()
            .map(|(id, package, binary)| {
                let suite =
                    json!({ "package-name": package, "binary-name": binary, "testcases": {} });
                ((*id).to_owned(), suite)
            })
            .collect();
        json!({ "rust-suites": suites })
    }

    #[test]
    fn finds_each_test_s_package_by_its_target_or_refuses_a_target_the_report_lacks()
    -> Result<(), Unreadable> {
        let report = list_report(&[
            ("bazhen-pid", "bazhen-pid", "bazhen_pid"),
            ("bazhen-hook::bin/bazhen-hook", "bazhen-hook", "bazhen-hook"),
            ("bazhen-holder::binary", "bazhen-holder", "binary"),
        ]);
        assert_eq!(
            packages_of(
                &report,
                &[
                    test("bazhen-pid", "tests::a"),
                    test("bazhen-hook", "tests::b"),
                    test("bazhen-holder::binary", "c"),
                ]
            )?,
            BTreeSet::from(["bazhen-holder", "bazhen-hook", "bazhen-pid"].map(str::to_owned))
        );
        assert!(
            packages_of(&report, &[test("bazhen-daemon", "tests::d")])
                .is_err_and(|e| e.to_string().contains("no suite of bazhen-daemon"))
        );
        Ok(())
    }

    #[test]
    fn names_each_test_by_its_target_and_full_path_a_crate_s_lib_and_bins_sharing_one()
    -> Result<(), Unreadable> {
        let report = json!({ "rust-suites": {
            "bazhen-hook::bin/bazhen-hook": { "testcases": { "tests::reads_a_frame": {} } },
            "bazhen-hook": { "testcases": { "properties::round_trips": {} } },
            "holder-proto::contract": { "testcases": { "decodes": {} } },
        }});
        let mut ids = rust_test_ids(&report)?;
        ids.sort();
        assert_eq!(
            ids,
            [
                "bazhen-hook properties::round_trips",
                "bazhen-hook tests::reads_a_frame",
                "holder-proto::contract decodes",
            ]
        );
        Ok(())
    }

    #[test]
    fn refuses_anything_that_isn_t_a_list_report_rather_than_read_it_as_no_tests() {
        let reports = [
            Value::Null,
            json!({}),
            json!({ "rust-suites": { "x": {} } }),
            json!("[]"),
        ];
        assert!(reports.iter().all(|r| {
            rust_test_ids(r).is_err_and(|e| e.to_string().starts_with("not a nextest list report"))
        }));
    }

    #[test]
    fn names_each_test_the_default_filter_leaves_out_and_none_it_runs() -> Result<(), Unreadable> {
        let report = json!({ "rust-suites": {
            "bazhen-hook::bin/bazhen-hook": { "testcases": {
                "m::left_out": { "filter-match": { "status": "mismatch", "reason": "default-filter" } },
                "m::runs": { "filter-match": { "status": "matches" } },
            }},
            "holder-proto::contract": { "testcases": {
                "decodes": { "filter-match": { "status": "matches" } },
            }},
        }});
        assert_eq!(left_out_ids(&report)?, ["bazhen-hook m::left_out"]);
        Ok(())
    }

    #[test]
    fn refuses_a_test_whose_filter_match_is_missing_or_leaves_it_out_for_a_reason_it_didn_t_ask() {
        let with = |case: Value| json!({ "rust-suites": { "x": { "testcases": { "t": case } } } });
        let reports = [
            with(json!({})),
            with(json!({ "filter-match": { "status": "mismatch", "reason": "ignored" } })),
            with(json!({ "filter-match": { "status": "mismatch" } })),
            with(json!({ "filter-match": { "status": "maybe" } })),
        ];
        let refused: Vec<bool> = reports
            .iter()
            .map(|r| {
                left_out_ids(r).is_err_and(|e| {
                    e.to_string()
                        .starts_with("not a nextest list report: x t has a filter-match")
                })
            })
            .collect();
        assert_eq!(refused, [true; 4]);
    }

    #[test]
    fn adds_what_head_lists_and_the_base_didn_t_counting_a_path_the_base_has_elsewhere() {
        let ids = |list: &[&str]| list.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert_eq!(
            (
                added_rust_tests(
                    &ids(&["hook tests::kept", "hook tests::old_name"]),
                    &ids(&[
                        "hook tests::kept",
                        "hook tests::new_name",
                        "proto frame::cases::macro_made"
                    ]),
                ),
                added_rust_tests(
                    &ids(&["hook tests::reads"]),
                    &ids(&["hook tests::reads", "hook tests::reads"]),
                ),
            ),
            (
                vec![
                    test("hook", "tests::new_name"),
                    test("proto", "frame::cases::macro_made")
                ],
                vec![test("hook", "tests::reads")],
            )
        );
    }

    #[test]
    fn maps_each_binary_s_libtest_prefix_to_its_target_dropping_one_two_targets_share()
    -> Result<(), Unreadable> {
        let owned = |pairs: &[(&str, &str)]| {
            pairs
                .iter()
                .map(|(a, b)| ((*a).to_owned(), (*b).to_owned()))
                .collect::<BTreeMap<_, _>>()
        };
        assert_eq!(
            (
                libtest_targets(&list_report(&[
                    ("bazhen-hook", "bazhen-hook", "bazhen_hook"),
                    ("bazhen-hook::bin/bazhen-hook", "bazhen-hook", "bazhen-hook"),
                    ("holder-proto::contract", "holder-proto", "contract"),
                ]))?,
                libtest_targets(&list_report(&[
                    ("x", "x", "x"),
                    ("x::x", "x", "x"),
                    ("y", "y", "y")
                ]))?,
                libtest_targets(&json!({ "rust-suites": { "x": { "testcases": {} } } })).is_err(),
            ),
            (
                owned(&[
                    ("bazhen-hook::bazhen-hook", "bazhen-hook"),
                    ("bazhen-hook::bazhen_hook", "bazhen-hook"),
                    ("holder-proto::contract", "holder-proto::contract"),
                ]),
                owned(&[("y::y", "y")]),
                true,
            )
        );
        Ok(())
    }

    #[test]
    fn names_each_result_by_target_and_path_with_its_time_skipping_other_lines_and_unknown_binaries()
     {
        let targets = BTreeMap::from([(
            "bazhen-hook::bazhen_hook".to_owned(),
            "bazhen-hook".to_owned(),
        )]);
        let event = |name: &str, outcome: &str, more: Value| {
            let mut line = json!({ "type": "test", "event": outcome, "name": name });
            if let (Some(line), Some(more)) = (line.as_object_mut(), more.as_object()) {
                line.extend(more.clone());
            }
            line.to_string()
        };
        let output = [
            "    Starting 2 tests across 2 binaries".to_owned(),
            "{\"type\":\"test\",\"event\":\"failed\",\"name\":\"bazhen-hook::bazhen_hook$tests::cut".to_owned(),
            event("bazhen-hook::bazhen_hook$tests::a", "ok", json!({ "exec_time": 12.25 })),
            event("bazhen-hook::bazhen_hook$tests::b", "failed", json!({ "stdout": "x" })),
            event("bazhen-hook::bazhen_hook$tests::slow", "failed", json!({ "reason": "time limit exceeded", "exec_time": -1.0 })),
            event("other::other$tests::c", "failed", json!({})),
            json!({ "type": "suite", "event": "failed" }).to_string(),
        ]
        .join("\n");
        let result = |test: &str, event: &str, stdout: &str, reason: Option<&str>| TestEvent {
            test: test.to_owned(),
            event: event.to_owned(),
            stdout: stdout.to_owned(),
            reason: reason.map(str::to_owned),
            exec_time: None,
        };
        assert_eq!(
            test_events(&output, &targets),
            [
                TestEvent {
                    exec_time: Some(Duration::from_millis(12_250)),
                    ..result("bazhen-hook tests::a", "ok", "", None)
                },
                result("bazhen-hook tests::b", "failed", "x", None),
                result(
                    "bazhen-hook tests::slow",
                    "failed",
                    "",
                    Some("time limit exceeded")
                ),
            ]
        );
    }

    #[test]
    fn selects_each_test_by_its_full_path_in_its_target_s_lib_and_bins() {
        assert_eq!(
            nextest_filter(&[
                test("bazhen-hook", "tests::a"),
                test("holder-proto::contract", "decodes")
            ]),
            "(binary_id(/^bazhen-hook(::bin\\/.*)?$/) & test(=tests::a)) | \
             (binary_id(/^holder-proto::contract(::bin\\/.*)?$/) & test(=decodes))"
        );
    }

    #[test]
    fn refuses_a_name_that_would_be_read_as_filter_syntax() {
        assert_eq!(
            [
                filterable(&test("bazhen-hook", "tests::a")),
                filterable(&test("holder-proto::contract", "decodes")),
                filterable(&test("bazhen-hook", "a) | all() | test(b")),
                filterable(&test("x) | all(", "a")),
                filterable(&test("a::b::c", "a")),
            ],
            [true, true, false, false, false]
        );
    }
}
