//! Nothing in the workspace's Rust sends a signal but the chokepoints `standards/signals.toml`
//! lists, which check the target (docs/standards/rust.md § Signals): a pid unchecked can end
//! every process the user owns. A raw call counts wherever it is named, as is the import of one,
//! and a `use` of libc or a `signal` module that brings in `kill`, `raise`, a glob or a rename, or
//! is a `pub use` another file could import through. `kill` and `raise` count by a libc or
//! `signal` module's path; a `syscall` or an `ioctl` by a number, a raw function an `extern`
//! block declares or a `link_name` names, and `asm!` count too, as does any ptrace. A product
//! chokepoint is exempt in its product code alone, where it may only call each by its path; its
//! tests send through `bazhen_test_signal` like any others, and may not reach its product code's
//! imports unread.
//! A string that runs a kill counts too (`shell`). An `ALLOWED_SIGNALS` entry lets one call
//! through, matched against the file's code text (`rust_code`), as many times as it says; a
//! fixture's entry lets through only a string's kill, and not one a process start is handed. And
//! only a crate's tests may take `bazhen_test_signal`, which sends to whatever a test names.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::ops::Range;

use proc_macro2::{Delimiter, Group, Ident, Span, TokenStream, TokenTree};
use syn::ext::IdentExt as _;

use crate::finding::Finding;
use crate::includes::{self, Included};
use crate::joined;
use crate::lists::{AllowedSignal, Signals};
use crate::pattern;
use crate::rust_code::{Code, doc_comment};
use crate::rust_source::{Lexed, Sources, flat, group, is, is_punct};
use crate::shell::{self, Kill, Literal, Patterns};
use crate::test_code::product;
use crate::tree::Tree;

const LISTS: &str = "standards/signals.toml";

/// The raw calls, by name: each sends a signal, or is a syscall's number for one, `SYS_ioctl`'s
/// request being one the scan doesn't read. Any ptrace counts: each request controls the tracee,
/// and several deliver a signal.
const RAW: &[&str] = &[
    "kill_process",
    "kill_process_group",
    "kill_current_process_group",
    "pidfd_send_signal",
    "killpg",
    "tgkill",
    "tkill",
    "sigqueue",
    "pthread_kill",
    "pthread_sigqueue",
    "SYS_kill",
    "SYS_tkill",
    "SYS_tgkill",
    "SYS_pidfd_send_signal",
    "SYS_rt_sigqueueinfo",
    "SYS_rt_tgsigqueueinfo",
    "ptrace",
    "SYS_ptrace",
    "vhangup",
    "SYS_vhangup",
    "SYS_ioctl",
];

/// The raw calls whose names other code uses too, read only by a `libc` or `signal` module's
/// path, in a `use` of one, or as a symbol.
const NAMED_BY_PATH: &[&str] = &["kill", "raise"];

/// The ioctl requests that signal a terminal's foreground process group: `TIOCSIG` any signal,
/// and `TIOCNOTTY` from a session leader and `TIOCVHANGUP` SIGHUP. Each is raw.
const TERMINAL_REQUESTS: &[&str] = &["TIOCSIG", "TIOCNOTTY", "TIOCVHANGUP"];

fn is_raw(name: &str) -> bool {
    RAW.contains(&name) || TERMINAL_REQUESTS.contains(&name)
}

/// A call read by one of its arguments, the syscall or the request it makes: its name, the
/// argument's place, the prefix a name for it by libc's path takes, and what a call by one the
/// scan can't read is found as.
struct ReadBy {
    name: &'static str,
    arg: usize,
    prefix: &'static str,
    unread: &'static str,
}

const SYSCALL: ReadBy = ReadBy {
    name: "syscall",
    arg: 0,
    prefix: "SYS_",
    unread: "a syscall by a number the scan can't read",
};

const IOCTL: ReadBy = ReadBy {
    name: "ioctl",
    arg: 1,
    prefix: "",
    unread: "an ioctl by a request the scan can't read",
};

const READ_BY: &[ReadBy] = &[SYSCALL, IOCTL];

fn read_by(name: &str) -> Option<&'static ReadBy> {
    READ_BY.iter().find(|read| read.name == name)
}

/// The call a raw request number counts as called by, as the argument that call is read by.
fn reader(raw: &str) -> Option<&'static str> {
    if raw.starts_with(SYSCALL.prefix) {
        Some(SYSCALL.name)
    } else if TERMINAL_REQUESTS.contains(&raw) {
        Some(IOCTL.name)
    } else {
        None
    }
}

/// The macros whose code is machine instructions, a syscall among them, which carry no name.
const ASM: &[&str] = &["asm", "global_asm", "naked_asm"];

/// How a raw call is named without being called: brought in by a `use` or an `extern crate`, or
/// taken as a value. Either way a child module, the file's tests, can reach it by a name the
/// scan doesn't read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Held {
    Imported,
    Value,
}

/// A signal found in a file. `literal` marks a kill by a string that no process start in the file
/// is handed, which a fixture may hold.
#[derive(Debug)]
struct Signal {
    at: usize,
    line: usize,
    call: String,
    held: Option<Held>,
    literal: bool,
}

/// A `use` statement, `pub` and all, to its `;`: where it is in the code text, and its words.
#[derive(Debug)]
struct Use {
    range: Range<usize>,
    line: usize,
    text: String,
    words: Vec<String>,
    public: bool,
}

#[derive(Default)]
struct Scan {
    direct: Vec<Signal>,
    uses: Vec<Use>,
    bare_kills: Vec<usize>,
    /// Where each argument a `ReadBy` call is read by is a name, by the call's name.
    requested: HashMap<usize, &'static str>,
    /// Where a `ReadBy` call is taken as a value by itself, not by a path.
    bare_values: HashSet<usize>,
    /// The `ReadBy` calls the file binds a local, a parameter or a field by the name of.
    bound: HashSet<&'static str>,
}

pub fn failures(
    tree: &dyn Tree,
    sources: &Sources,
    test_only: &BTreeSet<String>,
    signals: &Signals,
) -> Vec<Finding> {
    let patterns = match Patterns::new() {
        Ok(patterns) => patterns,
        Err(why) => return vec![pattern::unbuilt("shell", &why)],
    };
    let mut out = list_failures(tree, signals);
    out.extend(test_signal_dependencies(tree));
    for (file, source) in &sources.parsed {
        let product_chokepoint = signals.product_chokepoints.contains(file);
        if signals.signal_chokepoints.contains_key(file) && !product_chokepoint {
            continue;
        }
        let code = Code::of(&source.lexed);
        let allowed = allowed_in(file, &code.text, signals, &mut out);
        let tests = TestLines::of(&source.lexed, test_only.contains(file));
        let mut found = signals_in(&source.lexed, &code, &patterns);
        found.extend(included_kills(
            file,
            &source.lexed,
            &code,
            tree,
            &patterns,
            test_only.contains(file),
        ));
        let calls: Vec<Signal> = found
            .into_iter()
            .filter(|s| {
                !allowed
                    .iter()
                    .any(|(span, fixture)| span.contains(&s.at) && (!fixture || s.literal))
            })
            .collect();
        for call in &calls {
            let in_test = tests.has(call.line);
            if product_chokepoint && !in_test {
                if let Some(held) = call.held {
                    out.push(held_finding(file, call, held));
                }
                continue;
            }
            out.push(
                Finding::new(
                    "signal-chokepoints.direct",
                    file,
                    format!(
                        "sends a signal directly ({}); send it through {}, which checks its \
                         target (docs/standards/testing.md).",
                        call.call,
                        chokepoint_for(file, in_test)
                    ),
                )
                .at_line(call.line),
            );
        }
        if product_chokepoint {
            out.extend(reach_failures(file, &source.lexed, &code, &tests, &calls));
        }
    }
    out
}

fn held_finding(file: &str, call: &Signal, held: Held) -> Finding {
    let what = match held {
        Held::Imported => "imports a raw signal",
        Held::Value => "takes a raw signal as a value",
    };
    Finding::new(
        "signal-chokepoints.held",
        file,
        format!(
            "{what} ({}); a chokepoint calls each by its path where it names it, as a name it \
             imports or holds reaches the file's tests (docs/standards/rust.md § Signals).",
            call.call
        ),
    )
    .at_line(call.line)
}

/// Each glob `use` and each bare `kill`, not a method's, on a chokepoint's test lines and on no
/// line with a call: either reaches a name its product code imports, which the scan doesn't
/// read there.
fn reach_failures(
    file: &str,
    lexed: &Lexed,
    code: &Code,
    tests: &TestLines,
    calls: &[Signal],
) -> Vec<Finding> {
    let scan = Scan::of(lexed, code);
    let globs = scan
        .uses
        .iter()
        .filter(|u| u.words.iter().any(|w| w == "*"))
        .map(|u| (u.range.start, u.line, u.text.clone()));
    let bare = scan
        .bare_kills
        .iter()
        .map(|&at| (at, code.line(at), "a bare kill".to_owned()));
    let mut reaches: Vec<(usize, usize, String)> = globs.chain(bare).collect();
    reaches.sort_unstable();
    reaches
        .into_iter()
        .filter(|(_, line, _)| tests.has(*line) && !calls.iter().any(|c| c.line == *line))
        .map(|(_, line, call)| {
            Finding::new(
                "signal-chokepoints.unread-reach",
                file,
                format!(
                    "a test in a chokepoint reaches its product code's imports through {call}, \
                     which the scan doesn't read; name what it takes, and send through \
                     bazhen_test_signal (docs/standards/rust.md § Signals)."
                ),
            )
            .at_line(line)
        })
        .collect()
}

