//! `Ported: <ts file> › <ts title> -> <rust target> › <rust test>`: a TypeScript test the base has
//! and HEAD doesn't, ported to a Rust test at HEAD, one the branch adds or one it already had.
//! Falsify doesn't judge the Rust test when it is new; port-cover checks that it is at HEAD and
//! fails wherever the TypeScript test did, and the two merge only together, so no pair is left
//! unchecked.
//!
//! Falsify checks the TypeScript side: a trailer applies when that test is one test in a test file
//! the branch changed or deleted, at the base, and none in it at HEAD, and when neither side is
//! named by another `Ported:` trailer. One that doesn't apply says why, and its Rust test, if new,
//! is judged as any new test is.

use std::collections::BTreeMap;

use crate::Unreadable;
use crate::calls::Reader;
use crate::changes::{ONLY_TYPESCRIPT, reads_as_typescript};
use crate::new_tests::{FileSides, IN_FILE, TestRef};
use crate::nextest::RustTest;
use crate::renames::test_ref;

const ARROW: &str = " -> ";
const PORTED_FORM: &str = "<ts file> › <ts title> -> <rust target> › <rust test>";

/// A TypeScript test and the Rust test it was ported to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Port {
    /// The trailer as written, less `Ported: ` and its end's whitespace.
    pub trailer: String,
    pub from: TestRef,
    pub to: RustTest,
}

/// What the trailers come to: the ports that may apply, and each trailer that can't, with why.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Ports {
    pub ports: Vec<Port>,
    pub refused: Vec<(String, String)>,
}

/// `<target> › <path>`, as falsify names a Rust test. A target holds no ` › ` and a path no space.
fn rust_ref(side: &str) -> Option<RustTest> {
    let (target, path) = side.split_once(IN_FILE)?;
    let plain = |s: &str| !s.is_empty() && !s.contains(char::is_whitespace);
    (plain(target) && plain(path)).then(|| RustTest {
        target: target.to_owned(),
        path: path.to_owned(),
    })
}

/// Each `Ported:` trailer in the branch's messages, once, in order: split at its last arrow,
/// since a TypeScript title may hold one and a Rust test's name can't, or why it can't be read.
#[must_use]
pub fn ported_trailers(messages: &str) -> Vec<Result<Port, (String, String)>> {
    let mut lines: Vec<&str> = Vec::new();
    for line in messages.lines() {
        if let Some(written) = line.strip_prefix("Ported: ")
            && !written.trim_end().is_empty()
            && !lines.contains(&written.trim_end())
        {
            lines.push(written.trim_end());
        }
    }
    lines
        .into_iter()
        .map(|trailer| {
            trailer
                .rsplit_once(ARROW)
                .and_then(|(from, to)| {
                    Some(Port {
                        trailer: trailer.to_owned(),
                        from: test_ref(from)?,
                        to: rust_ref(to)?,
                    })
                })
                .ok_or_else(|| {
                    (
                        trailer.to_owned(),
                        format!("it isn't written as {PORTED_FORM}"),
                    )
                })
        })
        .collect()
}

/// How many tests in `source` are titled `title`, or why `source` can't be read.
fn titled(
    reader: &dyn Reader,
    source: Option<&str>,
    title: &str,
) -> Result<Result<usize, String>, Unreadable> {
    Ok(reader.calls(source.unwrap_or_default())?.map(|calls| {
        calls
            .iter()
            .filter(|c| c.title.as_deref() == Some(title))
            .count()
    }))
}

/// Why the TypeScript side of `port` isn't a test the base has and HEAD doesn't, or `None` when
/// it is. `olds` holds the test files the branch changed or deleted, by their paths at the base.
fn ts_refusal(
    port: &Port,
    olds: &BTreeMap<String, FileSides>,
    reader: &dyn Reader,
) -> Result<Option<String>, Unreadable> {
    let TestRef { file, title } = &port.from;
    let Some(old) = olds.get(file) else {
        return Ok(Some(format!(
            "{file} isn't the base path of a test file the branch changed or deleted"
        )));
    };
    let at_head = old.other_path();
    if let Some(unread) = [file.as_str(), at_head]
        .into_iter()
        .find(|p| !reads_as_typescript(p))
    {
        return Ok(Some(format!("{unread}: {ONLY_TYPESCRIPT}")));
    }
    match titled(reader, old.base.as_deref(), title)? {
        Err(why) => return Ok(Some(format!("the base's copy of {file} has {why}"))),
        Ok(0) => return Ok(Some(format!("the base has no test \"{title}\" in {file}"))),
        Ok(1) => {}
        Ok(n) => {
            return Ok(Some(format!(
                "the base has {n} tests \"{title}\" in {file}"
            )));
        }
    }
    Ok(match titled(reader, old.head.as_deref(), title)? {
        Err(why) => Some(format!("HEAD's copy of {at_head} has {why}")),
        Ok(0) => None,
        Ok(_) => Some(format!("HEAD still has a test \"{title}\" in {at_head}")),
    })
}

