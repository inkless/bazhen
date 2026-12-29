//! The Makefile is the repository's menu: its targets are every command the repository runs. It
//! is read here as make reads it and held to what made the commands safe to run: every target
//! runs afresh, every step that starts tests runs under a cap, a target's deps run in order and get
//! none of its ARGS, the gates run their pinned commands, and `check` runs each gate. Anything make
//! would read that this doesn't (another makefile, an include, a variable, a pattern rule, a recipe
//! line whose failure make ignores) is refused, so no target can run something round these rules.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use crate::capped;
use crate::finding::Finding;
use crate::tree::Tree;

pub const MAKEFILE: &str = "Makefile";

/// The Makefile's settings, exactly: ARGS reaches the named target's own command alone, as neither
/// a dep's make nor one a script starts inherits it, and sub-makes say nothing of directories.
pub const MAKEFILE_SETTINGS: [&str; 4] = [
    "MAKE := $(MAKE_COMMAND)",
    "MAKEFLAGS += --no-print-directory",
    "MAKEOVERRIDES :=",
    "unexport ARGS",
];

/// What a recipe appends to its own command: the words a person put in ARGS, unexpanded by make.
pub const OWN_ARGS: &str = "$(value ARGS)";

/// `make help`, the menu: each target that has a `##`, with what follows it. The menu is what
/// documents a target, so the docs may name only those.
pub const HELP_COMMAND: &str = concat!(
    r#"@exec awk -F ':.*## ' 'BEGIN { print "make <target> [ARGS=\"<its arguments>\"]\n" } "#,
    r#"/^[a-z][a-z0-9-]*:.*## / { printf "  %-22s %s\n", $$1, $$2 }' Makefile"#,
);

/// The only command lines that take no ARGS, by target, each with why. Every other passes the
/// words a person put in ARGS on to its program, so `make <target> ARGS=…` never drops them unseen.
pub const ARGLESS_LINES: [(&str, &str, &str); 2] = [
    (
        "help",
        HELP_COMMAND,
        "the menu lists every target, and takes nothing",
    ),
    (
        "web-build",
        "exec chmod -R g-w,o-w apps/web/dist",
        "it fixes the build's permissions after vite, whose line takes the ARGS",
    ),
];

/// The targets whose deps run at once, each with why. Anywhere else deps run one at a time, in
/// order: a dep may build what the next one runs.
pub const PARALLEL_TARGETS: [(&str, &str); 1] = [(
    "dev",
    "its two servers never exit, so run in order the first would hold the second off forever",
)];

/// The make targets that run the Rust gates, exactly. The commands themselves are fixed in
/// crates/bazhen-xtask/src/gate.rs; the tests run under a cap like any, and clippy under one too, so
/// that its build counts with the tests' under the slice they share.
pub const RUST_GATE_TARGETS: [(&str, &str); 4] = [
    ("gate-fmt", "scripts/xtask.sh xtask gate fmt"),
    (
        "lint-rust",
        "scripts/xtask.sh capped --memory 4G --time 30m -- scripts/xtask.sh xtask gate lint",
    ),
    ("deny", "scripts/xtask.sh xtask gate deny"),
    (
        "test-rust",
        "scripts/xtask.sh capped --memory 6G --time 30m -- scripts/xtask.sh xtask gate test",
    ),
];

/// The deps of a gate target, which has none else: `test-rust`'s census tests read the repository's
/// TypeScript through node, which needs the packages installed, so a fresh checkout passes it
/// with no step before it. The install is a no-op where the lockfile is current.
pub const GATE_DEPS: [(&str, &[&str]); 1] = [("test-rust", &["install"])];

/// The first dep of each step of `check` that runs node, pnpm, npx or a tool in `node_modules`,
/// itself or through a dep: a fresh checkout has no packages installed, so the gate would be red
/// on that alone until a later step installed them. The install is a no-op where the lockfile is
/// current. A rail that starts node from Rust, as test-rust's census tests do, shows no such word
/// in its recipe, so `GATE_DEPS` pins its install instead.
pub const PACKAGES_DEP: &str = "install";

/// The programs that run node, or read the packages pnpm installs, by their name.
const PACKAGE_PROGRAMS: [&str; 3] = ["node", "pnpm", "npx"];

/// What `check`'s own command is, around its steps: `scripts/check.sh` runs each step as a make
/// of its own, in order, whether the last was green or red, so one red gate doesn't hide what the
/// others find. It and `test-api`, which runs CI's api job the same way, are the targets whose
/// deps are words of their command and not `$(MAKE)` lines, as a dep that fails ends a recipe.
pub const CHECK_COMMAND: (&str, &str) = ("exec scripts/check.sh ", " -- $(value ARGS)");

/// The steps of `check` and `format-check` that run each gate. `check` also runs
/// `rust-schema-check`, the Rust schema's generator and its leak checks, which nothing else after a
/// merge runs.
pub const GATE_STEPS: [(&str, &[&str]); 2] = [
    (
        "check",
        &[
            "format-check",
            "lint-rust",
            "deny",
            "test-rust",
            "rust-schema-check",
        ],
    ),
    ("format-check", &["gate-fmt"]),
];

/// The halves of `check` CI runs as steps of their own, and the one step of it CI leaves to
/// test-rust-all, which runs the same nextest run with the ignored tests as well. Together they
/// run each of check's steps, and nothing else.
pub const CHECK_HALVES: [&str; 2] = ["check-ts", "check-rust"];
pub const CHECK_LEFT_TO_CI: &str = "test-rust";

/// The only package.json scripts, by file: pnpm's own install hook, which make can't start.
pub const PACKAGE_SCRIPTS: [(&str, &str, &str); 1] = [("package.json", "prepare", "husky")];

/// A target of the Makefile: its `##` text, its deps in the order they run, and its own command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub line: usize,
    pub doc: Option<String>,
    pub deps: Vec<String>,
    pub parallel: bool,
    pub command: Option<String>,
}

/// The Makefile as read: its targets by name, and why it holds something this doesn't read or a
/// target breaks the rules above.
#[derive(Debug, Default)]
pub struct Makefile {
    pub targets: BTreeMap<String, Target>,
    pub failures: Vec<Finding>,
}

impl Makefile {
    /// The targets a person or CI may run: those on `make help`'s menu, which have a `##`.
    pub fn menu(&self) -> BTreeSet<String> {
        self.targets
            .iter()
            .filter(|(_, t)| t.doc.is_some())
            .map(|(name, _)| name.clone())
            .collect()
    }
}

fn is_target_name(word: &str) -> bool {
    let mut chars = word.chars();
    chars.next().is_some_and(|c| c.is_ascii_lowercase())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// Whether a physical line goes on to the next: it ends in an odd run of backslashes, the last
/// of which is the continuation and the rest in pairs.
fn continues(physical: &str) -> bool {
    physical.chars().rev().take_while(|c| *c == '\\').count() % 2 == 1
}

/// The Makefile's lines, each continued line joined to the one it continues, with where it began.
fn logical_lines(text: &str) -> Vec<(usize, String)> {
    let raw: Vec<&str> = text.split('\n').collect();
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(first) = raw.get(i) {
        let start = i;
        let mut line = (*first).to_owned();
        while raw.get(i).is_some_and(|physical| continues(physical)) && i + 1 < raw.len() {
            i += 1;
            line.pop();
            let next = raw.get(i).copied().unwrap_or_default().trim();
            line = if line.ends_with('\\') {
                format!("{line}{next}")
            } else {
                format!("{} {next}", line.trim_end())
            };
        }
        out.push((start + 1, line));
        i += 1;
    }
    out
}

/// What a recipe line's text names of make's other than $(MAKE), ARGS and `$$`.
fn make_references(text: &str) -> Vec<String> {
    let rest = text
        .replace("$$", "")
        .replace("$(MAKE)", "")
        .replace(OWN_ARGS, "");
    let mut out = Vec::new();
    let mut chars = rest.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        if c != '$' {
            continue;
        }
        let close = match chars.peek() {
            Some((_, '(')) => Some(')'),
            Some((_, '{')) => Some('}'),
            _ => None,
        };
        let end = match close {
            Some(close) => rest
                .get(at + 2..)
                .and_then(|after| after.find(close))
                .map_or(rest.len(), |i| at + 2 + i + 1),
            None => chars.peek().map_or(at + 1, |(i, c)| i + c.len_utf8()),
        };
        out.push(rest.get(at..end).unwrap_or_default().to_owned());
        while chars.peek().is_some_and(|(i, _)| *i < end) {
            chars.next();
        }
    }
    out
}

