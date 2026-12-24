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

use bazhen_protocol::roles::{BUILTIN_ROLES, RoleDefinition, RoleSource};
use bazhen_work_config::role_file::{PROMPT_MAX, RoleFile, SYNTAX, parse_role};
use serde::Serialize;

/// A role file of front matter and a body, as one is written.
fn file(front: &str, body: &str) -> String {
    format!("---\n{front}\n---\n{body}\n")
}

const BODY: &str = "Do the work.";

/// What a case is meant to read as: a role, a problem, or a problem a YAML syntax error raises,
/// whose words after `SYNTAX` are the parser's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Class {
    Role,
    Problem,
    Syntax,
}

use Class::{Problem, Role, Syntax};

struct Case {
    name: String,
    key: String,
    text: String,
    class: Class,
}

fn case(name: impl Into<String>, text: impl Into<String>, class: Class) -> Case {
    Case {
        name: name.into(),
        key: "tester".to_owned(),
        text: text.into(),
        class,
    }
}

/// Cases of front matter, each with the usual body.
fn fronts(fronts: &[(&str, &str, Class)]) -> impl Iterator<Item = Case> {
    fronts
        .iter()
        .map(|&(name, front, class)| case(name, file(front, BODY), class))
}

const KEYS_AND_SCALARS: &[(&str, &str, Class)] = &[
    ("a title alone", "title: Tester", Role),
    (
        "every key",
        "title: Tester\ndescription: Tests it.\ngrants: [worker, lead]\nsinglePerTask: true\nmaxActiveTasks: 2\nneeds: [project]\npriority: 10\nicon: compass\ncolor: cyan",
        Role,
    ),
    (
        "grants as a block list",
        "title: T\ngrants:\n  - worker\n  - reviewer",
        Role,
    ),
    ("an empty grant list", "title: T\ngrants: []", Role),
    ("a quoted title", "title: 'Tester: the one'", Role),
    (
        "a double-quoted title with escapes",
        "title: \"Tab\\there \\u00e9\"",
        Role,
    ),
    ("a block title", "title: |\n  Two\n  lines", Role),
    (
        "a folded description",
        "title: T\ndescription: >\n  one\n  two\n",
        Role,
    ),
    (
        "a multi-line plain title",
        "title: Two\n  lines\n\n  and a third",
        Role,
    ),
    (
        "a multi-line plain description",
        "title: T\ndescription: one\n  two",
        Role,
    ),
    (
        "keys a number and a string",
        "title: T\n1: a\n\"1\": b",
        Problem,
    ),
    (
        "keys a bool and a string",
        "title: T\ntrue: a\n'true': b",
        Problem,
    ),
    ("keys a number twice", "title: T\n1: a\n1.0: b", Syntax),
    ("keys null twice", "title: T\n~: a\nnull: b", Syntax),
    (
        "a title keyed twice by quoting",
        "title: A\n'title': B",
        Syntax,
    ),
    ("a title trimmed", "title: '  T  '", Role),
    ("a title of spaces", "title: '   '", Problem),
    ("an empty title", "title: ''", Problem),
];

/// Lengths at and past each bound, in bytes, code units, code points and graphemes.
fn lengths() -> Vec<Case> {
    let title =
        |name, title: String, class| case(name, file(&format!("title: {title}"), BODY), class);
    let description = |name, description: String, class| {
        let front = format!("title: T\ndescription: {description}");
        case(name, file(&front, BODY), class)
    };
    vec![
        title("a title of 80", "t".repeat(80), Role),
        title("a title of 81", "t".repeat(81), Problem),
        title("a title of 80 astral", "😀".repeat(80), Role),
        title("a title of 81 astral", "😀".repeat(81), Problem),
        title(
            "a title of 81 code units",
            format!("{}t", "😀".repeat(40)),
            Role,
        ),
        title(
            "a title of 81 combined",
            format!("{}e", "e\u{301}".repeat(40)),
            Problem,
        ),
        description("a description of 500", "d".repeat(500), Role),
        description("a description of 501", "d".repeat(501), Problem),
    ]
}

