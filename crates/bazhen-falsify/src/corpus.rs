//! The standards corpus's cases (`standards/corpus/<family>.toml`), as falsify judges them: each
//! case is a test of `scripts/standards-corpus.test.ts`, run under its name. This reads the case
//! files as `scripts/standards-corpus-cases.ts` does, and refuses what it refuses, but for a rule's
//! pattern, which is a JavaScript regex only the TypeScript runner compiles.
//!
//! A rule's pattern counts in what a case checks as its text, where the TypeScript takes the
//! compiled regex's `source`, which escapes a `/` and a line end: so `a/b` and `a\/b` are one
//! pattern there and two here, and changing one to the other makes the case new here only.

use std::collections::{BTreeMap, HashMap};

use serde_json::{Map, Value as Json};
use toml::Value;

use crate::Unreadable;
use crate::calls::{Literal, Reader, TestLiterals};
use crate::new_tests::FileSides;
use crate::renames::test_ref;
use crate::text::{is_js_space, js_trim};

/// The test file whose tests are the corpus's cases.
pub const CORPUS_TESTS: &str = "scripts/standards-corpus.test.ts";
/// The folder of the case files.
pub const CORPUS_FOLDER: &str = "standards/corpus/";
/// What a case's `from` looks like.
pub const FROM_FORM: &str = "<test file> › <test title>";

const FILE_KEYS: [&str; 3] = ["rules", "base", "case"];
const BASE_KEYS: [&str; 1] = ["files"];
const CASE_KEYS: [&str; 8] = [
    "name", "from", "uses", "args", "files", "drop", "edit", "finding",
];
const EDIT_KEYS: [&str; 3] = ["file", "old", "new"];
const FINDING_KEYS: [&str; 5] = ["rule", "file", "line", "item", "text"];

/// One finding the check gives for a case.
#[derive(Debug, Clone, PartialEq)]
pub struct Finding {
    pub rule: String,
    pub file: String,
    pub line: Option<Value>,
    pub item: Option<String>,
    pub text: String,
}

/// A case with its base, drops and edits applied.
#[derive(Debug, Clone, PartialEq)]
pub struct Case {
    pub family: String,
    pub name: String,
    pub from: Option<String>,
    pub args: toml::Table,
    pub files: BTreeMap<String, String>,
    pub findings: Vec<Finding>,
    /// The pattern of each rule its findings name, by id.
    pub patterns: BTreeMap<String, String>,
}

type Table = toml::Table;

fn only(table: &Table, keys: &[&str], at: &str) -> Result<(), String> {
    match table.keys().find(|key| !keys.contains(&key.as_str())) {
        Some(stray) => Err(format!("{at}: holds {stray}, which a case file doesn't")),
        None => Ok(()),
    }
}

fn text(value: Option<&Value>, at: &str) -> Result<String, String> {
    value
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| format!("{at} isn't a string"))
}

/// `value` as a path relative to the case's tree: no leading or trailing `/`, `.`, `..` or `//`.
fn rel_path(value: Option<&Value>, at: &str) -> Result<String, String> {
    let path = text(value, at)?;
    if path.split('/').any(|part| matches!(part, "" | "." | "..")) {
        return Err(format!(
            "{at} isn't a relative path with no . or .. parts: \"{path}\""
        ));
    }
    Ok(path)
}

fn texts(value: Option<&Value>, at: &str) -> Result<Vec<String>, String> {
    let Some(value) = value else {
        return Ok(Vec::new());
    };
    let items = value
        .as_array()
        .ok_or_else(|| format!("{at} isn't a list of strings"))?;
    items
        .iter()
        .enumerate()
        .map(|(i, item)| text(Some(item), &format!("{at}[{i}]")))
        .collect()
}

fn tree(value: Option<&Value>, at: &str) -> Result<BTreeMap<String, String>, String> {
    let Some(value) = value else {
        return Ok(BTreeMap::new());
    };
    let table = value
        .as_table()
        .ok_or_else(|| format!("{at} isn't a table of paths"))?;
    table
        .iter()
        .map(|(path, body)| {
            let key = rel_path(Some(&Value::String(path.clone())), &format!("{at} key"))?;
            Ok((key, text(Some(body), &format!("{at}.\"{path}\""))?))
        })
        .collect()
}