/// Where a file that wants to send a signal should send it from.
fn chokepoint_for(file: &str, in_test: bool) -> &'static str {
    let integration = file
        .strip_prefix("crates/")
        .and_then(|rest| rest.split_once('/'))
        .is_some_and(|(_, within)| within.starts_with("tests/"));
    if in_test || integration {
        "bazhen_test_signal (crates/bazhen-test-signal)"
    } else if file.starts_with("crates/bazhen-holder/src/") {
        "crates/bazhen-holder/src/guard.rs"
    } else {
        "crates/bazhen-host-guard (docs/standards/rust.md § Signals)"
    }
}

/// What is wrong with the lists themselves: a chokepoint or an allowed file that no longer
/// exists, whose entry would let a copy put there send, and a Rust chokepoint outside the tests'
/// crate that `PRODUCT_CHOKEPOINTS` doesn't list, which would exempt its tests, or an entry
/// there that is no chokepoint.
fn list_failures(tree: &dyn Tree, signals: &Signals) -> Vec<Finding> {
    let paths = tree.paths();
    let missing = |list: &str, file: &str| {
        Finding::new(
            "signal-chokepoints.missing-file",
            LISTS,
            format!("{list} lists missing {file}."),
        )
    };
    let mut out: Vec<Finding> = signals
        .signal_chokepoints
        .keys()
        .filter(|file| !paths.contains(*file))
        .map(|file| missing("SIGNAL_CHOKEPOINTS", file))
        .collect();
    out.extend(
        signals
            .allowed_signals
            .keys()
            .filter(|file| !paths.contains(*file))
            .map(|file| missing("ALLOWED_SIGNALS", file)),
    );
    for file in signals.signal_chokepoints.keys() {
        let rust = std::path::Path::new(file)
            .extension()
            .is_some_and(|e| e == "rs");
        if rust
            && !file.starts_with("crates/bazhen-test-signal/")
            && !signals.product_chokepoints.contains(file)
        {
            out.push(Finding::new(
                "signal-chokepoints.product-unlisted",
                LISTS,
                format!(
                    "{file} is a Rust chokepoint; list it in PRODUCT_CHOKEPOINTS, so its tests \
                     send through bazhen_test_signal like any others."
                ),
            ));
        }
    }
    for file in &signals.product_chokepoints {
        if !signals.signal_chokepoints.contains_key(file) {
            out.push(Finding::new(
                "signal-chokepoints.product-not-chokepoint",
                LISTS,
                format!("PRODUCT_CHOKEPOINTS lists {file}, which is no chokepoint."),
            ));
        }
    }
    out
}

/// Where in `text` the `ALLOWED_SIGNALS` entries for `file` allow a signal, and whether as a
/// fixture's, each entry found as many times as it says or a finding. An entry whose pattern
/// doesn't build allows nothing.
fn allowed_in(
    file: &str,
    text: &str,
    signals: &Signals,
    out: &mut Vec<Finding>,
) -> Vec<(Range<usize>, bool)> {
    let mut allowed = Vec::new();
    for entry in signals.allowed_signals.get(file).into_iter().flatten() {
        match spans(entry, text) {
            Ok(spans) => {
                let count = entry.count.map_or(1, |c| c.get() as usize);
                if spans.len() != count {
                    out.push(Finding::new(
                        "signal-chokepoints.allowed-count",
                        file,
                        format!(
                            "an allowed signal ({}) is found {} times, not {count}; list each \
                             call it allows in standards/signals.toml.",
                            entry.why,
                            spans.len()
                        ),
                    ));
                }
                let fixture = entry.fixture == Some(true);
                allowed.extend(spans.into_iter().map(|span| (span, fixture)));
            }
            Err(why) => out.push(Finding::new(
                "signal-chokepoints.allowed-pattern",
                LISTS,
                format!("an ALLOWED_SIGNALS entry for {file}: {why}, so it allows nothing."),
            )),
        }
    }
    allowed
}

/// Each place `entry` matches `text`: each match, or the first match of its `at` within it.
fn spans(entry: &AllowedSignal, text: &str) -> Result<Vec<Range<usize>>, String> {
    let code = pattern::regex(&entry.code)?;
    let at = entry.at.as_deref().map(pattern::regex).transpose()?;
    Ok(code
        .find_iter(text.as_bytes())
        .filter(|m| !m.is_empty())
        .map(|m| {
            let part = at
                .as_ref()
                .and_then(|at| at.find(text.as_bytes().get(m.range()).unwrap_or_default()));
            part.map_or(m.range(), |p| m.start() + p.start()..m.start() + p.end())
        })
        .collect())
}

/// The lines of a file only tests compile: all of a test-only module, or each line holding
/// code under `#[cfg(test)]`.
struct TestLines {
    whole: bool,
    lines: BTreeSet<usize>,
}

impl TestLines {
    fn of(lexed: &Lexed, whole: bool) -> Self {
        let mut kept = Vec::new();
        spans_of(product(lexed.tokens.clone()), &mut kept);
        let kept: HashSet<usize> = kept.iter().map(|s| s.byte_range().start).collect();
        let mut all = Vec::new();
        spans_of(lexed.tokens.clone(), &mut all);
        let lines = all
            .iter()
            .filter(|s| !kept.contains(&s.byte_range().start))
            .flat_map(|s| s.start().line..=s.end().line)
            .collect();
        Self { whole, lines }
    }

    fn has(&self, line: usize) -> bool {
        self.whole || self.lines.contains(&line)
    }
}

/// The span of each token of `stream`, a group's delimiters included.
fn spans_of(stream: TokenStream, out: &mut Vec<Span>) {
    for token in stream {
        match token {
            TokenTree::Group(g) => {
                out.push(g.span_open());
                spans_of(g.stream(), out);
                out.push(g.span_close());
            }
            other => out.push(other.span()),
        }
    }
}

/// Every raw signal named in a file, allowed or not.
fn signals_in(lexed: &Lexed, code: &Code, patterns: &Patterns) -> Vec<Signal> {
    let Scan {
        mut direct,
        uses,
        bare_values,
        bound,
        ..
    } = Scan::of(lexed, code);
    direct.retain(|s| {
        read_by(&s.call).is_none()
            || !(uses.iter().any(|u| u.range.contains(&s.at))
                || bound.contains(s.call.as_str()) && bare_values.contains(&s.at))
    });
    for signal in &mut direct {
        let imported =
            signal.call.starts_with("extern") || uses.iter().any(|u| u.range.contains(&signal.at));
        if imported {
            signal.held = Some(Held::Imported);
        }
    }
    let imports: Vec<Signal> = uses
        .iter()
        .filter(|u| !direct.iter().any(|d| u.range.contains(&d.at)))
        .filter_map(signal_import)
        .collect();
    direct.extend(imports);
    let mut literals = Vec::new();
    literals_in(lexed.tokens.clone(), code, &mut literals);
    direct.extend(
        string_kills(lexed, code, patterns, &literals)
            .into_iter()
            .map(|kill| Signal {
                at: kill.at,
                line: code.line(kill.at),
                call: kill.call,
                held: None,
                literal: kill.literal,
            }),
    );
    direct.sort_by_key(|s| s.at);
    direct
}

/// The kills `literals`, the file's strings, start, and those the strings its code joins start
/// where none of its own does, and the kill program each binding to a string names that a process
/// start in the file is handed by the binding's name.
fn string_kills(
    lexed: &Lexed,
    code: &Code,
    patterns: &Patterns,
    literals: &[Literal],
) -> Vec<Kill> {
    let mut kills = shell::kills(literals, &code.text, patterns);
    let mut built = Vec::new();
    joined::joined(lexed.tokens.clone(), code, &mut built);
    let own: HashSet<usize> = kills.iter().map(|k| k.at).collect();
    kills.extend(
        shell::kills(&built, &code.text, patterns)
            .into_iter()
            .filter(|k| !own.contains(&k.at)),
    );
    let mut bound = Vec::new();
    joined::bindings(lexed.tokens.clone(), code, &mut bound);
    for (name, value) in bound {
        let named = literals
            .iter()
            .chain(&built)
            .find(|l| value.contains(&l.at) && shell::names_kill_program(&l.value));
        let Some(named) = named else { continue };
        if kills.iter().any(|k| k.at == named.at)
            || !shell::starts_binding(&code.text, &name).unwrap_or(true)
        {
            continue;
        }
        kills.push(Kill {
            at: named.at,
            call: format!("a kill by \"{}\", started as {name}", named.value),
            literal: false,
        });
    }
    kills
}

/// The kills the text an include brings into `file`'s product code starts, and each include
/// there whose text the scan can't read. A test's includes aren't read (`includes`).
fn included_kills(
    file: &str,
    lexed: &Lexed,
    code: &Code,
    tree: &dyn Tree,
    patterns: &Patterns,
    test_only: bool,
) -> Vec<Signal> {
    let within = file
        .strip_prefix("crates/")
        .and_then(|rest| rest.split_once('/'))
        .map_or("", |(_, within)| within);
    if test_only || within.starts_with("tests/") || within.starts_with("benches/") {
        return Vec::new();
    }
    let mut out = Vec::new();
    for brought in includes::included(file, product(lexed.tokens.clone()), code, tree) {
        match brought {
            Included::Text { path, text } => out.extend(
                shell::kills(std::slice::from_ref(&text), &code.text, patterns)
                    .into_iter()
                    .map(|kill| Signal {
                        at: kill.at,
                        line: code.line(kill.at),
                        call: format!("a kill by the text {path} includes"),
                        held: None,
                        literal: kill.literal,
                    }),
            ),
            Included::Unread { at, why } => out.push(Signal {
                at,
                line: code.line(at),
                call: format!("an include of text the scan can't read, as {why}"),
                held: None,
                literal: false,
            }),
        }
    }
    out
}

