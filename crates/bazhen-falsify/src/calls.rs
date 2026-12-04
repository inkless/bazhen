//! The test calls of a TypeScript test file, as `scripts/test-calls.ts` reads them: falsify asks
//! it through `node scripts/test-calls.ts --serve`, one JSON request a line, so both falsifies read
//! a test file with the same scanner.

use serde_json::{Value, json};

use crate::Unreadable;
use crate::text::lone_surrogates_replaced;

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

impl TestCall {
    /// Whether vitest titles each of the call's cases from its title: its chain, before the call
    /// that takes the title, has an `.each` or a `.for` outside any brackets, as
    /// `it.concurrent.each(rows)("t %s", f)` has. No result of the run then has the title as
    /// written, so the test is found by none. A body that isn't a JSON list of tokens has neither.
    #[must_use]
    pub fn titles_each_case(&self) -> bool {
        let Ok(tokens) = serde_json::from_str::<Vec<String>>(&self.body) else {
            return false;
        };
        let mut depth = 0_usize;
        let mut member = false;
        for token in tokens.iter().take_while(|t| *t != "\0") {
            match token.as_str() {
                "(" | "[" | "{" => depth += 1,
                ")" | "]" | "}" => depth = depth.saturating_sub(1),
                "each" | "for" if member && depth == 0 => return true,
                _ => {}
            }
            member = depth == 0 && matches!(token.as_str(), "." | "?.");
        }
        false
    }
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

    /// The source's code tokens, comments and layout aside.
    ///
    /// # Errors
    ///
    /// As [`Reader::calls`].
    fn tokens(&self, source: &str) -> Result<Read<Vec<String>>, Unreadable>;
}

/// The request line for the calls of `source`.
#[must_use]
pub fn calls_request(source: &str) -> String {
    json!({ "calls": source }).to_string()
}

/// The request line for the code tokens of `source`.
#[must_use]
pub fn tokens_request(source: &str) -> String {
    json!({ "tokens": source }).to_string()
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
    let value: Value =
        serde_json::from_str(&lone_surrogates_replaced(line)).map_err(Unreadable::AnswerNotJson)?;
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

/// The tokens an answer to [`tokens_request`] gives.
///
/// # Errors
///
/// An answer that isn't one: falsify fails rather than read code as unchanged.
pub fn tokens_answer(line: &str) -> Result<Read<Vec<String>>, Unreadable> {
    let tokens = match answered(line)? {
        Ok(tokens) => tokens,
        Err(why) => return Ok(Err(why)),
    };
    tokens
        .as_array()
        .ok_or_else(|| not_answer("tokens that aren't a list"))?
        .iter()
        .map(|token| {
            token
                .as_str()
                .map(str::to_owned)
                .ok_or_else(|| not_answer("a token that isn't a string"))
        })
        .collect::<Result<_, _>>()
        .map(Ok)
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
        let line = r#"{"ok":[{"title":"a","titleTokens":"[\"\\\"a\\\"\"]","body":"[\"it\"]"},{"titleTokens":"[\"name\"]","body":"[]"},{"title":"\ud800x","titleTokens":"[]","body":"[]"}]}"#;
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
                // JSON.stringify writes a lone surrogate as an escape, which reads as U+FFFD.
                TestCall {
                    title: Some("\u{fffd}x".to_owned()),
                    title_tokens: "[]".to_owned(),
                    body: "[]".to_owned(),
                },
            ]))
        );
    }

    #[test]
    fn tells_a_call_whose_chain_titles_each_case_from_one_whose_title_is_its_own() {
        let titled = |body: &[&str]| TestCall {
            title: Some("t %s".to_owned()),
            title_tokens: "[]".to_owned(),
            body: serde_json::to_string(body).unwrap_or_default(),
        };
        let calls = [
            titled(&["it", ".", "each", "(", "rows", ")", "(", "\0", ")"]),
            titled(&[
                "test",
                ".",
                "concurrent",
                ".",
                "for",
                "(",
                "rows",
                ")",
                "(",
                "\0",
                ")",
            ]),
            titled(&["it", ".", "each", "`a`", "(", "\0", ")"]),
            titled(&["it", "(", "\0", ",", "(", ")", "=>", "x", ".", "each", ")"]),
            titled(&[
                "it", ".", "runIf", "(", "x", ".", "for", ")", "(", "\0", ")",
            ]),
            titled(&["it", "(", "\0", ")"]),
            TestCall {
                body: "it.each(rows)".to_owned(),
                ..titled(&[])
            },
        ];
        assert_eq!(
            calls.map(|c| c.titles_each_case()),
            [true, true, true, false, false, false, false]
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
    fn asks_for_a_source_s_tokens_and_reads_them_refusing_a_list_of_anything_else() {
        assert_eq!(
            (
                tokens_request("a\n"),
                tokens_answer(r#"{"ok":["const","v","=","2"]}"#).ok(),
                tokens_answer(r#"{"unreadable":"unterminated"}"#).ok(),
                tokens_answer(r#"{"ok":["a",1]}"#).is_err(),
                tokens_answer(r#"{"ok":"a"}"#).is_err(),
            ),
            (
                r#"{"tokens":"a\n"}"#.to_owned(),
                Some(Ok(["const", "v", "=", "2"].map(str::to_owned).to_vec())),
                Some(Err("unterminated".to_owned())),
                true,
                true,
            )
        );
    }
}
