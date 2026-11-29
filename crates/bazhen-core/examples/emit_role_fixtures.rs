//! Prints what this crate makes of a role file's text, as `{ "<file>": "<text>" }`, for
//! `cargo xtask schema` to write into `packages/protocol/fixtures/roles/`: for each case, the
//! definition it reads or the problem it names, and the built-in roles as the daemon reads them.
//! A problem a YAML syntax error raises is marked `syntax`, since only the words before the
//! parser's own are this crate's: another reader agrees with the rest word for word.
//!
//! The cases are written here, not read from a file of their own, so each long one stays as short
//! to read as what makes it, and `fixtures/roles/` holds only what this prints.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;

use bazhen_core::role_file::{PROMPT_MAX, SYNTAX, parse_role};
use bazhen_protocol::roles::{BUILTIN_ROLES, RoleDefinition, RoleSource};
use serde::Serialize;

/// A role file of front matter and a body, as one is written.
fn file(front: &str, body: &str) -> String {
    format!("---\n{front}\n---\n{body}\n")
}

const BODY: &str = "Do the work.";

struct Case {
    name: String,
    key: String,
    text: String,
}

fn case(name: impl Into<String>, text: impl Into<String>) -> Case {
    Case {
        name: name.into(),
        key: "tester".to_owned(),
        text: text.into(),
    }
}

/// Cases of front matter, each with the usual body.
fn fronts(fronts: &[(&str, &str)]) -> impl Iterator<Item = Case> {
    fronts
        .iter()
        .map(|&(name, front)| case(name, file(front, BODY)))
}

const KEYS_AND_SCALARS: &[(&str, &str)] = &[
    ("a title alone", "title: Tester"),
    (
        "every key",
        "title: Tester\ndescription: Tests it.\ngrants: [worker, lead]\nsinglePerTask: true\nmaxActiveTasks: 2",
    ),
    (
        "grants as a block list",
        "title: T\ngrants:\n  - worker\n  - reviewer",
    ),
    ("an empty grant list", "title: T\ngrants: []"),
    ("a quoted title", "title: 'Tester: the one'"),
    (
        "a double-quoted title with escapes",
        "title: \"Tab\\there \\u00e9\"",
    ),
    ("a block title", "title: |\n  Two\n  lines"),
    (
        "a folded description",
        "title: T\ndescription: >\n  one\n  two\n",
    ),
    (
        "a multi-line plain title",
        "title: Two\n  lines\n\n  and a third",
    ),
    (
        "a multi-line plain description",
        "title: T\ndescription: one\n  two",
    ),
    ("keys a number and a string", "title: T\n1: a\n\"1\": b"),
    ("keys a bool and a string", "title: T\ntrue: a\n'true': b"),
    ("keys a number twice", "title: T\n1: a\n1.0: b"),
    ("keys null twice", "title: T\n~: a\nnull: b"),
    ("a title keyed twice by quoting", "title: A\n'title': B"),
    ("a title trimmed", "title: '  T  '"),
    ("a title of spaces", "title: '   '"),
    ("an empty title", "title: ''"),
];

/// Lengths at and past each bound, in bytes, code units, code points and graphemes.
fn lengths() -> Vec<Case> {
    let title = |name, title: String| case(name, file(&format!("title: {title}"), BODY));
    let description = |name, description: String| {
        case(
            name,
            file(&format!("title: T\ndescription: {description}"), BODY),
        )
    };
    vec![
        title("a title of 80", "t".repeat(80)),
        title("a title of 81", "t".repeat(81)),
        title("a title of 80 astral", "😀".repeat(80)),
        title("a title of 81 astral", "😀".repeat(81)),
        title("a title of 81 code units", format!("{}t", "😀".repeat(40))),
        title(
            "a title of 81 combined",
            format!("{}e", "e\u{301}".repeat(40)),
        ),
        description("a description of 500", "d".repeat(500)),
        description("a description of 501", "d".repeat(501)),
    ]
}

const SPACES_AND_TYPES: &[(&str, &str)] = &[
    (
        "a title in non-breaking spaces",
        "title: \"\\u00a0T\\u3000\"",
    ),
    ("a title in a byte order mark", "title: \"\\ufeffT\\ufeff\""),
    ("a title in next-lines", "title: \"\\u0085T\\u0085\""),
    ("a title in zero-width spaces", "title: \"\\u200bT\""),
    ("a number title", "title: 12"),
    ("a bool title", "title: true"),
    ("a null title", "title: ~"),
    ("an empty title value", "title:"),
    ("a list title", "title: [a]"),
    ("a map title", "title: {a: b}"),
    ("a null description", "title: T\ndescription: null"),
    ("a number description", "title: T\ndescription: 3"),
    ("singlePerTask True", "title: T\nsinglePerTask: True"),
    ("singlePerTask FALSE", "title: T\nsinglePerTask: FALSE"),
    ("singlePerTask yes", "title: T\nsinglePerTask: yes"),
    ("singlePerTask quoted", "title: T\nsinglePerTask: 'true'"),
    ("singlePerTask 1", "title: T\nsinglePerTask: 1"),
    ("singlePerTask null", "title: T\nsinglePerTask: null"),
];