/// Where a target's own command line's `exec <program>` prefix ends, after a `cd <dir> &&` at
/// most, and the program's first character: make passes a SIGTERM to its children alone, and a
/// shell left between make and the program dies of it and leaves the program running.
fn exec_prefix(body: &str) -> Option<usize> {
    let start = body.len() - body.trim_start_matches(['@', ' ', '\t', '+', '-']).len();
    let mut rest = body.get(start..)?;
    if let Some(after) = rest.strip_prefix("cd ") {
        let dir = after
            .find(|c: char| c.is_ascii_whitespace() || ";&|<>()`'\"".contains(c))
            .unwrap_or(after.len());
        if dir > 0
            && after
                .get(dir..)
                .is_some_and(|tail| tail.starts_with(" && "))
        {
            rest = after.get(dir + 4..)?;
        }
    }
    let program = rest.strip_prefix("exec ")?;
    let first = program
        .chars()
        .next()
        .filter(|c| !c.is_ascii_whitespace())?;
    Some(body.len() - program.len() + first.len_utf8())
}

/// `text` with each quoted span handed to `quoted` and replaced by what it gives: `'…'` and
/// `"…"` with its backslash escapes, as the shell reads them; a backslash outside a quote makes
/// the character after it plain. An unclosed quote is left as it is.
fn replace_quoted(text: &str, quoted: impl Fn(&str) -> String) -> String {
    let mut out = String::new();
    let mut i = 0;
    let bytes = text.as_bytes();
    while let Some(&b) = bytes.get(i) {
        let end = match b {
            b'\'' => text
                .get(i + 1..)
                .and_then(|t| t.find('\''))
                .map(|j| i + 1 + j + 1),
            b'"' => {
                let mut j = i + 1;
                loop {
                    match bytes.get(j) {
                        Some(b'\\') if j + 1 < bytes.len() => j += 2,
                        Some(b'"') => break Some(j + 1),
                        Some(_) => j += 1,
                        None => break None,
                    }
                }
            }
            _ => None,
        };
        if let Some(end) = end {
            out.push_str(&quoted(text.get(i..end).unwrap_or_default()));
            i = end;
        } else if b == b'\\' {
            out.push('\\');
            i += 1;
            if let Some(c) = text.get(i..).and_then(|t| t.chars().next()) {
                out.push(c);
                i += c.len_utf8();
            }
        } else {
            let c = text
                .get(i..)
                .and_then(|t| t.chars().next())
                .unwrap_or_default();
            out.push(c);
            i += c.len_utf8().max(1);
        }
    }
    out
}

/// The index of the `close` that matches an `open` just before `from`, each other `open` matched
/// by its own. A quoted `close` and an escaped one close nothing, as bash reads them. `None`
/// where the end is not known, which includes where it depends on whether a bracket inside a
/// nested `$${…}`, `$$[…]` or `$$(…)` is the span's own: bash counts it in some of those, so it
/// ends `$((${x:-))}))` at the first `))`, and dash reads the nested expansion whole.
fn matching_close(text: &str, from: usize, open: u8, close: u8) -> Option<usize> {
    let end = close_reading(text, from, open, close, false);
    end.filter(|_| close_reading(text, from, open, close, true) == end)
}

/// `matching_close` as one shell reads it: with `nested`, each `$${`, `$$[` and `$$(` in the
/// span is matched by its own close, and nothing inside it ends the span; without, every bracket
/// counts as the span's own, wherever it sits.
fn close_reading(text: &str, from: usize, open: u8, close: u8, nested: bool) -> Option<usize> {
    let mut frames = vec![(open, close, 0_usize)];
    let bytes = text.as_bytes();
    let mut i = from;
    while let Some(&b) = bytes.get(i) {
        match b {
            b'\\' => i += 1,
            // What a `$'` opens depends on the shell: ANSI-C quoting in bash, a plain quote in
            // dash. So where its span ends is not known.
            b'\'' if bytes.get(i.wrapping_sub(1)) == Some(&b'$') => return None,
            b'\'' => i += text.get(i + 1..)?.find('\'')? + 1,
            b'"' => {
                i += 1;
                loop {
                    match bytes.get(i) {
                        Some(b'\\') => i += 2,
                        Some(b'"') => break,
                        // An expansion in the quotes may hold quotes of its own, so where the
                        // span ends is no longer certain.
                        Some(b'$' | b'`') | None => return None,
                        Some(_) => i += 1,
                    }
                }
            }
            b'$' if bytes.get(i + 1) == Some(&b'$') => {
                i += 1;
                let inner = match bytes.get(i + 1) {
                    Some(b'{') => Some((b'{', b'}')),
                    Some(b'[') => Some((b'[', b']')),
                    Some(b'(') => Some((b'(', b')')),
                    _ => None,
                };
                if let Some((inner_open, inner_close)) = inner.filter(|_| nested) {
                    frames.push((inner_open, inner_close, 0));
                    i += 1;
                }
            }
            b => {
                let (frame_open, frame_close, depth) = frames.last_mut()?;
                if b == *frame_open {
                    *depth += 1;
                } else if b == *frame_close && *depth > 0 {
                    *depth -= 1;
                } else if b == *frame_close {
                    frames.pop();
                    if frames.is_empty() {
                        return Some(i);
                    }
                }
            }
        }
        i += 1;
    }
    None
}

/// Where the arithmetic opened by the `$$((` that ends just before `from` ends, just past its
/// `))`, or `None` where it is no arithmetic: the `)` that matches its second `(` is not followed
/// by another, so `$$((true) )` is a command substitution.
fn arithmetic_end(text: &str, from: usize) -> Option<usize> {
    matching_close(text, from, b'(', b')')
        .filter(|i| text.as_bytes().get(i + 1) == Some(&b')'))
        .map(|i| i + 2)
}

/// Where the text inside each expansion of `text` the shell may read as arithmetic lies:
/// `$$((…))`, bash's `$$[…]`, and each `$${…}`, whose subscripts and offsets bash reads as
/// arithmetic. One whose end is not known runs to the end of `text`; a `$$((` whose `)` that
/// matches its second `(` is followed by no other opens a command substitution, not arithmetic.
fn arithmetic_spans(text: &str) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    for (at, _) in text.match_indices("$$") {
        let (from, open, close) = match text.as_bytes().get(at + 2..) {
            Some([b'(', b'(', ..]) => (at + 4, b'(', b')'),
            Some([b'[', ..]) => (at + 3, b'[', b']'),
            Some([b'{', ..]) => (at + 3, b'{', b'}'),
            _ => continue,
        };
        match matching_close(text, from, open, close) {
            None => out.push(from..text.len()),
            Some(end) if open != b'(' || text.as_bytes().get(end + 1) == Some(&b')') => {
                out.push(from..end);
            }
            Some(_) => {}
        }
    }
    out
}

/// Whether `text` runs a command from inside an expansion the shell may read as arithmetic. The
/// shell expands arithmetic as if it were in double quotes, so a quote in it hides nothing: a
/// backtick in one, or a `$$(` that opens no arithmetic of its own, runs, whatever quotes it sits
/// in. Each opener is judged once, not once for each span holding it, which nesting makes cubic.
fn arithmetic_runs(text: &str) -> bool {
    let spans = arithmetic_spans(text);
    let substitutions = text.match_indices("$$(").filter(|(at, _)| {
        !text.get(*at..).is_some_and(|t| t.starts_with("$$(("))
            || arithmetic_end(text, at + 4).is_none()
    });
    text.match_indices('`')
        .chain(substitutions)
        .any(|(at, _)| spans.iter().any(|span| span.contains(&at)))
}

/// `text` with each `$$((` that opens arithmetic, which `arithmetic_runs` reads on its own,
/// written `((`, and what it holds kept.
fn without_arithmetic(text: &str) -> String {
    let mut out = String::new();
    let mut from = 0;
    while let Some(at) = text
        .get(from..)
        .and_then(|t| t.find("$$(("))
        .map(|i| from + i)
    {
        out.push_str(text.get(from..at).unwrap_or_default());
        out.push_str(if arithmetic_end(text, at + 4).is_some() {
            "(("
        } else {
            "$$(("
        });
        from = at + 4;
    }
    out.push_str(text.get(from..).unwrap_or_default());
    out
}

/// `text` less each `$${name}` a shell expands without running anything.
fn without_braced_variables(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find("$${") {
        let body = rest.get(at + 3..).unwrap_or_default();
        let close = body.find(['}', '`', '(']);
        out.push_str(rest.get(..at).unwrap_or_default());
        if let Some(close) = close.filter(|i| body.get(*i..).is_some_and(|t| t.starts_with('}'))) {
            rest = body.get(close + 1..).unwrap_or_default();
        } else {
            out.push_str("$${");
            rest = body;
        }
    }
    out.push_str(rest);
    out
}

