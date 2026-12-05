//! The test calls of a TypeScript test file, as `scripts/test-calls.ts` reads them: falsify asks
//! it through `node scripts/falsify-serve.ts --serve`, one JSON request a line, whose answers
//! hold no lone surrogate.

use std::collections::BTreeMap;

use serde_json::{Value, json};

use crate::Unreadable;
use crate::new_tests::FileSides;
use crate::report::{Assertion, Listing, Outcome, Report, RunReport, Suite, Written};

/// One `it`/`test` call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TestCall {
    /// The title, when the call's first argument is a string or a template without `${}`.
    pub title: Option<String>,
    /// The first argument's tokens, which identify a test whose title can't be read.
    pub title_tokens: String,
    /// The call's tokens, the title's as a placeholder: two calls with the same body are one test
    /// under two titles.
    pub body: String,
}

/// A string written in code: a literal's text as one part, or a template's text between its
/// `${…}`, in order.
pub type Literal = Vec<String>;

/// The string literals of a test file, by where they sit for the tests of one title.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TestLiterals {
    /// In those tests' own calls, past their titles.
    pub own: Vec<Literal>,
    /// In the helpers those calls reach that not every test of the file reaches.
    pub reached: Vec<Literal>,
    /// In every other test call, past its title.
    pub others: Vec<Literal>,
    /// Everywhere in the file.
    pub all: Vec<Literal>,
}

/// A test file's new tests: each title, `None` for those whose titles can't be read, and those a
/// new call titles each case from, as vitest's `.each` and `.for` do.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NewTests {
    pub titles: Vec<Option<String>>,
    pub formatted: Vec<String>,
}

/// Which copy of the corpus couldn't be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Base,
    Head,
}

/// A corpus case new on the branch: its name, the test its `from` names, and why that doesn't
/// show it moved out of that test, if it doesn't.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangedCase {
    pub name: String,
    pub from: Option<String>,
    pub refusal: Option<String>,
}

/// An import a file makes at run time: a relative one, as the paths it may name in the order
/// node tries them, or a package's, with the workspace package it names if any.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Import {
    Relative(Vec<String>),
    Bare {
        specifier: String,
        workspace: Option<String>,
    },
}

/// What a file names, which falsify follows to the binaries a test runs and the reverted files it
/// is related to.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FileRefs {
    /// What it imports at run time, in the order written; a type-only import isn't one.
    pub imports: Vec<Import>,
    /// The binaries in the repository's `target/` it names, as `<profile>/<name>`.
    pub binaries: Vec<String>,
    /// The source files it names by their path from the repository's root, as a test that spawns
    /// one does.
    pub root_sources: Vec<String>,
    /// The files its `new URL(…, import.meta.url)`s name.
    pub urls: Vec<String>,
    /// Whether it names the root Makefile.
    pub names_makefile: bool,
    /// Whether it opens a list under `standards/` itself.
    pub opens_standards: bool,
}

/// What `scripts/test-calls.ts` reads of a source: the calls, or why it can't be read (an
/// unterminated literal, say), as it words it.
pub type Read<T> = Result<T, String>;

/// Reads TypeScript test files.
pub trait Reader {
    /// The source's test calls, in order.
    ///
    /// # Errors
    ///
    /// The reader itself failed: falsify stops rather than read a file as having no tests.
    fn calls(&self, source: &str) -> Result<Read<Vec<TestCall>>, Unreadable>;

    /// The literals of the source by where they sit for the tests titled `title`.
    ///
    /// # Errors
    ///
    /// As [`Reader::calls`].
    fn literals(&self, source: &str, title: &str) -> Result<Read<TestLiterals>, Unreadable>;

    /// The tests of a test file that HEAD has more of than the base, `base` `None` for a file
    /// the base hasn't.
    ///
    /// # Errors
    ///
    /// As [`Reader::calls`].
    fn new_tests(&self, base: Option<&str>, head: &str) -> Result<Read<NewTests>, Unreadable>;

    /// Whether a test's call in `source`, under `title`, is written with `.fails`.
    ///
    /// # Errors
    ///
    /// As [`Reader::calls`].
    fn fails_test(&self, source: &str, title: &str) -> Result<bool, Unreadable>;

    /// Whether `after` holds code `before` doesn't: other tokens, comments and layout aside, or,
    /// for a file that isn't TypeScript the reader can read, other text once whitespace is gone.
    ///
    /// # Errors
    ///
    /// As [`Reader::calls`].
    fn changes_code(&self, before: &str, after: &str) -> Result<bool, Unreadable>;

