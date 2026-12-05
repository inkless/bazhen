//! Where in the source a test's failure may point for it to be the test's own assertion: a line
//! of test code that calls no product `#[track_caller]` function.

use std::collections::BTreeMap;

use crate::mutants::Unmutate;
use crate::nextest::TestEvent;
use crate::rust_source::test_module_files;

/// Lines `start..=end` of `file`, counted from 1.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineSpan {
    pub file: String,
    pub start: usize,
    pub end: usize,
}

impl LineSpan {
    fn holds(&self, line: usize) -> bool {
        (self.start..=self.end).contains(&line)
    }
}

/// Whether a line starts at column 0 and isn't part of the item above it: rustfmt indents an
/// item's body, and puts at column 0 only its closing brace and a wrapped signature's `)`, `where`
/// and opening `{`.
fn starts_an_item(line: &str) -> bool {
    line.chars()
        .next()
        .is_some_and(|c| !c.is_whitespace() && c != ')')
        && !line.starts_with('{')
        && line
            .strip_prefix("where")
            .is_none_or(|rest| rest.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_'))
}

/// Where a line of Rust starts: in code, or inside a literal or comment that rustfmt leaves as
/// written, so its text can sit at column 0 without starting an item.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Within {
    Code,
    Str,
    RawStr { hashes: usize },
    Comment { depth: usize },
}

/// For each line of `source`, whether it starts inside a string literal or a block comment.
fn starts_inside_literal(source: &str) -> Vec<bool> {
    let mut within = Within::Code;
    let mut inside = Vec::new();
    for line in source.split('\n') {
        inside.push(within != Within::Code);
        let mut chars = line.chars().peekable();
        while let Some(c) = chars.next() {
            within = match (within, c) {
                (Within::Code, '/') if chars.peek() == Some(&'/') => break,
                (Within::Code, '/') if chars.peek() == Some(&'*') => {
                    chars.next();
                    Within::Comment { depth: 1 }
                }
                (Within::Code, '"') => Within::Str,
                (Within::Code, 'r') => {
                    let mut probe = chars.clone();
                    let mut hashes = 0;
                    while probe.next_if_eq(&'#').is_some() {
                        hashes += 1;
                    }
                    if probe.next_if_eq(&'"').is_some() {
                        chars = probe;
                        Within::RawStr { hashes }
                    } else {
                        Within::Code
                    }
                }
                // A char literal, `'"'` or `'\''` among them; a lifetime is left as code.
                (Within::Code, '\'') => {
                    let mut probe = chars.clone();
                    match probe.next() {
                        Some('\\') => {
                            probe.next();
                            while probe.next().is_some_and(|c| c != '\'') {}
                            chars = probe;
                        }
                        Some(_) if probe.next_if_eq(&'\'').is_some() => chars = probe,
                        _ => {}
                    }
                    Within::Code
                }
                (Within::Str, '\\') => {
                    chars.next();
                    Within::Str
                }
                (Within::Str, '"') => Within::Code,
                (Within::RawStr { hashes }, '"') => {
                    let mut probe = chars.clone();
                    let mut closing = 0;
                    while closing < hashes && probe.next_if_eq(&'#').is_some() {
                        closing += 1;
                    }
                    if closing == hashes {
                        chars = probe;
                        Within::Code
                    } else {
                        within
                    }
                }
                (Within::Comment { depth }, '/') if chars.next_if_eq(&'*').is_some() => {
                    Within::Comment { depth: depth + 1 }
                }
                (Within::Comment { depth }, '*') if chars.next_if_eq(&'/').is_some() => {
                    if depth == 1 {
                        Within::Code
                    } else {
                        Within::Comment { depth: depth - 1 }
                    }
                }
                (other, _) => other,
            };
        }
    }
    inside
}

fn is_integration_test(file: &str) -> bool {
    file.strip_prefix("crates/")
        .and_then(|rest| rest.split_once('/'))
        .is_some_and(|(krate, rest)| !krate.is_empty() && rest.starts_with("tests/"))
}

