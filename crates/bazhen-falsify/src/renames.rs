//! `Renamed: <old file> › <old title> -> <new file> › <new title>`: a test the base has, moved to
//! another file or given a new title, and otherwise unchanged, isn't new.
//!
//! Known limits, against JavaScript's regexes, on lines no real trailer has: arrows are found
//! without overlap, so in ` -> -> ` only the first is one; a line ends only at `\n` (or `\r\n`), not
//! at a lone `\r`, U+2028 or U+2029 as JavaScript's multiline `$` does; and a trailer's end is
//! trimmed of Rust's whitespace, which isn't JavaScript's `trimEnd` (U+0085 is one, U+FEFF isn't).

use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::Unreadable;
use crate::calls::Reader;
use crate::changes::{ONLY_TYPESCRIPT, reads_as_typescript};
use crate::new_tests::{FileSides, IN_FILE, TestRef};

const ARROW: &str = " -> ";
const RENAMED_FORM: &str = "<old file> › <old title> -> <new file> › <new title>";

/// What falsify prints before the `Renamed:` lines a judged test that is a base test needs.
pub const MOVED_OR_RENAMED: &str = "Some are a test the base has, moved to another file or under a new title. If that is all they are, say so in a commit message on the branch:";

/// One way to read a trailer: the old test and the new.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reading {
    pub from: TestRef,
    pub to: TestRef,
}

/// A `Renamed:` trailer as written, with each reading of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Trailer {
    pub trailer: String,
    pub readings: Vec<Reading>,
}

/// `<file> › <title>`, split at its first `›`, since a path holds none and a title may.
#[must_use]
pub fn test_ref(side: &str) -> Option<TestRef> {
    let (file, title) = side.split_once(IN_FILE)?;
    (!file.is_empty() && !title.is_empty()).then(|| TestRef::new(file, title))
}

/// Each `Renamed:` trailer in the branch's messages, once, in order, with each reading of it:
/// split at each of its arrows in turn, since a title could hold one. A trailer with no reading
/// names no file on one side.
#[must_use]
pub fn rename_trailers(messages: &str) -> Vec<Trailer> {
    let mut lines: Vec<&str> = Vec::new();
    for line in messages.lines() {
        if let Some(written) = line.strip_prefix("Renamed: ")
            && !written.is_empty()
            && !lines.contains(&written.trim_end())
        {
            lines.push(written.trim_end());
        }
    }
    lines
        .into_iter()
        .map(|trailer| {
            let readings = trailer
                .match_indices(ARROW)
                .filter_map(|(at, _)| {
                    let (from, to) = trailer.split_at(at);
                    let to = to.strip_prefix(ARROW)?;
                    Some(Reading {
                        from: test_ref(from)?,
                        to: test_ref(to)?,
                    })
                })
                .collect();
            Trailer {
                trailer: trailer.to_owned(),
                readings,
            }
        })
        .collect()
}

/// The trailer line that says `from` is `to`.
#[must_use]
pub fn renamed_line(Reading { from, to }: &Reading) -> String {
    format!(
        "Renamed: {} › {} -> {} › {}",
        from.file, from.title, to.file, to.title
    )
}

/// A test with a readable title, and its call's tokens, the title's left out.
struct Block {
    title: String,
    body: String,
}

/// The tests in a file with a readable title, or why the file can't be read.
fn tests_in(
    reader: &dyn Reader,
    source: Option<&str>,
) -> Result<Result<Vec<Block>, String>, Unreadable> {
    Ok(reader.calls(source.unwrap_or_default())?.map(|calls| {
        calls
            .into_iter()
            .filter_map(|c| {
                c.title.map(|title| Block {
                    title,
                    body: c.body,
                })
            })
            .collect()
    }))
}

fn titled<'a>(tests: &'a [Block], title: &str) -> Vec<&'a Block> {
    tests.iter().filter(|t| t.title == title).collect()
}