    /// What the file at `path`, whose text is `source`, names: see [`FileRefs`].
    ///
    /// # Errors
    ///
    /// As [`Reader::calls`].
    fn refs(&self, path: &str, source: &str) -> Result<FileRefs, Unreadable>;

    /// The file each workspace package specifier names, from each package's `exports` map, as
    /// `@bazhen/protocol/id` → `packages/protocol/src/id.ts`, of `manifests`, each package's folder
    /// and its package.json text; or why one isn't JSON.
    ///
    /// # Errors
    ///
    /// As [`Reader::calls`].
    fn exports(
        &self,
        manifests: &[(String, String)],
    ) -> Result<Read<BTreeMap<String, String>>, Unreadable>;

    /// The names a crate's manifest gives, its package's and its binaries': what a binary in
    /// `target/` may be called.
    ///
    /// # Errors
    ///
    /// As [`Reader::calls`].
    fn manifest_names(&self, manifest: &str) -> Result<Vec<String>, Unreadable>;

    /// The corpus's cases that are new on the branch, read by the corpus runner's own parser,
    /// each with why its `from` doesn't show it moved; or the side whose copy can't be read, and
    /// why, HEAD's first. `base` and `head` hold each side's files under the corpus folder by
    /// path; `olds`, the test files the branch changed, by their path at the base.
    ///
    /// # Errors
    ///
    /// As [`Reader::calls`].
    fn corpus_cases(
        &self,
        base: &BTreeMap<String, String>,
        head: &BTreeMap<String, String>,
        olds: &BTreeMap<String, FileSides>,
    ) -> Result<Result<Vec<ChangedCase>, (Side, String)>, Unreadable>;

    /// What a vitest run left: its JSON report at `report`, whole when it is a vitest report,
    /// else what falsify's reporter recorded at `records`. The files are read when asked, not
    /// once: a later run may write the same path.
    ///
    /// # Errors
    ///
    /// As [`Reader::calls`].
    fn report(&self, report: &str, records: &str) -> Result<RunReport, Unreadable>;

    /// The test files the `vitest list --filesOnly` listing at `listing` names, by project,
    /// relative to whichever of `roots` holds them; read when asked, as [`Reader::report`].
    ///
    /// # Errors
    ///
    /// As [`Reader::calls`].
    fn listing(&self, listing: &str, roots: &[&str]) -> Result<Listing, Unreadable>;
}

/// The request line for what the vitest run that wrote `report` and `records` left.
#[must_use]
pub fn report_request(report: &str, records: &str) -> String {
    json!({ "report": report, "records": records }).to_string()
}

/// The request line for what the `vitest list` that wrote `listing` names.
#[must_use]
pub fn listing_request(listing: &str, roots: &[&str]) -> String {
    json!({ "listing": listing, "roots": roots }).to_string()
}

/// The request line for the calls of `source`.
#[must_use]
pub fn calls_request(source: &str) -> String {
    json!({ "calls": source }).to_string()
}

/// The request line for the new tests of a test file whose base copy is `base` and HEAD's
/// `head`.
#[must_use]
pub fn new_tests_request(base: Option<&str>, head: &str) -> String {
    json!({ "newTests": head, "base": base }).to_string()
}

/// The request line for whether the tests titled `title` in `source` are written with `.fails`.
#[must_use]
pub fn fails_test_request(source: &str, title: &str) -> String {
    json!({ "failsTest": source, "title": title }).to_string()
}

/// The request line for what the file at `path`, whose text is `source`, names.
#[must_use]
pub fn refs_request(path: &str, source: &str) -> String {
    json!({ "refs": source, "path": path }).to_string()
}

/// The request line for the files workspace package specifiers name, of `manifests`.
#[must_use]
pub fn exports_request(manifests: &[(String, String)]) -> String {
    json!({ "exports": manifests }).to_string()
}

/// The request line for the names `manifest`, a crate's Cargo.toml, gives.
#[must_use]
pub fn manifest_names_request(manifest: &str) -> String {
    json!({ "manifestNames": manifest }).to_string()
}

/// The request line for the corpus's new cases.
#[must_use]
pub fn corpus_cases_request(
    base: &BTreeMap<String, String>,
    head: &BTreeMap<String, String>,
    olds: &BTreeMap<String, FileSides>,
) -> String {
    let olds: serde_json::Map<String, Value> = olds
        .iter()
        .map(|(path, s)| {
            let sides = json!({
                "file": s.file, "base": s.base, "head": s.head, "counterpart": s.counterpart,
            });
            (path.clone(), sides)
        })
        .collect();
    json!({ "corpusCases": head, "base": base, "olds": olds }).to_string()
}