/// What opens ANSI-C quoting in bash and a plain quote in dash, which is `/bin/sh` on some
/// systems: where its quote ends depends on the shell, so no line holding it can be read.
const ANSI_C_QUOTE: &str = "$$'";

/// Whether a command line, its quoted text left out, still runs a second program or one round
/// the exec: an operator, a backtick or a `$$(`, a double-quoted string's or arithmetic's
/// included. A line it can't read, for an ANSI-C quote, is taken to.
fn runs_another(body: &str, exec_end: usize) -> bool {
    let after_exec = body.get(exec_end..).unwrap_or_default();
    if body.contains(ANSI_C_QUOTE) || arithmetic_runs(after_exec) {
        return true;
    }
    let after_exec = without_arithmetic(after_exec);
    let unquoted = replace_quoted(
        &without_braced_variables(&after_exec.replace(OWN_ARGS, "")),
        |q| {
            if q.starts_with('\'') {
                return String::new();
            }
            let mut plain = String::new();
            let mut chars = q.chars();
            while let Some(c) = chars.next() {
                if c == '\\' {
                    chars.next();
                } else {
                    plain.push(c);
                }
            }
            let mut subs = Vec::new();
            let bytes = plain.as_bytes();
            for (i, b) in bytes.iter().enumerate() {
                if *b == b'`' {
                    subs.push("`");
                } else if plain.get(i..).is_some_and(|t| t.starts_with("$$(")) {
                    subs.push("$$(");
                }
            }
            subs.join(" ")
        },
    );
    unquoted.contains(['&', '|', ';', '`']) || unquoted.contains("$$(")
}

/// Whether a command line takes `$(value ARGS)` as words of their own: each one unquoted, joined
/// to no other text, after no redirection or escaped space, and on a line with no `#` comment.
fn takes_own_args(body: &str) -> bool {
    if body.contains(ANSI_C_QUOTE) {
        return false;
    }
    let bare = replace_quoted(body, |_| "''".to_owned());
    let comment = bare.char_indices().any(|(i, c)| {
        c == '#'
            && bare
                .get(..i)
                .is_none_or(|b| b.is_empty() || b.ends_with(char::is_whitespace))
    });
    if comment {
        return false;
    }
    let own = bare
        .match_indices(OWN_ARGS)
        .filter(|(at, _)| {
            let before = bare.get(..*at).unwrap_or_default();
            let after = bare.get(at + OWN_ARGS.len()..).unwrap_or_default();
            let starts_word = before.is_empty() || before.ends_with(char::is_whitespace);
            let ends_word = after.is_empty() || after.starts_with(char::is_whitespace);
            let escaped_space = before
                .strip_suffix(char::is_whitespace)
                .is_some_and(|word| word.chars().rev().take_while(|c| *c == '\\').count() % 2 == 1);
            let redirected = before.trim_end().ends_with(['<', '>']);
            starts_word && ends_word && !redirected && !escaped_space
        })
        .count();
    own > 0 && own == body.matches(OWN_ARGS).count()
}

/// The open target's name, line, `##` text and what its recipe has given so far.
struct Open {
    name: String,
    line: usize,
    doc: Option<String>,
    deps: Vec<String>,
    parallel: bool,
    command: Option<String>,
    recipe_lines: usize,
}

fn at(line: usize, rule: &'static str, message: String) -> Finding {
    Finding::new(rule, MAKEFILE, message).at_line(line)
}

/// One recipe line of `open`, read into its deps or its command.
fn recipe_line(open: &mut Open, line: usize, body: &str, out: &mut Vec<Finding>) {
    let name = open.name.clone();
    open.recipe_lines += 1;
    if let Some(prefix) = body
        .trim_start_matches(['@', ' ', '\t'])
        .chars()
        .next()
        .filter(|c| matches!(c, '-' | '+'))
    {
        out.push(at(
            line,
            "makefile.line-prefix",
            format!(
                "the \"{name}\" target starts a line with `{prefix}`: `-` would pass a failing line \
                 and `+` would run one under `make -n`."
            ),
        ));
    }
    for found in make_references(body) {
        out.push(at(
            line,
            "makefile.foreign-variable",
            format!(
                "the \"{name}\" target names `{found}`, which the standards check doesn't read: a \
                 recipe names make's $(MAKE) and $(value ARGS) alone, and writes the shell's `$` as \
                 `$$`."
            ),
        ));
    }
    let words: Vec<&str> = body.split_ascii_whitespace().collect();
    let without_make = body.replace("$(MAKE)", "");
    if words.first() == Some(&"$(MAKE)")
        && !without_make.contains([';', '&', '|', '<', '>', '`'])
        && !without_make.contains("$(")
    {
        dep_line(open, line, &words, out);
    } else if body.contains("$(MAKE)") {
        out.push(at(
            line,
            "makefile.nested-make",
            format!(
                "the \"{name}\" target runs $(MAKE) inside a command; a dep is a `$(MAKE) <dep>` \
                 line of its own."
            ),
        ));
    } else {
        command_line(open, line, body, out);
    }
}