/// The test code in a Rust file: all of a file in a crate's `tests/`, and elsewhere each top-level
/// item under a bare `#[cfg(test)]`. rustfmt, which the gates enforce, indents everything inside a
/// top-level item but the text of a string or block comment, which it leaves as written, so the
/// item ends at the next line that starts at column 0 outside one: its own closing brace, or the
/// next item when it fits on one line. A test module nested in another item isn't
/// found, which only ever costs a kill.
#[must_use]
pub fn test_code(file: &str, source: &str) -> Vec<LineSpan> {
    let lines: Vec<&str> = source.split('\n').collect();
    let span = |start: usize, end: usize| LineSpan {
        file: file.to_owned(),
        start,
        end,
    };
    if is_integration_test(file) {
        return vec![span(1, lines.len())];
    }
    let inside = starts_inside_literal(source);
    let line = |i: usize| lines.get(i).copied();
    let starts_item =
        |i: usize| line(i).is_some_and(starts_an_item) && !inside.get(i).copied().unwrap_or(false);
    let mut spans = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        if line(i) != Some("#[cfg(test)]") || inside.get(i).copied().unwrap_or(false) {
            i += 1;
            continue;
        }
        let mut item = i + 1;
        while line(item).is_some_and(|l| l.starts_with("#[")) {
            item += 1;
        }
        if item >= lines.len() {
            break;
        }
        let mut next = item + 1;
        while next < lines.len() && !starts_item(next) {
            next += 1;
        }
        if next >= lines.len() {
            break;
        }
        // Its own closing brace, whatever follows it on the line, or else the next item.
        let end = if line(next).is_some_and(|l| l.starts_with('}')) {
            next
        } else {
            next - 1
        };
        spans.push(span(i + 1, end + 1));
        i = end + 1;
    }
    spans
}

/// Where `\b<word>` starts in `text`, each time: `word` with no word character before it.
fn word_starts<'a>(text: &'a str, word: &'a str) -> impl Iterator<Item = usize> + 'a {
    text.match_indices(word).filter_map(move |(at, _)| {
        let before = text.get(..at).and_then(|t| t.chars().next_back());
        (!before.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')).then_some(at)
    })
}

/// The product functions marked `#[track_caller]` in a file: a panic in one names its caller's
/// line, so a test's line that calls one is not the test's own assertion.
#[must_use]
pub fn track_callers(source: &str, tests: &[LineSpan]) -> Vec<String> {
    let lines: Vec<&str> = source.split('\n').collect();
    let fn_name = |line: &str| {
        word_starts(line, "fn").find_map(|at| {
            let rest = line.get(at + 2..)?;
            let name = rest.trim_start();
            let name: String = name
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                .collect();
            (rest.len() > rest.trim_start().len() && !name.is_empty()).then_some(name)
        })
    };
    lines
        .iter()
        .enumerate()
        .filter(|(i, line)| {
            line.trim() == "#[track_caller]" && !tests.iter().any(|s| s.holds(i + 1))
        })
        .filter_map(|(i, _)| {
            lines
                .iter()
                .skip(i + 1)
                .take(5)
                .find_map(|next| fn_name(next))
        })
        .collect()
}

/// Which lines of the workspace's Rust source, unmutated, are test code: what `test_code` finds in
/// a file, and the whole of a file of a module declared `#[cfg(test)] mod name;`, or of a module
/// inside one, whose cfg it inherits.
#[derive(Debug)]
pub struct TestCode {
    files: BTreeMap<String, (Vec<String>, Vec<LineSpan>)>,
    callers: Vec<String>,
}

impl TestCode {
    /// Reads `sources`, each Rust file of the workspace by its path.
    #[must_use]
    pub fn new(sources: &BTreeMap<String, String>) -> Self {
        let test_only = test_module_files(sources);
        let files: BTreeMap<String, (Vec<String>, Vec<LineSpan>)> = sources
            .iter()
            .map(|(file, source)| {
                let lines: Vec<String> = source.split('\n').map(str::to_owned).collect();
                let tests = if test_only.contains(file) {
                    vec![LineSpan {
                        file: file.clone(),
                        start: 1,
                        end: lines.len(),
                    }]
                } else {
                    test_code(file, source)
                };
                (file.clone(), (lines, tests))
            })
            .collect();
        let callers = sources
            .iter()
            .flat_map(|(file, source)| {
                track_callers(source, files.get(file).map_or(&[][..], |(_, t)| t))
            })
            .collect();
        Self { files, callers }
    }

    /// Whether line `at` of `file` in the mutated tree, read back through `original`, is a line of
    /// test code that calls no product `#[track_caller]` function.
    #[must_use]
    pub fn holds(&self, original: &Unmutate, file: &str, at: usize) -> bool {
        let (Some((lines, tests)), Some(line)) = (self.files.get(file), original.line(file, at))
        else {
            return false;
        };
        let text = line
            .checked_sub(1)
            .and_then(|i| lines.get(i))
            .map_or("", String::as_str);
        tests.iter().any(|s| s.holds(line)) && !self.calls_one(text)
    }

    fn calls_one(&self, text: &str) -> bool {
        self.callers.iter().any(|name| {
            word_starts(text, name).any(|at| {
                text.get(at + name.len()..)
                    .is_some_and(|rest| rest.trim_start().starts_with('('))
            })
        })
    }
}

/// Each `<path>.rs:<line>:<column>` a test's output names: the path and the line.
fn places(stdout: &str) -> Vec<(&str, usize)> {
    let path_char = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '/' | '-');
    let mut found = Vec::new();
    let mut rest = stdout;
    while let Some(start) = rest.find(path_char) {
        let run = rest.get(start..).unwrap_or_default();
        let len = run.find(|c| !path_char(c)).unwrap_or(run.len());
        let (path, after) = run.split_at(len);
        let digits = |t: &str| t.find(|c: char| !c.is_ascii_digit()).unwrap_or(t.len());
        let place = after.strip_prefix(':').and_then(|t| {
            let line = digits(t);
            let column = t.get(line..)?.strip_prefix(':')?;
            let col = digits(column);
            let number = t.get(..line)?.parse().ok()?;
            (path
                .strip_suffix(".rs")
                .is_some_and(|stem| !stem.is_empty())
                && col > 0)
                .then_some((number, len + 2 + line + col))
        });
        match place {
            Some((line, end)) => {
                found.push((path, line));
                rest = run.get(end..).unwrap_or_default();
            }
            _ => rest = after,
        }
    }
    found
}