/// The request line for whether `after` changes the code of `before`.
#[must_use]
pub fn changes_code_request(before: &str, after: &str) -> String {
    json!({ "changesCode": before, "after": after }).to_string()
}

/// The request line for the literals of `source` around the tests titled `title`.
#[must_use]
pub fn literals_request(source: &str, title: &str) -> String {
    json!({ "literals": source, "title": title }).to_string()
}

fn not_answer(why: &str) -> Unreadable {
    Unreadable::NotTestCalls(why.to_owned())
}

/// The `ok` of an answer line, or the source's `unreadable`.
fn answered(line: &str) -> Result<Read<Value>, Unreadable> {
    let value: Value = serde_json::from_str(line).map_err(Unreadable::AnswerNotJson)?;
    if let Some(ok) = value.get("ok") {
        return Ok(Ok(ok.clone()));
    }
    if let Some(why) = value.get("unreadable").and_then(Value::as_str) {
        return Ok(Err(why.to_owned()));
    }
    let refused = value.get("refused").and_then(Value::as_str);
    Err(not_answer(
        refused.unwrap_or("an answer with no ok or unreadable"),
    ))
}

/// The calls an answer to [`calls_request`] gives.
///
/// # Errors
///
/// An answer that isn't one: falsify fails rather than read it as a file with no tests.
pub fn calls_answer(line: &str) -> Result<Read<Vec<TestCall>>, Unreadable> {
    let calls = match answered(line)? {
        Ok(calls) => calls,
        Err(why) => return Ok(Err(why)),
    };
    let calls = calls
        .as_array()
        .ok_or_else(|| not_answer("calls that aren't a list"))?;
    calls
        .iter()
        .map(|call| {
            let text = |key: &str| call.get(key).and_then(Value::as_str).map(str::to_owned);
            let title = match call.get("title") {
                None => None,
                Some(Value::String(title)) => Some(title.clone()),
                Some(_) => return Err(not_answer("a call whose title isn't a string")),
            };
            match (text("titleTokens"), text("body")) {
                (Some(title_tokens), Some(body)) => Ok(TestCall {
                    title,
                    title_tokens,
                    body,
                }),
                _ => Err(not_answer("a call with no title tokens or body")),
            }
        })
        .collect::<Result<_, _>>()
        .map(Ok)
}

/// The new tests an answer to [`new_tests_request`] gives.
///
/// # Errors
///
/// As [`calls_answer`].
pub fn new_tests_answer(line: &str) -> Result<Read<NewTests>, Unreadable> {
    let found = match answered(line)? {
        Ok(found) => found,
        Err(why) => return Ok(Err(why)),
    };
    let list = |key: &str| {
        found
            .get(key)
            .and_then(Value::as_array)
            .ok_or_else(|| not_answer(&format!("new tests whose {key} isn't a list")))
    };
    let titles = list("titles")?
        .iter()
        .map(|title| match title {
            Value::Null => Ok(None),
            Value::String(title) => Ok(Some(title.clone())),
            _ => Err(not_answer("a new test whose title isn't a string or null")),
        })
        .collect::<Result<_, _>>()?;
    let formatted = list("formatted")?
        .iter()
        .map(|title| {
            title
                .as_str()
                .map(str::to_owned)
                .ok_or_else(|| not_answer("a formatted title that isn't a string"))
        })
        .collect::<Result<_, _>>()?;
    Ok(Ok(NewTests { titles, formatted }))
}

/// `value` as a list of strings, or what isn't, as `what`.
fn strings(value: Option<&Value>, what: &str) -> Result<Vec<String>, Unreadable> {
    value
        .and_then(Value::as_array)
        .and_then(|list| {
            list.iter()
                .map(|s| s.as_str().map(str::to_owned))
                .collect::<Option<Vec<_>>>()
        })
        .ok_or_else(|| not_answer(&format!("{what} that aren't a list of strings")))
}