/// Each string in `stream`, but a doc comment's, in order: where its `"` is in the code text, and
/// its value, a byte or C string's read as UTF-8.
fn literals_in(stream: TokenStream, code: &Code, out: &mut Vec<Literal>) {
    let tokens: Vec<TokenTree> = stream.into_iter().collect();
    let mut i = 0;
    while let Some(token) = tokens.get(i) {
        if let Some((_, next)) = doc_comment(&tokens, i) {
            i = next;
            continue;
        }
        match token {
            TokenTree::Group(g) => literals_in(g.stream(), code, out),
            other => out.extend(joined::string_at(other, code)),
        }
        i += 1;
    }
}

const TEST_SIGNAL_MANIFEST: &str = "crates/bazhen-test-signal/Cargo.toml";

/// Each line of a member's manifest that names bazhen-test-signal outside a dev-dependencies
/// table, plain or a target's: it sends signals to whatever a test names, with checks fit for a
/// test, so no product may link it. Read by line, so any mention counts, a comment's included.
fn test_signal_dependencies(tree: &dyn Tree) -> Vec<Finding> {
    let mut out = Vec::new();
    for path in tree.paths() {
        let member = path
            .strip_prefix("crates/")
            .and_then(|rest| rest.strip_suffix("/Cargo.toml"))
            .is_some_and(|name| !name.is_empty() && !name.contains('/'));
        if !member || path == TEST_SIGNAL_MANIFEST {
            continue;
        }
        let Ok(Ok(text)) = tree.read(path).map(String::from_utf8) else {
            continue;
        };
        let mut table = String::new();
        for (i, line) in text.split('\n').enumerate() {
            let header = line
                .trim_start()
                .strip_prefix('[')
                .and_then(|rest| rest.split_once(']'))
                .map(|(name, _)| name)
                .filter(|name| !name.is_empty());
            if let Some(name) = header {
                table = name.trim().replace(['"', '\''], "");
            }
            let dev = table.split('.').any(|part| part == "dev-dependencies");
            if dev || !names_test_signal(line) {
                continue;
            }
            out.push(
                Finding::new(
                    "signal-chokepoints.test-signal-dependency",
                    path,
                    format!(
                        "takes bazhen-test-signal under [{table}]; only [dev-dependencies] may, as \
                         it signals whatever a test names (docs/standards/testing.md)."
                    ),
                )
                .at_line(i + 1),
            );
        }
    }
    out
}

/// Whether `line` names bazhen-test-signal as a word of its own.
fn names_test_signal(line: &str) -> bool {
    let word = |c: Option<char>| c.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_');
    line.match_indices("bazhen-test-signal").any(|(at, name)| {
        let before = line.get(..at).and_then(|b| b.chars().next_back());
        let after = line.get(at + name.len()..).and_then(|a| a.chars().next());
        !word(before) && !word(after)
    })
}

/// A `use` that renames `syscall` or `ioctl`, from whatever crate, or that names libc or a
/// `signal` module and brings in `kill`, a glob or a rename, or is a `pub use`: a name for a kill
/// the scan doesn't read, here or in a file importing it.
fn signal_import(u: &Use) -> Option<Signal> {
    let has = |word: &str| u.words.iter().any(|w| w == word);
    let renamed = u.words.windows(2).find_map(|pair| match pair {
        [name, word] if word == "as" && read_by(name).is_some() => Some(name),
        _ => None,
    });
    let call = if let Some(name) = renamed {
        format!("{}, which renames {name}", u.text)
    } else {
        let what = if has("libc") {
            "libc"
        } else if has("signal") {
            "a `signal` module"
        } else {
            return None;
        };
        let imported = NAMED_BY_PATH.iter().find(|name| has(name));
        let how = if u.public {
            "is a `pub use`".to_owned()
        } else if let Some(name) = imported {
            format!("imports {name}")
        } else if has("*") {
            "imports a glob".to_owned()
        } else if has("as") {
            "renames".to_owned()
        } else {
            return None;
        };
        format!("{}, which names {what} and {how}", u.text)
    };
    Some(Signal {
        at: u.range.start,
        line: u.line,
        call,
        held: Some(Held::Imported),
        literal: false,
    })
}

impl Scan {
    fn of(lexed: &Lexed, code: &Code) -> Self {
        let mut scan = Self::default();
        scan.walk(lexed.tokens.clone(), code);
        scan
    }

    fn walk(&mut self, stream: TokenStream, code: &Code) {
        let tokens: Vec<TokenTree> = stream.into_iter().collect();
        let mut i = 0;
        while let Some(token) = tokens.get(i) {
            if let Some((_, next)) = doc_comment(&tokens, i) {
                i = next;
                continue;
            }
            match token {
                TokenTree::Ident(ident) => self.ident(&tokens, i, &ident.unraw().to_string(), code),
                TokenTree::Group(g) => self.walk(g.stream(), code),
                _ => {}
            }
            i += 1;
        }
    }

    fn ident(&mut self, tokens: &[TokenTree], i: usize, name: &str, code: &Code) {
        let Some(token) = tokens.get(i) else { return };
        let at = start(token, code);
        let ident_at = |k: usize, word: &str| matches!(tokens.get(k), Some(TokenTree::Ident(w)) if is(w, word));
        let path = |k: usize| is_punct(tokens.get(k), ':') && is_punct(tokens.get(k + 1), ':');
        let before = i.checked_sub(1).and_then(|b| tokens.get(b));
        let ident_at_before =
            |word: &str| matches!(before, Some(TokenTree::Ident(w)) if is(w, word));
        let found = |call: String, after: usize, held: Option<Held>, this: &mut Self| {
            let called = match reader(&call) {
                Some(reader) => this.requested.get(&at) == Some(&reader),
                None => called_at(tokens, after),
            };
            this.direct.push(Signal {
                at,
                line: code.line(at),
                call,
                held: held.or((!called).then_some(Held::Value)),
                literal: false,
            });
        };
        match name {
            "use" => {
                let used = use_at(tokens, i, code);
                if let Some(brace) = kill_group(tokens, i + 1) {
                    let end = end(tokens.get(brace), code).unwrap_or(at);
                    let text = squeeze(code.text.get(at..end).unwrap_or_default());
                    found(text, brace + 1, Some(Held::Imported), self);
                }
                self.uses.extend(used);
            }
            "extern"
                if ident_at(i + 1, "crate")
                    && (ident_at(i + 2, "libc") || ident_at(i + 2, "nix"))
                    && ident_at(i + 3, "as") =>
            {
                let krate = if ident_at(i + 2, "libc") {
                    "libc"
                } else {
                    "nix"
                };
                found(
                    format!("extern crate {krate} as"),
                    i + 4,
                    Some(Held::Imported),
                    self,
                );
            }
            "libc" | "signal" if path(i + 1) => {
                if let Some(raw) = NAMED_BY_PATH.iter().find(|raw| ident_at(i + 3, raw)) {
                    found(format!("{name}::{raw}"), i + 4, None, self);
                }
            }
            "extern" => self.extern_block(tokens, i, code),
            "link_name" if is_punct(tokens.get(i + 1), '=') => {
                if let Some(symbol) = tokens.get(i + 2).and_then(read_symbol) {
                    self.symbol(at, format!("link_name of {symbol}"), code);
                }
            }
            "dlsym" | "dlvsym" => {
                let args = group(tokens.get(i + 1), Delimiter::Parenthesis);
                if let Some(symbol) = args.and_then(|a| symbol_in(a.stream())) {
                    self.symbol(at, format!("{name} of {symbol}"), code);
                }
            }
            _ if read_by(name).is_some()
                && !is_punct(before, '.')
                && !ident_at_before("fn")
                && !path(i + 1) =>
            {
                self.read_name(tokens, i, name, code);
            }
            _ if name.starts_with("ioctl_") && is_punct(tokens.get(i + 1), '!') => {
                self.ioctl_macro(tokens, i, name, code);
            }
            _ if ASM.contains(&name)
                && (is_punct(tokens.get(i + 1), '!') || ident_at(i + 1, "as")) =>
            {
                let how = if ident_at(i + 1, "as") { " as" } else { "!" };
                self.direct.push(Signal {
                    at,
                    line: code.line(at),
                    call: format!("{name}{how}, whose syscalls the scan can't read"),
                    held: None,
                    literal: false,
                });
            }
            "kill" if !is_punct(before, '.') => {
                self.bare_kills.push(at);
            }
            "ptrace" if path(i + 1) && matches!(tokens.get(i + 3), Some(TokenTree::Ident(_))) => {
                if let Some(function) = tokens.get(i + 3) {
                    found(format!("ptrace::{function}"), i + 4, None, self);
                }
            }
            _ if is_raw(name) => {
                let declared = ident_at_before("fn").then_some(Held::Imported);
                found(name.to_owned(), i + 1, declared, self);
            }
            _ => {}
        }
    }