/// Why the test `title` of `to` isn't the base's test `from_title` of `from`, moved to another
/// file or given a new title, or `None` when it is. `from` is the old file at the base, paired with
/// its path at HEAD; `to` the new file at HEAD, paired with its path at the base. It is a rename
/// only when the old title is one test in the old file at the base and none in it at HEAD, the new
/// title one in the new file at HEAD and none in it at the base, and the test's block is the base's
/// with only its title changed. A file whose path on either side isn't plain TypeScript is never
/// read.
///
/// # Errors
///
/// The reader failed.
pub fn rename_refusal(
    from: &FileSides,
    from_title: &str,
    to: &FileSides,
    to_title: &str,
    reader: &dyn Reader,
) -> Result<Option<String>, Unreadable> {
    let old_at_head = from.other_path();
    let new_at_base = to.other_path();
    if let Some(unread) = [
        from.file.as_str(),
        old_at_head,
        new_at_base,
        to.file.as_str(),
    ]
    .into_iter()
    .find(|p| !reads_as_typescript(p))
    {
        return Ok(Some(format!("{unread}: {ONLY_TYPESCRIPT}")));
    }
    let mut read = Vec::new();
    for (text, copy) in [
        (&from.base, format!("the base's copy of {}", from.file)),
        (&from.head, format!("HEAD's copy of {old_at_head}")),
        (&to.base, format!("the base's copy of {new_at_base}")),
        (&to.head, format!("HEAD's copy of {}", to.file)),
    ] {
        match tests_in(reader, text.as_deref())? {
            Ok(tests) => read.push(tests),
            Err(why) => return Ok(Some(format!("{copy} has {why}"))),
        }
    }
    let [old_before, old_after, new_before, new_after] = <[Vec<Block>; 4]>::try_from(read)
        .map_err(|_| Unreadable::NotTestCalls("four copies read as fewer".to_owned()))?;
    let old = titled(&old_before, from_title);
    let many = |n: usize, side: &str, title: &str, file: &str| {
        if n == 0 {
            format!("{side} has no test \"{title}\" in {file}")
        } else {
            format!("{side} has {n} tests \"{title}\" in {file}")
        }
    };
    let [old] = old.as_slice() else {
        return Ok(Some(many(old.len(), "the base", from_title, &from.file)));
    };
    if !titled(&old_after, from_title).is_empty() {
        return Ok(Some(format!(
            "HEAD still has a test \"{from_title}\" in {old_at_head}"
        )));
    }
    if !titled(&new_before, to_title).is_empty() {
        return Ok(Some(format!(
            "the base already has a test \"{to_title}\" in {new_at_base}"
        )));
    }
    let now = titled(&new_after, to_title);
    let [now] = now.as_slice() else {
        return Ok(Some(many(now.len(), "HEAD", to_title, &to.file)));
    };
    Ok((old.body != now.body)
        .then(|| format!("\"{to_title}\" isn't \"{from_title}\" with only its title changed")))
}

/// The one test of the base's in `olds`, the test files a move or rename could have left, that the
/// test `title` of `to` is, moved or under a new title, by the rule [`rename_refusal`] applies.
///
/// # Errors
///
/// The reader failed.
pub fn renamed_from(
    to: &FileSides,
    title: &str,
    olds: &[&FileSides],
    reader: &dyn Reader,
) -> Result<Option<TestRef>, Unreadable> {
    let Ok(now) = tests_in(reader, to.head.as_deref())? else {
        return Ok(None);
    };
    let Some(body) = titled(&now, title).first().map(|t| t.body.clone()) else {
        return Ok(None);
    };
    let mut found = Vec::new();
    for old in olds {
        let Ok(before) = tests_in(reader, old.base.as_deref())? else {
            continue;
        };
        for t in before.iter().filter(|t| t.body == body) {
            if rename_refusal(old, &t.title, to, title, reader)?.is_none() {
                found.push(TestRef::new(&old.file, &t.title));
            }
        }
    }
    Ok(match found.as_slice() {
        [one] => Some(one.clone()),
        _ => None,
    })
}

