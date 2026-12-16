//! A branch's new TypeScript tests: the titles a test file has more of at HEAD than at the base.

use crate::Unreadable;
use crate::calls::Reader;
use crate::changes::{ONLY_TYPESCRIPT, reads_as_typescript};
use crate::report::Span;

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

/// The new tests of a file, and why it couldn't be read when it couldn't.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewTitles {
    pub titles: Vec<String>,
    /// Those of `titles` a new call titles each case from, as vitest's `.each` and `.for` do.
    pub formatted: Vec<String>,
    /// Each of `titles` with the lines of every call at HEAD that has it.
    pub lines: Vec<(String, Vec<Span>)>,
    pub unreadable: Option<String>,
}

/// The titles of the tests in a test file that HEAD has more of than the base, as the reader
/// counts them, each whose title it can't read as one [`unparsed_in`] marker. So is a side that
/// can't be read at all, with why, and a file whose path on either side isn't plain TypeScript.
/// `sides.file` is the path at HEAD.
///
/// # Errors
///
/// The reader failed.
pub fn changed_tests(sides: &FileSides, reader: &dyn Reader) -> Result<NewTitles, Unreadable> {
    let file = &sides.file;
    let unparsed = |why: String| NewTitles {
        titles: vec![unparsed_in(file)],
        formatted: Vec::new(),
        lines: Vec::new(),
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
    let head = sides.head.as_deref().unwrap_or_default();
    let found = match reader.new_tests(sides.base.as_deref(), head)? {
        Ok(found) => found,
        Err(why) => return Ok(unparsed(why)),
    };
    let mut titles: Vec<String> = Vec::new();
    for title in found.titles {
        let title = title.unwrap_or_else(|| unparsed_in(file));
        if !titles.contains(&title) {
            titles.push(title);
        }
    }
    Ok(NewTitles {
        titles,
        formatted: found.formatted,
        lines: found.lines,
        unreadable: None,
    })
}

#[cfg(test)]
pub(crate) mod fake {
    //! A [`Reader`] over sources the test names, for the modules that read tests.

    use std::collections::{BTreeMap, HashMap};

    use crate::Unreadable;
    use crate::calls::{
        ChangedCase, FileRefs, NewTests, Read, Reader, Side, TestCall, TestLiterals,
    };
    use crate::new_tests::FileSides;
    use crate::report::{Listing, Report, RunReport, Written};

    /// A call titled `title` whose body is `body`; `None` for a title that can't be read, which is
    /// counted by `body` as its title's tokens.
    pub(crate) fn call(title: Option<&str>, body: &str) -> TestCall {
        TestCall {
            title: title.map(str::to_owned),
            title_tokens: body.to_owned(),
            body: body.to_owned(),
            lines: [1, 1],
        }
    }

    #[derive(Debug, Default)]
    pub(crate) struct Fake {
        pub(crate) calls: HashMap<String, Read<Vec<TestCall>>>,
        pub(crate) literals: HashMap<(String, String), Read<TestLiterals>>,
        /// By HEAD's copy: none new for one it doesn't hold.
        pub(crate) new_tests: HashMap<String, Read<NewTests>>,
        /// By path: nothing named for one it doesn't hold.
        pub(crate) refs: HashMap<String, FileRefs>,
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

        fn new_tests(&self, _base: Option<&str>, head: &str) -> Result<Read<NewTests>, Unreadable> {
            Ok(self
                .new_tests
                .get(head)
                .cloned()
                .unwrap_or_else(|| Ok(NewTests::default())))
        }

        fn fails_test(&self, _source: &str, _title: &str) -> Result<bool, Unreadable> {
            Ok(false)
        }

        fn changes_code(&self, before: &str, after: &str) -> Result<bool, Unreadable> {
            Ok(before != after)
        }

        fn refs(&self, path: &str, _source: &str) -> Result<FileRefs, Unreadable> {
            Ok(self.refs.get(path).cloned().unwrap_or_default())
        }

        fn exports(
            &self,
            _manifests: &[(String, String)],
        ) -> Result<Read<BTreeMap<String, String>>, Unreadable> {
            Ok(Ok(BTreeMap::new()))
        }

        fn manifest_names(&self, _manifest: &str) -> Result<Vec<String>, Unreadable> {
            Ok(Vec::new())
        }

        fn corpus_cases(
            &self,
            _base: &BTreeMap<String, String>,
            _head: &BTreeMap<String, String>,
            _olds: &BTreeMap<String, FileSides>,
        ) -> Result<Result<Vec<ChangedCase>, (Side, String)>, Unreadable> {
            Ok(Ok(Vec::new()))
        }

        fn report(&self, _report: &str, _records: &str) -> Result<RunReport, Unreadable> {
            Ok(RunReport {
                written: Written::Missing,
                whole: None,
                recorded: Report::default(),
            })
        }

        fn listing(&self, _listing: &str, _roots: &[&str]) -> Result<Listing, Unreadable> {
            Ok(Listing {
                written: Written::Missing,
                projects: None,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fake::Fake;
    use super::*;
    use crate::calls::NewTests;

    fn sides(file: &str, base: Option<&str>, head: &str, counterpart: Option<&str>) -> FileSides {
        FileSides {
            file: file.to_owned(),
            base: base.map(str::to_owned),
            head: Some(head.to_owned()),
            counterpart: counterpart.map(str::to_owned),
        }
    }

    #[test]
    fn names_the_new_tests_whose_titles_can_t_be_read_once_unparsed() -> Result<(), Unreadable> {
        let mut reader = Fake::default();
        reader.new_tests.insert(
            "head".to_owned(),
            Ok(NewTests {
                titles: vec![
                    Some("a".to_owned()),
                    None,
                    Some(unparsed_in("x.test.ts")),
                    Some("b %s".to_owned()),
                ],
                formatted: vec!["b %s".to_owned()],
                lines: vec![("b %s".to_owned(), vec![[2, 4]])],
            }),
        );
        let found = changed_tests(&sides("x.test.ts", Some("base"), "head", None), &reader)?;
        assert_eq!(
            found,
            NewTitles {
                titles: vec!["a".to_owned(), unparsed_in("x.test.ts"), "b %s".to_owned()],
                formatted: vec!["b %s".to_owned()],
                lines: vec![("b %s".to_owned(), vec![[2, 4]])],
                unreadable: None,
            }
        );
        Ok(())
    }

    #[test]
    fn counts_a_file_it_can_t_read_as_one_unparsed_test_saying_why() -> Result<(), Unreadable> {
        let mut reader = Fake::default();
        reader
            .new_tests
            .insert("bad".to_owned(), Err("HEAD's copy has x".to_owned()));
        let why = |s: &FileSides| -> Result<_, Unreadable> {
            let found = changed_tests(s, &reader)?;
            Ok((found.titles == [unparsed_in(&s.file)], found.unreadable))
        };
        let t = |why: &str| (true, Some(why.to_owned()));
        assert_eq!(
            [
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
                t("HEAD's copy has x"),
                t(ONLY_TYPESCRIPT),
                t(&format!(
                    "{ONLY_TYPESCRIPT}, and its base copy is x.test.tsx"
                )),
            ]
        );
        Ok(())
    }
}