/// The ports whose TypeScript side is a test the base has and HEAD doesn't, each test named by no
/// other trailer, and why each other trailer doesn't apply, in the trailers' order. Whether the
/// Rust side is at HEAD is port-cover's to say.
///
/// # Errors
///
/// The reader failed.
pub fn ts_sides_applied(
    messages: &str,
    olds: &BTreeMap<String, FileSides>,
    reader: &dyn Reader,
) -> Result<Ports, Unreadable> {
    let trailers = ported_trailers(messages);
    let read: Vec<Port> = trailers
        .iter()
        .filter_map(|t| t.as_ref().ok().cloned())
        .collect();
    let named_twice = |port: &Port| {
        let from = read.iter().filter(|p| p.from == port.from).count() > 1;
        let to = read.iter().filter(|p| p.to == port.to).count() > 1;
        match (from, to) {
            (true, _) => Some(format!(
                "{} › {} is named by more than one Ported: trailer",
                port.from.file, port.from.title
            )),
            (false, true) => Some(format!(
                "{} › {} is named by more than one Ported: trailer",
                port.to.target, port.to.path
            )),
            (false, false) => None,
        }
    };
    let mut ports = Ports::default();
    for trailer in trailers {
        let port = match trailer {
            Ok(port) => port,
            Err(refused) => {
                ports.refused.push(refused);
                continue;
            }
        };
        let why = match named_twice(&port).or_else(|| pair_refusal(&port)) {
            Some(why) => Some(why),
            None => ts_refusal(&port, olds, reader)?,
        };
        match why {
            Some(why) => ports.refused.push((port.trailer, why)),
            None => ports.ports.push(port),
        }
    }
    Ok(ports)
}

/// Of `added`, the Rust tests the branch adds, those left to judge once `ports` take theirs.
#[must_use]
pub fn judged_after(added: &[RustTest], ports: &[Port]) -> Vec<RustTest> {
    added
        .iter()
        .filter(|t| !ports.iter().any(|p| p.to == **t))
        .cloned()
        .collect()
}

/// The lines falsify prints of the ports that apply and the trailers that don't.
#[must_use]
pub fn ported_lines(ports: &Ports) -> Vec<String> {
    let mut lines: Vec<String> = ports
        .ports
        .iter()
        .map(|Port { from, to, .. }| {
            format!(
                "falsify: PORTED {} › {} (from {} › {}), not judged: port-cover checks it",
                to.target, to.path, from.file, from.title
            )
        })
        .collect();
    lines.extend(ports.refused.iter().map(|(trailer, why)| {
        format!(
            "falsify: Ported: {trailer} doesn't apply ({why}), so its Rust test, if new, is judged"
        )
    }));
    lines
}

/// A TypeScript suite whose tests port-cover checks ports of, by the binary it runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Shape {
    /// tests/holder, which runs `target/debug/bazhen-holder`.
    Holder,
    /// tests/cli, which runs the CLI `BAZHEN_CLI` names.
    Cli,
}

impl Shape {
    /// The package whose binary the suite runs, and so whose crate the Rust test is in.
    #[must_use]
    pub fn package(self) -> &'static str {
        match self {
            Self::Holder => "bazhen-holder",
            Self::Cli => "bazhen",
        }
    }

    pub(crate) fn project(self) -> &'static str {
        match self {
            Self::Holder => "holder",
            Self::Cli => "cli",
        }
    }

    /// The packages the suite's runs need built: the binary and those it starts.
    pub(crate) fn built(self) -> &'static [&'static str] {
        match self {
            Self::Holder => &[
                "bazhen-holder",
                "bazhen-holder-engine",
                "bazhen-stand-in-daemon",
            ],
            Self::Cli => &["bazhen", "bazhen-hook", "bazhen-holder-engine"],
        }
    }
}

