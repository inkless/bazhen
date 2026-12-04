//! A branch's new TypeScript tests: the titles a test file has more of at HEAD than at the base.

use std::collections::HashMap;

use crate::Unreadable;
use crate::calls::{Reader, TestCall};
use crate::changes::{ONLY_TYPESCRIPT, reads_as_typescript};

/// A test: its file and its title.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TestRef {
    pub file: String,
    pub title: String,
}

impl TestRef {
    #[must_use]
    pub fn new(file: &str, title: &str) -> Self {
        Self {
            file: file.to_owned(),
            title: title.to_owned(),
        }
    }
}

/// `<file> › <title>`, as falsify names a test.
pub const IN_FILE: &str = " › ";

/// A test file's text at the base and at HEAD, `None` where that side has no such file.
/// `counterpart` is its path on the side `file` doesn't name, when git renamed it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FileSides {
    pub file: String,
    pub base: Option<String>,
    pub head: Option<String>,
    pub counterpart: Option<String>,
}

impl FileSides {
    /// The file's path on its other side.
    #[must_use]
    pub fn other_path(&self) -> &str {
        self.counterpart.as_deref().unwrap_or(&self.file)
    }
}

/// The title of the new tests in `file` whose titles can't be read: it classifies as INVALID, so
/// it needs a control.
#[must_use]
pub fn unparsed_in(file: &str) -> String {
    format!("<unparsed test in {file}>")
}

/// What a test is counted by: its title, or the tokens of one that can't be read.
fn counted_by(call: &TestCall) -> String {
    call.title
        .clone()
        .unwrap_or_else(|| format!("\0{}", call.title_tokens))
}

/// The new tests of a file, and why it couldn't be read when it couldn't.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewTitles {
    pub titles: Vec<String>,
    /// Those of `titles` a new call titles each case from ([`TestCall::titles_each_case`]).
    pub formatted: Vec<String>,
    pub unreadable: Option<String>,
}

/// The titles of the tests in a test file that HEAD has more of than the base, read from both
/// sides' test calls, so a test that only moved, or whose body or layout changed under its
/// title, isn't new. A test whose title can't be read counts by its title's tokens, and each new
/// one adds an [`unparsed_in`] marker. So does a side that can't be read at all, with why, and a
/// file whose path on either side isn't plain TypeScript. A new title a new call titles each case
/// from is `formatted` too. `sides.file` is the path at HEAD.
///
/// # Errors
///
/// The reader failed.
pub fn changed_tests(sides: &FileSides, reader: &dyn Reader) -> Result<NewTitles, Unreadable> {
    let file = &sides.file;
    let unparsed = |why: String| NewTitles {
        titles: vec![unparsed_in(file)],
        formatted: Vec::new(),
        unreadable: Some(why),
    };
    let counterpart = sides.other_path();
    if !reads_as_typescript(file) {
        return Ok(unparsed(ONLY_TYPESCRIPT.to_owned()));
    }
    if !reads_as_typescript(counterpart) {
        return Ok(unparsed(format!(
            "{ONLY_TYPESCRIPT}, and its base copy is {counterpart}"
        )));
    }
    let before = match &sides.base {
        None => Vec::new(),
        Some(text) => match reader.calls(text)? {
            Ok(calls) => calls,
            Err(why) => return Ok(unparsed(format!("the base's copy has {why}"))),
        },
    };
    let after = match reader.calls(sides.head.as_deref().unwrap_or_default())? {
        Ok(calls) => calls,
        Err(why) => return Ok(unparsed(format!("HEAD's copy has {why}"))),
    };
    let mut left: HashMap<String, i64> = HashMap::new();
    for call in &before {
        *left.entry(counted_by(call)).or_default() += 1;
    }
    let mut titles: Vec<String> = Vec::new();
    let mut formatted: Vec<String> = Vec::new();
    for call in &after {
        let count = left.entry(counted_by(call)).or_default();
        if *count <= 0 {
            let title = call.title.clone().unwrap_or_else(|| unparsed_in(file));
            if call.title.is_some() && call.titles_each_case() && !formatted.contains(&title) {
                formatted.push(title.clone());
            }
            if !titles.contains(&title) {
                titles.push(title);
            }
        }
        *count -= 1;
    }
    Ok(NewTitles {
        titles,
        formatted,
        unreadable: None,
    })
}

#[cfg(test)]
pub(crate) mod fake {
    //! A [`Reader`] over sources the test names, for the modules that read tests.

    use std::collections::HashMap;

    use crate::Unreadable;
    use crate::calls::{Read, Reader, TestCall, TestLiterals};

    /// A call titled `title` whose body is `body`; `None` for a title that can't be read, which is
    /// counted by `body` as its title's tokens.
    pub(crate) fn call(title: Option<&str>, body: &str) -> TestCall {
        TestCall {
            title: title.map(str::to_owned),
            title_tokens: body.to_owned(),
            body: body.to_owned(),
        }
    }

    #[derive(Debug, Default)]
    pub(crate) struct Fake {
        pub(crate) calls: HashMap<String, Read<Vec<TestCall>>>,
        pub(crate) literals: HashMap<(String, String), Read<TestLiterals>>,
        pub(crate) tokens: HashMap<String, Read<Vec<String>>>,
    }