fn tables<'a>(value: Option<&'a Value>, at: &str) -> Result<Vec<&'a Table>, String> {
    let Some(value) = value else {
        return Ok(Vec::new());
    };
    value
        .as_array()
        .and_then(|items| {
            items
                .iter()
                .map(Value::as_table)
                .collect::<Option<Vec<_>>>()
        })
        .ok_or_else(|| format!("{at} isn't an array of tables"))
}

/// A line number as TOML gives one: a whole number above 0, written as one or as a float.
fn is_line(value: &Value) -> bool {
    match value {
        Value::Integer(n) => *n > 0,
        Value::Float(f) => f.is_finite() && f.fract() == 0.0 && *f > 0.0,
        _ => false,
    }
}

fn finding(table: &Table, at: &str) -> Result<Finding, String> {
    only(table, &FINDING_KEYS, at)?;
    let line = table.get("line").cloned();
    if line.as_ref().is_some_and(|l| !is_line(l)) {
        return Err(format!("{at}.line isn't a line number"));
    }
    Ok(Finding {
        rule: text(table.get("rule"), &format!("{at}.rule"))?,
        file: rel_path(table.get("file"), &format!("{at}.file"))?,
        line,
        item: table
            .get("item")
            .map(|item| text(Some(item), &format!("{at}.item")))
            .transpose()?,
        text: text(table.get("text"), &format!("{at}.text"))?,
    })
}

/// Whether `from` is `<test file> › <test title>`: neither side starting with a space.
fn is_from(from: &str) -> bool {
    let line_end = from
        .find(['\n', '\r', '\u{2028}', '\u{2029}'])
        .unwrap_or(from.len());
    from.chars().next().is_some_and(|c| !is_js_space(c))
        && from.match_indices(" › ").any(|(at, arrow)| {
            at >= 1
                && at < line_end
                && from
                    .get(at + arrow.len()..)
                    .and_then(|rest| rest.chars().next())
                    .is_some_and(|c| !is_js_space(c))
        })
}

/// The case `table` of `family` over `base`, resolved: its files, drops, then edits, in order.
fn resolved(
    family: &str,
    base: &BTreeMap<String, String>,
    table: &Table,
    at: &str,
) -> Result<Case, String> {
    only(table, &CASE_KEYS, at)?;
    let name = text(table.get("name"), &format!("{at}.name"))?;
    if js_trim(&name).is_empty() {
        return Err(format!("{at}.name is empty"));
    }
    let at = format!("{at} (\"{name}\")");
    let from = table
        .get("from")
        .map(|from| text(Some(from), &format!("{at}.from")))
        .transpose()?;
    if from.as_deref().is_some_and(|from| !is_from(from)) {
        return Err(format!("{at}.from isn't {FROM_FORM}"));
    }
    let args = match table.get("args") {
        None => Table::new(),
        Some(Value::Table(args)) => args.clone(),
        Some(_) => return Err(format!("{at}.args isn't a table")),
    };
    texts(table.get("uses"), &format!("{at}.uses"))?;
    let mut files = base.clone();
    files.extend(tree(table.get("files"), &format!("{at}.files"))?);
    for (i, path) in texts(table.get("drop"), &format!("{at}.drop"))?
        .into_iter()
        .enumerate()
    {
        rel_path(
            Some(&Value::String(path.clone())),
            &format!("{at}.drop[{i}]"),
        )?;
        if files.remove(&path).is_none() {
            return Err(format!("{at}.drop names {path}, which it doesn't have"));
        }
    }
    for (i, edit) in tables(table.get("edit"), &format!("{at}.edit"))?
        .into_iter()
        .enumerate()
    {
        let here = format!("{at}.edit[{i}]");
        only(edit, &EDIT_KEYS, &here)?;
        let file = rel_path(edit.get("file"), &format!("{here}.file"))?;
        let old = text(edit.get("old"), &format!("{here}.old"))?;
        let now = text(edit.get("new"), &format!("{here}.new"))?;
        let Some(body) = files.get_mut(&file) else {
            return Err(format!("{here} edits {file}, which it doesn't have"));
        };
        let times = if old.is_empty() {
            0
        } else {
            body.matches(old.as_str()).count()
        };
        if times != 1 {
            return Err(format!(
                "{here}: its old text is in {file} {times} times, not once"
            ));
        }
        *body = body.replacen(old.as_str(), &now, 1);
    }
    let findings = tables(table.get("finding"), &format!("{at}.finding"))?
        .into_iter()
        .enumerate()
        .map(|(i, f)| finding(f, &format!("{at}.finding[{i}]")))
        .collect::<Result<_, _>>()?;
    Ok(Case {
        family: family.to_owned(),
        name,
        from,
        args,
        files,
        findings,
        patterns: BTreeMap::new(),
    })
}