/// A `$(MAKE) <dep>` line of `open`'s recipe, as `words`: deps come first, one a line, but for a
/// target that may run them at once, with a job each.
fn dep_line(open: &mut Open, line: usize, words: &[&str], out: &mut Vec<Finding>) {
    let name = open.name.clone();
    let jobs = words
        .get(1)
        .and_then(|w| w.strip_prefix("-j"))
        .filter(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        .and_then(|n| n.parse::<usize>().ok());
    let named = words
        .get(if jobs.is_some() { 2 } else { 1 }..)
        .unwrap_or_default();
    if open.command.is_some() {
        out.push(at(
            line,
            "makefile.dep-after-command",
            format!("the \"{name}\" target runs a dep after its own command; deps come first."),
        ));
    }
    if let Some(jobs) = jobs {
        if !PARALLEL_TARGETS.iter().any(|(t, _)| *t == name) || jobs != named.len() {
            out.push(at(
                line,
                "makefile.parallel-deps",
                format!(
                    "the \"{name}\" target runs its deps at once: only the targets \
                     PARALLEL_TARGETS in crates/bazhen-standards/src/make.rs lists may, each \
                     with as many jobs as deps. Run each dep on a line of its own, so they run \
                     in order under `make -j` too."
                ),
            ));
        }
        open.parallel = true;
    } else if named.len() != 1 {
        out.push(at(
            line,
            "makefile.dep-line",
            format!(
                "the \"{name}\" target's `$(MAKE)` line must run one dep and nothing else: two \
                 goals of one make run at once under `make -j`, and a variable or option runs \
                 another command than the dep's own."
            ),
        ));
    }
    open.deps.extend(
        named
            .iter()
            .filter(|d| is_target_name(d))
            .map(|d| (*d).to_owned()),
    );
}

/// A command line of `open`'s recipe: one program, `exec`ed, taking the ARGS.
fn command_line(open: &mut Open, line: usize, body: &str, out: &mut Vec<Finding>) {
    let name = open.name.clone();
    if exec_prefix(body).is_none_or(|end| runs_another(body, end)) {
        out.push(at(
            line,
            "makefile.exec-command",
            format!(
                "the \"{name}\" target's command line must be one program, `exec`ed after a \
                 `cd <dir> &&` at most: make passes a SIGTERM to its children alone, so a shell \
                 left between make and the program would leave it running."
            ),
        ));
    }
    let argless = ARGLESS_LINES
        .iter()
        .any(|(t, l, _)| *t == name && *l == body);
    if !takes_own_args(body) && !argless {
        out.push(at(
            line,
            "makefile.own-args",
            format!(
                "the \"{name}\" target's command line must take `{OWN_ARGS}`, unquoted and as \
                 words of their own, joined to no other text and after no redirection, on a \
                 line with no `#` comment, or the shell would drop the ARGS a person gives it, \
                 or join them (ARGLESS_LINES in crates/bazhen-standards/src/make.rs lists the \
                 lines that may not take them)."
            ),
        ));
    }
    open.command = Some(match open.command.take() {
        Some(before) => format!("{before} && {body}"),
        None => body.to_owned(),
    });
}

/// Ends the open target, if any: its recipe ends at a blank line, a comment or another line.
fn close(open: &mut Option<Open>, targets: &mut BTreeMap<String, Target>, out: &mut Vec<Finding>) {
    if let Some(t) = open.take() {
        if t.recipe_lines == 0 {
            out.push(at(
                t.line,
                "makefile.no-recipe",
                format!("the \"{}\" target has no recipe; it runs nothing.", t.name),
            ));
        }
        targets.insert(
            t.name,
            Target {
                line: t.line,
                doc: t.doc,
                deps: t.deps,
                parallel: t.parallel,
                command: t.command,
            },
        );
    }
}

/// The target a line that is no setting, comment or .PHONY line opens, if it opens one.
fn target_line(
    line: usize,
    raw: &str,
    targets: &BTreeMap<String, Target>,
    out: &mut Vec<Finding>,
) -> Option<Open> {
    let rule = raw
        .split_once(':')
        .filter(|(name, rest)| is_target_name(name) && !rest.starts_with([':', '=']));
    let Some((name, rest)) = rule else {
        out.push(at(
            line,
            "makefile.foreign-line",
            format!(
                "make reads `{}`, and the standards check doesn't: the Makefile holds its \
                 settings, .PHONY lines and targets alone.",
                raw.trim()
            ),
        ));
        return None;
    };
    let doc = rest
        .trim_start()
        .strip_prefix("## ")
        .filter(|d| !d.is_empty())
        .map(|d| d.trim().to_owned());
    if doc.is_none() && !rest.trim().is_empty() {
        out.push(at(
            line,
            "makefile.prerequisites",
            format!(
                "the \"{name}\" target names prerequisites; its deps go in its recipe, a \
                 `$(MAKE) <dep>` line each, so they run in order under `make -j` and get none \
                 of its ARGS."
            ),
        ));
    }
    if targets.contains_key(name) {
        out.push(at(
            line,
            "makefile.duplicate-target",
            format!("the \"{name}\" target is defined twice."),
        ));
    }
    Some(Open {
        name: name.to_owned(),
        line,
        doc,
        deps: Vec::new(),
        parallel: false,
        command: None,
        recipe_lines: 0,
    })
}

/// Each recipe line that goes on to the next right after a `$`, as `logical_lines` joins them.
/// make reads `$\` as a variable and runs the next line as a command of its own, and the shell
/// joins `$$\` to the next line with no space, so `$$\` then `(…)` runs a command.
fn dollar_continuations(text: &str) -> Vec<Finding> {
    let mut out = Vec::new();
    let mut recipe = false;
    let mut continuing = false;
    for (i, physical) in text.split('\n').enumerate() {
        if !continuing {
            recipe = physical.starts_with('\t');
        }
        continuing = continues(physical);
        if recipe && continuing && physical.trim_end_matches('\\').ends_with('$') {
            out.push(at(
                i + 1,
                "makefile.dollar-continuation",
                "a recipe line can't go on to the next right after a `$`: make reads `$\\` as a \
                 variable and runs the next line on its own, and the shell joins `$$\\` to the \
                 next line with no space."
                    .to_owned(),
            ));
        }
    }
    out
}

/// The Makefile read as make reads it.
pub fn read(text: &str) -> Makefile {
    let mut made = Makefile::default();
    let out = &mut made.failures;
    let mut phony = BTreeSet::new();
    let mut settings = BTreeSet::new();
    let mut open: Option<Open> = None;
    out.extend(dollar_continuations(text));
    for (line, raw) in logical_lines(text) {
        if let Some(recipe) = raw.strip_prefix('\t') {
            match open.as_mut() {
                Some(target) => recipe_line(target, line, recipe.trim(), out),
                None => out.push(at(
                    line,
                    "makefile.orphan-recipe",
                    "a recipe line that follows no target's line or recipe directly.".to_owned(),
                )),
            }
            continue;
        }
        // A recipe ends at a blank line or a comment, so no line far below a target joins it.
        close(&mut open, &mut made.targets, out);
        if raw.trim().is_empty() || raw.trim_start().starts_with('#') {
            continue;
        }
        if MAKEFILE_SETTINGS.contains(&raw.as_str()) {
            settings.insert(raw);
        } else if let Some(names) = raw.strip_prefix(".PHONY:")
            && phony_list(names)
        {
            phony.extend(names.split_ascii_whitespace().map(str::to_owned));
        } else {
            open = target_line(line, &raw, &made.targets, out);
        }
    }
    close(&mut open, &mut made.targets, out);
    out.extend(whole_file_failures(&made.targets, &settings, &phony));
    made
}

/// Why the Makefile read as `targets` lacks a setting, a target isn't .PHONY or runs a dep that
/// is no target, or .PHONY names one that isn't.
fn whole_file_failures(
    targets: &BTreeMap<String, Target>,
    settings: &BTreeSet<String>,
    phony: &BTreeSet<String>,
) -> Vec<Finding> {
    let mut out = Vec::new();
    for setting in MAKEFILE_SETTINGS.iter().filter(|s| !settings.contains(**s)) {
        out.push(Finding::new(
            "makefile.settings",
            MAKEFILE,
            format!(
                "needs `{setting}` (MAKEFILE_SETTINGS in crates/bazhen-standards/src/make.rs), so \
                 ARGS reaches the named target's own command alone."
            ),
        ));
    }
    for (name, target) in targets {
        if !phony.contains(name) {
            out.push(at(
                target.line,
                "makefile.not-phony",
                format!(
                    "the \"{name}\" target must be .PHONY: make would take a file of its name as up \
                     to date and run nothing."
                ),
            ));
        }
        for dep in target.deps.iter().filter(|d| !targets.contains_key(*d)) {
            out.push(at(
                target.line,
                "makefile.unknown-dep",
                format!("the \"{name}\" target runs `{dep}`, which is no target."),
            ));
        }
    }
    for name in phony.iter().filter(|n| !targets.contains_key(*n)) {
        out.push(Finding::new(
            "makefile.phony-no-target",
            MAKEFILE,
            format!(".PHONY names `{name}`, which is no target."),
        ));
    }
    out
}

/// Whether `.PHONY:`'s rest is a list of target names, each after one space or more.
fn phony_list(rest: &str) -> bool {
    rest.starts_with(' ')
        && !rest.trim().is_empty()
        && !rest.ends_with(' ')
        && rest
            .split(' ')
            .filter(|w| !w.is_empty())
            .all(is_target_name)
}

/// A target's own command as its shell reads it, less the ARGS a person adds.
fn shell_command(command: &str) -> String {
    let text = command
        .replace(&format!(" {OWN_ARGS}"), "")
        .replace(OWN_ARGS, "")
        .replace("$$", "$");
    let mut out = String::new();
    let mut rest = text.as_str();
    loop {
        let after_at = rest.trim_start_matches('@');
        let (cd, after_cd) = match after_at.strip_prefix("cd ").and_then(|t| {
            let dir = t.find(char::is_whitespace)?;
            t.get(dir..)?.strip_prefix(" && ").map(|tail| (dir, tail))
        }) {
            Some((dir, tail)) => (after_at.get(..3 + dir + 4).unwrap_or_default(), tail),
            None => ("", after_at),
        };
        let consumed = if let Some(program) = after_cd.strip_prefix("exec ") {
            out.push_str(cd);
            rest.len() - program.len()
        } else {
            0
        };
        rest = rest.get(consumed..).unwrap_or_default();
        let Some(i) = rest.find("&& ") else {
            out.push_str(rest);
            return out;
        };
        out.push_str(rest.get(..i + 3).unwrap_or_default());
        rest = rest.get(i + 3..).unwrap_or_default();
    }
}

/// Why `ARGLESS_LINES` lists a line its target doesn't run, or a target that isn't there.
fn stale_argless_lines(targets: &BTreeMap<String, Target>) -> Vec<Finding> {
    ARGLESS_LINES
        .iter()
        .filter(|(name, line, _)| {
            targets
                .get(*name)
                .and_then(|t| t.command.as_ref())
                .is_none_or(|command| {
                    !format!(" && {command} && ").contains(&format!(" && {line} && "))
                })
        })
        .map(|(name, line, _)| {
            Finding::new(
                "makefile.stale-argless",
                "crates/bazhen-standards/src/make.rs",
                format!(
                    "ARGLESS_LINES lists `{line}` for the \"{name}\" target, which doesn't run it."
                ),
            )
        })
        .collect()
}

/// A package.json's scripts, by name; scripts whose value isn't a string are left out.
pub(crate) fn package_scripts(file: &str, text: &str) -> Result<BTreeMap<String, String>, Finding> {
    let value: serde_json::Value = serde_json::from_str(text).map_err(|error| {
        Finding::new(
            "makefile.package-json",
            file,
            format!("isn't JSON: {error}"),
        )
    })?;
    Ok(value
        .get("scripts")
        .and_then(serde_json::Value::as_object)
        .into_iter()
        .flatten()
        .filter_map(|(k, v)| v.as_str().map(|v| (k.clone(), v.to_owned())))
        .collect())
}

fn package_script_failures(file: &str, text: &str) -> Vec<Finding> {
    let scripts = match package_scripts(file, text) {
        Ok(scripts) => scripts,
        Err(finding) => return vec![finding],
    };
    let allowed: BTreeMap<&str, &str> = PACKAGE_SCRIPTS
        .iter()
        .filter(|(f, _, _)| *f == file)
        .map(|(_, name, script)| (*name, *script))
        .collect();
    let names: BTreeSet<&str> = scripts
        .keys()
        .map(String::as_str)
        .chain(allowed.keys().copied())
        .collect();
    names
        .into_iter()
        .filter(|name| scripts.get(*name).map(String::as_str) != allowed.get(name).copied())
        .map(|name| match allowed.get(name) {
            None => Finding::new(
                "makefile.package-script",
                file,
                format!(
                    "the \"{name}\" script belongs in a Makefile target: the repository's commands \
                     are make's (PACKAGE_SCRIPTS in crates/bazhen-standards/src/make.rs)."
                ),
            ),
            Some(script) => Finding::new(
                "makefile.prepare-script",
                file,
                format!("the \"{name}\" script must be `{script}`."),
            ),
        })
        .collect()
}

fn is_other_makefile(path: &str) -> bool {
    let base = path.rsplit('/').next().unwrap_or(path);
    path != MAKEFILE
        && (matches!(base, "GNUmakefile" | "Makefile" | "makefile")
            || std::path::Path::new(base)
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("mk")))
}