    impl Fake {
        /// Calls titled each of `titles` in turn, each with the body `<title>()`.
        pub(crate) fn with(mut self, source: &str, titles: &[&str]) -> Self {
            let calls = titles
                .iter()
                .map(|t| call(Some(t), &format!("{t}()")))
                .collect();
            self.calls.insert(source.to_owned(), Ok(calls));
            self
        }

        pub(crate) fn with_calls(mut self, source: &str, calls: Read<Vec<TestCall>>) -> Self {
            self.calls.insert(source.to_owned(), calls);
            self
        }

        pub(crate) fn with_literals(
            mut self,
            source: &str,
            title: &str,
            found: Read<TestLiterals>,
        ) -> Self {
            self.literals
                .insert((source.to_owned(), title.to_owned()), found);
            self
        }
    }

    impl Reader for Fake {
        fn calls(&self, source: &str) -> Result<Read<Vec<TestCall>>, Unreadable> {
            Ok(self.calls.get(source).cloned().unwrap_or(Ok(Vec::new())))
        }

        fn literals(&self, source: &str, title: &str) -> Result<Read<TestLiterals>, Unreadable> {
            Ok(self
                .literals
                .get(&(source.to_owned(), title.to_owned()))
                .cloned()
                .unwrap_or(Ok(TestLiterals::default())))
        }

        fn tokens(&self, source: &str) -> Result<Read<Vec<String>>, Unreadable> {
            Ok(self
                .tokens
                .get(source)
                .cloned()
                .unwrap_or_else(|| Ok(source.split_whitespace().map(str::to_owned).collect())))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fake::{Fake, call};
    use super::*;

    fn sides(file: &str, base: Option<&str>, head: &str, counterpart: Option<&str>) -> FileSides {
        FileSides {
            file: file.to_owned(),
            base: base.map(str::to_owned),
            head: Some(head.to_owned()),
            counterpart: counterpart.map(str::to_owned),
        }
    }

    #[test]
    fn counts_a_title_new_only_when_head_has_more_of_it_than_the_base() -> Result<(), Unreadable> {
        let reader = Fake::default()
            .with("base", &["a", "b", "b"])
            .with("head", &["b", "c", "a", "b", "b", "c"]);
        let found = changed_tests(&sides("x.test.ts", Some("base"), "head", None), &reader)?;
        let added = changed_tests(&sides("x.test.ts", None, "head", None), &reader)?;
        assert_eq!(
            (found.titles, found.unreadable, added.titles),
            (
                vec!["c".to_owned(), "b".to_owned()],
                None,
                vec!["b".to_owned(), "c".to_owned(), "a".to_owned()]
            )
        );
        Ok(())
    }

    #[test]
    fn counts_a_title_it_can_t_read_by_its_tokens_and_names_each_new_one_unparsed()
    -> Result<(), Unreadable> {
        let reader = Fake::default()
            .with_calls(
                "base",
                Ok(vec![
                    call(None, "name"),
                    call(None, "gone"),
                    call(None, "left"),
                ]),
            )
            .with_calls(
                "head",
                Ok(vec![
                    call(None, "name"),
                    call(None, "other"),
                    call(None, "more"),
                ]),
            );
        let found = changed_tests(&sides("x.test.ts", Some("base"), "head", None), &reader)?;
        assert_eq!(found.titles, [unparsed_in("x.test.ts")]);
        Ok(())
    }

    #[test]
    fn marks_a_new_title_formatted_when_a_new_call_of_it_titles_each_case() -> Result<(), Unreadable>
    {
        let each = |title: &str| TestCall {
            body: serde_json::json!(["it", ".", "each", "(", "rows", ")", "(", "\0", ")"])
                .to_string(),
            ..call(Some(title), "")
        };
        let reader = Fake::default()
            .with_calls("base", Ok(vec![each("old %s")]))
            .with_calls(
                "head",
                Ok(vec![
                    each("old %s"),
                    each("new %s"),
                    call(Some("plain"), "plain()"),
                ]),
            );
        let found = changed_tests(&sides("x.test.ts", Some("base"), "head", None), &reader)?;
        assert_eq!(
            (found.titles, found.formatted),
            (
                vec!["new %s".to_owned(), "plain".to_owned()],
                vec!["new %s".to_owned()]
            )
        );
        Ok(())
    }

    #[test]
    fn counts_a_file_it_can_t_read_as_one_unparsed_test_saying_why() -> Result<(), Unreadable> {
        let reader = Fake::default()
            .with_calls("bad", Err("an unterminated literal at offset 3".to_owned()))
            .with("good", &["a"]);
        let why = |s: &FileSides| -> Result<_, Unreadable> {
            let found = changed_tests(s, &reader)?;
            Ok((found.titles == [unparsed_in(&s.file)], found.unreadable))
        };
        let t = |why: &str| (true, Some(why.to_owned()));
        assert_eq!(
            [
                why(&sides("x.test.ts", Some("bad"), "good", None))?,
                why(&sides("x.test.ts", Some("good"), "bad", None))?,
                why(&sides("x.test.tsx", None, "good", None))?,
                why(&sides(
                    "x.test.ts",
                    Some("good"),
                    "good",
                    Some("x.test.tsx")
                ))?,
            ],
            [
                t("the base's copy has an unterminated literal at offset 3"),
                t("HEAD's copy has an unterminated literal at offset 3"),
                t(ONLY_TYPESCRIPT),
                t(&format!(
                    "{ONLY_TYPESCRIPT}, and its base copy is x.test.tsx"
                )),
            ]
        );
        Ok(())
    }
}