/// What the trailers do to the branch's new tests.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Applied {
    /// The new tests the trailers show are a base test, each once, in the order found.
    pub renamed: Vec<Reading>,
    /// Each trailer that applies to none, with why, in the trailers' order.
    pub refused: Vec<(String, String)>,
}

/// Which of the branch's new tests `found` the `Renamed:` trailers show are a base test, moved or
/// under a new title, and why each trailer that applies to none doesn't. `olds` holds the files
/// of `leavable_test_files`, by their exact paths at the base; `news` gives a new test's file. A
/// base test named the old test of two tests is neither's, so a trailer per copy can't leave out a
/// copy.
///
/// # Errors
///
/// The reader failed.
pub fn applied_renames(
    found: &[TestRef],
    trailers: &[Trailer],
    olds: &BTreeMap<String, FileSides>,
    news: &dyn Fn(&str) -> FileSides,
    reader: &dyn Reader,
) -> Result<Applied, Unreadable> {
    let mut refusals: HashMap<&str, String> = HashMap::new();
    let mut claims: Vec<(&str, &TestRef, &TestRef)> = Vec::new();
    for to in found {
        for Trailer { trailer, readings } in trailers {
            for reading in readings.iter().filter(|r| r.to == *to) {
                let from = &reading.from;
                let why = match olds.get(&from.file) {
                    None => Some(format!(
                        "{} isn't the base path of a .test.ts file the branch changed",
                        from.file
                    )),
                    Some(old) => {
                        rename_refusal(old, &from.title, &news(&to.file), &to.title, reader)?
                    }
                };
                match why {
                    None => claims.push((trailer, from, to)),
                    Some(why) => {
                        refusals.entry(trailer).or_insert(why);
                    }
                }
            }
        }
    }
    let mut claimants: HashMap<&TestRef, BTreeSet<&TestRef>> = HashMap::new();
    for (_, from, to) in &claims {
        claimants.entry(from).or_default().insert(to);
    }
    let mut applied: BTreeSet<&str> = BTreeSet::new();
    let mut renamed: Vec<Reading> = Vec::new();
    for (trailer, from, to) in &claims {
        if claimants.get(from).map_or(0, BTreeSet::len) > 1 {
            refusals.insert(
                trailer,
                format!(
                    "{} › {} is named the old test of more than one test",
                    from.file, from.title
                ),
            );
            continue;
        }
        applied.insert(trailer);
        if !renamed.iter().any(|r| r.to == **to) {
            renamed.push(Reading {
                from: (*from).clone(),
                to: (*to).clone(),
            });
        }
    }
    let refused = trailers
        .iter()
        .filter(|t| !applied.contains(t.trailer.as_str()))
        .map(|Trailer { trailer, readings }| {
            let why = if readings.is_empty() {
                format!("it names no file: write it as {RENAMED_FORM}")
            } else {
                refusals
                    .get(trailer.as_str())
                    .cloned()
                    .unwrap_or_else(|| "the branch adds no test of that name".to_owned())
            };
            (trailer.clone(), why)
        })
        .collect();
    Ok(Applied { renamed, refused })
}