const SPACES_AND_TYPES: &[(&str, &str, Class)] = &[
    (
        "a title in non-breaking spaces",
        "title: \"\\u00a0T\\u3000\"",
        Role,
    ),
    (
        "a title in a byte order mark",
        "title: \"\\ufeffT\\ufeff\"",
        Role,
    ),
    ("a title in next-lines", "title: \"\\u0085T\\u0085\"", Role),
    ("a title in zero-width spaces", "title: \"\\u200bT\"", Role),
    ("a number title", "title: 12", Problem),
    ("a bool title", "title: true", Problem),
    ("a null title", "title: ~", Problem),
    ("an empty title value", "title:", Problem),
    ("a list title", "title: [a]", Problem),
    ("a map title", "title: {a: b}", Problem),
    ("a null description", "title: T\ndescription: null", Problem),
    ("a number description", "title: T\ndescription: 3", Problem),
    ("singlePerTask True", "title: T\nsinglePerTask: True", Role),
    (
        "singlePerTask FALSE",
        "title: T\nsinglePerTask: FALSE",
        Role,
    ),
    ("singlePerTask yes", "title: T\nsinglePerTask: yes", Problem),
    (
        "singlePerTask quoted",
        "title: T\nsinglePerTask: 'true'",
        Problem,
    ),
    ("singlePerTask 1", "title: T\nsinglePerTask: 1", Problem),
    (
        "singlePerTask null",
        "title: T\nsinglePerTask: null",
        Problem,
    ),
];

/// How each kind of YAML scalar reads as a limit.
const MAX_ACTIVE_TASKS: &[(&str, Class)] = &[
    ("1", Role),
    ("+3", Role),
    ("007", Role),
    ("1.0", Role),
    ("2.", Role),
    ("1e1", Role),
    ("1.5e1", Role),
    ("0x10", Role),
    ("0o7", Role),
    ("0b1", Problem),
    ("0", Problem),
    ("-1", Problem),
    ("1.5", Problem),
    (".5", Problem),
    ("1_000", Problem),
    ("'1'", Problem),
    ("~", Role),
    ("null", Role),
    ("NULL", Role),
    ("Null", Role),
    ("nul", Problem),
    (".inf", Problem),
    ("-.Inf", Problem),
    (".nan", Problem),
    (".NaN", Problem),
    ("9007199254740993", Problem),
    ("1e400", Problem),
    ("[1]", Problem),
    ("true", Problem),
];

fn max_active_tasks() -> impl Iterator<Item = Case> {
    MAX_ACTIVE_TASKS.iter().map(|&(value, class)| {
        let front = format!("title: T\nmaxActiveTasks: {value}");
        case(format!("maxActiveTasks {value}"), file(&front, BODY), class)
    })
}

const GRANTS: &[(&str, &str, Class)] = &[
    ("grants not a list", "title: T\ngrants: worker", Problem),
    (
        "a grant of no valid role",
        "title: T\ngrants: [Lead]",
        Problem,
    ),
    ("a grant of a number", "title: T\ngrants: [1]", Problem),
    ("a grant of null", "title: T\ngrants: [~]", Problem),
    (
        "a second grant invalid",
        "title: T\ngrants: [worker, 'a b']",
        Problem,
    ),
];

const NEEDS: &[(&str, &str, Class)] = &[
    ("needs a project", "title: T\nneeds: [project]", Role),
    (
        "a need named twice",
        "title: T\nneeds: [project, project]",
        Role,
    ),
    ("an empty needs list", "title: T\nneeds: []", Role),
    ("needs not a list", "title: T\nneeds: project", Problem),
    ("needs null", "title: T\nneeds: ~", Problem),
    (
        "a need of no known word",
        "title: T\nneeds: [Project]",
        Problem,
    ),
    ("a need of a number", "title: T\nneeds: [1]", Problem),
    (
        "a second need unknown",
        "title: T\nneeds: [project, 'a b']",
        Problem,
    ),
];

/// How the role is listed, where a value that isn't one is a notice, and the role is still one.
const LISTED: &[(&str, &str, Class)] = &[
    ("a priority below 0", "title: T\npriority: -5", Role),
    ("a priority of 1.0", "title: T\npriority: 1.0", Role),
    ("a priority of -0", "title: T\npriority: -0.0", Role),
    (
        "the highest priority",
        "title: T\npriority: 9007199254740991",
        Role,
    ),
    (
        "a priority past the highest",
        "title: T\npriority: 9007199254740992",
        Role,
    ),
    ("a priority of 1.5", "title: T\npriority: 1.5", Role),
    ("a quoted priority", "title: T\npriority: '1'", Role),
    ("a priority of .nan", "title: T\npriority: .nan", Role),
    ("a priority of .inf", "title: T\npriority: .inf", Role),
    (
        "null for how it is listed",
        "title: T\npriority: ~\nicon: null\ncolor:",
        Role,
    ),
    (
        "an icon it doesn't take",
        "title: T\nicon: Flag\ncolor: pink",
        Role,
    ),
    ("an icon list", "title: T\nicon: [flag]", Role),
    (
        "a color it doesn't take",
        "title: T\nicon: flag\ncolor: red",
        Role,
    ),
    ("a color alone", "title: T\ncolor: pink", Role),
    (
        "nothing it is listed by taken",
        "color: 1\nicon: 2\ntitle: T\npriority: high",
        Role,
    ),
    (
        "a bad priority and a bad title",
        "title: 3\npriority: high",
        Problem,
    ),
];