/// The suite a TypeScript test is in, or why port-cover doesn't check a port of it.
///
/// # Errors
///
/// A test of tests/api, which port-cover doesn't check yet, or of any other suite.
pub fn shape_of(file: &str) -> Result<Shape, String> {
    if file.starts_with("tests/holder/") {
        Ok(Shape::Holder)
    } else if file.starts_with("tests/cli/") {
        Ok(Shape::Cli)
    } else if file.starts_with("tests/api/") {
        Err(format!(
            "{file} is an api test, and port-cover doesn't check api ports until they are \
             supported: they run the real agents, which its budget can't fit"
        ))
    } else {
        Err(format!(
            "{file} isn't a tests/holder or tests/cli test, the suites port-cover checks ports of"
        ))
    }
}

/// The package a Rust test's target is in: `bazhen-holder::holder` is in `bazhen-holder`.
#[must_use]
pub fn crate_of(target: &str) -> &str {
    target.split("::").next().unwrap_or(target)
}

/// Why port-cover won't check `port`, if it won't.
#[must_use]
pub fn pair_refusal(port: &Port) -> Option<String> {
    let shape = match shape_of(&port.from.file) {
        Ok(shape) => shape,
        Err(why) => return Some(why),
    };
    let package = crate_of(&port.to.target);
    (package != shape.package()).then(|| {
        format!(
            "{} › {} is in {package}, and a port of a {} test goes to {}, the crate whose binary \
             it ran",
            port.to.target,
            port.to.path,
            shape.project(),
            shape.package()
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::new_tests::fake::Fake;

    fn rust(target: &str, path: &str) -> RustTest {
        RustTest {
            target: target.to_owned(),
            path: path.to_owned(),
        }
    }

    fn port(trailer: &str) -> Port {
        let Some(Ok(port)) = ported_trailers(&format!("Ported: {trailer}")).pop() else {
            panic!("{trailer} doesn't read");
        };
        port
    }

    #[test]
    fn takes_holder_and_cli_ports_to_their_crate_and_refuses_api_ports_until_supported() {
        let refusals = [
            "tests/holder/a.test.ts › t -> bazhen-holder::holder › m::t",
            "tests/cli/a.test.ts › t -> bazhen › m::t",
            "tests/cli/a.test.ts › t -> bazhen::bin/bazhen › m::t",
            "tests/holder/a.test.ts › t -> bazhen › m::t",
            "tests/api/a.test.ts › t -> bazhen-daemon › m::t",
            "packages/x/src/a.test.ts › t -> bazhen › m::t",
        ]
        .map(|p| {
            pair_refusal(&port(p)).map(|why| why.split(',').next().unwrap_or_default().to_owned())
        });
        assert_eq!(
            refusals,
            [
                None,
                None,
                None,
                Some("bazhen › m::t is in bazhen".to_owned()),
                Some("tests/api/a.test.ts is an api test".to_owned()),
                Some("packages/x/src/a.test.ts isn't a tests/holder or tests/cli test".to_owned()),
            ]
        );
    }

    /// CI's port-cover job skips a branch whose messages hold no line
    /// `git log --grep='^Ported: '` matches (.github/workflows/ci.yml), so a trailer read from any
    /// other line would leave its pair unchecked while falsify takes its Rust test as ported.
    /// `--grep` matches each line of a message, so it matches a line that starts `Ported: `.
    #[test]
    fn reads_a_trailer_only_from_a_line_that_starts_as_ci_s_skip_grep_matches() {
        let pair = "a.test.ts › t -> c › m::t";
        let lines = [
            (format!("Ported: {pair}"), true),
            (format!("Ported: {pair}\r"), true),
            (format!("Ported:  {pair}"), true),
            (format!(" Ported: {pair}"), false),
            (format!("\tPorted: {pair}"), false),
            (format!("ported: {pair}"), false),
            (format!("PORTED: {pair}"), false),
            (format!("Ported:{pair}"), false),
            (format!("Ported:\t{pair}"), false),
            (format!("> Ported: {pair}"), false),
            (format!("Co-Authored-By: x Ported: {pair}"), false),
        ];
        let read = |line: &str| !ported_trailers(&format!("x\n\n{line}\n")).is_empty();
        let grep_matches = |line: &str| line.starts_with("Ported: ");
        assert_eq!(
            lines
                .clone()
                .map(|(line, _)| (read(&line), grep_matches(&line))),
            lines.map(|(_, read)| (read, read))
        );
    }

    #[test]
    fn reads_each_trailer_once_split_at_its_last_arrow_and_refuses_one_of_another_form() {
        let messages = "x\n\nPorted: a.test.ts › says a -> b -> bazhen-x::t › m::says_a  \n\
                        Ported: a.test.ts › says a -> b -> bazhen-x::t › m::says_a\n\
                        Ported: a.test.ts › c -> m::c\n\
                        Ported: a.test.ts › d -> bazhen-x › m d\n\
                        Ported: \n";
        assert_eq!(
            ported_trailers(messages),
            [
                Ok(Port {
                    trailer: "a.test.ts › says a -> b -> bazhen-x::t › m::says_a".to_owned(),
                    from: TestRef::new("a.test.ts", "says a -> b"),
                    to: rust("bazhen-x::t", "m::says_a"),
                }),
                Err((
                    "a.test.ts › c -> m::c".to_owned(),
                    format!("it isn't written as {PORTED_FORM}")
                )),
                Err((
                    "a.test.ts › d -> bazhen-x › m d".to_owned(),
                    format!("it isn't written as {PORTED_FORM}")
                )),
            ]
        );
    }

    fn sides(file: &str, base: Option<&str>, head: Option<&str>) -> (String, FileSides) {
        (
            file.to_owned(),
            FileSides {
                file: file.to_owned(),
                base: base.map(str::to_owned),
                head: head.map(str::to_owned),
                counterpart: None,
            },
        )
    }

    #[test]
    fn applies_the_ts_side_of_a_test_the_base_has_once_and_head_has_not_and_says_why_not_else() {
        let reader = Fake::default()
            .with("kept+gone", &["kept", "gone"])
            .with("kept", &["kept"])
            .with("twice", &["t", "t"])
            .with_calls("broken", Err("an unterminated literal".to_owned()));
        let olds: BTreeMap<String, FileSides> = [
            sides("tests/holder/a.test.ts", Some("kept+gone"), Some("kept")),
            sides("tests/holder/d.test.ts", Some("kept+gone"), None),
            sides("tests/holder/t.test.ts", Some("twice"), None),
            sides("tests/holder/u.test.ts", Some("broken"), None),
            sides("tests/holder/x.test.tsx", Some("kept"), None),
            sides("tests/api/p.test.ts", Some("kept+gone"), None),
            sides("tests/holder/c.test.ts", Some("kept+gone"), None),
        ]
        .into_iter()
        .collect();
        let messages = "Ported: tests/holder/a.test.ts › gone -> bazhen-holder::t › m::gone\n\
                        Ported: tests/holder/d.test.ts › gone -> bazhen-holder::t › m::deleted\n\
                        Ported: tests/holder/a.test.ts › kept -> bazhen-holder::t › m::kept\n\
                        Ported: tests/holder/a.test.ts › none -> bazhen-holder::t › m::none\n\
                        Ported: tests/holder/t.test.ts › t -> bazhen-holder::t › m::t\n\
                        Ported: tests/holder/u.test.ts › u -> bazhen-holder::t › m::u\n\
                        Ported: tests/holder/x.test.tsx › kept -> bazhen-holder::t › m::x\n\
                        Ported: tests/holder/o.test.ts › o -> bazhen-holder::t › m::o\n\
                        Ported: tests/holder/d.test.ts › kept -> bazhen-holder::t › m::twin\n\
                        Ported: tests/holder/a.test.ts › kept -> bazhen-holder::t › m::twin\n\
                        Ported: tests/api/p.test.ts › gone -> bazhen-holder::t › m::p\n\
                        Ported: tests/holder/c.test.ts › gone -> bazhen › m::c\n\
                        Ported: nothing\n";
        let refused = |trailer: &str, why: &str| (trailer.to_owned(), why.to_owned());
        assert_eq!(
            ts_sides_applied(messages, &olds, &reader).ok(),
            Some(Ports {
                ports: vec![
                    port("tests/holder/a.test.ts › gone -> bazhen-holder::t › m::gone"),
                    port("tests/holder/d.test.ts › gone -> bazhen-holder::t › m::deleted"),
                ],
                refused: vec![
                    refused(
                        "tests/holder/a.test.ts › kept -> bazhen-holder::t › m::kept",
                        "tests/holder/a.test.ts › kept is named by more than one Ported: trailer"
                    ),
                    refused(
                        "tests/holder/a.test.ts › none -> bazhen-holder::t › m::none",
                        "the base has no test \"none\" in tests/holder/a.test.ts"
                    ),
                    refused(
                        "tests/holder/t.test.ts › t -> bazhen-holder::t › m::t",
                        "the base has 2 tests \"t\" in tests/holder/t.test.ts"
                    ),
                    refused(
                        "tests/holder/u.test.ts › u -> bazhen-holder::t › m::u",
                        "the base's copy of tests/holder/u.test.ts has an unterminated literal"
                    ),
                    refused(
                        "tests/holder/x.test.tsx › kept -> bazhen-holder::t › m::x",
                        &format!("tests/holder/x.test.tsx: {ONLY_TYPESCRIPT}")
                    ),
                    refused(
                        "tests/holder/o.test.ts › o -> bazhen-holder::t › m::o",
                        "tests/holder/o.test.ts isn't the base path of a test file the branch changed or \
                         deleted"
                    ),
                    refused(
                        "tests/holder/d.test.ts › kept -> bazhen-holder::t › m::twin",
                        "bazhen-holder::t › m::twin is named by more than one Ported: trailer"
                    ),
                    refused(
                        "tests/holder/a.test.ts › kept -> bazhen-holder::t › m::twin",
                        "tests/holder/a.test.ts › kept is named by more than one Ported: trailer"
                    ),
                    refused(
                        "tests/api/p.test.ts › gone -> bazhen-holder::t › m::p",
                        "tests/api/p.test.ts is an api test, and port-cover doesn't check api \
                         ports until they are supported: they run the real agents, which its \
                         budget can't fit"
                    ),
                    refused(
                        "tests/holder/c.test.ts › gone -> bazhen › m::c",
                        "bazhen › m::c is in bazhen, and a port of a holder test goes to \
                         bazhen-holder, the crate whose binary it ran"
                    ),
                    refused("nothing", &format!("it isn't written as {PORTED_FORM}")),
                ],
            })
        );
    }

    #[test]
    fn refuses_a_port_of_a_test_head_still_has() {
        let reader = Fake::default().with("kept", &["kept"]);
        let olds = [sides("tests/holder/a.test.ts", Some("kept"), Some("kept"))]
            .into_iter()
            .collect();
        assert_eq!(
            ts_sides_applied(
                "Ported: tests/holder/a.test.ts › kept -> bazhen-holder::t › m::k\n",
                &olds,
                &reader
            )
            .ok()
            .map(|p| p.refused),
            Some(vec![(
                "tests/holder/a.test.ts › kept -> bazhen-holder::t › m::k".to_owned(),
                "HEAD still has a test \"kept\" in tests/holder/a.test.ts".to_owned()
            )])
        );
    }

    #[test]
    fn leaves_the_rust_test_of_each_port_unjudged_and_prints_each_port_and_refusal() {
        let added = [rust("c::t", "m::ported"), rust("c::t", "m::other")];
        let ports = Ports {
            ports: vec![
                port("a.test.ts › p -> c::t › m::ported"),
                port("a.test.ts › q -> c::t › m::kept_at_base"),
            ],
            refused: vec![("x".to_owned(), "why".to_owned())],
        };
        assert_eq!(
            (judged_after(&added, &ports.ports), ported_lines(&ports)),
            (
                vec![rust("c::t", "m::other")],
                vec![
                    "falsify: PORTED c::t › m::ported (from a.test.ts › p), not judged: \
                     port-cover checks it"
                        .to_owned(),
                    "falsify: PORTED c::t › m::kept_at_base (from a.test.ts › q), not judged: \
                     port-cover checks it"
                        .to_owned(),
                    "falsify: Ported: x doesn't apply (why), so its Rust test, if new, is judged"
                        .to_owned(),
                ]
            )
        );
    }
}