/// How each kind of YAML scalar reads as a limit.
const MAX_ACTIVE_TASKS: &[&str] = &[
    "1",
    "+3",
    "007",
    "1.0",
    "2.",
    "1e1",
    "1.5e1",
    "0x10",
    "0o7",
    "0b1",
    "0",
    "-1",
    "1.5",
    ".5",
    "1_000",
    "'1'",
    "~",
    "null",
    "NULL",
    "Null",
    "nul",
    ".inf",
    "-.Inf",
    ".nan",
    ".NaN",
    "9007199254740993",
    "1e400",
    "[1]",
    "true",
];

fn max_active_tasks() -> impl Iterator<Item = Case> {
    MAX_ACTIVE_TASKS.iter().map(|value| {
        let front = format!("title: T\nmaxActiveTasks: {value}");
        case(format!("maxActiveTasks {value}"), file(&front, BODY))
    })
}

const GRANTS: &[(&str, &str)] = &[
    ("grants not a list", "title: T\ngrants: worker"),
    ("a grant of no valid role", "title: T\ngrants: [Lead]"),
    ("a grant of a number", "title: T\ngrants: [1]"),
    ("a grant of null", "title: T\ngrants: [~]"),
    (
        "a second grant invalid",
        "title: T\ngrants: [worker, 'a b']",
    ),
];

fn grant_lengths() -> impl Iterator<Item = Case> {
    [("a grant of 33", 32), ("a grant of 32", 31)]
        .into_iter()
        .map(|(name, bs)| {
            let front = format!("title: T\ngrants: [a{}]", "b".repeat(bs));
            case(name, file(&front, BODY))
        })
}