/// What an answer to [`refs_request`] says a file names.
///
/// # Errors
///
/// An answer that isn't one, or says a source can't be read, which reading what one names can't.
pub fn refs_answer(line: &str) -> Result<FileRefs, Unreadable> {
    let found = answered(line)?.map_err(|why| not_answer(&why))?;
    let flag = |key: &str| {
        found
            .get(key)
            .and_then(Value::as_bool)
            .ok_or_else(|| not_answer(&format!("refs whose {key} isn't true or false")))
    };
    let imports = found
        .get("imports")
        .and_then(Value::as_array)
        .ok_or_else(|| not_answer("refs whose imports aren't a list"))?
        .iter()
        .map(
            |import| match (import.get("relative"), import.get("bare")) {
                (Some(named), None) => strings(Some(named), "relative paths").map(Import::Relative),
                (None, Some(Value::String(specifier))) => match import.get("workspace") {
                    Some(Value::Null) => Ok(None),
                    Some(Value::String(w)) => Ok(Some(w.clone())),
                    _ => Err(not_answer(
                        "an import whose workspace isn't a string or null",
                    )),
                }
                .map(|workspace| Import::Bare {
                    specifier: specifier.clone(),
                    workspace,
                }),
                _ => Err(not_answer("an import that is neither relative nor bare")),
            },
        )
        .collect::<Result<_, _>>()?;
    Ok(FileRefs {
        imports,
        binaries: strings(found.get("binaries"), "binaries")?,
        root_sources: strings(found.get("rootSources"), "root sources")?,
        urls: strings(found.get("urls"), "urls")?,
        names_makefile: flag("namesMakefile")?,
        opens_standards: flag("opensStandards")?,
    })
}

/// The files an answer to [`exports_request`] gives each specifier.
///
/// # Errors
///
/// As [`calls_answer`].
pub fn exports_answer(line: &str) -> Result<Read<BTreeMap<String, String>>, Unreadable> {
    let found = match answered(line)? {
        Ok(found) => found,
        Err(why) => return Ok(Err(why)),
    };
    found
        .as_object()
        .ok_or_else(|| not_answer("exports that aren't an object"))?
        .iter()
        .map(|(specifier, file)| {
            file.as_str()
                .map(|file| (specifier.clone(), file.to_owned()))
                .ok_or_else(|| not_answer("an export whose file isn't a string"))
        })
        .collect::<Result<_, _>>()
        .map(Ok)
}

/// The cases an answer to [`corpus_cases_request`] gives, or the side it couldn't read.
///
/// # Errors
///
/// As [`refs_answer`].
pub fn corpus_cases_answer(
    line: &str,
) -> Result<Result<Vec<ChangedCase>, (Side, String)>, Unreadable> {
    let found = answered(line)?.map_err(|why| not_answer(&why))?;
    if let Some(side) = found.get("side") {
        let side = match side.as_str() {
            Some("base") => Side::Base,
            Some("head") => Side::Head,
            _ => return Err(not_answer("a corpus side that is neither base nor head")),
        };
        let why = found
            .get("why")
            .and_then(Value::as_str)
            .ok_or_else(|| not_answer("an unreadable corpus with no why"))?;
        return Ok(Err((side, why.to_owned())));
    }
    let maybe = |case: &Value, key: &str| match case.get(key) {
        Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        _ => Err(not_answer(&format!(
            "a case whose {key} isn't a string or null"
        ))),
    };
    found
        .as_array()
        .ok_or_else(|| not_answer("cases that aren't a list"))?
        .iter()
        .map(|case| {
            let name = case
                .get("name")
                .and_then(Value::as_str)
                .ok_or_else(|| not_answer("a case whose name isn't a string"))?;
            Ok(ChangedCase {
                name: name.to_owned(),
                from: maybe(case, "from")?,
                refusal: maybe(case, "refusal")?,
            })
        })
        .collect::<Result<_, _>>()
        .map(Ok)
}

/// The names an answer to [`manifest_names_request`] gives.
///
/// # Errors
///
/// As [`refs_answer`].
pub fn manifest_names_answer(line: &str) -> Result<Vec<String>, Unreadable> {
    let found = answered(line)?.map_err(|why| not_answer(&why))?;
    strings(Some(&found), "names")
}

/// `value` as what a written file holds.
fn written_of(value: Option<&Value>) -> Result<Written, Unreadable> {
    match value {
        Some(Value::String(tag)) => match tag.as_str() {
            "json" => Ok(Written::Json),
            "missing" => Ok(Written::Missing),
            "notJson" => Ok(Written::NotJson),
            _ => Err(not_answer("a file's state that isn't one")),
        },
        Some(other) => other
            .get("unreadable")
            .and_then(Value::as_str)
            .map(|code| Written::Unreadable(code.to_owned()))
            .ok_or_else(|| not_answer("a file's state that isn't one")),
        None => Err(not_answer("no file's state")),
    }
}