/// Why the Makefile or a package.json's scripts would let a command run unchecked, with the
/// Makefile as read, for the rules that name its targets.
pub fn failures(tree: &dyn Tree, counts_kills: &[String]) -> (Makefile, Vec<Finding>) {
    let mut out: Vec<Finding> = tree
        .paths()
        .iter()
        .filter(|p| is_other_makefile(p))
        .map(|p| {
            Finding::new(
                "makefile.other-makefile",
                p,
                "make would read it, and the standards check doesn't: the repository's commands are \
                 the root Makefile's targets.",
            )
        })
        .collect();
    let made = read_root(tree);
    out.extend(made.failures.iter().cloned());
    let targets = &made.targets;
    out.extend(capped_failures(targets, counts_kills));
    out.extend(pinned_failures(targets));
    out.extend(stale_argless_lines(targets));
    out.extend(package_json_failures(tree));
    (made, out)
}

/// The root Makefile as read, or why it can't be.
fn read_root(tree: &dyn Tree) -> Makefile {
    if tree.paths().contains(MAKEFILE) {
        match tree.read(MAKEFILE).map(String::from_utf8) {
            Ok(Ok(text)) => read(&text),
            _ => Makefile {
                failures: vec![Finding::new(
                    "makefile.missing",
                    MAKEFILE,
                    "can't be read as UTF-8 text.",
                )],
                ..Makefile::default()
            },
        }
    } else {
        Makefile {
            failures: vec![Finding::new(
                "makefile.missing",
                MAKEFILE,
                "is missing; its targets are the repository's commands.",
            )],
            ..Makefile::default()
        }
    }
}

/// Why a target's command would start tests round a cap, or count memory kills unlisted.
fn capped_failures(targets: &BTreeMap<String, Target>, counts_kills: &[String]) -> Vec<Finding> {
    let mut out = Vec::new();
    let counts: BTreeSet<String> = counts_kills.iter().cloned().collect();
    for (name, target) in targets {
        if let Some(command) = &target.command {
            out.extend(capped::failures(
                MAKEFILE,
                name,
                &shell_command(command),
                &counts,
            ));
        } else if counts.contains(name) {
            out.extend(capped::failures(MAKEFILE, name, "", &counts));
        }
    }
    for name in counts.iter().filter(|n| !targets.contains_key(*n)) {
        out.push(Finding::new(
            "makefile.counted-kills-stale",
            "standards/tests.toml",
            format!("COUNTED_KILLS_TARGETS lists `{name}`, which is no Makefile target."),
        ));
    }
    out
}

/// The steps `check`'s command names, in order, if it is `CHECK_COMMAND` around them.
fn check_steps(targets: &BTreeMap<String, Target>) -> Option<Vec<String>> {
    let command = targets.get("check")?.command.as_deref()?;
    let steps = command
        .strip_prefix(CHECK_COMMAND.0)?
        .strip_suffix(CHECK_COMMAND.1)?;
    let steps: Vec<String> = steps.split(' ').map(str::to_owned).collect();
    steps.iter().all(|s| is_target_name(s)).then_some(steps)
}

/// Why `check`'s command isn't `CHECK_COMMAND` around steps that are targets, added to `out`, and
/// the steps it does name.
fn check_command_failures(
    targets: &BTreeMap<String, Target>,
    out: &mut Vec<Finding>,
) -> Vec<String> {
    let steps = check_steps(targets);
    if targets
        .get("check")
        .is_none_or(|t| !t.deps.is_empty() || steps.is_none())
    {
        out.push(Finding::new(
            "makefile.check-command",
            MAKEFILE,
            format!(
                "the \"check\" target must run `{}<steps>{}` and nothing else, with no deps \
                 (CHECK_COMMAND in crates/bazhen-standards/src/make.rs): a dep that is red \
                 would end its recipe, and hide the gates after it.",
                CHECK_COMMAND.0, CHECK_COMMAND.1
            ),
        ));
    }
    let steps = steps.unwrap_or_default();
    for step in steps.iter().filter(|s| !targets.contains_key(*s)) {
        out.push(Finding::new(
            "makefile.unknown-dep",
            MAKEFILE,
            format!("the \"check\" target runs `{step}`, which is no target."),
        ));
    }
    steps
}

/// Why `help`, a gate, or `check` and its halves don't run what they are pinned to.
fn pinned_failures(targets: &BTreeMap<String, Target>) -> Vec<Finding> {
    let mut out = Vec::new();
    let help = targets.get("help");
    if help.and_then(|t| t.command.as_deref()) != Some(HELP_COMMAND)
        || help.is_none_or(|t| t.doc.is_none())
    {
        out.push(Finding::new(
            "makefile.help-command",
            MAKEFILE,
            format!(
                "the \"help\" target, on its own menu, must run `{HELP_COMMAND}` (HELP_COMMAND in \
                 crates/bazhen-standards/src/make.rs): it lists the targets the docs may name."
            ),
        ));
    }
    for (name, command) in RUST_GATE_TARGETS {
        let want = format!("exec {command} {OWN_ARGS}");
        let target = targets.get(name);
        let deps: &[&str] = GATE_DEPS
            .iter()
            .find(|(gate, _)| *gate == name)
            .map_or(&[], |(_, deps)| deps);
        if target.is_none_or(|t| t.command.as_deref() != Some(want.as_str()) || t.deps != deps) {
            out.push(Finding::new(
                "makefile.gate-command",
                MAKEFILE,
                format!(
                    "the \"{name}\" target must run `{want}` after its deps {deps:?} and nothing else \
                     (RUST_GATE_TARGETS and GATE_DEPS in crates/bazhen-standards/src/make.rs); a \
                     gate's command changes in crates/bazhen-xtask/src/gate.rs."
                ),
            ));
        }
    }
    let check_steps = check_command_failures(targets, &mut out);
    let deps_of = |name: &str| {
        if name == "check" {
            check_steps.clone()
        } else {
            targets.get(name).map_or_else(Vec::new, |t| t.deps.clone())
        }
    };
    for (name, steps) in GATE_STEPS {
        let named = deps_of(name);
        for step in steps.iter().filter(|s| !named.iter().any(|n| n == *s)) {
            out.push(Finding::new(
                "makefile.required-dep",
                MAKEFILE,
                format!("the \"{name}\" target must run `{step}` among its deps."),
            ));
        }
    }
    let check_steps = deps_of("check");
    for step in check_steps.iter().filter(|s| {
        targets
            .get(s.as_str())
            .and_then(|t| t.deps.first())
            .map(String::as_str)
            != Some(PACKAGES_DEP)
            && reaches_packages(targets, s)
    }) {
        out.push(Finding::new(
            "makefile.gate-install",
            MAKEFILE,
            format!(
                "the \"{step}\" target, a step of \"check\", runs node or a tool in node_modules, \
                 itself or through a dep, so its first dep must be `{PACKAGES_DEP}` (PACKAGES_DEP \
                 in crates/bazhen-standards/src/make.rs): in a fresh checkout it would be red for \
                 want of the packages alone."
            ),
        ));
    }
    let halves: Vec<String> = CHECK_HALVES.iter().flat_map(|half| deps_of(half)).collect();
    let both = CHECK_HALVES.join(" and ");
    for step in check_steps
        .iter()
        .filter(|s| *s != CHECK_LEFT_TO_CI && !halves.contains(s))
    {
        out.push(Finding::new(
            "makefile.check-step-unhalved",
            MAKEFILE,
            format!(
                "the \"check\" target runs `{step}`, which neither of {both} does, so CI would skip \
                 it (CHECK_HALVES in crates/bazhen-standards/src/make.rs)."
            ),
        ));
    }
    for step in halves
        .iter()
        .filter(|s| !check_steps.contains(s) || *s == CHECK_LEFT_TO_CI)
    {
        out.push(Finding::new(
            "makefile.check-half-skips",
            MAKEFILE,
            format!(
                "{both} run `{step}` and \"check\" doesn't, or leaves it to CI's test-rust-all: CI \
                 would check what a local check doesn't."
            ),
        ));
    }
    out
}

