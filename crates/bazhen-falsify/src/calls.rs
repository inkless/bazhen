//! The test calls of a TypeScript test file, as `scripts/test-calls.ts` reads them: falsify asks
//! it through `node scripts/falsify-serve.ts --serve`, one JSON request a line, whose answers
//! hold no lone surrogate.

use std::collections::BTreeMap;

use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::Unreadable;
use crate::new_tests::FileSides;
use crate::report::{Listing, RunReport, Span};

/// One `it`/`test` call.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TestCall {
    /// The title, when the call's first argument is a string or a template without `${}`.
    #[serde(default)]
    pub title: Option<String>,
    /// The first argument's tokens, which identify a test whose title can't be read.
    pub title_tokens: String,
    /// The call's tokens, the title's as a placeholder: two calls with the same body are one test
    /// under two titles.
    pub body: String,
    /// The lines of its `it`/`test` and of the `(` that takes its title.
    pub lines: Span,
}

/// A string written in code: a literal's text as one part, or a template's text between its
/// `${…}`, in order.
pub type Literal = Vec<String>;

/// The string literals of a test file, by where they sit for the tests of one title.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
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

/// A test file's new tests: each title, `None` for those whose titles can't be read, and each
/// title with the lines of every call at HEAD that has it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewTests {
    pub titles: Vec<Option<String>>,
    pub lines: Vec<(String, Vec<Span>)>,
}

/// Which copy of the corpus couldn't be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    Base,
    Head,
}

/// A corpus case the branch changed: its name, the test its `from` names, why that doesn't show
/// it moved out of that test, if it doesn't, and the one path it renamed, old then new, if that
/// is all that changed.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChangedCase {
    pub name: String,
    pub from: Option<String>,
    pub refusal: Option<String>,
    pub renamed: Option<(String, String)>,
}

/// An import a file makes at run time: a relative one, as the paths it may name in the order
/// node tries them, or a package's, with the workspace package it names if any.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(from = "ImportAnswer")]
pub enum Import {
    Relative(Vec<String>),
    Bare {
        specifier: String,
        workspace: Option<String>,
    },
}

/// An import as the reader gives it: `{"relative": […]}` or `{"bare": …, "workspace": …}`.
#[derive(Deserialize)]
#[serde(untagged, deny_unknown_fields)]
enum ImportAnswer {
    Relative {
        relative: Vec<String>,
    },
    Bare {
        bare: String,
        workspace: Option<String>,
    },
}

impl From<ImportAnswer> for Import {
    fn from(answer: ImportAnswer) -> Self {
        match answer {
            ImportAnswer::Relative { relative } => Self::Relative(relative),
            ImportAnswer::Bare { bare, workspace } => Self::Bare {
                specifier: bare,
                workspace,
            },
        }
    }
}

/// What a file names, which falsify follows to the binaries a test runs and the reverted files it
/// is related to.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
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

/// An answer line: what the reader read, that the source can't be read and why, or that the
/// server refused the request.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
enum Answer<T> {
    Ok(T),
    Unreadable(String),
    Refused(String),
}

/// What an answer line gives, or the source's `unreadable`. A line that isn't JSON, or isn't an
/// answer of `T`'s shape, is refused: falsify fails rather than read it as a file with no tests.
fn answered<T: DeserializeOwned>(line: &str) -> Result<Read<T>, Unreadable> {
    match serde_json::from_str::<Answer<T>>(line) {
        Ok(Answer::Ok(found)) => Ok(Ok(found)),
        Ok(Answer::Unreadable(why)) => Ok(Err(why)),
        Ok(Answer::Refused(why)) => Err(not_answer(&why)),
        Err(error) if error.is_data() => Err(not_answer(&error.to_string())),
        Err(error) => Err(Unreadable::AnswerNotJson(error)),
    }
}

/// What an answer line gives, to a question no source can fail: its `unreadable` is refused too.
fn answered_read<T: DeserializeOwned>(line: &str) -> Result<T, Unreadable> {
    answered(line)?.map_err(|why| not_answer(&why))
}

/// The calls an answer to [`calls_request`] gives.
///
/// # Errors
///
/// An answer that isn't one: falsify fails rather than read it as a file with no tests.
pub fn calls_answer(line: &str) -> Result<Read<Vec<TestCall>>, Unreadable> {
    answered(line)
}

/// The new tests an answer to [`new_tests_request`] gives.
///
/// # Errors
///
/// As [`calls_answer`].
pub fn new_tests_answer(line: &str) -> Result<Read<NewTests>, Unreadable> {
    answered(line)
}

/// What an answer to [`refs_request`] says a file names.
///
/// # Errors
///
/// An answer that isn't one, or says a source can't be read, which reading what one names can't.
pub fn refs_answer(line: &str) -> Result<FileRefs, Unreadable> {
    answered_read(line)
}