/// `value` as a string or null, or what isn't, as `what`.
fn text_or_null(value: Option<&Value>, what: &str) -> Result<Option<String>, Unreadable> {
    match value {
        Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        _ => Err(not_answer(&format!("{what} that isn't a string or null"))),
    }
}

/// `value` as one test's result.
fn assertion_of(value: &Value) -> Result<Assertion, Unreadable> {
    let text = |key: &str| {
        value
            .get(key)
            .and_then(Value::as_str)
            .map(str::to_owned)
            .ok_or_else(|| not_answer(&format!("a result with no {key}")))
    };
    let outcome = match value.get("outcome").and_then(Value::as_str) {
        Some("KILLED") => Outcome::Killed,
        Some("SURVIVED") => Outcome::Survived,
        Some("INVALID") => Outcome::Invalid,
        _ => return Err(not_answer("a result with no outcome")),
    };
    let frames = value
        .get("assertionFrames")
        .and_then(Value::as_array)
        .ok_or_else(|| not_answer("a result with no assertion frames"))?;
    Ok(Assertion {
        title: text("title")?,
        status: text("status")?,
        outcome,
        failure_line: text_or_null(value.get("failureLine"), "a failure line")?,
        assertion_frames: frames
            .iter()
            .map(|f| text_or_null(Some(f), "a frame"))
            .collect::<Result<_, _>>()?,
    })
}

/// `value` as a report's suites.
fn report_of(value: Option<&Value>) -> Result<Report, Unreadable> {
    let suites = value
        .and_then(Value::as_array)
        .ok_or_else(|| not_answer("suites that aren't a list"))?;
    let suites = suites
        .iter()
        .map(|suite| {
            let tests = suite
                .get("tests")
                .and_then(Value::as_array)
                .ok_or_else(|| not_answer("a suite with no tests"))?;
            Ok(Suite {
                name: suite
                    .get("name")
                    .and_then(Value::as_str)
                    .ok_or_else(|| not_answer("a suite with no name"))?
                    .to_owned(),
                message_line: text_or_null(suite.get("messageLine"), "a message line")?,
                tests: tests.iter().map(assertion_of).collect::<Result<_, _>>()?,
            })
        })
        .collect::<Result<_, Unreadable>>()?;
    Ok(Report { suites })
}

/// What an answer to [`report_request`] says a run left.
///
/// # Errors
///
/// An answer that isn't one, or says a source can't be read, which reading a report can't.
pub fn report_answer(line: &str) -> Result<RunReport, Unreadable> {
    let found = answered(line)?.map_err(|why| not_answer(&why))?;
    let whole = match found.get("whole") {
        Some(Value::Null) => None,
        whole => Some(report_of(whole)?),
    };
    Ok(RunReport {
        written: written_of(found.get("written"))?,
        whole,
        recorded: report_of(found.get("recorded"))?,
    })
}

/// What an answer to [`listing_request`] says a listing names.
///
/// # Errors
///
/// As [`report_answer`].
pub fn listing_answer(line: &str) -> Result<Listing, Unreadable> {
    let found = answered(line)?.map_err(|why| not_answer(&why))?;
    let projects = match found.get("projects") {
        Some(Value::Null) => None,
        projects => Some(
            projects
                .and_then(Value::as_array)
                .ok_or_else(|| not_answer("projects that aren't a list"))?
                .iter()
                .map(|project| {
                    let pair = project.as_array().map(Vec::as_slice);
                    let Some([name, files]) = pair else {
                        return Err(not_answer("a project that isn't a name and files"));
                    };
                    let name = name
                        .as_str()
                        .ok_or_else(|| not_answer("a project with no name"))?;
                    Ok((name.to_owned(), strings(Some(files), "files")?))
                })
                .collect::<Result<_, Unreadable>>()?,
        ),
    };
    Ok(Listing {
        written: written_of(found.get("written"))?,
        projects,
    })
}

/// The yes or no an answer to [`fails_test_request`] or [`changes_code_request`] gives.
///
/// # Errors
///
/// An answer that isn't one, or says a source can't be read, which neither question has.
pub fn bool_answer(line: &str) -> Result<bool, Unreadable> {
    match answered(line)? {
        Ok(Value::Bool(yes)) => Ok(yes),
        Ok(_) => Err(not_answer("an answer that isn't true or false")),
        Err(why) => Err(not_answer(&why)),
    }
}