/// The rules a case file declares, each id its family's, each with its pattern as written.
fn rules_of(
    family: &str,
    value: Option<&Value>,
    path: &str,
) -> Result<HashMap<String, String>, String> {
    let Some(value) = value else {
        return Ok(HashMap::new());
    };
    let table = value
        .as_table()
        .ok_or_else(|| format!("{path}: rules isn't a table of ids"))?;
    table
        .iter()
        .map(|(id, pattern)| {
            let at = format!("{path}: rules.\"{id}\"");
            if id
                .strip_prefix(family)
                .and_then(|rest| rest.strip_prefix('.'))
                .is_none_or(str::is_empty)
            {
                return Err(format!(
                    "{at} isn't an id of the {family} family ({family}.<what>)"
                ));
            }
            let source = text(Some(pattern), &at)?;
            if source.is_empty() {
                return Err(format!(
                    "{at} is an empty pattern, which finds every message"
                ));
            }
            Ok((id.clone(), source))
        })
        .collect()
}

/// The family a path names, as `standards/corpus/<family>.toml`.
fn family_of(path: &str) -> Option<&str> {
    path.strip_prefix(CORPUS_FOLDER)?
        .strip_suffix(".toml")
        .filter(|family| !family.is_empty() && !family.contains('/'))
}

/// Every case of the corpus whose files `corpus` holds, by path, each resolved; or why they
/// can't be read, naming the file and case: anything that isn't a case file, a name two cases
/// share, and a finding whose rule its file doesn't declare.
///
/// # Errors
///
/// As above.
pub fn parse_corpus(corpus: &BTreeMap<String, String>) -> Result<Vec<Case>, String> {
    let mut cases: Vec<Case> = Vec::new();
    let mut seen: HashMap<String, String> = HashMap::new();
    for (path, source) in corpus {
        let Some(family) = family_of(path) else {
            return Err(format!(
                "{path} isn't a case file (^standards\\/corpus\\/([^/]+)\\.toml$)"
            ));
        };
        let doc: Table = source
            .parse()
            .map_err(|error: toml::de::Error| format!("{path}: {}", error.message()))?;
        only(&doc, &FILE_KEYS, path)?;
        let ids = rules_of(family, doc.get("rules"), path)?;
        let shared = match doc.get("base") {
            None => Table::new(),
            Some(Value::Table(base)) => base.clone(),
            Some(_) => return Err(format!("{path}: base isn't a table")),
        };
        only(&shared, &BASE_KEYS, &format!("{path}: base"))?;
        let base = tree(shared.get("files"), &format!("{path}: base.files"))?;
        for (i, table) in tables(doc.get("case"), &format!("{path}: case"))?
            .into_iter()
            .enumerate()
        {
            let mut one = resolved(family, &base, table, &format!("{path}: case[{i}]"))?;
            for f in &one.findings {
                let Some(pattern) = ids.get(&f.rule) else {
                    return Err(format!(
                        "{path}: case \"{}\" has a finding of rule {}, which its rules don't declare",
                        one.name, f.rule
                    ));
                };
                one.patterns.insert(f.rule.clone(), pattern.clone());
            }
            if let Some(twin) = seen.get(&one.name) {
                return Err(format!(
                    "{path}: case \"{}\" has the name of a case in {twin}",
                    one.name
                ));
            }
            seen.insert(one.name.clone(), path.clone());
            cases.push(one);
        }
    }
    Ok(cases)
}