fn grant_lengths() -> impl Iterator<Item = Case> {
    [("a grant of 33", 32, Problem), ("a grant of 32", 31, Role)]
        .into_iter()
        .map(|(name, bs, class)| {
            let front = format!("title: T\ngrants: [a{}]", "b".repeat(bs));
            case(name, file(&front, BODY), class)
        })
}

const KEYS_AND_SYNTAX: &[(&str, &str, Class)] = &[
    ("an unknown key", "title: W\nmaxActiveTask: 1", Problem),
    ("two unknown keys", "title: W\nzed: 1\nalpha: 2", Problem),
    (
        "an unknown key and a bad value",
        "zed: 1\ntitle: 3",
        Problem,
    ),
    (
        "a bad value then an unknown key",
        "title: 3\nzed: 1",
        Problem,
    ),
    ("two bad values", "title: 3\ndescription: 4", Problem),
    (
        "bad values out of order",
        "description: 4\ntitle: 3",
        Problem,
    ),
    ("a missing title and a bad grant", "grants: [X]", Problem),
    ("a quoted key", "\"title\": T", Role),
    ("a number key", "title: T\n1: x", Problem),
    ("a comment", "# a comment\ntitle: T # trailing", Role),
    ("a flow map", "{title: T, singlePerTask: true}", Role),
    ("a duplicate key", "title: A\ntitle: B", Syntax),
    ("front matter a scalar", "hello", Problem),
    ("front matter a list", "- a", Problem),
    ("front matter null", "~", Problem),
    ("front matter a comment", "# nothing", Problem),
    ("front matter blank", "", Problem),
    ("front matter of spaces", "   ", Problem),
    ("a document end marker", "title: T\n...", Role),
    (
        "a tab in indentation",
        "title: T\ngrants:\n\t- worker",
        Syntax,
    ),
    (
        "an unclosed flow",
        "title: [unclosed\nsecret: hunter2",
        Syntax,
    ),
    ("a bad indent", "title: T\n  description: d", Syntax),
    ("an unclosed quote", "title: 'T", Syntax),
    ("a bad escape", r#"title: "\q""#, Syntax),
    ("a lone colon", ": x", Problem),
];

/// Front matter's every key, and how each kind of YAML scalar reads in it.
fn front() -> impl Iterator<Item = Case> {
    fronts(KEYS_AND_SCALARS)
        .chain(lengths())
        .chain(fronts(SPACES_AND_TYPES))
        .chain(max_active_tasks())
        .chain(fronts(GRANTS))
        .chain(grant_lengths())
        .chain(fronts(NEEDS))
        .chain(fronts(LISTED))
        .chain(fronts(KEYS_AND_SYNTAX))
}

/// Where front matter starts and ends, as whole files.
const LINES: &[(&str, &str, Class)] = &[
    ("no front matter", "Do the work.", Problem),
    (
        "front matter unclosed",
        "---\ntitle: T\nDo the work.",
        Problem,
    ),
    (
        "nothing between the lines",
        "---\n---\nDo the work.",
        Problem,
    ),
    ("a blank line between", "---\n\n---\nDo the work.", Problem),
    (
        "CRLF lines",
        "---\r\ntitle: T\r\n---\r\nDo the work.\r\n",
        Role,
    ),
    (
        "a closing line with spaces",
        "---\ntitle: T\n--- \t\nDo the work.",
        Role,
    ),
    (
        "a closing line with text",
        "---\ntitle: T\n--- x\nDo the work.\n---\nmore",
        Syntax,
    ),
    ("a closing line at the end", "---\ntitle: T\n---", Problem),
    (
        "a closing line of four",
        "---\ntitle: T\n----\nDo it.\n---\nAgain.",
        Syntax,
    ),
    (
        "a body with its own rule",
        "---\ntitle: T\n---\nOne.\n---\nTwo.\n",
        Role,
    ),
    (
        "a space before the opening",
        " ---\ntitle: T\n---\nDo it.",
        Problem,
    ),
    (
        "a byte order mark first",
        "\u{feff}---\ntitle: T\n---\nDo it.",
        Problem,
    ),
    (
        "an opening with spaces",
        "--- \ntitle: T\n---\nDo it.",
        Problem,
    ),
];

/// What follows front matter, and how its length is counted.
fn bodies() -> Vec<Case> {
    let body = |name, body: &str, class| case(name, file("title: W", body), class);
    let astral = "😀".repeat(PROMPT_MAX / 2);
    vec![
        body("a body of spaces", "  \n", Problem),
        body("a body in a byte order mark", "\u{feff}", Problem),
        body("a body in next-lines", "\u{85}x\u{85}", Role),
        body("a body trimmed", "\n\n  Test it.  \n\n", Role),
        body("a body of 10000", &"p".repeat(PROMPT_MAX), Role),
        body("a body of 10001", &"p".repeat(PROMPT_MAX + 1), Problem),
        body("a body of 10000 astral", &astral, Role),
        body("a body of 10001 astral", &format!("{astral}p"), Problem),
        body("a body of 10000 accents", &"é".repeat(PROMPT_MAX), Role),
        case(
            "a replacement character",
            file("title: W\u{fffd}", "x\u{fffd}"),
            Role,
        ),
    ]
}

fn shape() -> impl Iterator<Item = Case> {
    LINES
        .iter()
        .map(|&(name, text, class)| case(name, text, class))
        .chain(bodies())
}

/// File names, as the role's key.
fn keys() -> impl Iterator<Item = Case> {
    let named = |name: String, key: String, text: &str, class| Case {
        name,
        key,
        text: text.to_owned(),
        class,
    };
    let keys = ["Worker", "1worker", "-a", "a_b", "a.b", ""]
        .map(str::to_owned)
        .into_iter()
        .chain([format!("a{}", "b".repeat(32)), "é".to_owned()]);
    let plain = file("title: W", BODY);
    keys.map(|key| {
        let quoted = serde_json::Value::from(key.as_str()).to_string();
        (format!("a file named {quoted}"), key, Problem)
    })
    .chain([
        ("a file named a-1".to_owned(), "a-1".to_owned(), Role),
        (
            "a file of 32".to_owned(),
            format!("a{}", "b".repeat(31)),
            Role,
        ),
    ])
    .map(move |(name, key, class)| named(name, key, &plain, class))
    .chain([named(
        "a bad name and no front matter".to_owned(),
        "Bad".to_owned(),
        "x",
        Problem,
    )])
}

#[derive(Debug, Serialize)]
struct Fixture {
    name: String,
    key: String,
    text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    role: Option<RoleDefinition>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    notices: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    problem: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    syntax: Option<bool>,
}

/// The fixture of `case`, which `parse_role` read as `read`, or why `read` isn't of the case's
/// class.
fn fixture(case: Case, read: Result<RoleFile, String>) -> Result<Fixture, String> {
    let Case {
        name,
        key,
        text,
        class,
    } = case;
    let (role, notices, problem, got) = match read {
        Ok(file) => (Some(file.role), file.notices, None, Role),
        Err(problem) if problem.starts_with(SYNTAX) => (None, Vec::new(), Some(problem), Syntax),
        Err(problem) => (None, Vec::new(), Some(problem), Problem),
    };
    if got != class {
        let words = problem.map(|problem| format!(": {problem}"));
        return Err(format!(
            "the role fixture case {name:?} is meant to read as {class:?}, and reads as {got:?}{}",
            words.unwrap_or_default()
        ));
    }
    Ok(Fixture {
        name,
        key,
        text,
        role,
        notices,
        problem,
        syntax: (class == Syntax).then_some(true),
    })
}

fn cases() -> Result<Vec<Fixture>, String> {
    let mut names = BTreeSet::new();
    front()
        .chain(shape())
        .chain(keys())
        .map(|case| {
            if !names.insert(case.name.clone()) {
                return Err(format!("two role fixture cases are named {}", case.name));
            }
            let read =
                parse_role(&case.key, case.text.as_bytes(), RoleSource::User).map_err(|p| p.words);
            fixture(case, read)
        })
        .collect()
}

/// The built-in roles, as the daemon reads the files it ships.
fn builtins() -> Result<Vec<RoleDefinition>, String> {
    let roles = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("config/roles");
    BUILTIN_ROLES
        .iter()
        .map(|key| {
            let bytes = std::fs::read(roles.join(format!("{key}.md")))
                .map_err(|e| format!("{key}: {e}"))?;
            parse_role(key, &bytes, RoleSource::Builtin)
                .map(|file| file.role)
                .map_err(|e| format!("{key}: {}", e.words))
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