/// Whether a result is a failure on the test's own assertion: it failed, it panicked, and every
/// place its output names is test code. That rules out a crash, a timeout, and a panic raised
/// anywhere else: in product code, in the standard library or in a dependency.
pub fn failed_on_assertion(result: &TestEvent, is_test: impl Fn(&str, usize) -> bool) -> bool {
    if result.event != "failed"
        || result.timed_out()
        || word_starts(&result.stdout, "panicked at ").next().is_none()
    {
        return false;
    }
    let places = places(&result.stdout);
    !places.is_empty() && places.iter().all(|(file, line)| is_test(file, *line))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mutants::unmutate;

    const LIB: &str = "crates/bazhen-hook/src/lib.rs";

    /// A crate's source as rustfmt writes it: product code, a test module, and product code after.
    const SOURCE: &str = "pub fn double(x: u32) -> u32 {\n    x * 2\n}\n\n#[track_caller]\npub fn checked(x: u32) -> u32 {\n    x\n}\n\npub fn never() -> ! {\n    panic!(\"never\")\n}\n\n#[cfg(test)]\nmod tests {\n    use super::*;\n\n    #[test]\n    fn doubles() {\n        assert_eq!(double(2), 4);\n        assert_eq!(checked(1), 1);\n    }\n}\n\npub fn after() {}\n";

    fn span(file: &str, start: usize, end: usize) -> LineSpan {
        LineSpan {
            file: file.to_owned(),
            start,
            end,
        }
    }

    fn sources(files: &[(&str, &str)]) -> BTreeMap<String, String> {
        files
            .iter()
            .map(|(f, s)| ((*f).to_owned(), (*s).to_owned()))
            .collect()
    }

    fn failed(stdout: &str) -> TestEvent {
        TestEvent {
            test: "t".to_owned(),
            event: "failed".to_owned(),
            stdout: stdout.to_owned(),
            reason: None,
            exec_time: None,
        }
    }

    fn panic_at(at: &str, message: &str) -> String {
        format!(
            "\nthread 'tests::t' (1) panicked at {at}:\n{message}\nnote: run with `RUST_BACKTRACE=1`"
        )
    }

    /// Whether a panic at `place` counts as the test's own, with `sources` unmutated.
    fn counts(code: &TestCode, place: &str) -> bool {
        let unchanged = unmutate("", "");
        failed_on_assertion(&failed(&panic_at(place, "assertion failed")), |f, l| {
            code.holds(&unchanged, f, l)
        })
    }

    #[test]
    fn spans_each_item_under_a_bare_cfg_test_to_its_closing_brace_at_column_0() {
        assert_eq!(
            [
                test_code(LIB, SOURCE),
                test_code(
                    LIB,
                    "#[cfg(test)]\n#[allow(x)]\nconst N: u8 = 1;\nfn f() {}\n"
                ),
                test_code(LIB, "#[cfg(test)]\nmod tests {\n    fn t() {}\n"),
                test_code(LIB, "#[cfg(all(test, unix))]\nmod tests {\n}\n"),
                test_code(
                    LIB,
                    "#[cfg(test)]\nmod tests {\n    fn t() {}\n} // tests\n\npub fn after() {}\n"
                ),
                test_code(
                    LIB,
                    "#[cfg(test)]\nfn long(\n    a: u32,\n) -> u32\nwhere\n    u32: Copy,\n{\n    a\n}\n\npub fn after() {}"
                ),
                test_code("crates/bazhen-hook/tests/reply.rs", "fn a() {}\nfn b() {}"),
            ],
            [
                vec![span(LIB, 14, 23)],
                vec![span(LIB, 1, 3)],
                vec![],
                vec![],
                vec![span(LIB, 1, 4)],
                vec![span(LIB, 1, 9)],
                vec![span("crates/bazhen-hook/tests/reply.rs", 1, 2)],
            ]
        );
    }

    #[test]
    fn spans_a_test_module_past_the_lines_of_its_strings_that_start_at_column_0() {
        let source = "#[cfg(test)]\nmod tests {\n    const TOML: &str = r#\"\nname = \"a\"\n}\n\"#;\n    const TEXT: &str = \"one\ntwo \\\" still\nthree\";\n    fn quote<'a>(s: &'a str) -> (char, &'a str) {\n        ('\"', s) // a \" in a comment\n    }\n}\n\npub fn after() {}\n";
        assert_eq!(test_code(LIB, source), [span(LIB, 1, 13)]);
    }

    #[test]
    fn ends_a_one_line_item_whose_brace_a_comment_follows_before_the_product_code_after_it() {
        let source = "pub fn triple(x: u32) -> u32 {\n    check(x < 100);\n    x * 3\n}\n\n#[cfg(test)]\nfn fixture() -> u32 { 2 } // fixture\n\nfn check(ok: bool) {\n    assert!(ok, \"broken\");\n}\n\n#[cfg(test)]\nmod tests {\n    use super::*;\n\n    #[test]\n    fn triple_runs() {\n        let _ = triple(2);\n    }\n}\n";
        let code = TestCode::new(&sources(&[(LIB, source)]));
        assert_eq!(
            (
                test_code(LIB, source),
                counts(&code, &format!("{LIB}:10:5"))
            ),
            (vec![span(LIB, 6, 8), span(LIB, 13, 21)], false)
        );
    }

    #[test]
    fn names_the_product_functions_marked_track_caller_not_the_tests() {
        let source = format!(
            "{SOURCE}#[cfg(test)]\nmod more {{\n    #[track_caller]\n    fn helper() {{}}\n}}\n"
        );
        assert_eq!(
            track_callers(&source, &test_code(LIB, &source)),
            ["checked"]
        );
    }

    #[test]
    fn counts_only_a_failure_that_panicked_at_a_line_of_test_code() {
        let code = TestCode::new(&sources(&[(LIB, SOURCE)]));
        let unchanged = unmutate("", "");
        let at = |place: &str, message: &str| {
            failed_on_assertion(&failed(&panic_at(place, message)), |f, l| {
                code.holds(&unchanged, f, l)
            })
        };
        let passed = TestEvent {
            event: "ok".to_owned(),
            ..failed(&panic_at(&format!("{LIB}:20:9"), "x"))
        };
        assert_eq!(
            [
                at(&format!("{LIB}:20:9"), "x"),
                failed_on_assertion(&passed, |_, _| true),
                failed_on_assertion(&failed("test timed out"), |_, _| true),
                at(&format!("{LIB}:11:5"), "x"),
                at(&format!("{LIB}:25:1"), "x"),
                at(&format!("{LIB}:21:9"), "x"),
                at(
                    "/rustc/4d91de4e/library/std/src/collections/hash/map.rs:1456:23",
                    "x"
                ),
                at(
                    "/home/u/.cargo/registry/src/index.crates.io-1/serde-1.0.0/src/de.rs:10:5",
                    "x"
                ),
                at("crates/other/src/lib.rs:20:9", "x"),
                at(
                    &format!("{LIB}:20:9"),
                    &format!("Test failed: never at {LIB}:11:5.")
                ),
            ],
            [
                true, false, false, false, false, false, false, false, false, false
            ]
        );
    }

    /// A thread of the test can panic at the test's own assertion while the test itself hangs on
    /// to its time limit: the limit ended it, not the assertion.
    #[test]
    fn never_counts_a_test_ended_at_its_time_limit_whatever_it_printed() {
        let at_assertion = failed(&panic_at(&format!("{LIB}:20:9"), "x"));
        let ended = TestEvent {
            reason: Some("time limit exceeded".to_owned()),
            ..at_assertion.clone()
        };
        assert_eq!(
            [
                failed_on_assertion(&at_assertion, |_, _| true),
                failed_on_assertion(&ended, |_, _| true)
            ],
            [true, false]
        );
    }

    #[test]
    fn counts_a_panic_in_a_file_of_a_module_declared_cfg_test_mod_name_and_of_each_module_in_it() {
        let code = TestCode::new(&sources(&[
            ("crates/x/src/lib.rs", "pub mod a;\nmod b;\n"),
            (
                "crates/x/src/a.rs",
                "pub fn f() {}\n\n#[cfg(test)]\nmod tests;\n",
            ),
            (
                "crates/x/src/a/tests.rs",
                "mod deep;\n\n#[test]\nfn t() {\n    assert!(false);\n}\n",
            ),
            (
                "crates/x/src/a/tests/deep.rs",
                "#[test]\nfn d() {\n    assert!(false);\n}\n",
            ),
            (
                "crates/x/src/b.rs",
                "mod c;\n\npub fn g() {\n    assert!(false);\n}\n",
            ),
            (
                "crates/x/src/b/c.rs",
                "pub fn h() {\n    assert!(false);\n}\n",
            ),
            ("crates/x/src/not.rs", "#[cfg(not(test))]\nmod tests;\n"),
            (
                "crates/x/src/not/tests.rs",
                "fn n() {\n    assert!(false);\n}\n",
            ),
            (
                "crates/x/src/unix.rs",
                "#[cfg(all(test, unix))]\nmod tests;\n",
            ),
            (
                "crates/x/src/unix/tests.rs",
                "fn u() {\n    assert!(false);\n}\n",
            ),
            (
                "crates/x/src/moved.rs",
                "#[path = \"elsewhere.rs\"]\n#[cfg(test)]\nmod tests;\n",
            ),
            (
                "crates/x/src/moved/tests.rs",
                "fn m() {\n    assert!(false);\n}\n",
            ),
            (
                "crates/x/src/inner.rs",
                "#![allow(dead_code)]\n\n#[cfg(test)]\nmod tests;\n",
            ),
            (
                "crates/x/src/inner/tests.rs",
                "fn i() {\n    assert!(false);\n}\n",
            ),
            (
                "crates/x/src/outer.rs",
                "mod wrap {\n    #[cfg(test)]\n    pub(crate) mod tests;\n}\n",
            ),
            (
                "crates/x/src/outer/wrap/tests.rs",
                "fn w() {\n    assert!(false);\n}\n",
            ),
        ]));
        assert_eq!(
            [
                "crates/x/src/a/tests.rs:5:5",
                "crates/x/src/a/tests/deep.rs:3:5",
                "crates/x/src/a.rs:1:1",
                "crates/x/src/b.rs:4:5",
                "crates/x/src/b/c.rs:2:5",
                "crates/x/src/not/tests.rs:2:5",
                "crates/x/src/unix/tests.rs:2:5",
                "crates/x/src/moved/tests.rs:2:5",
                "crates/x/src/inner/tests.rs:2:5",
                "crates/x/src/outer/wrap/tests.rs:2:5",
            ]
            .map(|place| counts(&code, place)),
            [
                true, true, false, false, false, false, false, false, true, true
            ]
        );
    }

    #[test]
    fn counts_a_line_of_a_test_module_calling_its_own_track_caller_helper() {
        let code = TestCode::new(&sources(&[
            (
                "crates/x/src/lib.rs",
                "#[cfg(test)]\nmod testing;\n\n#[cfg(test)]\nmod tests;\n",
            ),
            (
                "crates/x/src/testing.rs",
                "#[track_caller]\npub fn holds(ok: bool) {\n    assert!(ok);\n}\n",
            ),
            (
                "crates/x/src/tests.rs",
                "#[test]\nfn t() {\n    crate::testing::holds(false);\n}\n",
            ),
        ]));
        assert!(counts(&code, "crates/x/src/tests.rs:3:5"));
    }

    #[test]
    fn reads_a_place_in_the_mutated_file_as_the_line_it_was_before_the_mutant() {
        // The mutant made `double`'s three lines one, so every later line moved up two.
        let code = TestCode::new(&sources(&[(LIB, SOURCE)]));
        let shrunk = unmutate("@@ -1,3 +1,1 @@\n", LIB);
        assert_eq!(
            [
                code.holds(&shrunk, LIB, 18),
                code.holds(&shrunk, LIB, 22),
                code.holds(&shrunk, LIB, 1)
            ],
            [true, false, false]
        );
    }
}