const KEYS_AND_SYNTAX: &[(&str, &str)] = &[
    ("an unknown key", "title: W\nmaxActiveTask: 1"),
    ("two unknown keys", "title: W\nzed: 1\nalpha: 2"),
    ("an unknown key and a bad value", "zed: 1\ntitle: 3"),
    ("a bad value then an unknown key", "title: 3\nzed: 1"),
    ("two bad values", "title: 3\ndescription: 4"),
    ("bad values out of order", "description: 4\ntitle: 3"),
    ("a missing title and a bad grant", "grants: [X]"),
    ("a quoted key", "\"title\": T"),
    ("a number key", "title: T\n1: x"),
    ("a comment", "# a comment\ntitle: T # trailing"),
    ("a flow map", "{title: T, singlePerTask: true}"),
    ("a duplicate key", "title: A\ntitle: B"),
    ("front matter a scalar", "hello"),
    ("front matter a list", "- a"),
    ("front matter null", "~"),
    ("front matter a comment", "# nothing"),
    ("front matter blank", ""),
    ("front matter of spaces", "   "),
    ("a document end marker", "title: T\n..."),
    ("a tab in indentation", "title: T\ngrants:\n\t- worker"),
    ("an unclosed flow", "title: [unclosed\nsecret: hunter2"),
    ("a bad indent", "title: T\n  description: d"),
    ("an unclosed quote", "title: 'T"),
    ("a bad escape", r#"title: "\q""#),
    ("a lone colon", ": x"),
];

/// Front matter's every key, and how each kind of YAML scalar reads in it.
fn front() -> impl Iterator<Item = Case> {
    fronts(KEYS_AND_SCALARS)
        .chain(lengths())
        .chain(fronts(SPACES_AND_TYPES))
        .chain(max_active_tasks())
        .chain(fronts(GRANTS))
        .chain(grant_lengths())
        .chain(fronts(KEYS_AND_SYNTAX))
}

/// Where front matter starts and ends, as whole files.
const LINES: &[(&str, &str)] = &[
    ("no front matter", "Do the work."),
    ("front matter unclosed", "---\ntitle: T\nDo the work."),
    ("nothing between the lines", "---\n---\nDo the work."),
    ("a blank line between", "---\n\n---\nDo the work."),
    ("CRLF lines", "---\r\ntitle: T\r\n---\r\nDo the work.\r\n"),
    (
        "a closing line with spaces",
        "---\ntitle: T\n--- \t\nDo the work.",
    ),
    (
        "a closing line with text",
        "---\ntitle: T\n--- x\nDo the work.\n---\nmore",
    ),
    ("a closing line at the end", "---\ntitle: T\n---"),
    (
        "a closing line of four",
        "---\ntitle: T\n----\nDo it.\n---\nAgain.",
    ),
    (
        "a body with its own rule",
        "---\ntitle: T\n---\nOne.\n---\nTwo.\n",
    ),
    ("a space before the opening", " ---\ntitle: T\n---\nDo it."),
    (
        "a byte order mark first",
        "\u{feff}---\ntitle: T\n---\nDo it.",
    ),
    ("an opening with spaces", "--- \ntitle: T\n---\nDo it."),
];

/// What follows front matter, and how its length is counted.
fn bodies() -> Vec<Case> {
    let body = |name, body: &str| case(name, file("title: W", body));
    let astral = "😀".repeat(PROMPT_MAX / 2);
    vec![
        body("a body of spaces", "  \n"),
        body("a body in a byte order mark", "\u{feff}"),
        body("a body in next-lines", "\u{85}x\u{85}"),
        body("a body trimmed", "\n\n  Test it.  \n\n"),
        body("a body of 10000", &"p".repeat(PROMPT_MAX)),
        body("a body of 10001", &"p".repeat(PROMPT_MAX + 1)),
        body("a body of 10000 astral", &astral),
        body("a body of 10001 astral", &format!("{astral}p")),
        body("a body of 10000 accents", &"é".repeat(PROMPT_MAX)),
        case(
            "a replacement character",
            file("title: W\u{fffd}", "x\u{fffd}"),
        ),
    ]
}

fn shape() -> impl Iterator<Item = Case> {
    LINES
        .iter()
        .map(|&(name, text)| case(name, text))
        .chain(bodies())
}

/// File names, as the role's key.
fn keys() -> impl Iterator<Item = Case> {
    let named = |name: String, key: String, text: &str| Case {
        name,
        key,
        text: text.to_owned(),
    };
    let keys = ["Worker", "1worker", "-a", "a_b", "a.b", ""]
        .map(str::to_owned)
        .into_iter()
        .chain([format!("a{}", "b".repeat(32)), "é".to_owned()]);
    let plain = file("title: W", BODY);
    keys.map(|key| {
        let quoted = serde_json::Value::from(key.as_str()).to_string();
        (format!("a file named {quoted}"), key)
    })
    .chain([
        ("a file named a-1".to_owned(), "a-1".to_owned()),
        ("a file of 32".to_owned(), format!("a{}", "b".repeat(31))),
    ])
    .map(move |(name, key)| named(name, key, &plain))
    .chain([named(
        "a bad name and no front matter".to_owned(),
        "Bad".to_owned(),
        "x",
    )])
}

#[derive(Debug, Serialize)]
struct Fixture {
    name: String,
    key: String,
    text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    role: Option<RoleDefinition>,
    #[serde(skip_serializing_if = "Option::is_none")]
    problem: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    syntax: Option<bool>,
}

fn cases() -> Result<Vec<Fixture>, String> {
    let mut names = BTreeSet::new();
    front()
        .chain(shape())
        .chain(keys())
        .map(|Case { name, key, text }| {
            if !names.insert(name.clone()) {
                return Err(format!("two role fixture cases are named {name}"));
            }
            let (role, problem) = match parse_role(&key, text.as_bytes(), RoleSource::User) {
                Ok(role) => (Some(role), None),
                Err(problem) => (None, Some(problem)),
            };
            let syntax = problem
                .as_deref()
                .filter(|problem| problem.starts_with(SYNTAX))
                .map(|_| true);
            Ok(Fixture {
                name,
                key,
                text,
                role,
                problem,
                syntax,
            })
        })
        .collect()
}

/// The built-in roles, as the daemon reads the files it ships.
fn builtins() -> Result<Vec<RoleDefinition>, String> {
    let roles = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../bazhen-daemon/roles");
    BUILTIN_ROLES
        .iter()
        .map(|key| {
            let bytes = std::fs::read(roles.join(format!("{key}.md")))
                .map_err(|e| format!("{key}: {e}"))?;
            parse_role(key, &bytes, RoleSource::Builtin).map_err(|e| format!("{key}: {e}"))
        })
        .collect()
}

/// `value` as `JSON.stringify(value, null, 2)` writes it, with a newline after.
fn json(value: &impl Serialize) -> Result<String, String> {
    serde_json::to_string_pretty(value)
        .map(|text| text + "\n")
        .map_err(|e| e.to_string())
}

fn main() -> ExitCode {
    let written = cases()
        .and_then(|cases| {
            Ok(BTreeMap::from([
                ("builtins.json", json(&builtins()?)?),
                ("cases.json", json(&cases)?),
            ]))
        })
        .and_then(|files| serde_json::to_string(&files).map_err(|e| e.to_string()))
        .and_then(|text| {
            std::io::stdout()
                .lock()
                .write_all((text + "\n").as_bytes())
                .map_err(|e| e.to_string())
        });
    match written {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            let _ = writeln!(std::io::stderr(), "emit_role_fixtures: {error}");
            ExitCode::FAILURE
        }
    }
}