fn json_of(value: &Value) -> Json {
    match value {
        Value::String(s) => Json::String(s.clone()),
        Value::Integer(n) => Json::from(*n),
        // JavaScript has one number type, so a whole float reads as the integer it equals: Rust
        // prints a whole float with no fraction, which parses as that integer.
        Value::Float(f) => f
            .to_string()
            .parse::<i64>()
            .map(Json::from)
            .ok()
            .or_else(|| serde_json::Number::from_f64(*f).map(Json::Number))
            .unwrap_or(Json::Null),
        Value::Boolean(b) => Json::Bool(*b),
        Value::Datetime(d) => Json::String(d.to_string()),
        Value::Array(items) => Json::Array(items.iter().map(json_of).collect()),
        Value::Table(table) => Json::Object(
            table
                .iter()
                .map(|(k, v)| (k.clone(), json_of(v)))
                .collect::<Map<_, _>>(),
        ),
    }
}

/// What a case checks, as text that two copies of the case share only when it is the same: its
/// name and `from` don't count, and nor do the lists it names (`uses`); its rules' patterns do.
#[must_use]
pub fn case_content(case: &Case) -> String {
    let findings: Vec<Json> = case
        .findings
        .iter()
        .map(|f| {
            let mut found = Map::new();
            found.insert("rule".to_owned(), Json::String(f.rule.clone()));
            found.insert("file".to_owned(), Json::String(f.file.clone()));
            if let Some(line) = &f.line {
                found.insert("line".to_owned(), json_of(line));
            }
            if let Some(item) = &f.item {
                found.insert("item".to_owned(), Json::String(item.clone()));
            }
            found.insert("text".to_owned(), Json::String(f.text.clone()));
            Json::Object(found)
        })
        .collect();
    serde_json::json!({
        "family": case.family,
        "args": json_of(&Value::Table(case.args.clone())),
        "files": case.files,
        "findings": findings,
        "patterns": case.patterns,
    })
    .to_string()
}

/// Which copy of the corpus couldn't be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Base,
    Head,
}

/// The corpus's cases that are new on the branch: a name the base's corpus doesn't have, or a
/// case that checks something else than the base's case of its name ([`case_content`]).
///
/// # Errors
///
/// A copy that can't be read, HEAD's first, with why.
pub fn changed_cases(
    base: &BTreeMap<String, String>,
    head: &BTreeMap<String, String>,
) -> Result<Vec<Case>, (Side, String)> {
    let after = parse_corpus(head).map_err(|why| (Side::Head, why))?;
    let before = parse_corpus(base).map_err(|why| (Side::Base, why))?;
    let was: HashMap<&str, String> = before
        .iter()
        .map(|c| (c.name.as_str(), case_content(c)))
        .collect();
    Ok(after
        .into_iter()
        .filter(|c| was.get(c.name.as_str()) != Some(&case_content(c)))
        .collect())
}

/// Whether the rest of `text`, after a literal's fixed head, is each of `parts` in turn, each
/// after one character or more.
fn fills(rest: &str, parts: &[String]) -> bool {
    let Some((part, more)) = parts.split_first() else {
        return rest.is_empty();
    };
    rest.char_indices().skip(1).any(|(at, _)| {
        rest.get(at..)
            .and_then(|tail| tail.strip_prefix(part.as_str()))
            .is_some_and(|tail| fills(tail, more))
    }) || (part.is_empty() && more.is_empty() && !rest.is_empty())
}

/// Whether `literal` holds exactly `text`: as one string, or as a template whose `${…}` all fall
/// in the last segment of `text`, a path, each standing for one character or more, once its fixed
/// text names a directory.
fn holds(literal: &Literal, text: &str) -> bool {
    let Some((head, rest)) = literal.split_first() else {
        return text.is_empty();
    };
    if rest.is_empty() {
        return head == text;
    }
    head.contains('/')
        && text
            .strip_prefix(head.as_str())
            .is_some_and(|tail| !tail.contains('/') && fills(tail, rest))
}