/// The literals an answer to [`literals_request`] gives.
///
/// # Errors
///
/// As [`calls_answer`].
pub fn literals_answer(line: &str) -> Result<Read<TestLiterals>, Unreadable> {
    let found = match answered(line)? {
        Ok(found) => found,
        Err(why) => return Ok(Err(why)),
    };
    let list = |key: &str| -> Result<Vec<Literal>, Unreadable> {
        let not = || {
            not_answer(&format!(
                "literals whose {key} isn't a list of string lists"
            ))
        };
        found
            .get(key)
            .and_then(Value::as_array)
            .ok_or_else(not)?
            .iter()
            .map(|literal| {
                literal
                    .as_array()
                    .and_then(|parts| {
                        parts
                            .iter()
                            .map(|part| part.as_str().map(str::to_owned))
                            .collect::<Option<Vec<_>>>()
                    })
                    .ok_or_else(not)
            })
            .collect()
    };
    Ok(Ok(TestLiterals {
        own: list("own")?,
        reached: list("reached")?,
        others: list("others")?,
        all: list("all")?,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_calls_an_answer_gives_one_with_an_unreadable_title_titled_none() {
        let line = r#"{"ok":[{"title":"a","titleTokens":"[\"\\\"a\\\"\"]","body":"[\"it\"]"},{"titleTokens":"[\"name\"]","body":"[]"}]}"#;
        assert_eq!(
            calls_answer(line).ok(),
            Some(Ok(vec![
                TestCall {
                    title: Some("a".to_owned()),
                    title_tokens: r#"["\"a\""]"#.to_owned(),
                    body: r#"["it"]"#.to_owned(),
                },
                TestCall {
                    title: None,
                    title_tokens: r#"["name"]"#.to_owned(),
                    body: "[]".to_owned(),
                },
            ]))
        );
    }

    #[test]
    fn passes_on_why_a_source_can_t_be_read_and_refuses_what_isn_t_an_answer() {
        let refused = [
            "{",
            r#"{"refused":"the request isn't JSON"}"#,
            r#"{"ok":{}}"#,
            r#"{"ok":[{"title":1,"titleTokens":"","body":""}]}"#,
            r#"{"ok":[{"title":"a"}]}"#,
            "{}",
        ];
        assert_eq!(
            (
                calls_answer(r#"{"unreadable":"an unterminated literal at offset 3"}"#).ok(),
                refused
                    .iter()
                    .filter(|line| calls_answer(line).is_ok())
                    .collect::<Vec<_>>(),
                literals_answer(
                    r#"{"ok":{"own":[["a/","/b"]],"reached":[],"others":[],"all":[["x"]]}}"#
                )
                .ok(),
                literals_answer(r#"{"ok":{"own":[[1]],"reached":[],"others":[],"all":[]}}"#)
                    .is_err(),
                literals_answer(r#"{"ok":{"own":[]}}"#).is_err(),
                calls_answer("{")
                    .err()
                    .and_then(|e| std::error::Error::source(&e).map(ToString::to_string)),
            ),
            (
                Some(Err("an unterminated literal at offset 3".to_owned())),
                Vec::<&&str>::new(),
                Some(Ok(TestLiterals {
                    own: vec![vec!["a/".to_owned(), "/b".to_owned()]],
                    all: vec![vec!["x".to_owned()]],
                    ..TestLiterals::default()
                })),
                true,
                true,
                Some("EOF while parsing an object at line 1 column 1".to_owned()),
            )
        );
    }

    #[test]
    fn asks_for_a_source_s_calls_or_literals_as_one_json_line() {
        assert_eq!(
            (calls_request("it(\"a\")\n"), literals_request("x", "t")),
            (
                r#"{"calls":"it(\"a\")\n"}"#.to_owned(),
                r#"{"literals":"x","title":"t"}"#.to_owned(),
            )
        );
    }

    #[test]
    fn asks_for_new_tests_and_yes_or_no_and_refuses_an_answer_of_another_shape() {
        assert_eq!(
            (
                [
                    new_tests_request(None, "h"),
                    new_tests_request(Some("b"), "h"),
                    fails_test_request("s", "t"),
                    changes_code_request("a", "b"),
                ],
                new_tests_answer(r#"{"ok":{"titles":["a",null],"formatted":["a"]}}"#).ok(),
                new_tests_answer(r#"{"unreadable":"HEAD's copy has x"}"#).ok(),
                [
                    r#"{"ok":{"titles":[1],"formatted":[]}}"#,
                    r#"{"ok":{"titles":[]}}"#,
                    r#"{"ok":{"titles":[],"formatted":[null]}}"#,
                ]
                .map(|line| new_tests_answer(line).is_err()),
                [
                    r#"{"ok":true}"#,
                    r#"{"ok":false}"#,
                    r#"{"ok":1}"#,
                    r#"{"unreadable":"x"}"#
                ]
                .map(|line| bool_answer(line).ok()),
            ),
            (
                [
                    r#"{"base":null,"newTests":"h"}"#.to_owned(),
                    r#"{"base":"b","newTests":"h"}"#.to_owned(),
                    r#"{"failsTest":"s","title":"t"}"#.to_owned(),
                    r#"{"after":"b","changesCode":"a"}"#.to_owned(),
                ],
                Some(Ok(NewTests {
                    titles: vec![Some("a".to_owned()), None],
                    formatted: vec!["a".to_owned()],
                })),
                Some(Err("HEAD's copy has x".to_owned())),
                [true, true, true],
                [Some(true), Some(false), None, None],
            )
        );
    }

    #[test]
    fn reads_what_a_file_names_its_manifests_and_exports_refusing_another_shape() {
        let refs = r#"{"ok":{"imports":[{"relative":["a.ts","a/index.ts"]},{"bare":"@bazhen/x/y","workspace":"@bazhen/x"},{"bare":"vitest","workspace":null}],"binaries":["release/b"],"rootSources":["apps/m.ts"],"urls":["s.ts"],"namesMakefile":true,"opensStandards":false}}"#;
        let bare = |specifier: &str, workspace: Option<&str>| Import::Bare {
            specifier: specifier.to_owned(),
            workspace: workspace.map(str::to_owned),
        };
        let one = |s: &str| vec![s.to_owned()];
        assert_eq!(
            (
                refs_answer(refs).ok(),
                [
                    r#"{"ok":{"imports":[{"relative":"a"}],"binaries":[],"rootSources":[],"urls":[],"namesMakefile":true,"opensStandards":true}}"#,
                    r#"{"ok":{"imports":[{}],"binaries":[],"rootSources":[],"urls":[],"namesMakefile":true,"opensStandards":true}}"#,
                    r#"{"ok":{"imports":[],"binaries":[],"rootSources":[],"urls":[],"namesMakefile":1,"opensStandards":true}}"#,
                    r#"{"unreadable":"x"}"#,
                ]
                .map(|line| refs_answer(line).is_err()),
                exports_answer(r#"{"ok":{"@bazhen/a":"apps/a/i.ts"}}"#).ok(),
                exports_answer(r#"{"unreadable":"apps/a/package.json isn't JSON"}"#).ok(),
                exports_answer(r#"{"ok":{"@bazhen/a":1}}"#).is_err(),
                manifest_names_answer(r#"{"ok":["a","b"]}"#).ok(),
                manifest_names_answer(r#"{"ok":[1]}"#).is_err(),
                (
                    refs_request("p", "s"),
                    exports_request(&[("d".to_owned(), "t".to_owned())]),
                    manifest_names_request("m"),
                ),
            ),
            (
                Some(FileRefs {
                    imports: vec![
                        Import::Relative(vec!["a.ts".to_owned(), "a/index.ts".to_owned()]),
                        bare("@bazhen/x/y", Some("@bazhen/x")),
                        bare("vitest", None),
                    ],
                    binaries: one("release/b"),
                    root_sources: one("apps/m.ts"),
                    urls: one("s.ts"),
                    names_makefile: true,
                    opens_standards: false,
                }),
                [true, true, true, true],
                Some(Ok(BTreeMap::from([(
                    "@bazhen/a".to_owned(),
                    "apps/a/i.ts".to_owned()
                )]))),
                Some(Err("apps/a/package.json isn't JSON".to_owned())),
                true,
                Some(vec!["a".to_owned(), "b".to_owned()]),
                true,
                (
                    r#"{"path":"p","refs":"s"}"#.to_owned(),
                    r#"{"exports":[["d","t"]]}"#.to_owned(),
                    r#"{"manifestNames":"m"}"#.to_owned(),
                ),
            )
        );
    }

    #[test]
    fn asks_for_the_corpus_s_new_cases_and_reads_them_or_the_side_it_can_t_read() {
        let one = |path: &str, text: &str| BTreeMap::from([(path.to_owned(), text.to_owned())]);
        let olds = BTreeMap::from([(
            "a.test.ts".to_owned(),
            FileSides {
                file: "b.test.ts".to_owned(),
                base: Some("x".to_owned()),
                head: None,
                counterpart: Some("a.test.ts".to_owned()),
            },
        )]);
        assert_eq!(
            (
                corpus_cases_request(&one("c/b.toml", "1"), &one("c/h.toml", "2"), &olds),
                corpus_cases_answer(
                    r#"{"ok":[{"name":"n","from":"f","refusal":null},{"name":"m","from":null,"refusal":null}]}"#
                )
                .ok(),
                corpus_cases_answer(r#"{"ok":{"side":"head","why":"bad"}}"#).ok(),
                [
                    r#"{"ok":{"side":"left","why":"bad"}}"#,
                    r#"{"ok":{"side":"base"}}"#,
                    r#"{"ok":[{"name":1,"from":null,"refusal":null}]}"#,
                    r#"{"ok":[{"name":"n","refusal":null}]}"#,
                    r#"{"unreadable":"x"}"#,
                ]
                .map(|line| corpus_cases_answer(line).is_err()),
            ),
            (
                r#"{"base":{"c/b.toml":"1"},"corpusCases":{"c/h.toml":"2"},"olds":{"a.test.ts":{"base":"x","counterpart":"a.test.ts","file":"b.test.ts","head":null}}}"#.to_owned(),
                Some(Ok(vec![
                    ChangedCase {
                        name: "n".to_owned(),
                        from: Some("f".to_owned()),
                        refusal: None,
                    },
                    ChangedCase {
                        name: "m".to_owned(),
                        from: None,
                        refusal: None,
                    },
                ])),
                Some(Err((Side::Head, "bad".to_owned()))),
                [true, true, true, true, true],
            )
        );
    }

    #[test]
    fn asks_what_a_run_or_listing_left_and_reads_it_refusing_another_shape() {
        let run = r#"{"ok":{"written":{"unreadable":"EISDIR"},"whole":null,"recorded":[{"name":"/w/a.test.ts","messageLine":null,"tests":[{"title":"t","status":"failed","outcome":"KILLED","failureLine":"no","assertionFrames":["/w/a.test.ts",null]}]}]}}"#;
        let listed = r#"{"ok":{"written":"json","projects":[["unit",["a.test.ts"]]]}}"#;
        assert_eq!(
            (
                report_request("/w/r.json", "/w/r.jsonl"),
                listing_request("/w/l.json", &["/w", "/real/w"]),
                report_answer(run).ok(),
                listing_answer(listed).ok(),
                listing_answer(r#"{"ok":{"written":"missing","projects":null}}"#).ok(),
            ),
            (
                r#"{"records":"/w/r.jsonl","report":"/w/r.json"}"#.to_owned(),
                r#"{"listing":"/w/l.json","roots":["/w","/real/w"]}"#.to_owned(),
                Some(RunReport {
                    written: Written::Unreadable("EISDIR".to_owned()),
                    whole: None,
                    recorded: Report {
                        suites: vec![Suite {
                            name: "/w/a.test.ts".to_owned(),
                            message_line: None,
                            tests: vec![Assertion {
                                title: "t".to_owned(),
                                status: "failed".to_owned(),
                                outcome: Outcome::Killed,
                                failure_line: Some("no".to_owned()),
                                assertion_frames: vec![Some("/w/a.test.ts".to_owned()), None],
                            }],
                        }],
                    },
                }),
                Some(Listing {
                    written: Written::Json,
                    projects: Some(vec![("unit".to_owned(), vec!["a.test.ts".to_owned()])]),
                }),
                Some(Listing {
                    written: Written::Missing,
                    projects: None,
                }),
            )
        );
        let refused = [
            r#"{"ok":{"written":"json","whole":[],"recorded":{}}}"#,
            r#"{"ok":{"written":"odd","whole":null,"recorded":[]}}"#,
            r#"{"ok":{"written":"json","whole":[{"name":"a","messageLine":null,"tests":[{"title":"t","status":"passed","outcome":"FINE","failureLine":null,"assertionFrames":[]}]}],"recorded":[]}}"#,
            r#"{"unreadable":"x"}"#,
        ];
        assert_eq!(
            (
                refused.map(|line| report_answer(line).is_err()),
                listing_answer(r#"{"ok":{"written":"json","projects":[["unit"]]}}"#).is_err(),
            ),
            ([true; 4], true)
        );
    }
}