/// The files an answer to [`exports_request`] gives each specifier.
///
/// # Errors
///
/// As [`calls_answer`].
pub fn exports_answer(line: &str) -> Result<Read<BTreeMap<String, String>>, Unreadable> {
    answered(line)
}

/// The corpus's cases as the reader gives them, or the side it couldn't read.
#[derive(Deserialize)]
#[serde(untagged)]
enum CorpusCases {
    Cases(Vec<ChangedCase>),
    Unread { side: Side, why: String },
}

/// The cases an answer to [`corpus_cases_request`] gives, or the side it couldn't read.
///
/// # Errors
///
/// As [`refs_answer`].
pub fn corpus_cases_answer(
    line: &str,
) -> Result<Result<Vec<ChangedCase>, (Side, String)>, Unreadable> {
    Ok(match answered_read(line)? {
        CorpusCases::Cases(cases) => Ok(cases),
        CorpusCases::Unread { side, why } => Err((side, why)),
    })
}

/// The names an answer to [`manifest_names_request`] gives.
///
/// # Errors
///
/// As [`refs_answer`].
pub fn manifest_names_answer(line: &str) -> Result<Vec<String>, Unreadable> {
    answered_read(line)
}

/// What an answer to [`report_request`] says a run left.
///
/// # Errors
///
/// As [`refs_answer`].
pub fn report_answer(line: &str) -> Result<RunReport, Unreadable> {
    answered_read(line)
}

/// What an answer to [`listing_request`] says a listing names.
///
/// # Errors
///
/// As [`refs_answer`].
pub fn listing_answer(line: &str) -> Result<Listing, Unreadable> {
    answered_read(line)
}

/// The yes or no an answer to [`fails_test_request`] or [`changes_code_request`] gives.
///
/// # Errors
///
/// An answer that isn't one, or says a source can't be read, which neither question has.
pub fn bool_answer(line: &str) -> Result<bool, Unreadable> {
    answered_read(line)
}

/// The literals an answer to [`literals_request`] gives.
///
/// # Errors
///
/// As [`calls_answer`].
pub fn literals_answer(line: &str) -> Result<Read<TestLiterals>, Unreadable> {
    answered(line)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::report::{Assertion, Outcome, Report, Suite, Written};

    #[test]
    fn reads_the_calls_an_answer_gives_one_with_an_unreadable_title_titled_none() {
        let line = r#"{"ok":[{"title":"a","titleTokens":"[\"\\\"a\\\"\"]","body":"[\"it\"]","lines":[1,2]},{"titleTokens":"[\"name\"]","body":"[]","lines":[3,3]}]}"#;
        assert_eq!(
            calls_answer(line).ok(),
            Some(Ok(vec![
                TestCall {
                    title: Some("a".to_owned()),
                    title_tokens: r#"["\"a\""]"#.to_owned(),
                    body: r#"["it"]"#.to_owned(),
                    lines: [1, 2],
                },
                TestCall {
                    title: None,
                    title_tokens: r#"["name"]"#.to_owned(),
                    body: "[]".to_owned(),
                    lines: [3, 3],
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
                new_tests_answer(r#"{"ok":{"titles":["a",null],"lines":[["a",[[1,3]]]]}}"#).ok(),
                new_tests_answer(r#"{"unreadable":"HEAD's copy has x"}"#).ok(),
                [
                    r#"{"ok":{"titles":[1],"lines":[]}}"#,
                    r#"{"ok":{"titles":[]}}"#,
                    r#"{"ok":{"titles":[],"formatted":[],"lines":[]}}"#,
                    r#"{"ok":{"titles":[],"lines":[["a",[[1]]]]}}"#,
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
                    lines: vec![("a".to_owned(), vec![[1, 3]])],
                })),
                Some(Err("HEAD's copy has x".to_owned())),
                [true, true, true, true],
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
                    r#"{"ok":[{"name":"n","from":"f","refusal":null,"renamed":null},{"name":"m","from":null,"refusal":null,"renamed":["a/b","a/c"]}]}"#
                )
                .ok(),
                corpus_cases_answer(r#"{"ok":{"side":"head","why":"bad"}}"#).ok(),
                [
                    r#"{"ok":{"side":"left","why":"bad"}}"#,
                    r#"{"ok":{"side":"base"}}"#,
                    r#"{"ok":[{"name":1,"from":null,"refusal":null,"renamed":null}]}"#,
                    r#"{"ok":[{"name":"n","form":null,"refusal":null,"renamed":null}]}"#,
                    r#"{"ok":[{"name":"n","from":null,"refusal":null,"renamed":["a"]}]}"#,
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
                        renamed: None,
                    },
                    ChangedCase {
                        name: "m".to_owned(),
                        from: None,
                        refusal: None,
                        renamed: Some(("a/b".to_owned(), "a/c".to_owned())),
                    },
                ])),
                Some(Err((Side::Head, "bad".to_owned()))),
                [true, true, true, true, true, true],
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
                                line: None,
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