fn holding(literals: &[Literal], text: &str) -> usize {
    literals.iter().filter(|l| holds(l, text)).count()
}

/// The texts of `texts` the test whose literals are `found` names as a string literal: in its own
/// call or a helper it reaches, or, unless `own_only`, in the file's code outside every other test
/// call, but never one borrowed from another test.
fn named_in<'a>(found: &TestLiterals, texts: &'a [String], own_only: bool) -> Vec<&'a String> {
    texts
        .iter()
        .filter(|text| {
            if own_only {
                holding(&found.own, text) + holding(&found.reached, text) > 0
            } else {
                holding(&found.all, text) > holding(&found.others, text)
            }
        })
        .collect()
}

/// Every string in `value`, an arg of a case: its strings, and the keys of its tables but, unless
/// `keys`, not its own.
fn strings_in(value: &Value, keys: bool, into: &mut Vec<String>) {
    match value {
        Value::String(s) => into.push(s.clone()),
        Value::Array(items) => items.iter().for_each(|item| strings_in(item, true, into)),
        Value::Table(table) => {
            for (key, item) in table {
                if keys {
                    into.push(key.clone());
                }
                strings_in(item, true, into);
            }
        }
        _ => {}
    }
}

/// Why a new case's `from` doesn't show it moved out of the test it names, or `None` when it
/// does: that test is one in its file at the base and none in it at HEAD, in a test file the branch
/// changed (`olds`, by its exact path at the base). The case must also be tied to that test, so a
/// case can't claim a removed test it has nothing to do with. The test names, as a string literal
/// of its own call, of a helper it reaches or of its file's setup, one of the case's input paths;
/// a case with no findings, one in its own call or a helper it reaches. A string of the case's args
/// there ties it too, so a family that takes no files can move. Each finding's file must be named
/// the same way, or the test's own call must hold the finding's whole text, as for a finding in a
/// file the check names but the test never builds (`standards/signals.toml`). Several cases may
/// name one test, which made several calls; what proves each is the base's check passing it. The
/// tie is a heuristic: a helper many tests reach lets a case claim any of them, so a branch that
/// moves cases also shows each equals a recorded call of its test (docs/standards/testing.md).
///
/// # Errors
///
/// The reader failed.
pub fn moved_refusal(
    case: &Case,
    olds: &BTreeMap<String, FileSides>,
    reader: &dyn Reader,
) -> Result<Option<String>, Unreadable> {
    let Some(from) = &case.from else {
        return Ok(Some("it has no from".to_owned()));
    };
    let Some(r) = test_ref(from) else {
        return Ok(Some(format!("it isn't {FROM_FORM}")));
    };
    let Some(old) = olds.get(&r.file) else {
        return Ok(Some(format!(
            "{} isn't the base path of a .test.ts file the branch changed",
            r.file
        )));
    };
    let at_head = old.other_path();
    for (text, copy, want) in [
        (&old.base, format!("the base's copy of {}", old.file), 1),
        (&old.head, format!("HEAD's copy of {at_head}"), 0),
    ] {
        let tests = match reader.calls(text.as_deref().unwrap_or_default())? {
            Ok(calls) => calls,
            Err(why) => return Ok(Some(format!("{copy} has {why}"))),
        };
        let count = tests
            .iter()
            .filter(|t| t.title.as_deref() == Some(r.title.as_str()))
            .count();
        if count != want {
            return Ok(Some(match (want, count) {
                (0, _) => format!("HEAD still has a test \"{}\" in {at_head}", r.title),
                (_, 0) => format!("the base has no test \"{}\" in {}", r.title, old.file),
                _ => format!("the base has {count} tests \"{}\" in {}", r.title, old.file),
            }));
        }
    }
    let found = match reader.literals(old.base.as_deref().unwrap_or_default(), &r.title)? {
        Ok(found) => found,
        Err(why) => return Ok(Some(format!("the base's copy of {} has {why}", old.file))),
    };
    let inputs: Vec<String> = case.files.keys().cloned().collect();
    let mut wanted = inputs.clone();
    for f in &case.findings {
        if !wanted.contains(&f.file) {
            wanted.push(f.file.clone());
        }
    }
    let named = named_in(&found, &wanted, case.findings.is_empty());
    let mut all_args = Vec::new();
    strings_in(&Value::Table(case.args.clone()), false, &mut all_args);
    let mut arg_texts: Vec<String> = Vec::new();
    for s in all_args {
        if !s.is_empty() && !arg_texts.contains(&s) {
            arg_texts.push(s);
        }
    }
    let own_args = named_in(&found, &arg_texts, true);
    let own = "in its own call or a helper it reaches";
    if !inputs.iter().any(|path| named.contains(&path)) && own_args.is_empty() {
        if inputs.is_empty() && arg_texts.is_empty() {
            return Ok(Some("it has no input to tie it to that test".to_owned()));
        }
        let mut none = Vec::new();
        if !inputs.is_empty() {
            none.push(format!(
                "none of its input paths ({}) as a string literal{}",
                inputs.join(", "),
                if case.findings.is_empty() {
                    format!(" {own}")
                } else {
                    String::new()
                }
            ));
        }
        if !arg_texts.is_empty() {
            none.push(format!(
                "none of its args' strings ({}) {own}",
                arg_texts.join(", ")
            ));
        }
        return Ok(Some(format!("that test names {}", none.join(", and "))));
    }
    let mut unnamed: Vec<&str> = Vec::new();
    for f in &case.findings {
        let whole = found
            .own
            .iter()
            .any(|l| matches!(l.as_slice(), [only] if *only == f.text));
        if !named.contains(&&f.file) && !whole && !unnamed.contains(&f.file.as_str()) {
            unnamed.push(&f.file);
        }
    }
    if !unnamed.is_empty() {
        return Ok(Some(format!(
            "that test doesn't name {}, where its findings are, as a string literal, nor hold their text in its own call",
            unnamed.join(", ")
        )));
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::new_tests::fake::Fake;

    fn corpus(files: &[(&str, &str)]) -> BTreeMap<String, String> {
        files
            .iter()
            .map(|(path, text)| ((*path).to_owned(), (*text).to_owned()))
            .collect()
    }

    const MACROS: &str = r#"
[rules]
"macros.defines-macro" = "^x"

[base.files]
"a.rs" = "base"

[[case]]
name = "flags a macro"
from = "scripts/x.test.ts › flags"
files = { "b.rs" = "macro_rules!" }
drop = ["a.rs"]
[case.args]
macroModules = { "crates/a/src/lib.rs" = "read" }
[[case.finding]]
rule = "macros.defines-macro"
file = "b.rs"
line = 1
text = "b.rs:1: defines a macro"

[[case]]
name = "edits the base"
edit = [{ file = "a.rs", old = "ba", new = "ca" }]
"#;

    #[test]
    fn resolves_each_case_over_its_file_s_base_with_its_drops_and_edits() -> Result<(), String> {
        let cases = parse_corpus(&corpus(&[("standards/corpus/macros.toml", MACROS)]))?;
        let summary: Vec<_> = cases
            .iter()
            .map(|c| {
                (
                    c.name.as_str(),
                    c.from.as_deref(),
                    c.files.clone(),
                    c.patterns.len(),
                )
            })
            .collect();
        assert_eq!(
            summary,
            [
                (
                    "flags a macro",
                    Some("scripts/x.test.ts › flags"),
                    corpus(&[("b.rs", "macro_rules!")]),
                    1
                ),
                ("edits the base", None, corpus(&[("a.rs", "case")]), 0),
            ]
        );
        Ok(())
    }

    #[test]
    fn refuses_whatever_isn_t_a_case_file_naming_where() {
        let one = |text: &str| parse_corpus(&corpus(&[("standards/corpus/m.toml", text)])).err();
        let case = |body: &str| one(&format!("[[case]]\nname = \"c\"\n{body}"));
        assert_eq!(
            [
                parse_corpus(&corpus(&[("standards/corpus/a/b.toml", "")])).err(),
                one("stray = 1"),
                one("[rules]\n\"other.x\" = \"p\""),
                one("[rules]\n\"m.x\" = \"\""),
                one("base = 1"),
                one("[[case]]\nname = \" \""),
                case("from = \"no arrow\""),
                case("args = 1"),
                case("uses = [1]"),
                case("uses = \"x\""),
                case("files = { \"../a\" = \"x\" }"),
                case("drop = [\"a\"]"),
                case("edit = [{ file = \"a\", old = \"x\", new = \"y\" }]"),
                case("files = { a = \"xx\" }\nedit = [{ file = \"a\", old = \"x\", new = \"y\" }]"),
                case("[[case.finding]]\nrule = \"m.x\"\nfile = \"a\"\ntext = \"t\""),
                case("[[case.finding]]\nrule = \"m.x\"\nfile = \"a\"\nline = 0\ntext = \"t\""),
                one("[[case]]\nname = \"c\"\n[[case]]\nname = \"c\""),
            ]
            .map(Option::unwrap_or_default),
            [
                "standards/corpus/a/b.toml isn't a case file (^standards\\/corpus\\/([^/]+)\\.toml$)",
                "standards/corpus/m.toml: holds stray, which a case file doesn't",
                "standards/corpus/m.toml: rules.\"other.x\" isn't an id of the m family (m.<what>)",
                "standards/corpus/m.toml: rules.\"m.x\" is an empty pattern, which finds every message",
                "standards/corpus/m.toml: base isn't a table",
                "standards/corpus/m.toml: case[0].name is empty",
                "standards/corpus/m.toml: case[0] (\"c\").from isn't <test file> › <test title>",
                "standards/corpus/m.toml: case[0] (\"c\").args isn't a table",
                "standards/corpus/m.toml: case[0] (\"c\").uses[0] isn't a string",
                "standards/corpus/m.toml: case[0] (\"c\").uses isn't a list of strings",
                "standards/corpus/m.toml: case[0] (\"c\").files key isn't a relative path with no . or .. parts: \"../a\"",
                "standards/corpus/m.toml: case[0] (\"c\").drop names a, which it doesn't have",
                "standards/corpus/m.toml: case[0] (\"c\").edit[0] edits a, which it doesn't have",
                "standards/corpus/m.toml: case[0] (\"c\").edit[0]: its old text is in a 2 times, not once",
                "standards/corpus/m.toml: case \"c\" has a finding of rule m.x, which its rules don't declare",
                "standards/corpus/m.toml: case[0] (\"c\").finding[0].line isn't a line number",
                "standards/corpus/m.toml: case \"c\" has the name of a case in standards/corpus/m.toml",
            ]
        );
    }

    #[test]
    fn takes_a_case_as_new_only_when_what_it_checks_changed() {
        let base = corpus(&[("standards/corpus/macros.toml", MACROS)]);
        let moved = MACROS
            .replace(
                "name = \"flags a macro\"",
                "name = \"flags a macro\"\nuses = [\"x\"]",
            )
            .replace("from = \"scripts/x.test.ts › flags\"\n", "");
        let changed = MACROS.replace("\"^x\"", "\"^y\"");
        let renamed = MACROS.replace("edits the base", "edits it");
        let names = |head: &str| {
            changed_cases(&base, &corpus(&[("standards/corpus/macros.toml", head)]))
                .map(|cases| cases.into_iter().map(|c| c.name).collect::<Vec<_>>())
        };
        assert_eq!(
            [
                names(&moved),
                names(&changed),
                names(&renamed),
                names(&MACROS.replace("line = 1", "line = 1.0")),
                names("x ="),
                changed_cases(&corpus(&[("x", "")]), &base)
                    .map(|c| c.len())
                    .map(|n| vec![n.to_string()]),
            ]
            .map(|found| found.map_err(|(side, _)| side)),
            [
                Ok(vec![]),
                Ok(vec!["flags a macro".to_owned()]),
                Ok(vec!["edits it".to_owned()]),
                Ok(vec![]),
                Err(Side::Head),
                Err(Side::Base),
            ]
        );
    }

    fn literals(
        own: &[&[&str]],
        reached: &[&[&str]],
        others: &[&[&str]],
        all: &[&[&str]],
    ) -> TestLiterals {
        let list = |ls: &[&[&str]]| -> Vec<Literal> {
            ls.iter()
                .map(|l| l.iter().map(|s| (*s).to_owned()).collect())
                .collect()
        };
        TestLiterals {
            own: list(own),
            reached: list(reached),
            others: list(others),
            all: list(all),
        }
    }

    #[test]
    fn holds_a_template_s_text_only_within_the_last_segment_of_a_path() {
        let l = |parts: &[&str]| -> Literal { parts.iter().map(|s| (*s).to_owned()).collect() };
        assert_eq!(
            [
                holds(&l(&["crates/h/src/t", ".rs"]), "crates/h/src/t0.rs"),
                holds(&l(&["crates/h/src/t", ".rs"]), "crates/h/src/t.rs"),
                holds(&l(&["crates/h/src/t", ".rs"]), "crates/h/src/t0/x.rs"),
                holds(&l(&["", "/a.rs"]), "x/a.rs"),
                holds(&l(&["a/", ""]), "a/b"),
                holds(&l(&["a/", "-", ".rs"]), "a/x-y.rs"),
                holds(&l(&["a/b"]), "a/b"),
            ],
            [true, false, false, false, true, true, true]
        );
    }

    #[test]
    fn ties_a_moved_case_to_the_removed_test_only_through_what_that_test_names()
    -> Result<(), Unreadable> {
        let source = "base";
        let olds = BTreeMap::from([(
            "scripts/x.test.ts".to_owned(),
            FileSides {
                file: "scripts/x.test.ts".to_owned(),
                base: Some(source.to_owned()),
                head: Some("head".to_owned()),
                counterpart: None,
            },
        )]);
        let reader = |found: TestLiterals| {
            Fake::default()
                .with(source, &["flags", "other"])
                .with("head", &["other"])
                .with_literals(source, "flags", Ok(found))
        };
        let cases =
            parse_corpus(&corpus(&[("standards/corpus/macros.toml", MACROS)])).unwrap_or_default();
        let Some(case) = cases.first() else {
            return Err(Unreadable::NotTestCalls("no case".to_owned()));
        };
        let why = |found: TestLiterals, case: &Case| moved_refusal(case, &olds, &reader(found));
        let elsewhere = Case {
            from: Some("scripts/y.test.ts › flags".to_owned()),
            ..case.clone()
        };
        let kept = Case {
            from: Some("scripts/x.test.ts › other".to_owned()),
            ..case.clone()
        };
        assert_eq!(
            [
                why(literals(&[&["b.rs"]], &[], &[], &[&["b.rs"]]), case)?,
                why(literals(&[&["read"]], &[], &[], &[]), case)?,
                why(literals(&[&["b.rs:1: defines a macro"], &["crates/a/src/lib.rs"]], &[], &[], &[]), case)?,
                why(literals(&[], &[], &[&["b.rs"]], &[&["b.rs"]]), case)?,
                why(literals(&[], &[], &[], &[]), &elsewhere)?,
                why(literals(&[], &[], &[], &[]), &kept)?,
            ],
            [
                None,
                Some("that test doesn't name b.rs, where its findings are, as a string literal, nor hold their text in its own call".to_owned()),
                None,
                Some("that test names none of its input paths (b.rs) as a string literal, and none of its args' strings (crates/a/src/lib.rs, read) in its own call or a helper it reaches".to_owned()),
                Some("scripts/y.test.ts isn't the base path of a .test.ts file the branch changed".to_owned()),
                Some("HEAD still has a test \"other\" in scripts/x.test.ts".to_owned()),
            ]
        );
        Ok(())
    }
}