    /// The `fn`s an `extern` block at `tokens[i]` declares by a name the scan reads but finds
    /// only by its path. A `RAW` name is found wherever it is written.
    fn extern_block(&mut self, tokens: &[TokenTree], i: usize, code: &Code) {
        let abi = usize::from(matches!(tokens.get(i + 1), Some(TokenTree::Literal(_))));
        let Some(body) = group(tokens.get(i + 1 + abi), Delimiter::Brace) else {
            return;
        };
        let items: Vec<TokenTree> = body.stream().into_iter().collect();
        for pair in items.windows(2) {
            let [TokenTree::Ident(f), declared @ TokenTree::Ident(name)] = pair else {
                continue;
            };
            let name = name.unraw().to_string();
            if is(f, "fn") && (NAMED_BY_PATH.contains(&name.as_str()) || read_by(&name).is_some()) {
                let at = start(declared, code);
                self.direct.push(Signal {
                    at,
                    line: code.line(at),
                    call: format!("extern fn {name}"),
                    held: Some(Held::Imported),
                    literal: false,
                });
            }
        }
    }

    /// A raw symbol named at `at` by a string, which reaches it by no name the scan reads.
    fn symbol(&mut self, at: usize, call: String, code: &Code) {
        self.direct.push(Signal {
            at,
            line: code.line(at),
            call,
            held: Some(Held::Imported),
            literal: false,
        });
    }

    /// A `ReadBy` call's `name` at `tokens[i]`: a local, a parameter or a field bound by it, or
    /// the call.
    fn read_name(&mut self, tokens: &[TokenTree], i: usize, name: &str, code: &Code) {
        let Some(read) = read_by(name) else { return };
        let before = i.checked_sub(1).and_then(|b| tokens.get(b));
        let bound = ["let", "mut", "ref"]
            .iter()
            .any(|w| matches!(before, Some(TokenTree::Ident(b)) if is(b, w)));
        if bound || is_punct(tokens.get(i + 1), ':') {
            self.bound.insert(read.name);
        } else {
            self.read_call(tokens, i, read, code);
        }
    }

    /// nix's ioctl macro `name` at `tokens[i]`, which builds its request from numbers, but for a
    /// `_bad` one handed a request the scan reads.
    fn ioctl_macro(&mut self, tokens: &[TokenTree], i: usize, name: &str, code: &Code) {
        let Some(token) = tokens.get(i) else { return };
        let args = group(tokens.get(i + 2), Delimiter::Parenthesis);
        let named = name.ends_with("_bad") && args.is_some_and(|a| self.request(a, &IOCTL, code));
        if !named {
            self.unread(start(token, code), &IOCTL, code);
        }
    }

    /// `read` at `tokens[i]`: called, the argument it is read by, which counts unless it is a
    /// name by libc's path; otherwise taken as a value, unless a `use` brings it in.
    fn read_call(&mut self, tokens: &[TokenTree], i: usize, read: &ReadBy, code: &Code) {
        let Some(token) = tokens.get(i) else { return };
        let at = start(token, code);
        let Some(args) = group(tokens.get(i + 1), Delimiter::Parenthesis) else {
            if !is_punct(i.checked_sub(1).and_then(|b| tokens.get(b)), ':') {
                self.bare_values.insert(at);
            }
            if !called_at(tokens, i + 1) {
                self.direct.push(Signal {
                    at,
                    line: code.line(at),
                    call: read.name.to_owned(),
                    held: Some(Held::Value),
                    literal: false,
                });
            }
            return;
        };
        if !self.request(args, read, code) {
            self.unread(at, read, code);
        }
    }

    /// Whether the argument `read` is read by among `args` is a name by libc's path that takes
    /// `read`'s prefix. Where it is a name by any path, `requested` holds.
    fn request(&mut self, args: &Group, read: &ReadBy, code: &Code) -> bool {
        let args: Vec<TokenTree> = args.stream().into_iter().collect();
        let Some((by_libc, name)) = args
            .split(|t| is_punct(Some(t), ','))
            .nth(read.arg)
            .and_then(constant)
        else {
            return false;
        };
        let at = code.range(name.span()).map_or(0, |r| r.start);
        self.requested.insert(at, read.name);
        by_libc && name.unraw().to_string().starts_with(read.prefix)
    }

    /// A call to `read` at `at` by an argument the scan can't read.
    fn unread(&mut self, at: usize, read: &ReadBy, code: &Code) {
        self.direct.push(Signal {
            at,
            line: code.line(at),
            call: read.unread.to_owned(),
            held: None,
            literal: false,
        });
    }
}

/// The name `arg` is, by a path or none and cast by `as` or not, and whether that path's last
/// module is libc.
fn constant(arg: &[TokenTree]) -> Option<(bool, &Ident)> {
    let mut k = usize::from(is_punct(arg.first(), ':')) * 2;
    let mut by_libc = false;
    while let Some(TokenTree::Ident(segment)) = arg.get(k)
        && is_punct(arg.get(k + 1), ':')
        && is_punct(arg.get(k + 2), ':')
    {
        by_libc = is(segment, "libc");
        k += 3;
    }
    let Some(TokenTree::Ident(name)) = arg.get(k) else {
        return None;
    };
    let plain = match arg.get(k + 1..).unwrap_or_default() {
        [] => true,
        [TokenTree::Ident(word), ty @ ..] if is(word, "as") => {
            !ty.is_empty()
                && ty
                    .iter()
                    .all(|t| matches!(t, TokenTree::Ident(_)) || is_punct(Some(t), ':'))
        }
        _ => false,
    };
    plain.then_some((by_libc, name))
}

/// The first symbol the scan reads that a string in `stream` names.
fn symbol_in(stream: TokenStream) -> Option<String> {
    stream.into_iter().find_map(|token| match &token {
        TokenTree::Group(g) => symbol_in(g.stream()),
        other => read_symbol(other),
    })
}

/// The name a string literal gives a symbol, a C or byte string's less its trailing NULs, when it
/// is one the scan reads.
fn read_symbol(token: &TokenTree) -> Option<String> {
    let TokenTree::Literal(literal) = token else {
        return None;
    };
    let value = match syn::Lit::new(literal.clone()) {
        syn::Lit::Str(s) => s.value(),
        syn::Lit::ByteStr(b) => String::from_utf8_lossy(&b.value()).into_owned(),
        syn::Lit::CStr(c) => c.value().to_string_lossy().into_owned(),
        _ => return None,
    };
    let name = value.trim_end_matches('\0').to_owned();
    let read = is_raw(&name) || NAMED_BY_PATH.contains(&name.as_str()) || read_by(&name).is_some();
    read.then_some(name)
}

/// The `use` statement whose `use` is `tokens[i]`, with a `pub` before it.
fn use_at(tokens: &[TokenTree], i: usize, code: &Code) -> Option<Use> {
    let mut first = i;
    let restricted = i
        .checked_sub(1)
        .and_then(|b| group(tokens.get(b), Delimiter::Parenthesis))
        .is_some();
    let before = |back: usize| {
        i.checked_sub(back)
            .and_then(|b| tokens.get(b))
            .is_some_and(|t| matches!(t, TokenTree::Ident(p) if p == "pub"))
    };
    if before(1) {
        first = i - 1;
    } else if restricted && before(2) {
        first = i - 2;
    }
    let stop = (i..tokens.len())
        .find(|&k| is_punct(tokens.get(k), ';'))
        .unwrap_or(tokens.len());
    let statement = tokens.get(first..stop)?;
    let from = start(tokens.get(first)?, code);
    // A doc comment has no place of its own in the code text, so the statement ends where the
    // last token that has one does, and is never dropped.
    let to = statement
        .iter()
        .rev()
        .find_map(|t| end(Some(t), code))
        .unwrap_or(from);
    let words = flat(statement.iter().cloned().collect())
        .iter()
        .filter_map(|t| match t {
            TokenTree::Ident(w) => Some(w.unraw().to_string()),
            TokenTree::Punct(p) if p.as_char() == '*' => Some("*".to_owned()),
            _ => None,
        })
        .collect();
    Some(Use {
        range: from..to,
        line: code.line(from),
        text: squeeze(code.text.get(from..to).unwrap_or_default()),
        words,
        public: first < i,
    })
}

/// The index of the `{…}` group `use nix::sys::signal::{…}` or `use libc::{…}` imports `kill`
/// in, its path starting at `tokens[from]`.
fn kill_group(tokens: &[TokenTree], from: usize) -> Option<usize> {
    let word = |k: usize, w: &str| matches!(tokens.get(k), Some(TokenTree::Ident(x)) if is(x, w));
    let sep = |k: usize| is_punct(tokens.get(k), ':') && is_punct(tokens.get(k + 1), ':');
    let brace = if word(from, "libc") && sep(from + 1) {
        from + 3
    } else if word(from, "nix")
        && sep(from + 1)
        && word(from + 3, "sys")
        && sep(from + 4)
        && word(from + 6, "signal")
        && sep(from + 7)
    {
        from + 9
    } else {
        return None;
    };
    let names = flat(group(tokens.get(brace), Delimiter::Brace)?.stream());
    names
        .iter()
        .any(|t| matches!(t, TokenTree::Ident(k) if is(k, "kill")))
        .then_some(brace)
}