/// Whether `name`, or a target it runs through its deps but `PACKAGES_DEP`, runs one of
/// `PACKAGE_PROGRAMS` by any path, or a tool in `node_modules`.
fn reaches_packages(targets: &BTreeMap<String, Target>, name: &str) -> bool {
    let mut seen = BTreeSet::from([PACKAGES_DEP]);
    let mut todo = vec![name];
    while let Some(next) = todo.pop() {
        if !seen.insert(next) {
            continue;
        }
        let Some(target) = targets.get(next) else {
            continue;
        };
        if target
            .command
            .as_deref()
            .is_some_and(|command| command.split_ascii_whitespace().any(runs_packages))
        {
            return true;
        }
        todo.extend(target.deps.iter().map(String::as_str));
    }
    false
}

/// Whether a command's `word` is a program that runs node or reads the installed packages.
fn runs_packages(word: &str) -> bool {
    let program = word.rsplit('/').next().unwrap_or(word);
    PACKAGE_PROGRAMS.contains(&program)
        || word.starts_with("node_modules/")
        || word.starts_with("./node_modules/")
        || word.contains("/node_modules/")
}

/// Why a package.json holds a script make should run, or can't be read.
fn package_json_failures(tree: &dyn Tree) -> Vec<Finding> {
    let mut out = Vec::new();
    for file in tree
        .paths()
        .iter()
        .filter(|p| p.rsplit('/').next() == Some("package.json"))
    {
        match tree.read(file).map(String::from_utf8) {
            Ok(Ok(text)) => out.extend(package_script_failures(file, &text)),
            _ => out.push(Finding::new(
                "makefile.package-json",
                file,
                "can't be read as UTF-8 text.",
            )),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::MemTree;

    const BASE: &str = r#"MAKE := $(MAKE_COMMAND)
MAKEFLAGS += --no-print-directory
MAKEOVERRIDES :=
unexport ARGS

.PHONY: help
help: ## This menu
	@exec awk -F ':.*## ' 'BEGIN { print "make <target> [ARGS=\"<its arguments>\"]\n" } /^[a-z][a-z0-9-]*:.*## / { printf "  %-22s %s\n", $$1, $$2 }' Makefile

.PHONY: check
check: ## Every gate
	exec scripts/check.sh format-check lint-rust deny test-rust rust-schema-check -- $(value ARGS)

.PHONY: check-ts
check-ts: ## Half
	$(MAKE) format-check

.PHONY: check-rust
check-rust: ## Half
	$(MAKE) rust-schema-check
	$(MAKE) lint-rust
	$(MAKE) deny

.PHONY: format-check
format-check: ## Formatting
	$(MAKE) install
	$(MAKE) gate-fmt
	exec node_modules/.bin/oxfmt --check $(value ARGS)

.PHONY: install
install:
	exec pnpm install --frozen-lockfile $(value ARGS)

.PHONY: rust-schema-check
rust-schema-check:
	exec scripts/xtask.sh xtask schema --check $(value ARGS)

.PHONY: gate-fmt
gate-fmt:
	exec scripts/xtask.sh xtask gate fmt $(value ARGS)

.PHONY: lint-rust
lint-rust:
	exec scripts/xtask.sh capped --memory 4G --time 30m -- scripts/xtask.sh xtask gate lint $(value ARGS)

.PHONY: deny
deny:
	exec scripts/xtask.sh xtask gate deny $(value ARGS)

.PHONY: test-rust
test-rust:
	$(MAKE) install
	exec scripts/xtask.sh capped --memory 6G --time 30m -- scripts/xtask.sh xtask gate test $(value ARGS)

.PHONY: web-build
web-build: ## The web client
	cd apps/web && exec vite build $(value ARGS)
	exec chmod -R g-w,o-w apps/web/dist
"#;

    /// The rules the base Makefile, with `edit` applied, breaks: `edit` replaces its one `old`.
    fn broken(old: &str, new: &str) -> Vec<&'static str> {
        assert_eq!(BASE.matches(old).count(), 1, "{old}");
        let mut tree = tree();
        tree.insert(MAKEFILE, BASE.replacen(old, new, 1));
        let mut rules: Vec<&str> = failures(&tree, &[]).1.iter().map(|f| f.rule).collect();
        rules.sort_unstable();
        rules
    }

    fn tree() -> MemTree {
        [
            (MAKEFILE, BASE),
            ("package.json", r#"{"scripts":{"prepare":"husky"}}"#),
        ]
        .into_iter()
        .collect()
    }

    /// A target `t` on the menu running `line`, added at the end of the base.
    fn with_target(line: &str) -> Vec<&'static str> {
        broken(
            "\texec chmod -R g-w,o-w apps/web/dist\n",
            &format!("\texec chmod -R g-w,o-w apps/web/dist\n\n.PHONY: t\nt: ## T\n{line}\n"),
        )
    }

    #[test]
    fn passes_the_standard_makefile_and_reads_its_menu() {
        let (made, found) = failures(&tree(), &[]);
        assert_eq!(found, vec![]);
        assert_eq!(
            made.menu().into_iter().collect::<Vec<_>>(),
            [
                "check",
                "check-rust",
                "check-ts",
                "format-check",
                "help",
                "web-build"
            ]
        );
        assert_eq!(
            check_steps(&made.targets).unwrap_or_default(),
            [
                "format-check",
                "lint-rust",
                "deny",
                "test-rust",
                "rust-schema-check"
            ]
        );
        assert_eq!(
            made.targets["web-build"].command.as_deref(),
            Some(
                "cd apps/web && exec vite build $(value ARGS) && exec chmod -R g-w,o-w apps/web/dist"
            )
        );
    }

    #[test]
    fn refuses_what_make_would_read_that_the_check_does_not() {
        for (old, new, rule) in [
            ("unexport ARGS\n", "", "makefile.settings"),
            (
                "unexport ARGS\n",
                "unexport ARGS\ninclude other.mk\n",
                "makefile.foreign-line",
            ),
            (
                "unexport ARGS\n",
                "unexport ARGS\nX = 1\n",
                "makefile.foreign-line",
            ),
            (
                "unexport ARGS\n",
                "unexport ARGS\n%.o: %.c\n",
                "makefile.foreign-line",
            ),
            (
                "unexport ARGS\n",
                "unexport ARGS\n\techo stray\n",
                "makefile.orphan-recipe",
            ),
            (".PHONY: deny\n", "", "makefile.not-phony"),
            (
                "\n.PHONY: deny\n",
                "\n.PHONY: deny gone\n",
                "makefile.phony-no-target",
            ),
            (
                "deny:\n\texec",
                "deny: lint-rust\n\texec",
                "makefile.prerequisites",
            ),
            (
                "\texec scripts/xtask.sh xtask gate deny $(value ARGS)\n",
                "",
                "makefile.no-recipe",
            ),
        ] {
            assert!(
                broken(old, new).contains(&rule),
                "{new:?}: {:?}",
                broken(old, new)
            );
        }
        assert_eq!(
            broken("\n.PHONY: test-rust\n", "\n.PHONY: test-rust\n"),
            Vec::<&str>::new()
        );
    }

    #[test]
    fn refuses_a_target_defined_twice_or_running_a_dep_that_is_none() {
        assert!(
            with_target("\texec true $(value ARGS)\n\n.PHONY: t\nt:\n\texec true $(value ARGS)")
                .contains(&"makefile.duplicate-target")
        );
        assert_eq!(
            with_target("\t$(MAKE) gone\n\texec true $(value ARGS)"),
            ["makefile.unknown-dep"]
        );
    }

    #[test]
    fn runs_deps_one_per_line_before_the_command() {
        assert_eq!(
            with_target("\t$(MAKE) deny\n\t$(MAKE) lint-rust\n\texec vite build $(value ARGS)"),
            Vec::<&str>::new()
        );
        assert_eq!(
            with_target("\texec vite build $(value ARGS)\n\t$(MAKE) deny"),
            ["makefile.dep-after-command"]
        );
        assert_eq!(
            with_target("\t$(MAKE) deny lint-rust"),
            ["makefile.dep-line"]
        );
        assert_eq!(
            with_target("\t$(MAKE) -j2 deny lint-rust"),
            ["makefile.parallel-deps"]
        );
        assert_eq!(
            with_target("\tcd x && $(MAKE) deny"),
            ["makefile.nested-make"]
        );
    }

    #[test]
    fn lets_only_a_listed_target_run_its_deps_at_once_with_a_job_each() {
        let dev = |jobs: &str| {
            broken(
                "\texec chmod -R g-w,o-w apps/web/dist\n",
                &format!(
                    "\texec chmod -R g-w,o-w apps/web/dist\n\n.PHONY: dev\ndev: ## Dev\n\t$(MAKE) {jobs} deny lint-rust\n"
                ),
            )
        };
        assert_eq!(dev("-j2"), Vec::<&str>::new());
        assert_eq!(dev("-j3"), ["makefile.parallel-deps"]);
    }

    #[test]
    fn joins_a_line_to_the_next_by_its_own_trailing_backslashes() {
        assert_eq!(
            logical_lines("t:\n\texec a\\\\\\\n\nu:\n\tb \\\n\tc \\\\\nd"),
            [
                (1, "t:".to_owned()),
                (2, "\texec a\\\\".to_owned()),
                (4, "u:".to_owned()),
                (5, "\tb c \\\\".to_owned()),
                (7, "d".to_owned()),
            ]
        );
    }

    #[test]
    fn holds_each_command_line_to_one_execed_program_taking_the_args() {
        for line in [
            "\texec vite build $(value ARGS)",
            "\t@exec vite build $(value ARGS)",
            "\tcd apps/web && exec vite build $(value ARGS)",
            "\texec node -e 'a; b | c' $(value ARGS)",
            "\texec sh -c \"echo $$HOME\" $(value ARGS)",
            "\texec echo $$((1 + 2)) $${HOME} $(value ARGS)",
            "\texec x \\\n\t  --flag $(value ARGS)",
            "\texec x a\\\\ $(value ARGS)",
            "\texec echo \\' $(value ARGS) \\' $(value ARGS)",
            "\texec x a\\  $(value ARGS)",
        ] {
            assert_eq!(with_target(line), Vec::<&str>::new(), "{line}");
        }
        for (line, rule) in [
            ("\tvite build $(value ARGS)", "makefile.exec-command"),
            (
                "\texec a $(value ARGS) && exec b $(value ARGS)",
                "makefile.exec-command",
            ),
            ("\texec a $(value ARGS); b", "makefile.exec-command"),
            ("\texec a $$(b) $(value ARGS)", "makefile.exec-command"),
            ("\texec a \"`b`\" $(value ARGS)", "makefile.exec-command"),
            ("\texec a $$((b) ) $(value ARGS)", "makefile.exec-command"),
            (
                "\texec x $$(( echo \"))\" ) ) $(value ARGS)",
                "makefile.exec-command",
            ),
            (
                "\texec x $$(( echo '))' ) ) $(value ARGS)",
                "makefile.exec-command",
            ),
            (
                "\texec x \"$$(( echo \"))\" ) )\" $(value ARGS)",
                "makefile.exec-command",
            ),
            (
                "\texec echo $$((printf %s $$'(\\'))') ) $(value ARGS)",
                "makefile.exec-command",
            ),
            ("\texec echo a\\\\\\\n\t$(value ARGS)", "makefile.own-args"),
            (
                "\texec echo $$((printf %s \"prefix($${x:-\"))\"}\" ) ) $(value ARGS)",
                "makefile.exec-command",
            ),
            (
                "\texec x $$'\\'' ; evil x 'y' $(value ARGS)",
                "makefile.exec-command",
            ),
            ("\texec x $$'\\' $(value ARGS) '", "makefile.own-args"),
            (
                "\texec echo $$(( printf %s $$'\\' ) ) '))' $(value ARGS)",
                "makefile.exec-command",
            ),
            (
                "\texec x $$'\\' ; evil x 'y' $(value ARGS)",
                "makefile.exec-command",
            ),
            (
                "\texec x $$$$'\\' ; evil x 'y' $(value ARGS)",
                "makefile.exec-command",
            ),
            (
                "\texec echo \\$$'\\' $$(printf %s Z) 'y' $(value ARGS)",
                "makefile.exec-command",
            ),
            (
                "\texec echo $$((printf %s \\$$'\\' ) ) '))' $(value ARGS)",
                "makefile.exec-command",
            ),
            ("\texec vite build", "makefile.own-args"),
            (
                "\texec vite build \"$(value ARGS)\" $(value ARGS)",
                "makefile.own-args",
            ),
            (
                "\texec vite build > $(value ARGS) $(value ARGS)",
                "makefile.own-args",
            ),
            ("\texec vite build a\\ $(value ARGS)", "makefile.own-args"),
            ("\texec vite build \"$(value ARGS)\"", "makefile.own-args"),
            ("\texec vite build x$(value ARGS)", "makefile.own-args"),
            ("\texec vite build > $(value ARGS)", "makefile.own-args"),
            ("\texec vite build # $(value ARGS)", "makefile.own-args"),
            ("\t-exec vite build $(value ARGS)", "makefile.line-prefix"),
            ("\t+exec vite build $(value ARGS)", "makefile.line-prefix"),
            ("\texec vite build $(ARGS)", "makefile.foreign-variable"),
            (
                "\texec vite build $$HOME ${X} $(value ARGS)",
                "makefile.foreign-variable",
            ),
        ] {
            assert!(
                with_target(line).contains(&rule),
                "{line}: {:?}",
                with_target(line)
            );
        }
    }

    #[test]
    fn reads_each_expansion_arithmetic_may_hold_raw_so_its_quotes_hide_no_command() {
        for line in [
            "\texec echo $$(( $$((1)) + 1 )) $(value ARGS)",
            "\texec echo $$(( '$$((1))' )) $(value ARGS)",
            "\texec echo $${x[1]} $${x:0:$$((1))} $$[1 + 2] $(value ARGS)",
            "\texec echo $$(( $${x:-1} + $$[1] + $$(( $${y[$$((1))]} )) )) $(value ARGS)",
            "\texec echo $$[ $${x:-1} + $$((1)) ] $${x[$${y:-1}]} $(value ARGS)",
        ] {
            assert_eq!(with_target(line), Vec::<&str>::new(), "{line}");
        }
        for line in [
            "\texec x $$(( '$$(cmd)' )) $(value ARGS)",
            "\texec x $$(( '`cmd`' )) $(value ARGS)",
            "\texec x $$(( $${x:-'$$(cmd)'} )) $(value ARGS)",
            "\texec x $$(( $$((1)) + '$$(cmd)' )) $(value ARGS)",
            "\texec x $${x['$$(cmd)']} $(value ARGS)",
            "\texec x $${x:'$$(cmd)'} $(value ARGS)",
            "\texec x $${x:0:'$$(cmd)'} $(value ARGS)",
            "\texec x $${x['`cmd`']} $(value ARGS)",
            "\texec x $${x:-'$$(cmd)'} $(value ARGS)",
            "\texec x $${x '$$(cmd)' $(value ARGS)",
            "\texec x $$[ '$$(cmd)' ] $(value ARGS)",
            "\texec x $$(( $${x:-))} + '$$(cmd)' )) $(value ARGS)",
            "\texec x $$[ $${x:-]} + '$$(cmd)' ] $(value ARGS)",
            "\texec x $$(( $$[ ))] + '$$(cmd)' )) $(value ARGS)",
        ] {
            assert_eq!(with_target(line), ["makefile.exec-command"], "{line}");
        }
        let nested = |inner: &str| {
            format!(
                "\texec x {}{inner}{} $(value ARGS)",
                "$$((".repeat(200),
                "))".repeat(200)
            )
        };
        assert_eq!(with_target(&nested("1")), Vec::<&str>::new());
        assert_eq!(with_target(&nested("'$$(cmd)'")), ["makefile.exec-command"]);
        for line in [
            "\texec x $$(( $${x:-))} )) ; cmd $(value ARGS)",
            "\texec x $$(( $${x:-))} )) $(value ARGS) $(value ARGS)",
            "\texec x $$(( 1 $(value ARGS)",
        ] {
            assert!(!with_target(line).is_empty(), "{line}");
        }
    }

    #[test]
    fn refuses_a_recipe_line_that_goes_on_right_after_a_dollar() {
        assert_eq!(
            broken("unexport ARGS\n", "unexport ARGS\n# costs $\\\n# more\n"),
            Vec::<&str>::new()
        );
        for line in [
            "\texec x $$\\\n\t(cmd) $(value ARGS)",
            "\texec x $$(( '$$\\\n\t(cmd)' )) $(value ARGS)",
            "\texec x $\\\n\tcmd $(value ARGS)",
            "\texec x $$\\\\\\\n\tcmd $(value ARGS)",
        ] {
            assert!(
                with_target(line).contains(&"makefile.dollar-continuation"),
                "{line}: {:?}",
                with_target(line)
            );
        }
    }

    #[test]
    fn caps_each_target_that_starts_tests() {
        assert_eq!(
            with_target("\texec vitest run $(value ARGS)"),
            ["makefile.uncapped-tests"]
        );
        assert_eq!(
            with_target(
                "\texec scripts/xtask.sh capped --memory 8G --time 20m -- vitest run $(value ARGS)"
            ),
            Vec::<&str>::new()
        );
    }

    #[test]
    fn pins_the_menu_the_gates_and_checks_halves() {
        assert_eq!(
            broken("help: ## This menu", "help:"),
            ["makefile.help-command"]
        );
        assert_eq!(
            broken(" %-22s %s", " %-20s %s"),
            [
                "makefile.help-command",
                "makefile.own-args",
                "makefile.stale-argless"
            ]
        );
        assert_eq!(
            broken("gate deny $(value ARGS)", "gate deny --all $(value ARGS)"),
            ["makefile.gate-command"]
        );
        assert_eq!(
            broken("\t$(MAKE) gate-fmt\n", ""),
            ["makefile.required-dep"]
        );
        assert_eq!(
            broken("test-rust:\n\t$(MAKE) install\n", "test-rust:\n"),
            ["makefile.gate-command"]
        );
        assert_eq!(
            broken(" format-check lint-rust deny", " lint-rust deny"),
            ["makefile.check-half-skips", "makefile.required-dep"]
        );
        assert_eq!(
            broken(
                "check-ts: ## Half\n\t$(MAKE) format-check\n",
                "check-ts: ## Half\n\texec true $(value ARGS)\n"
            ),
            ["makefile.check-step-unhalved"]
        );
        assert_eq!(
            broken(
                "check: ## Every gate\n\texec scripts/check.sh",
                "check: ## Every gate\n\t$(MAKE) format-check\n\texec scripts/check.sh"
            ),
            ["makefile.check-command"]
        );
        assert_eq!(
            broken(" rust-schema-check -- ", " rust-schema-check no-such -- "),
            ["makefile.check-step-unhalved", "makefile.unknown-dep"]
        );
        assert_eq!(
            broken(
                "\t$(MAKE) rust-schema-check\n\t$(MAKE) lint-rust\n\t$(MAKE) deny\n",
                "\t$(MAKE) rust-schema-check\n\t$(MAKE) lint-rust\n\t$(MAKE) deny\n\t$(MAKE) test-rust\n"
            ),
            ["makefile.check-half-skips"]
        );
        assert_eq!(
            broken("\texec chmod -R g-w,o-w apps/web/dist\n", ""),
            ["makefile.stale-argless"]
        );
    }

    #[test]
    fn installs_the_packages_first_in_each_step_of_check_that_runs_node() {
        assert_eq!(
            broken(
                "format-check: ## Formatting\n\t$(MAKE) install\n",
                "format-check: ## Formatting\n"
            ),
            ["makefile.gate-install"]
        );
        assert_eq!(
            broken(
                "\t$(MAKE) install\n\t$(MAKE) gate-fmt\n",
                "\t$(MAKE) gate-fmt\n\t$(MAKE) install\n"
            ),
            ["makefile.gate-install"]
        );
        let through_a_dep = |first: &str, tool: &str| {
            broken(
                "\n.PHONY: rust-schema-check\nrust-schema-check:\n",
                &format!(
                    "\n.PHONY: tool\ntool:\n\t{tool} $(value ARGS)\n\n\
                     .PHONY: rust-schema-check\nrust-schema-check:\n{first}\t$(MAKE) tool\n"
                ),
            )
        };
        for tool in [
            "exec node scripts/tool.ts",
            "exec /usr/bin/node scripts/tool.ts",
            "exec pnpm exec tsc -b",
            "exec npx tsc -b",
            "exec ./node_modules/.bin/tsc -b",
            "cd tools/site && exec ../../node_modules/.bin/vite build",
        ] {
            assert_eq!(through_a_dep("", tool), ["makefile.gate-install"], "{tool}");
            assert_eq!(
                through_a_dep("\t$(MAKE) install\n", tool),
                Vec::<&str>::new(),
                "{tool}"
            );
        }
        for tool in ["exec scripts/node-tool.sh", "exec cargo run --bin nodes"] {
            assert_eq!(through_a_dep("", tool), Vec::<&str>::new(), "{tool}");
        }
        assert_eq!(
            with_target("\texec node scripts/tool.ts $(value ARGS)"),
            Vec::<&str>::new()
        );
    }

    #[test]
    fn refuses_another_makefile_and_any_package_script_but_prepare() {
        let mut tree = tree();
        for path in [
            "GNUmakefile",
            "crates/a/Makefile",
            "build/rules.mk",
            "apps/web/makefile",
        ] {
            tree.insert(path, "");
        }
        tree.insert(
            "apps/web/package.json",
            r#"{"scripts":{"build":"vite build"},"name":"web"}"#,
        );
        tree.insert(
            "package.json",
            r#"{"scripts":{"prepare":"husky install","test":"vitest"}}"#,
        );
        tree.insert("docs/Makefile.md", "");
        let (_, found) = failures(&tree, &[]);
        let mut found: Vec<(&str, &str)> =
            found.iter().map(|f| (f.file.as_str(), f.rule)).collect();
        found.sort_unstable();
        assert_eq!(
            found,
            [
                ("GNUmakefile", "makefile.other-makefile"),
                ("apps/web/makefile", "makefile.other-makefile"),
                ("apps/web/package.json", "makefile.package-script"),
                ("build/rules.mk", "makefile.other-makefile"),
                ("crates/a/Makefile", "makefile.other-makefile"),
                ("package.json", "makefile.package-script"),
                ("package.json", "makefile.prepare-script"),
            ]
        );
    }

    #[test]
    fn fails_closed_on_a_missing_makefile_or_package_json_that_isnt_json() {
        let mut tree = tree();
        tree.remove(MAKEFILE);
        tree.insert("package.json", "{");
        let rules: BTreeSet<&str> = failures(&tree, &[]).1.iter().map(|f| f.rule).collect();
        assert!(
            rules.contains("makefile.missing") && rules.contains("makefile.package-json"),
            "{rules:?}"
        );
    }

    #[test]
    fn requires_and_allows_counted_kills_on_the_listed_targets_alone() {
        let line = "\texec scripts/xtask.sh capped --memory 8G --time 20m --memory-kills-counted -- vitest run $(value ARGS)";
        let mut tree = tree();
        tree.insert(
            MAKEFILE,
            BASE.replace(
                "\texec chmod -R g-w,o-w apps/web/dist\n",
                &format!("\texec chmod -R g-w,o-w apps/web/dist\n\n.PHONY: t\nt: ## T\n{line}\n"),
            ),
        );
        let rules = |counts: &[&str]| {
            let counts: Vec<String> = counts.iter().map(|c| (*c).to_owned()).collect();
            failures(&tree, &counts)
                .1
                .iter()
                .map(|f| f.rule)
                .collect::<Vec<_>>()
        };
        assert_eq!(rules(&["t"]), Vec::<&str>::new());
        assert_eq!(rules(&[]), ["makefile.counted-kills"]);
        assert_eq!(rules(&["t", "deny"]), ["makefile.counted-kills-missing"]);
        assert_eq!(rules(&["t", "gone"]), ["makefile.counted-kills-stale"]);
    }

    #[test]
    fn reads_a_command_as_its_shell_does_less_the_args() {
        assert_eq!(
            shell_command(
                "@cd a && exec b $$X $(value ARGS) && exec c$(value ARGS) && d && exec e"
            ),
            "cd a && b $X && c && d && e"
        );
    }
}
