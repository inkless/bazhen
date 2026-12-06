//! The test calls of a TypeScript test file, as `scripts/test-calls.ts` reads them: falsify asks
//! it through `node scripts/falsify-serve.ts --serve`, one JSON request a line, whose answers
//! hold no lone surrogate.

use serde_json::{Value, json};

use crate::Unreadable;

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
}