/// Whether what follows a name at `tokens[after]` calls it: `(…)`, or `::<…>(…)`.
fn called_at(tokens: &[TokenTree], after: usize) -> bool {
    if group(tokens.get(after), Delimiter::Parenthesis).is_some() {
        return true;
    }
    if !(is_punct(tokens.get(after), ':')
        && is_punct(tokens.get(after + 1), ':')
        && is_punct(tokens.get(after + 2), '<'))
    {
        return false;
    }
    let mut k = after + 3;
    while let Some(token) = tokens.get(k) {
        match token {
            TokenTree::Punct(p) if p.as_char() == '<' => return false,
            TokenTree::Punct(p) if p.as_char() == '>' => {
                return group(tokens.get(k + 1), Delimiter::Parenthesis).is_some();
            }
            _ => k += 1,
        }
    }
    false
}

/// Where `token` starts in the code text.
fn start(token: &TokenTree, code: &Code) -> usize {
    let span = match token {
        TokenTree::Group(g) => g.span_open(),
        other => other.span(),
    };
    code.range(span).map_or(0, |r| r.start)
}

/// Where `token` ends in the code text.
fn end(token: Option<&TokenTree>, code: &Code) -> Option<usize> {
    let span = match token? {
        TokenTree::Group(g) => g.span_close(),
        other => other.span(),
    };
    code.range(span).map(|r| r.end)
}