/// The lines falsify prints of what [`applied_renames`] found, and the new tests left to judge.
#[must_use]
pub fn left_after(found: &[TestRef], applied: &Applied) -> (Vec<String>, Vec<TestRef>) {
    let mut lines: Vec<String> = applied
        .renamed
        .iter()
        .map(|Reading { from, to }| {
            format!(
                "falsify: RENAMED {} › {} (was {} › {}), not judged",
                to.file, to.title, from.file, from.title
            )
        })
        .collect();
    lines.extend(applied.refused.iter().map(|(trailer, why)| {
        format!("falsify: Renamed: {trailer} doesn't apply ({why}), so its test is judged")
    }));
    let gone: BTreeSet<&TestRef> = applied.renamed.iter().map(|r| &r.to).collect();
    let left = found
        .iter()
        .filter(|t| !gone.contains(t))
        .cloned()
        .collect();
    (lines, left)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::new_tests::fake::{Fake, call};

    fn sides(file: &str, base: Option<&str>, head: Option<&str>) -> FileSides {
        FileSides {
            file: file.to_owned(),
            base: base.map(str::to_owned),
            head: head.map(str::to_owned),
            counterpart: None,
        }
    }

    fn t(file: &str, title: &str) -> TestRef {
        TestRef::new(file, title)
    }

    #[test]
    fn reads_each_trailer_once_with_a_reading_at_each_arrow() {
        let messages = "x\n\nRenamed: a.test.ts › old -> b.test.ts › new  \nRenamed: a.test.ts › x -> y -> a.test.ts › z\nRenamed: a.test.ts › old -> b.test.ts › new\nRenamed: old -> new\n";
        let trailers = rename_trailers(messages);
        assert_eq!(
            trailers
                .iter()
                .map(|tr| (tr.trailer.as_str(), tr.readings.clone()))
                .collect::<Vec<_>>(),
            [
                (
                    "a.test.ts › old -> b.test.ts › new",
                    vec![Reading {
                        from: t("a.test.ts", "old"),
                        to: t("b.test.ts", "new")
                    }]
                ),
                (
                    "a.test.ts › x -> y -> a.test.ts › z",
                    vec![
                        Reading {
                            from: t("a.test.ts", "x"),
                            to: t("y -> a.test.ts", "z")
                        },
                        Reading {
                            from: t("a.test.ts", "x -> y"),
                            to: t("a.test.ts", "z")
                        }
                    ]
                ),
                ("old -> new", vec![]),
            ]
        );
    }

    #[test]
    fn takes_a_test_for_the_base_s_only_when_its_block_is_the_base_s_under_a_new_title()
    -> Result<(), Unreadable> {
        let reader = Fake::default()
            .with("old-base", &["old", "kept"])
            .with("old-head", &["kept"])
            .with("twice", &["old", "old"])
            .with("still", &["old", "kept"])
            .with_calls("new-head", Ok(vec![call(Some("new"), "old()")]))
            .with_calls("changed", Ok(vec![call(Some("new"), "other()")]))
            .with("has-new", &["new"])
            .with_calls("bad", Err("an unterminated literal at offset 1".to_owned()));
        let from = |base, head| sides("a.test.ts", Some(base), Some(head));
        let to = |base: Option<&str>, head| sides("b.test.ts", base, Some(head));
        let why = |from: &FileSides, title: &str, to: &FileSides| {
            rename_refusal(from, title, to, "new", &reader)
        };
        let ok = from("old-base", "old-head");
        let renamed_file = FileSides {
            counterpart: Some("a.test.tsx".to_owned()),
            ..ok.clone()
        };
        assert_eq!(
            [
                why(&ok, "old", &to(None, "new-head"))?,
                why(&ok, "gone", &to(None, "new-head"))?,
                why(&from("twice", "old-head"), "old", &to(None, "new-head"))?,
                why(&from("old-base", "still"), "old", &to(None, "new-head"))?,
                why(&ok, "old", &to(Some("has-new"), "new-head"))?,
                why(&ok, "old", &to(None, "old-head"))?,
                why(&ok, "old", &to(None, "changed"))?,
                why(&from("bad", "old-head"), "old", &to(None, "new-head"))?,
                why(&renamed_file, "old", &to(None, "new-head"))?,
            ],
            [
                None,
                Some("the base has no test \"gone\" in a.test.ts".to_owned()),
                Some("the base has 2 tests \"old\" in a.test.ts".to_owned()),
                Some("HEAD still has a test \"old\" in a.test.ts".to_owned()),
                Some("the base already has a test \"new\" in b.test.ts".to_owned()),
                Some("HEAD has no test \"new\" in b.test.ts".to_owned()),
                Some("\"new\" isn't \"old\" with only its title changed".to_owned()),
                Some(
                    "the base's copy of a.test.ts has an unterminated literal at offset 1"
                        .to_owned()
                ),
                Some(format!("a.test.tsx: {ONLY_TYPESCRIPT}")),
            ]
        );
        Ok(())
    }

    #[test]
    fn finds_the_one_base_test_a_new_test_is_and_none_when_two_could_be() -> Result<(), Unreadable>
    {
        let reader = Fake::default()
            .with("a-base", &["old"])
            .with("c-base", &["old"])
            .with_calls("new-head", Ok(vec![call(Some("new"), "old()")]));
        let to = sides("b.test.ts", None, Some("new-head"));
        let a = sides("a.test.ts", Some("a-base"), None);
        let c = sides("c.test.ts", Some("c-base"), None);
        assert_eq!(
            (
                renamed_from(&to, "new", &[&a], &reader)?,
                renamed_from(&to, "new", &[&a, &c], &reader)?,
                renamed_from(&to, "none", &[&a], &reader)?,
            ),
            (Some(t("a.test.ts", "old")), None, None)
        );
        Ok(())
    }

    #[test]
    fn leaves_out_what_a_trailer_shows_and_says_why_each_other_trailer_doesn_t_apply()
    -> Result<(), Unreadable> {
        let reader = Fake::default().with("a-base", &["old", "twin"]).with_calls(
            "b-head",
            Ok(vec![
                call(Some("new"), "old()"),
                call(Some("one"), "twin()"),
                call(Some("two"), "twin()"),
                call(Some("plain"), "plain()"),
            ]),
        );
        let olds = BTreeMap::from([(
            "a.test.ts".to_owned(),
            sides("a.test.ts", Some("a-base"), None),
        )]);
        let news = |file: &str| sides(file, None, Some("b-head"));
        let found = [
            t("b.test.ts", "new"),
            t("b.test.ts", "one"),
            t("b.test.ts", "two"),
            t("b.test.ts", "plain"),
        ];
        let trailers = rename_trailers(
            "Renamed: a.test.ts › old -> b.test.ts › new\n\
             Renamed: a.test.ts › twin -> b.test.ts › one\n\
             Renamed: a.test.ts › twin -> b.test.ts › two\n\
             Renamed: z.test.ts › old -> b.test.ts › plain\n\
             Renamed: a.test.ts › old -> b.test.ts › missing\n\
             Renamed: nothing\n",
        );
        let applied = applied_renames(&found, &trailers, &olds, &news, &reader)?;
        let (lines, left) = left_after(&found, &applied);
        let twin = "a.test.ts › twin is named the old test of more than one test".to_owned();
        assert_eq!(
            (applied.refused, lines.first().cloned(), left),
            (
                vec![
                    (
                        "a.test.ts › twin -> b.test.ts › one".to_owned(),
                        twin.clone()
                    ),
                    ("a.test.ts › twin -> b.test.ts › two".to_owned(), twin),
                    (
                        "z.test.ts › old -> b.test.ts › plain".to_owned(),
                        "z.test.ts isn't the base path of a .test.ts file the branch changed"
                            .to_owned()
                    ),
                    (
                        "a.test.ts › old -> b.test.ts › missing".to_owned(),
                        "the branch adds no test of that name".to_owned()
                    ),
                    (
                        "nothing".to_owned(),
                        format!("it names no file: write it as {RENAMED_FORM}")
                    ),
                ],
                Some(
                    "falsify: RENAMED b.test.ts › new (was a.test.ts › old), not judged".to_owned()
                ),
                vec![
                    t("b.test.ts", "one"),
                    t("b.test.ts", "two"),
                    t("b.test.ts", "plain")
                ],
            )
        );
        Ok(())
    }
}