/// `text` with each run of whitespace as one space.
fn squeeze(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_code::test_only_files;
    use crate::tree::MemTree;

    const LISTS: &str = r#"
PRODUCT_CHOKEPOINTS = ["crates/bazhen-holder/src/guard.rs"]
[SIGNAL_CHOKEPOINTS]
"crates/bazhen-holder/src/guard.rs" = "the holder's"
"crates/bazhen-test-signal/src/lib.rs" = "the tests'"
[ALLOWED_SIGNALS]
[NON_SIGNALLING_CLOSES]
"#;

    /// Each finding in `files`, beside the chokepoints, under `lists`: its rule's last part, its
    /// place, and what it found, with where a direct one is sent.
    fn found(lists: &str, files: &[(&str, &str)]) -> Vec<String> {
        let signals: Signals = toml::from_str(lists).expect("lists");
        let mut all = vec![
            ("crates/bazhen-holder/src/guard.rs", ""),
            ("crates/bazhen-test-signal/src/lib.rs", ""),
        ];
        all.retain(|(base, _)| !files.iter().any(|(path, _)| path == base));
        all.extend_from_slice(files);
        let tree: MemTree = all.into_iter().collect();
        let sources = Sources::read(&tree);
        assert_eq!(sources.failures, [], "every file parses");
        let mut out = failures(&tree, &sources, &test_only_files(&sources), &signals);
        out.sort_by(|a, b| (&a.file, a.line, &a.message).cmp(&(&b.file, b.line, &b.message)));
        out.iter()
            .map(|f| {
                let m = &f.message;
                let between = |from: &str, to: &str| {
                    m.split_once(from)
                        .and_then(|(_, rest)| rest.split_once(to))
                        .map_or("", |(part, _)| part)
                        .to_owned()
                };
                let what = match f.rule {
                    "signal-chokepoints.direct" => format!(
                        "{} > {}",
                        between("(", "); "),
                        between("send it through ", " ")
                    ),
                    "signal-chokepoints.held" => {
                        format!("{} {}", between("", " a raw"), between("(", "); "))
                    }
                    "signal-chokepoints.unread-reach" => between("through ", ", which the scan"),
                    _ => m.split(": error").next().unwrap_or_default().to_owned(),
                };
                let rule = f.rule.trim_start_matches("signal-chokepoints.");
                format!("{rule} {}:{} {what}", f.file, f.line.unwrap_or(0))
            })
            .collect()
    }

    #[test]
    fn finds_each_raw_call_by_line_and_none_in_a_comment_a_string_or_a_method() {
        let text = "use rustix::process::{kill_process as k, kill_process_group};\nfn f() {\n    rustix::process::kill_current_process_group(Signal::KILL);\n    rustix::process::pidfd_send_signal(&fd, Signal::KILL);\n    unsafe { libc::kill(pid, libc::SIGKILL) };\n    unsafe { libc::killpg(pgid, libc::SIGKILL) };\n    nix::sys::signal::kill(pid, None);\n    unsafe { libc::tgkill(tgid, tid, libc::SIGKILL) };\n    unsafe { libc::syscall(libc::SYS_tkill, tid, 9) };\n    unsafe { nix::libc::r#kill(pid, 9) };\n    unsafe { libc::sigqueue(p, 9, v) };\n    rustix::process::kill_process_group::<P>(p, s);\n    m!(kill_process(p, s));\n    // kill_process(pid, Signal::KILL)\n    /* libc::kill(-1, 9) */\n    /// libc::killpg(1, 9)\n    let s = \"kill_process_group(pid)\";\n    let r = r#\"libc::killpg(1, 9)\"#;\n    test_kill_process(pid).is_ok();\n    child.kill();\n}\n";
        let host = "crates/bazhen-host-guard";
        assert_eq!(
            found(LISTS, &[("crates/a/src/lib.rs", text)]),
            [
                ("1", "kill_process"),
                ("1", "kill_process_group"),
                ("3", "kill_current_process_group"),
                ("4", "pidfd_send_signal"),
                ("5", "libc::kill"),
                ("6", "killpg"),
                ("7", "signal::kill"),
                ("8", "tgkill"),
                ("9", "SYS_tkill"),
                ("10", "libc::kill"),
                ("11", "sigqueue"),
                ("12", "kill_process_group"),
                ("13", "kill_process"),
            ]
            .map(|(line, call)| format!("direct crates/a/src/lib.rs:{line} {call} > {host}"))
        );
    }

    #[test]
    fn finds_pthread_kill_and_pthread_sigqueue_anywhere_and_raise_only_by_a_signal_path() {
        let text = "use libc::{getpid, raise};\nuse nix::sys::signal::raise as r;\nfn f() {\n    unsafe { libc::pthread_kill(t, 9) };\n    unsafe { libc::pthread_sigqueue(t, 9, v) };\n    nix::sys::pthread::pthread_kill(t, Signal::SIGKILL);\n    unsafe { libc::raise(libc::SIGKILL) };\n    nix::sys::signal::raise(Signal::SIGTERM);\n    let p = libc::pthread_kill;\n    crate::descriptors::raise();\n    granting.raise(store);\n    unsafe { libc::syscall(libc::SYS_rt_tgsigqueueinfo, a, b, c, d) };\n}\n";
        let host = "crates/bazhen-host-guard";
        assert_eq!(
            found(LISTS, &[("crates/a/src/lib.rs", text)]),
            [
                (
                    "1",
                    "use libc::{getpid, raise}, which names libc and imports raise"
                ),
                ("2", "signal::raise"),
                ("4", "pthread_kill"),
                ("5", "pthread_sigqueue"),
                ("6", "pthread_kill"),
                ("7", "libc::raise"),
                ("8", "signal::raise"),
                ("9", "pthread_kill"),
                ("12", "SYS_rt_tgsigqueueinfo"),
            ]
            .map(|(line, call)| format!("direct crates/a/src/lib.rs:{line} {call} > {host}"))
        );
    }

    #[test]
    fn finds_a_syscall_by_number_a_raw_symbol_an_extern_block_declares_and_asm() {
        let text = "extern \"C\" {\n    fn kill(pid: i32, sig: i32) -> i32;\n    #[link_name = \"kill\"]\n    fn harmless(pid: i32, sig: i32) -> i32;\n    #[link_name = \"getpid\"]\n    fn getpid() -> i32;\n}\nunsafe extern \"C\" { fn raise(sig: i32) -> i32; fn syscall(n: c_long) -> c_long; }\nfn f() {\n    unsafe { libc::syscall(62, pid, 9) };\n    unsafe { syscall(n, pid, 9) };\n    unsafe { libc::syscall(libc::SYS_exit, 0) };\n    unsafe { libc::syscall(libc::SYS_getpid) };\n    unsafe { libc::syscall(libc::SYS_kill + 0, pid, 9) };\n    let s = libc::syscall;\n    unsafe { core::arch::asm!(\"syscall\", in(\"rax\") 62) };\n    x.syscall(1);\n}\nuse libc::syscall;\nfn syscall_of(n: i64) {}\nextern crate alloc;\n";
        let host = "crates/bazhen-host-guard";
        let number = "a syscall by a number the scan can't read";
        assert_eq!(
            found(LISTS, &[("crates/a/src/lib.rs", text)]),
            [
                ("2", "extern fn kill"),
                ("3", "link_name of kill"),
                ("8", "extern fn raise"),
                ("8", "extern fn syscall"),
                ("10", number),
                ("11", number),
                ("14", "SYS_kill"),
                ("14", number),
                ("15", "syscall"),
                ("16", "asm!, whose syscalls the scan can't read"),
            ]
            .map(|(line, call)| format!("direct crates/a/src/lib.rs:{line} {call} > {host}"))
        );
    }

    #[test]
    fn finds_a_raw_symbol_dlsym_looks_up_an_asm_renamed_and_a_syscall_numbered_by_no_libc_path() {
        let text = "fn f(&self) {\n    let p = unsafe { libc::dlsym(libc::RTLD_DEFAULT, c\"raise\".as_ptr()) };\n    let q = unsafe { dlvsym(h, CString::new(\"tgkill\").unwrap().as_ptr(), v) };\n    let r = unsafe { libc::dlsym(h, b\"getpid\\0\".as_ptr().cast()) };\n    unsafe { libc::syscall(SYS_getpid) };\n    unsafe { libc::syscall(nix::libc::SYS_getpid) };\n    unsafe { libc::syscall(::libc::SYS_gettid) };\n    let syscall = 3;\n    g(syscall, self.syscall);\n}\nstruct S { syscall: u32 }\nuse std::arch::asm as emit;\nfn h(syscall: i32) {}\n";
        let host = "crates/bazhen-host-guard";
        assert_eq!(
            found(LISTS, &[("crates/a/src/lib.rs", text)]),
            [
                ("2", "dlsym of raise"),
                ("3", "dlvsym of tgkill"),
                ("5", "a syscall by a number the scan can't read"),
                ("12", "asm as, whose syscalls the scan can't read"),
            ]
            .map(|(line, call)| format!("direct crates/a/src/lib.rs:{line} {call} > {host}"))
        );
        assert_eq!(
            found(
                LISTS,
                &[("crates/a/src/lib.rs", "fn f() { g(syscall); }\n")]
            ),
            [format!("direct crates/a/src/lib.rs:1 syscall > {host}")]
        );
    }

    #[test]
    fn finds_any_ptrace_and_tiocsig_wherever_they_are_named() {
        let text = "use nix::sys::ptrace;\nfn f() {\n    unsafe { libc::ptrace(libc::PTRACE_KILL, pid, 0, 0) };\n    nix::sys::ptrace::kill(pid);\n    ptrace::cont(pid, Signal::SIGKILL);\n    unsafe { libc::ioctl(fd, libc::TIOCSIG, 9) };\n    unsafe { libc::syscall(libc::SYS_ptrace, 8, pid, 0, 0) };\n    let p = unsafe { libc::dlsym(h, c\"ptrace\".as_ptr()) };\n    let w = libc::TIOCSWINSZ;\n    prctl::set_ptracer(PTracer::Any);\n}\nextern \"C\" { fn ptrace(r: c_int, p: pid_t) -> c_long; }\n";
        let host = "crates/bazhen-host-guard";
        assert_eq!(
            found(LISTS, &[("crates/a/src/lib.rs", text)]),
            [
                ("1", "ptrace"),
                ("3", "ptrace"),
                ("4", "ptrace::kill"),
                ("5", "ptrace::cont"),
                ("6", "TIOCSIG"),
                ("7", "SYS_ptrace"),
                ("8", "dlsym of ptrace"),
                ("12", "ptrace"),
            ]
            .map(|(line, call)| format!("direct crates/a/src/lib.rs:{line} {call} > {host}"))
        );
    }

    #[test]
    fn holds_a_product_chokepoint_to_ptrace_it_imports_or_declares_and_lets_its_path_calls_be() {
        let guard = "fn f() {\n    unsafe { libc::ptrace(libc::PTRACE_KILL, p, 0, 0) };\n    nix::sys::ptrace::kill(p);\n    nix::sys::ptrace::cont::<P>(p, s);\n}\nuse nix::sys::ptrace;\nuse nix::sys::ptrace::{cont, detach};\nextern \"C\" { fn killpg(g: i32, s: i32) -> i32; }\n";
        let g = "crates/bazhen-holder/src/guard.rs";
        assert_eq!(
            found(LISTS, &[(g, guard)]),
            [
                format!("held {g}:6 imports ptrace"),
                format!("held {g}:7 imports ptrace"),
                format!("held {g}:8 imports killpg"),
            ]
        );
    }

    #[test]
    fn finds_an_ioctl_by_a_request_not_named_by_libcs_path_taken_as_a_value_or_built_by_nix() {
        let text = "use libc::ioctl;\nfn f(x: &X) {\n    unsafe { libc::ioctl(fd, 0x5436, 9) };\n    unsafe { ioctl(fd.as_raw_fd(), REQUEST, sig) };\n    unsafe { rustix::ioctl::ioctl(&fd, Setter::<OP, c_int>::new(9)) };\n    let f = libc::ioctl;\n    unsafe { libc::ioctl(fd, libc::TIOCSWINSZ, &ws) };\n    unsafe { libc::ioctl(f(a, b), ::libc::TIOCSWINSZ as _, &ws) };\n    unsafe { libc::ioctl(fd, libc::TIOCSWINSZ | 1, &ws) };\n    x.ioctl(1);\n    let d = unsafe { libc::dlsym(h, c\"ioctl\".as_ptr()) };\n}\nfn ioctl() {}\nioctl_write_int!(tiocsig, b'T', 0x36);\nioctl_write_int_bad!(winsz, nix::libc::TIOCSWINSZ);\nioctl_write_int_bad!(sig, request_code_none!(b'T', 0x36));\nextern \"C\" { fn ioctl(fd: i32, r: u64) -> i32; }\nfn g(ioctl: i32) -> i32 { h(ioctl) }\n";
        let host = "crates/bazhen-host-guard";
        let unread = "an ioctl by a request the scan can't read";
        assert_eq!(
            found(LISTS, &[("crates/a/src/lib.rs", text)]),
            [
                ("3", unread),
                ("4", unread),
                ("5", unread),
                ("6", "ioctl"),
                ("9", unread),
                ("11", "dlsym of ioctl"),
                ("14", unread),
                ("16", unread),
                ("17", "extern fn ioctl"),
            ]
            .map(|(line, call)| format!("direct crates/a/src/lib.rs:{line} {call} > {host}"))
        );
    }

    #[test]
    fn holds_a_product_chokepoint_to_tiocsig_called_only_as_an_ioctls_request() {
        let guard = "fn f() {\n    unsafe { libc::ioctl(fd, libc::TIOCSIG, 9) };\n    unsafe { libc::ioctl(fd, libc::TIOCSIG as _, 9) };\n    unsafe { libc::ioctl(fd, 0x5436, 9) };\n    unsafe { libc::syscall(libc::SYS_ptrace, 8, p, 0, 0) };\n}\nconst R: c_ulong = libc::TIOCSIG;\nfn g() { unsafe { libc::syscall(libc::TIOCSIG, 0) } }\nfn h() { unsafe { libc::ioctl(fd, libc::SYS_kill, 9) } }\n";
        let g = "crates/bazhen-holder/src/guard.rs";
        assert_eq!(
            found(LISTS, &[(g, guard)]),
            [
                format!("held {g}:7 takes TIOCSIG"),
                format!("held {g}:8 takes TIOCSIG"),
                format!("held {g}:9 takes SYS_kill"),
            ]
        );
    }

    #[test]
    fn finds_an_ioctl_a_syscall_makes_by_its_number() {
        let text = "fn f() {\n    unsafe { libc::syscall(libc::SYS_ioctl, fd, 0x40045436, 9) };\n    unsafe { libc::syscall(libc::SYS_getpid) };\n}\n";
        let host = "crates/bazhen-host-guard";
        assert_eq!(
            found(LISTS, &[("crates/a/src/lib.rs", text)]),
            [format!("direct crates/a/src/lib.rs:2 SYS_ioctl > {host}")]
        );
    }

    #[test]
    fn finds_a_use_that_renames_ioctl_from_any_crate() {
        let text = "use rustix::ioctl::ioctl as io;\nuse rustix::ioctl::{Setter, ioctl as set};\npub use rustix::ioctl::ioctl as request;\nuse rustix::ioctl::{Setter, ioctl};\nuse rustix::ioctl;\npub use rustix::ioctl::ioctl;\nfn f() { unsafe { io(&fd, Setter::<0x40045436, c_int>::new(9)) }; }\n";
        let host = "crates/bazhen-host-guard";
        assert_eq!(
            found(LISTS, &[("crates/a/src/lib.rs", text)]),
            [
                ("1", "use rustix::ioctl::ioctl as io, which renames ioctl"),
                (
                    "2",
                    "use rustix::ioctl::{Setter, ioctl as set}, which renames ioctl"
                ),
                (
                    "3",
                    "pub use rustix::ioctl::ioctl as request, which renames ioctl"
                ),
            ]
            .map(|(line, call)| format!("direct crates/a/src/lib.rs:{line} {call} > {host}"))
        );
    }

    #[test]
    fn finds_a_terminal_hangup_and_holds_a_chokepoint_to_its_request() {
        let text = "fn f() {\n    unsafe { libc::ioctl(fd, libc::TIOCNOTTY) };\n    unsafe { libc::ioctl(fd, libc::TIOCVHANGUP) };\n    unsafe { libc::vhangup() };\n    unsafe { libc::syscall(libc::SYS_vhangup) };\n}\n";
        let guard = "fn f() {\n    unsafe { libc::ioctl(fd, libc::TIOCNOTTY) };\n    unsafe { libc::ioctl(fd, libc::TIOCVHANGUP) };\n}\nconst H: c_ulong = libc::TIOCVHANGUP;\n";
        let host = "crates/bazhen-host-guard";
        let g = "crates/bazhen-holder/src/guard.rs";
        assert_eq!(
            found(LISTS, &[("crates/a/src/lib.rs", text), (g, guard)]),
            [
                format!("direct crates/a/src/lib.rs:2 TIOCNOTTY > {host}"),
                format!("direct crates/a/src/lib.rs:3 TIOCVHANGUP > {host}"),
                format!("direct crates/a/src/lib.rs:4 vhangup > {host}"),
                format!("direct crates/a/src/lib.rs:5 SYS_vhangup > {host}"),
                format!("held {g}:5 takes TIOCVHANGUP"),
            ]
        );
    }

    #[test]
    fn holds_a_product_chokepoint_to_raw_symbols_it_declares_and_lets_its_path_calls_be() {
        let guard = "fn f() {\n    unsafe { libc::raise(9) };\n    unsafe { libc::syscall(62, p, 9) };\n    unsafe { libc::pthread_kill(t, 9) };\n}\nextern \"C\" { fn raise(s: i32) -> i32; }\n";
        let g = "crates/bazhen-holder/src/guard.rs";
        assert_eq!(
            found(LISTS, &[(g, guard)]),
            [format!("held {g}:6 imports extern fn raise")]
        );
    }

    #[test]
    fn finds_a_use_of_libc_or_a_signal_module_that_brings_in_kill_a_glob_or_a_rename_or_is_pub() {
        let uses = "use libc::*;\nuse std::io::*;\nuse nix::{sys::signal::{kill, Signal}, unistd::Pid};\nuse nix::unistd::*;\nuse nix::sys::{signal::*, wait::*};\nuse rustix::process as p;\nuse nix::{sys::signal::*};\nuse libc_print::*;\nuse nix::{\n    sys::{signal::{self as s}, wait},\n};\nuse libc::{c_int, pid_t};\nuse nix::libc as c;\nuse nix::sys::signal::{Signal, SigSet};\nuse nix::libc::*;\nuse tokio::signal::unix::{signal, SignalKind};\nuse crate::a::signal::*;\nuse nix::sys::{signal::{r#kill}};\nextern crate libc as c2;\nuse tokio::signal as ts;\n";
        let public = "pub use nix::sys::signal;\npub(crate) use libc;\npub(in crate::a) use nix::sys::signal::Signal;\npub use std::io;\nuse nix::sys::signal;\nfn f() { use libc::{getpid, kill}; }\n";
        let lines = |file: &str| -> Vec<String> {
            found(
                LISTS,
                &[(file, if file.ends_with("a.rs") { uses } else { public })],
            )
            .iter()
            .map(|f| f.split(' ').nth(1).unwrap_or_default().to_owned())
            .collect()
        };
        assert_eq!(
            lines("crates/x/src/a.rs"),
            [1, 3, 5, 7, 9, 13, 15, 17, 18, 19, 20].map(|l| format!("crates/x/src/a.rs:{l}"))
        );
        assert_eq!(
            lines("crates/x/src/b.rs"),
            [1, 2, 3, 6].map(|l| format!("crates/x/src/b.rs:{l}"))
        );
        assert_eq!(
            found(
                LISTS,
                &[
                    ("crates/x/src/c.rs", "use crate::a::signal::*;\n"),
                    (
                        "crates/x/src/d.rs",
                        "pub use nix::sys::signal;\nuse libc::{getpid, kill};\n"
                    ),
                ]
            ),
            [
                "direct crates/x/src/c.rs:1 use crate::a::signal::*, which names a `signal` module and imports a glob > crates/bazhen-host-guard",
                "direct crates/x/src/d.rs:1 pub use nix::sys::signal, which names a `signal` module and is a `pub use` > crates/bazhen-host-guard",
                "direct crates/x/src/d.rs:2 use libc::{getpid, kill} > crates/bazhen-host-guard",
            ]
        );
    }

    #[test]
    fn reads_a_use_a_doc_comment_ends_inside_a_macros_tokens() {
        assert_eq!(
            found(
                LISTS,
                &[(
                    "crates/x/src/a.rs",
                    "m! {\n    use libc::*\n    /// d\n    ;\n    pub use nix::sys::signal /** e */\n}\n"
                )]
            ),
            [
                "direct crates/x/src/a.rs:2 use libc::*, which names libc and imports a glob > crates/bazhen-host-guard",
                "direct crates/x/src/a.rs:5 pub use nix::sys::signal, which names a `signal` module and is a `pub use` > crates/bazhen-host-guard",
            ]
        );
    }

    #[test]
    fn sends_a_tests_call_to_the_tests_crate_and_product_codes_to_its_own_and_leaves_chokepoints_be()
     {
        assert_eq!(
            found(
                LISTS,
                &[
                    (
                        "crates/bazhen-holder/src/a.rs",
                        "fn f() { kill_process(p, s); }\n#[cfg(test)]\nmod tests {\n    fn g() { kill_process(p, s); }\n}\n"
                    ),
                    (
                        "crates/bazhen-holder-engine/src/a.rs",
                        "fn f() { nix::sys::signal::kill(pid, None); }\n"
                    ),
                    ("crates/bazhen-x/tests/t.rs", "fn t() { killpg(p, 9); }\n"),
                    ("crates/bazhen-x/src/lib.rs", "#[cfg(test)]\nmod tests;\n"),
                    ("crates/bazhen-x/src/tests.rs", "fn t() { tkill(p, 9); }\n"),
                    (
                        "crates/bazhen-test-signal/src/lib.rs",
                        "fn f() { kill_process(p, s); }\n"
                    ),
                ]
            ),
            [
                "direct crates/bazhen-holder-engine/src/a.rs:1 signal::kill > crates/bazhen-host-guard",
                "direct crates/bazhen-holder/src/a.rs:1 kill_process > crates/bazhen-holder/src/guard.rs,",
                "direct crates/bazhen-holder/src/a.rs:4 kill_process > bazhen_test_signal",
                "direct crates/bazhen-x/src/tests.rs:1 tkill > bazhen_test_signal",
                "direct crates/bazhen-x/tests/t.rs:1 killpg > bazhen_test_signal",
            ]
        );
    }

    #[test]
    fn fails_a_raw_call_a_product_chokepoint_imports_or_holds_but_not_one_it_calls_by_path() {
        let guard = "use libc::kill as k;\nuse nix::sys::signal as s;\nextern crate libc as l;\npub use libc::kill;\nuse rustix::process::kill_process;\nuse rustix::process::{Pid, Signal};\nfn f() { rustix::process::kill_process_group(p, s); unsafe { libc::kill(p, 9) }; }\nconst K: fn(Pid, Signal) -> io::Result<()> = rustix::process::kill_process;\nconst N: c_long = libc::SYS_kill;\nfn g() { unsafe { f(libc::SYS_tkill) } }\nfn h() { unsafe { libc::syscall(libc::SYS_pidfd_send_signal, fd, 0, none, 0) }; }\nfn i() { rustix::process::kill_process_group::<P>(p, s); }\npub use nix::sys::signal::Signal;\n#[cfg(test)]\nmod tests {\n    fn t() { kill_process(p, s); }\n}\n";
        let g = "crates/bazhen-holder/src/guard.rs";
        assert_eq!(
            found(LISTS, &[(g, guard)]),
            [
                format!("held {g}:1 imports libc::kill"),
                format!(
                    "held {g}:2 imports use nix::sys::signal as s, which names a `signal` module and renames"
                ),
                format!("held {g}:3 imports extern crate libc as"),
                format!("held {g}:4 imports libc::kill"),
                format!("held {g}:5 imports kill_process"),
                format!("held {g}:8 takes kill_process"),
                format!("held {g}:9 takes SYS_kill"),
                format!("held {g}:10 takes SYS_tkill"),
                format!(
                    "held {g}:13 imports pub use nix::sys::signal::Signal, which names a `signal` module and is a `pub use`"
                ),
                format!("direct {g}:16 kill_process > bazhen_test_signal"),
            ]
        );
    }

    #[test]
    fn fails_a_glob_use_or_a_bare_kill_in_a_chokepoints_tests_which_reach_its_imports_unseen() {
        let guard = "use std::io::*;\nfn f() -> u8 {\n    let _ = kill;\n    0\n}\n#[cfg(test)]\nmod tests {\n    use super::*;\n    use crate::guard::{self, *};\n    use std::process::Command;\n    fn g() {\n        let k = kill;\n        super::kill(p, 9);\n        let k = r#kill;\n        child.kill().unwrap();\n        child . r#kill();\n        test_kill_process(p);\n        let _ = Signal::KILL;\n        unsafe { libc::kill(p, 9) };\n        let killed = kill_switch.is_on();\n    }\n}\n";
        let g = "crates/bazhen-holder/src/guard.rs";
        assert_eq!(
            found(LISTS, &[(g, guard)]),
            [
                format!("unread-reach {g}:8 use super::*"),
                format!("unread-reach {g}:9 use crate::guard::{{self, *}}"),
                format!("unread-reach {g}:12 a bare kill"),
                format!("unread-reach {g}:13 a bare kill"),
                format!("unread-reach {g}:14 a bare kill"),
                format!("direct {g}:19 libc::kill > bazhen_test_signal"),
            ]
        );
    }

    #[test]
    fn allows_only_the_calls_an_entry_matches_in_the_code_text_as_many_times_as_it_says() {
        let lists = format!(
            "{LISTS}{}",
            r#"
[[ALLOWED_SIGNALS."crates/a/src/lib.rs"]]
code = 'log\(""\); unsafe \{ libc::kill\(child, 0\)'
why = "a probe"
[[ALLOWED_SIGNALS."crates/a/src/lib.rs"]]
code = 'fn stop\(\) \{[^}]*\}'
at = '\bkillpg\b'
why = "two stops"
count = 2
[[ALLOWED_SIGNALS."crates/b/src/lib.rs"]]
code = 'killpg\('
why = "gone"
[[ALLOWED_SIGNALS."crates/c/src/lib.rs"]]
code = '[\s\S]*'
why = "a fixture"
fixture = true
[[ALLOWED_SIGNALS."crates/d/src/lib.rs"]]
code = '('
why = "unbuilt"
"#
        );
        let a = "fn probe() { log(\"probing\"); unsafe { libc::kill(child, 0) }; }\nfn other() { unsafe { libc::kill(other, 0) }; }\nfn stop() { killpg(a, 9); kill_process(b, s); }\nfn stop() { /* x */ killpg(a, 9); }\n";
        let found = found(
            &lists,
            &[
                ("crates/a/src/lib.rs", a),
                ("crates/b/src/lib.rs", "fn f() {}\n"),
                ("crates/c/src/lib.rs", "fn f() { killpg(a, 9); }\n"),
                ("crates/d/src/lib.rs", "fn f() { killpg(a, 9); }\n"),
            ],
        );
        assert_eq!(
            found,
            [
                "direct crates/a/src/lib.rs:2 libc::kill > crates/bazhen-host-guard",
                "direct crates/a/src/lib.rs:3 kill_process > crates/bazhen-host-guard",
                "allowed-count crates/b/src/lib.rs:0 an allowed signal (gone) is found 0 times, not 1; list each call it allows in standards/signals.toml.",
                "direct crates/c/src/lib.rs:1 killpg > crates/bazhen-host-guard",
                "direct crates/d/src/lib.rs:1 killpg > crates/bazhen-host-guard",
                "allowed-pattern standards/signals.toml:0 an ALLOWED_SIGNALS entry for crates/d/src/lib.rs: ( isn't a pattern",
            ]
        );
    }

    #[test]
    fn names_a_listed_file_that_is_gone_and_holds_product_chokepoints_to_the_rust_ones() {
        let lists = r#"
PRODUCT_CHOKEPOINTS = ["crates/x/src/gone.rs"]
[SIGNAL_CHOKEPOINTS]
"crates/bazhen-holder/src/guard.rs" = "the holder's"
"crates/bazhen-test-signal/src/lib.rs" = "the tests'"
"packages/x/src/signal.ts" = "gone"
[[ALLOWED_SIGNALS."scripts/gone.ts"]]
code = 'x'
why = "gone"
[NON_SIGNALLING_CLOSES]
"#;
        assert_eq!(
            found(lists, &[]),
            [
                "missing-file standards/signals.toml:0 ALLOWED_SIGNALS lists missing scripts/gone.ts.",
                "product-not-chokepoint standards/signals.toml:0 PRODUCT_CHOKEPOINTS lists crates/x/src/gone.rs, which is no chokepoint.",
                "missing-file standards/signals.toml:0 SIGNAL_CHOKEPOINTS lists missing packages/x/src/signal.ts.",
                "product-unlisted standards/signals.toml:0 crates/bazhen-holder/src/guard.rs is a Rust chokepoint; list it in PRODUCT_CHOKEPOINTS, so its tests send through bazhen_test_signal like any others.",
            ]
        );
    }

    /// Each `source` case of `shell_cases.toml`, held as data there: in a Rust string here, its
    /// kills would be kills by a command line in this file.
    fn sources() -> Vec<toml::Table> {
        let cases: toml::Table = include_str!("shell_cases.toml").parse().unwrap_or_default();
        cases
            .get("source")
            .and_then(toml::Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|case| case.as_table().cloned())
            .collect()
    }

    #[test]
    fn finds_a_kill_a_string_runs_by_a_shell_a_start_a_wrapper_or_strings_in_a_row() {
        let cases = sources();
        assert_eq!(cases.len(), 20);
        let text = |case: &toml::Table, key: &str| {
            case.get(key)
                .and_then(toml::Value::as_str)
                .unwrap_or_default()
                .to_owned()
        };
        for case in &cases {
            let lists = format!("{LISTS}{}", text(case, "allowed"));
            let body = text(case, "text");
            let file = format!("fn f() {{\n{body}\n}}\n");
            let want: Vec<String> = case
                .get("calls")
                .and_then(toml::Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(toml::Value::as_str)
                .map(|call| {
                    let (line, call) = call.split_once(' ').unwrap_or_default();
                    let line = line.parse::<usize>().unwrap_or_default() + 1;
                    format!("direct crates/x/src/a.rs:{line} {call} > crates/bazhen-host-guard")
                })
                .collect();
            assert_eq!(
                found(&lists, &[("crates/x/src/a.rs", &file)]),
                want,
                "{body}"
            );
        }
    }

    #[test]
    fn reads_the_text_product_code_includes_as_a_string_and_fails_one_it_cant_read() {
        let code = "const RUN: &str = include_str!(\"run.sh\");\nconst PROSE: &[u8] = include_bytes!(\"../notes.md\");\nconst GONE: &str = include_str!(\"gone.sh\");\nconst BUILT: &str = include_str!(concat!(env!(\"CARGO_MANIFEST_DIR\"), \"/stop.sh\"));\nconst MADE: &str = include_str!(concat!(\"st\", \"op.sh\"));\nmacro_rules! m { ($p:literal) => { include_str!($p) }; }\nconst ABS: &str = include_str!(\"/etc/x.sh\");\nconst LOOSE: &str = include_str!(concat!(\"a\", env!(\"CARGO_MANIFEST_DIR\")));\n#[cfg(test)]\nmod tests {\n    const T: &str = include_str!(\"run.sh\");\n}\n";
        let cases: toml::Table = include_str!("shell_cases.toml").parse().unwrap_or_default();
        let included: Vec<(&str, &str)> = cases
            .get("included")
            .and_then(toml::Value::as_table)
            .into_iter()
            .flatten()
            .filter_map(|(path, text)| Some((path.as_str(), text.as_str()?)))
            .collect();
        assert_eq!(included.len(), 5, "shell_cases.toml's included files");
        let fuzzed =
            "const S: &str = include_str!(concat!(env!(\"CARGO_MANIFEST_DIR\"), \"/stop.sh\"));\n";
        let mut files = vec![
            ("crates/x/src/a.rs", code),
            ("crates/x/Cargo.toml", "[package]\nname = \"x\"\n"),
            ("crates/x/fuzz/Cargo.toml", "[package]\nname = \"x-fuzz\"\n"),
            ("crates/x/fuzz/fuzz_targets/t.rs", fuzzed),
            ("crates/y/src/b.rs", fuzzed),
            (
                "crates/x/tests/t.rs",
                "const T: &str = include_str!(\"../src/run.sh\");\n",
            ),
        ];
        files.extend(included);
        let host = "crates/bazhen-host-guard";
        assert_eq!(
            found(LISTS, &files),
            [
                ("x/fuzz/fuzz_targets/t.rs:1", "a kill by the text crates/x/fuzz/stop.sh includes"),
                ("x/src/a.rs:1", "a kill by the text crates/x/src/run.sh includes"),
                (
                    "x/src/a.rs:3",
                    "an include of text the scan can't read, as the tree holds no crates/x/src/gone.sh"
                ),
                ("x/src/a.rs:4", "a kill by the text crates/x/stop.sh includes"),
                ("x/src/a.rs:5", "a kill by the text crates/x/src/stop.sh includes"),
                (
                    "x/src/a.rs:6",
                    "an include of text the scan can't read, as its path is built from more than strings"
                ),
                (
                    "x/src/a.rs:7",
                    "an include of text the scan can't read, as its path is absolute"
                ),
                (
                    "x/src/a.rs:8",
                    "an include of text the scan can't read, as its path is built from more than strings"
                ),
                (
                    "y/src/b.rs:1",
                    "an include of text the scan can't read, as no Cargo.toml above it says what CARGO_MANIFEST_DIR is"
                ),
            ]
            .map(|(place, call)| format!("direct crates/{place} {call} > {host}"))
        );
    }

    #[test]
    fn holds_bazhen_test_signal_to_dev_dependencies_by_each_line_naming_it() {
        let manifest = "# bazhen-test-signal\n[package]\nname = \"a\"\n[dependencies]\nbazhen-test-signal = { workspace = true }\nbazhen-test-signals = 1\n[dev-dependencies]\nbazhen-test-signal = { workspace = true }\n[target.'cfg(unix)'.dev-dependencies.bazhen-test-signal]\nworkspace = true\n[target.\"cfg(unix)\".dependencies]\nx = { package = \"bazhen-test-signal\" }\n[features]\nt = [\"dep:bazhen-test-signal\"]\n";
        let tree: MemTree = [
            ("crates/a/Cargo.toml", manifest),
            (
                "crates/bazhen-test-signal/Cargo.toml",
                "[dependencies]\nbazhen-test-signal = 1\n",
            ),
            (
                "crates/a/fuzz/Cargo.toml",
                "[dependencies]\nbazhen-test-signal = 1\n",
            ),
            (
                "Cargo.toml",
                "[workspace.dependencies]\nbazhen-test-signal = { path = \"x\" }\n",
            ),
        ]
        .into_iter()
        .collect();
        let found: Vec<String> = test_signal_dependencies(&tree)
            .iter()
            .map(|f| {
                let table = f.message.split_once('[').map_or("", |(_, rest)| rest);
                let table = table.split_once(']').map_or("", |(t, _)| t);
                format!("{}:{} [{table}]", f.file, f.line.unwrap_or(0))
            })
            .collect();
        assert_eq!(
            found,
            [
                "crates/a/Cargo.toml:1 []",
                "crates/a/Cargo.toml:5 [dependencies]",
                "crates/a/Cargo.toml:12 [target.cfg(unix).dependencies]",
                "crates/a/Cargo.toml:14 [features]",
            ]
        );
    }
}
