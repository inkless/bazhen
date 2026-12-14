//! A Rust test that signals processes it didn't start is ignored as doing so, so it runs only in a
//! sandbox (docs/standards/testing.md § Hermeticity): every test of a binary that runs the holder,
//! and any whose body closes a child, signals one, respawns, ends or retires a session, or sweeps
//! the ledger, itself or through a helper in its file, a const that makes a session, a type whose
//! Drop does, or a macro of a file that does. A call counts however it is written: a method, a
//! path (`Child::close(&mut c)`), a trait's (`<C as Close>::close(c)`) or with a turbofish. In a
//! crate that can reach bazhen-holder, a mention of its `Session`, or a call on what a `session()`
//! gives, counts too.
//!
//! What closes and signals nothing is passed over: a tokio `Semaphore`'s or `TaskTracker`'s own
//! `close()`, on a name its function binds once, surely as one, or on a field of a struct the file
//! declares once with that field as one; and a stream's `close()` in a function
//! `NON_SIGNALLING_CLOSES` lists, with why.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use proc_macro2::{Delimiter, TokenStream, TokenTree};
use syn::ext::IdentExt as _;

use crate::attributes::SIGNALS_IGNORE;
use crate::finding::Finding;
use crate::lists::Reasons;
use crate::metadata::Metadata;
use crate::rust_source::{Sources, string};
use crate::test_code::product;

const HOLDER_BINARY: &str = "CARGO_BIN_EXE_bazhen-holder";
const HOLDER_CRATE: &str = "crates/bazhen-holder";
const HOLDER: &str = "bazhen-holder";

/// Types whose `close()` only stops them giving out more, by their full paths.
const HARMLESS_CLOSERS: [&str; 2] = ["tokio::sync::Semaphore", "tokio_util::task::TaskTracker"];

/// Rust's keywords, reserved words and the contextual `union`. Besides `OPERAND_KEYWORDS`, none
/// ends an operand, so a `|` after one opens a closure, if anything: `move |x|`, `return |x|`.
const KEYWORDS: [&str; 53] = [
    "abstract", "as", "async", "await", "become", "box", "break", "const", "continue", "crate",
    "do", "dyn", "else", "enum", "extern", "false", "final", "fn", "for", "gen", "if", "impl",
    "in", "let", "loop", "macro", "match", "mod", "move", "mut", "override", "priv", "pub", "ref",
    "return", "self", "Self", "static", "struct", "super", "trait", "true", "try", "type",
    "typeof", "union", "unsafe", "unsized", "use", "virtual", "where", "while", "yield",
];

/// The keywords that are a value or a path's end, so may end an operand.
const OPERAND_KEYWORDS: [&str; 6] = ["self", "Self", "super", "crate", "true", "false"];

/// The workspace crates, by directory, that can name bazhen-holder's `Session`: the holder, and
/// each member that depends on it through a dependency of any kind, however many members deep.
///
/// # Errors
///
/// When the holder isn't among them, as when Cargo's workspace root isn't where its manifests
/// are, a finding saying so, so a mismatch can't empty the set without a word.
pub fn holder_reaching(meta: &Metadata) -> Result<BTreeSet<String>, Finding> {
    let mut reaches: BTreeSet<&str> = BTreeSet::from([HOLDER]);
    let mut grew = true;
    while grew {
        grew = false;
        for package in &meta.packages {
            if !reaches.contains(package.name.as_str())
                && package
                    .dependencies
                    .iter()
                    .any(|d| reaches.contains(d.name.as_str()))
            {
                reaches.insert(&package.name);
                grew = true;
            }
        }
    }
    let root = format!("{}/", meta.workspace_root.trim_end_matches('/'));
    let crates: BTreeSet<String> = meta
        .packages
        .iter()
        .filter(|p| reaches.contains(p.name.as_str()))
        .filter_map(|p| p.manifest_path.strip_prefix(&root))
        .map(|path| path.trim_end_matches("/Cargo.toml").to_owned())
        .collect();
    if crates.contains(HOLDER_CRATE) {
        Ok(crates)
    } else {
        Err(Finding::new(
            "signalling-tests.holder-unfound",
            "Cargo.toml",
            format!(
                "cargo metadata names no bazhen-holder at {HOLDER_CRATE} under its workspace root \
                 {}, so the crates that can reach the holder's Session can't be told and every \
                 crate is scanned for it.",
                meta.workspace_root
            ),
        ))
    }
}

/// Each test that signals processes it didn't start but isn't ignored as doing so, and each
/// `NON_SIGNALLING_CLOSES` entry that is stale or gives no reason. A mention of `Session` counts
/// only in `holder_crates`, by directory; with none, in every crate.
pub fn failures(
    sources: &Sources,
    test_only: &BTreeSet<String>,
    closes: &Reasons,
    holder_crates: Option<&BTreeSet<String>>,
) -> Vec<Finding> {
    let files: Vec<(&String, _)> = sources
        .parsed
        .iter()
        .filter(|(file, _)| !file.contains("/fuzz/"))
        .collect();
    let holder_binaries: BTreeSet<&str> = files
        .iter()
        .filter(|(_, source)| source.lexed.source().contains(HOLDER_BINARY))
        .filter_map(|(file, _)| test_binary(file))
        .collect();
    let mut seen = BTreeMap::new();
    let mut out = Vec::new();
    for (file, source) in files {
        let crate_dir = file.splitn(3, '/').take(2).collect::<Vec<_>>().join("/");
        let toks = Toks::of(source.lexed.tokens.clone());
        let binary = test_binary(file);
        let all_tests = binary.is_some() || test_only.contains(file.as_str());
        let product_fns = (!all_tests).then(|| product_fn_starts(source.lexed.tokens.clone()));
        let view = View::of(&toks, product_fns.as_ref());
        let mut excluded = view.harmless_closes();
        excluded.extend(view.listed_closes(file, closes, &mut seen));
        let holder = holder_crates.is_none_or(|crates| crates.contains(&crate_dir));
        let whole_binary = binary.is_some_and(|b| holder_binaries.contains(b));
        out.extend(
            view.unmarked(holder, &excluded, whole_binary)
                .into_iter()
                .map(|line| unmarked(file, line, whole_binary)),
        );
    }
    out.extend(listed_failures(closes, &seen));
    out
}

fn unmarked(file: &str, line: usize, whole_binary: bool) -> Finding {
    let why = if whole_binary {
        "its binary runs the holder"
    } else {
        "it closes a child or sweeps the ledger"
    };
    Finding::new(
        "signalling-tests.unmarked",
        file,
        format!(
            "this test signals processes it didn't start ({why}), so it carries \
             #[ignore = \"{SIGNALS_IGNORE}\"] and starts with \
             `bazhen_test_signal::require_sandbox().unwrap();` (docs/standards/testing.md)."
        ),
    )
    .at_line(line)
}

/// Why an entry of `closes` is stale or has no reason, given what the scan saw of each: whether
/// its function closed a stream.
fn listed_failures(closes: &Reasons, seen: &BTreeMap<String, bool>) -> Vec<Finding> {
    closes
        .iter()
        .filter_map(|(key, reason)| {
            let (rule, why) = match seen.get(key) {
                None => (
                    "signalling-tests.close-missing",
                    ", but no such function exists.",
                ),
                Some(false) => ("signalling-tests.close-signals", ", but closes no stream."),
                Some(true) if reason.trim().is_empty() => (
                    "signalling-tests.close-unexplained",
                    " with no reason it signals nothing.",
                ),
                Some(true) => return None,
            };
            Some(Finding::new(
                rule,
                "standards/signals.toml",
                format!("{key} is in NON_SIGNALLING_CLOSES{why}"),
            ))
        })
        .collect()
}

/// A Rust test file's test binary: `tests/<name>.rs`, or every file under `tests/<name>/`.
fn test_binary(file: &str) -> Option<&str> {
    let mut parts = file.splitn(4, '/');
    let (Some("crates"), Some(name), Some("tests"), Some(rest)) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return None;
    };
    let stem = rest.split(['/', '.']).next().filter(|s| !s.is_empty())?;
    let len = "crates/".len() + name.len() + "/tests/".len() + stem.len();
    file.get(..len)
}

/// Where each `fn` of `stream`'s product code starts: one only tests compile isn't there.
fn product_fn_starts(stream: TokenStream) -> HashSet<usize> {
    fn walk(stream: TokenStream, out: &mut HashSet<usize>) {
        for token in stream {
            match token {
                TokenTree::Group(g) => walk(g.stream(), out),
                TokenTree::Ident(i) if i == "fn" => {
                    out.insert(i.span().byte_range().start);
                }
                _ => {}
            }
        }
    }
    let mut out = HashSet::new();
    walk(product(stream), &mut out);
    out
}

#[derive(Debug)]
enum Kind {
    Open(Delimiter),
    Close,
    Ident(String),
    Punct(char),
    Lit { text: String, value: Option<String> },
}

#[derive(Debug)]
struct Tok {
    kind: Kind,
    at: usize,
    line: usize,
    /// For an `Open`, its `Close`, and the reverse.
    pair: usize,
}

/// A file's tokens in a row, each group as an `Open` and a `Close` around its own: read as text
/// is, token by token, with what comes before and after each.
struct Toks(Vec<Tok>);

impl Toks {
    fn of(stream: TokenStream) -> Self {
        let mut out = Vec::new();
        flatten(stream, &mut out);
        Self(out)
    }

    fn len(&self) -> usize {
        self.0.len()
    }

    fn kind(&self, i: usize) -> Option<&Kind> {
        self.0.get(i).map(|t| &t.kind)
    }

    fn ident(&self, i: usize) -> Option<&str> {
        match self.kind(i) {
            Some(Kind::Ident(s)) => Some(s),
            _ => None,
        }
    }

    fn is_ident(&self, i: usize, word: &str) -> bool {
        self.ident(i) == Some(word)
    }

    fn is_punct(&self, i: usize, c: char) -> bool {
        matches!(self.kind(i), Some(Kind::Punct(p)) if *p == c)
    }

    /// The `Close` of the group `i` opens in `delimiter`.
    fn open(&self, i: usize, delimiter: Delimiter) -> Option<usize> {
        match self.0.get(i) {
            Some(Tok {
                kind: Kind::Open(d),
                pair,
                ..
            }) if *d == delimiter => Some(*pair),
            _ => None,
        }
    }

    /// The braces of the innermost block around `i`.
    fn enclosing_brace(&self, i: usize) -> Option<(usize, usize)> {
        (0..i)
            .rev()
            .find(|&o| {
                self.open(o, Delimiter::Brace)
                    .is_some_and(|close| close > i)
            })
            .map(|o| (o, self.pair(o)))
    }

    fn pair(&self, i: usize) -> usize {
        self.0.get(i).map_or(i, |t| t.pair)
    }

    fn line(&self, i: usize) -> usize {
        self.0.get(i).map_or(0, |t| t.line)
    }

    fn at(&self, i: usize) -> usize {
        self.0.get(i).map_or(0, |t| t.at)
    }

    /// Whether the token before `i` is a word or a `.`, as the text before a name can be.
    fn blocked(&self, i: usize) -> bool {
        i.checked_sub(1).is_some_and(|p| {
            self.is_punct(p, '.')
                || match self.kind(p) {
                    Some(Kind::Ident(_)) => true,
                    Some(Kind::Lit { text, .. }) => text
                        .chars()
                        .next_back()
                        .is_some_and(|c| c.is_alphanumeric() || c == '_'),
                    _ => false,
                }
        })
    }

    /// Whether `i` and the token after it are `::`.
    fn path_sep(&self, i: usize) -> bool {
        self.is_punct(i, ':') && self.is_punct(i + 1, ':')
    }

    fn path_sep_before(&self, i: usize) -> bool {
        i.checked_sub(2).is_some_and(|p| self.path_sep(p))
    }

    /// Whether `i` is a method named through its type or trait: `Child::close`, `Self::close`,
    /// `<C as Close>::close` or `Child::<T>::close`, not a module's function, as
    /// `bazhen_test_signal::signal` or `libc::signal` is.
    fn through_a_type(&self, i: usize) -> bool {
        self.path_sep_before(i)
            && i.checked_sub(3).is_some_and(|p| {
                self.is_punct(p, '>')
                    || self
                        .ident(p)
                        .is_some_and(|w| w.starts_with(|c: char| c.is_ascii_uppercase()))
            })
    }

    /// Just past the `>` matching the `<` at `i`, groups whole, an arrow's `>` not one.
    fn past_angles(&self, i: usize) -> Option<usize> {
        let mut depth = 0usize;
        let mut j = i;
        while j < self.len() {
            match self.kind(j) {
                Some(Kind::Open(_)) => j = self.pair(j),
                Some(Kind::Close) => return None,
                Some(Kind::Punct('<')) => depth += 1,
                Some(Kind::Punct('>')) if !self.is_punct(j.wrapping_sub(1), '-') => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        return Some(j + 1);
                    }
                }
                _ => {}
            }
            j += 1;
        }
        None
    }

    /// Whether a call's arguments start at `i`: `(`, or a turbofish and then `(`.
    fn call_follows(&self, i: usize) -> bool {
        if self.open(i, Delimiter::Parenthesis).is_some() {
            return true;
        }
        self.path_sep(i)
            && self.is_punct(i + 2, '<')
            && self
                .past_angles(i + 2)
                .is_some_and(|j| self.open(j, Delimiter::Parenthesis).is_some())
    }

    /// Where what starts at `from` ends, before `end`: at the first token at its own level that
    /// `stop` takes, or at the end of the group it is in.
    fn pattern_end(&self, from: usize, end: usize, stop: impl Fn(usize) -> bool) -> usize {
        let mut i = from;
        while i < end {
            if stop(i) {
                return i;
            }
            match self.kind(i) {
                Some(Kind::Open(_)) => i = self.pair(i) + 1,
                Some(Kind::Close) => return i,
                _ => i += 1,
            }
        }
        end
    }

    /// Each closure's parameters from `from` to `end`, as the range from its opening `|` to just
    /// past its closing one. A `|` after a token that ends an operand is an operator, as is a
    /// `|` at the byte after it, the second of a `||`. Any other `|` opens a closure whose
    /// parameters end at the next `|` in its group, or at the group's end. So a `|` that may be
    /// either is taken as a closure's, which can only make a range wider. Such a `|` may be an
    /// operator, and the `|` it runs to a closure's opening one: `{ x } | |y| y`, or
    /// `{ x } | 1; |y| y`. So that `|` is read again, unless a token that ends an operand comes
    /// before it, as a parameter does, or it is the second of a `||`. A `|` read again is never
    /// taken as opening an empty `||`: in `|x: Vec<u8>||y| y` the `|` after it opens a closure.
    fn closure_params(&self, from: usize, end: usize) -> Vec<(usize, usize)> {
        let mut out = Vec::new();
        let mut i = from;
        let mut again = false;
        while i < end {
            if !self.is_punct(i, '|') {
                i += 1;
            } else if i.checked_sub(1).is_some_and(|p| self.ends_operand(p)) {
                let or = self.is_punct(i + 1, '|') && self.at(i + 1) == self.at(i) + 1;
                i += if or { 2 } else { 1 };
            } else {
                let close = self.pattern_end(i + 1, end, |j| self.is_punct(j, '|'));
                out.push((i, close + 1));
                let empty = !again && close == i + 1 && self.at(close) == self.at(i) + 1;
                let parameter = close.checked_sub(1).is_some_and(|p| self.ends_operand(p));
                again = !(empty || parameter);
                i = if again { close } else { close + 1 };
            }
        }
        out
    }

    /// Whether the token at `i` can end an operand: a literal; a `)`, `?`, or `]` but an
    /// attribute's, outer or inner; `.await`; or a word that is no keyword but one of `OPERAND_KEYWORDS`, nor a
    /// label's or lifetime's.
    fn ends_operand(&self, i: usize) -> bool {
        match self.kind(i) {
            Some(Kind::Lit { .. } | Kind::Punct('?')) => true,
            Some(Kind::Close) => {
                let open = self.pair(i);
                match self.kind(open) {
                    Some(Kind::Open(Delimiter::Parenthesis)) => true,
                    Some(Kind::Open(Delimiter::Bracket)) => {
                        let bang = self.is_punct(open.wrapping_sub(1), '!');
                        let hash = open.wrapping_sub(if bang { 2 } else { 1 });
                        !self.is_punct(hash, '#')
                    }
                    _ => false,
                }
            }
            Some(Kind::Ident(w)) if w == "await" => self.is_punct(i.wrapping_sub(1), '.'),
            Some(Kind::Ident(w)) => {
                !self.is_punct(i.wrapping_sub(1), '\'')
                    && (OPERAND_KEYWORDS.contains(&w.as_str()) || !KEYWORDS.contains(&w.as_str()))
            }
            _ => false,
        }
    }

    /// Where a type that starts at `from` ends: at a `,`, `;`, `=`, `|` or `{` outside its angle
    /// brackets, or a bracket it didn't open.
    fn type_end(&self, from: usize, end: usize) -> usize {
        let mut depth = 0usize;
        let mut i = from;
        while i < end {
            match self.kind(i) {
                Some(Kind::Open(d)) => {
                    if *d == Delimiter::Brace && depth == 0 {
                        return i;
                    }
                    i = self.pair(i);
                }
                Some(Kind::Close) => return i,
                Some(Kind::Punct('<')) => depth += 1,
                Some(Kind::Punct('>')) if !self.is_punct(i.wrapping_sub(1), '-') => {
                    match depth.checked_sub(1) {
                        Some(d) => depth = d,
                        None => return i,
                    }
                }
                Some(Kind::Punct(',' | ';' | '=' | '|')) if depth == 0 => return i,
                _ => {}
            }
            i += 1;
        }
        end
    }

    /// The group `open` opens split at its top-level commas, each part as a range, none empty.
    fn parts(&self, open: usize) -> Vec<(usize, usize)> {
        let close = self.pair(open);
        let mut out = Vec::new();
        let mut start = open + 1;
        let mut i = start;
        while i < close {
            match self.kind(i) {
                Some(Kind::Open(_)) => i = self.pair(i),
                Some(Kind::Punct(',')) => {
                    out.push((start, i));
                    start = i + 1;
                }
                _ => {}
            }
            i += 1;
        }
        out.push((start, close));
        out.retain(|(s, e)| s < e);
        out
    }

    /// The tokens from `from` to `end` as text, without spaces but between two words.
    fn render(&self, from: usize, end: usize) -> String {
        let mut out = String::new();
        let mut word = false;
        for i in from..end {
            let (piece, is_word) = match self.kind(i) {
                Some(Kind::Ident(s)) => (s.clone(), true),
                Some(Kind::Lit { text, .. }) => (text.clone(), true),
                Some(Kind::Punct(c)) => (c.to_string(), false),
                Some(Kind::Open(d)) => (delimiters(*d).0.to_owned(), false),
                Some(Kind::Close) => match self.kind(self.pair(i)) {
                    Some(Kind::Open(d)) => (delimiters(*d).1.to_owned(), false),
                    _ => (String::new(), false),
                },
                None => (String::new(), false),
            };
            if word && is_word {
                out.push(' ');
            }
            out.push_str(&piece);
            word = is_word;
        }
        out
    }
}

fn delimiters(d: Delimiter) -> (&'static str, &'static str) {
    match d {
        Delimiter::Parenthesis => ("(", ")"),
        Delimiter::Brace => ("{", "}"),
        Delimiter::Bracket => ("[", "]"),
        Delimiter::None => ("", ""),
    }
}

fn flatten(stream: TokenStream, out: &mut Vec<Tok>) {
    for token in stream {
        match token {
            TokenTree::Group(g) => {
                let open = out.len();
                let start = g.span_open();
                out.push(Tok {
                    kind: Kind::Open(g.delimiter()),
                    at: start.byte_range().start,
                    line: start.start().line,
                    pair: open,
                });
                flatten(g.stream(), out);
                let close = out.len();
                let end = g.span_close();
                out.push(Tok {
                    kind: Kind::Close,
                    at: end.byte_range().start,
                    line: end.start().line,
                    pair: open,
                });
                if let Some(t) = out.get_mut(open) {
                    t.pair = close;
                }
            }
            TokenTree::Ident(i) => out.push(Tok {
                kind: Kind::Ident(i.unraw().to_string()),
                at: i.span().byte_range().start,
                line: i.span().start().line,
                pair: 0,
            }),
            TokenTree::Punct(p) => out.push(Tok {
                kind: Kind::Punct(p.as_char()),
                at: p.span().byte_range().start,
                line: p.span().start().line,
                pair: 0,
            }),
            TokenTree::Literal(l) => {
                let span = l.span();
                let value = string(Some(&TokenTree::Literal(l.clone())));
                out.push(Tok {
                    kind: Kind::Lit {
                        text: l.to_string(),
                        value,
                    },
                    at: span.byte_range().start,
                    line: span.start().line,
                    pair: 0,
                });
            }
        }
    }
}

/// A function: where its `fn` is, its name, its body's braces if it has one, whether only tests
/// compile it, and the type of the outermost impl around it.
struct Func {
    kw: usize,
    name: String,
    body: Option<(usize, usize)>,
    /// What its call reaches: its body, or for one declared without, as a trait's method is,
    /// the block it is declared in, whose default methods the call may run.
    reach: (usize, usize),
    sig_end: usize,
    test: bool,
    impl_type: Option<String>,
}

/// An impl block: from its `impl` to its body's close, its type's name, and whether it is Drop's.
struct Impl {
    start: usize,
    close: usize,
    type_name: String,
    drop: bool,
}

/// What a file says, read for the rule: its tokens, impls, functions and uses.
struct View<'a> {
    toks: &'a Toks,
    impls: Vec<Impl>,
    fns: Vec<Func>,
    uses: Vec<(String, String)>,
    /// The body of each `macro_rules!`, by its brackets.
    macros: Vec<(usize, usize)>,
    /// What isn't Rust as written, by its brackets: each `macro_rules!` body and each macro
    /// call's arguments, nested ones too.
    unexpanded: Vec<(usize, usize)>,
}

impl<'a> View<'a> {
    /// `product_fns`, where each `fn` of product code starts, or none when every function is a
    /// test's.
    fn of(toks: &'a Toks, product_fns: Option<&HashSet<usize>>) -> Self {
        let mut view = Self {
            toks,
            impls: Vec::new(),
            fns: Vec::new(),
            uses: Vec::new(),
            macros: Vec::new(),
            unexpanded: Vec::new(),
        };
        view.macros = view.macro_bodies();
        view.unexpanded = view.macros.clone();
        view.unexpanded.extend(view.macro_args());
        view.impls = view.impl_blocks();
        view.fns = (0..toks.len())
            .filter(|&i| toks.is_ident(i, "fn"))
            .filter_map(|kw| {
                let name = toks.ident(kw + 1)?.to_owned();
                let (sig_end, body) = view.fn_body(kw + 2);
                let impl_type = view
                    .impls
                    .iter()
                    .find(|b| b.start < kw && kw < b.close)
                    .map(|b| b.type_name.clone());
                let test = product_fns.is_none_or(|p| !p.contains(&toks.at(kw)));
                let reach = body
                    .or_else(|| toks.enclosing_brace(kw))
                    .map_or((0, 0), |(open, close)| (open + 1, close));
                Some(Func {
                    kw,
                    name,
                    body,
                    reach,
                    sig_end,
                    test,
                    impl_type,
                })
            })
            .collect();
        view.uses = view.used_paths();
        view
    }

    /// From just past a function's name: where its signature ends, and its body's braces, or
    /// none for a function declared without one.
    fn fn_body(&self, from: usize) -> (usize, Option<(usize, usize)>) {
        let t = self.toks;
        let mut depth = 0i32;
        let mut i = from;
        while i < t.len() {
            match t.kind(i) {
                Some(Kind::Open(Delimiter::Brace)) if depth <= 0 => {
                    return (i, Some((i, t.pair(i))));
                }
                Some(Kind::Open(_)) => i = t.pair(i),
                Some(Kind::Close) => return (i, None),
                Some(Kind::Punct('<')) => depth += 1,
                Some(Kind::Punct('>')) if !t.is_punct(i.wrapping_sub(1), '-') => depth -= 1,
                Some(Kind::Punct(';')) if depth <= 0 => return (i, None),
                _ => {}
            }
            i += 1;
        }
        (i, None)
    }

    /// Each impl item: an `impl` where an item starts, its head read to its body.
    fn impl_blocks(&self) -> Vec<Impl> {
        let t = self.toks;
        let mut out = Vec::new();
        for i in 0..t.len() {
            if !t.is_ident(i, "impl") {
                continue;
            }
            // An item, or one a macro is handed among its arguments; `impl Drop for` is one
            // wherever it is.
            let item = i.checked_sub(1).is_none_or(|p| {
                t.is_punct(p, ';')
                    || t.is_punct(p, ',')
                    || matches!(t.kind(p), Some(Kind::Open(_) | Kind::Close))
                    || t.is_ident(p, "unsafe")
                    || t.is_ident(p, "default")
            }) || (t.is_ident(i + 1, "Drop") && t.is_ident(i + 2, "for"));
            if !item {
                continue;
            }
            let mut j = i + 1;
            if t.is_punct(j, '<') {
                match t.past_angles(j) {
                    Some(past) => j = past,
                    None => continue,
                }
            }
            let head = j;
            let mut depth = 0i32;
            let (mut for_at, mut where_at, mut open) = (None, None, None);
            while j < t.len() {
                match t.kind(j) {
                    Some(Kind::Open(Delimiter::Brace)) if depth <= 0 => {
                        open = Some(j);
                        break;
                    }
                    Some(Kind::Open(_)) => j = t.pair(j),
                    Some(Kind::Close) => break,
                    Some(Kind::Punct('<')) => depth += 1,
                    Some(Kind::Punct('>')) if !t.is_punct(j.wrapping_sub(1), '-') => {
                        depth -= 1;
                    }
                    Some(Kind::Punct(';')) if depth <= 0 => break,
                    Some(Kind::Ident(w)) if depth <= 0 && w == "for" && where_at.is_none() => {
                        for_at = Some(j);
                    }
                    Some(Kind::Ident(w)) if depth <= 0 && w == "where" => {
                        where_at = where_at.or(Some(j));
                    }
                    _ => {}
                }
                j += 1;
            }
            let Some(open) = open else { continue };
            let type_from = for_at.map_or(head, |f| f + 1);
            let type_end = where_at.unwrap_or(open);
            let trait_last =
                for_at.and_then(|f| (head..f).rev().find_map(|k| t.ident(k)).map(str::to_owned));
            let type_name = (type_from..type_end)
                .find(|&k| {
                    t.ident(k).is_some()
                        && !matches!(t.ident(k), Some("dyn" | "mut"))
                        && (k + 1 == type_end || t.is_punct(k + 1, '<'))
                })
                .and_then(|k| t.ident(k))
                .unwrap_or_default()
                .to_owned();
            out.push(Impl {
                start: i,
                close: t.pair(open),
                type_name,
                drop: trait_last.as_deref() == Some("Drop"),
            });
        }
        out
    }

    /// Each path a `use` brings in, with the name it is brought in as: `*` for a glob.
    fn used_paths(&self) -> Vec<(String, String)> {
        let t = self.toks;
        let mut out = Vec::new();
        for i in 0..t.len() {
            if t.is_ident(i, "use") {
                let end = t.pattern_end(i + 1, t.len(), |j| t.is_punct(j, ';'));
                self.use_tree(i + 1, end, "", &mut out);
            }
        }
        out
    }

    fn use_tree(&self, from: usize, end: usize, prefix: &str, out: &mut Vec<(String, String)>) {
        let t = self.toks;
        let mut path: Vec<String> = Vec::new();
        let mut i = from;
        if t.path_sep(i) {
            i += 2;
        }
        while i < end {
            match t.kind(i) {
                Some(Kind::Ident(w)) if w == "as" => {
                    let alias = t.ident(i + 1).unwrap_or_default().to_owned();
                    out.push((join(prefix, &path), alias));
                    return;
                }
                Some(Kind::Ident(w)) => {
                    path.push(w.clone());
                    i += 1;
                }
                Some(Kind::Punct(':')) => i += 1,
                Some(Kind::Punct('*')) => {
                    out.push((join(prefix, &path), "*".to_owned()));
                    return;
                }
                Some(Kind::Open(Delimiter::Brace)) => {
                    let inner = join(prefix, &path);
                    for (s, e) in t.parts(i) {
                        self.use_tree(s, e, &inner, out);
                    }
                    return;
                }
                _ => return,
            }
        }
        if path.last().is_some_and(|last| last != "self") {
            let name = path.last().cloned().unwrap_or_default();
            out.push((join(prefix, &path), name));
        }
    }

    /// The `close` of each `.close()` that closes a tokio `Semaphore` or `TaskTracker`: a name the
    /// innermost function around it binds once, surely as one; `self.<name>`, where the type of
    /// the function's impl is a struct the file declares once with that field as one; or
    /// `<binding>.<name>`, where the function binds `binding` once, surely as such a struct.
    fn harmless_closes(&self) -> HashSet<usize> {
        let t = self.toks;
        let mut out = HashSet::new();
        for i in 0..t.len() {
            let empty = t
                .open(i + 1, Delimiter::Parenthesis)
                .is_some_and(|close| close == i + 2);
            if !t.is_ident(i, "close") || !empty || !t.is_punct(i.wrapping_sub(1), '.') {
                continue;
            }
            let Some(at) = i.checked_sub(2) else { continue };
            let Some(name) = t.ident(at) else { continue };
            let owner = if t.is_punct(at.wrapping_sub(1), '.') {
                match at.checked_sub(2) {
                    Some(o) if t.ident(o).is_some() && !t.blocked(o) => t.ident(o),
                    _ => continue,
                }
            } else if t.blocked(at) {
                continue;
            } else {
                None
            };
            let Some(f) = self
                .fns
                .iter()
                .filter(|f| f.body.is_some_and(|(_, close)| f.kw < i && i < close))
                .max_by_key(|f| f.kw)
            else {
                continue;
            };
            let harmless = match owner {
                None => self.once(f, name, &|from, end| self.harmless_type(from, end)),
                Some("self") => self.harmless_field(f.impl_type.as_deref(), name),
                Some(owner) => self.struct_names().iter().any(|ty| {
                    self.harmless_field(Some(ty), name)
                        && self.once(f, owner, &|from, end| self.bare_type(from, end) == *ty)
                }),
            };
            if harmless {
                out.insert(i);
            }
        }
        out
    }

    fn struct_names(&self) -> Vec<String> {
        let t = self.toks;
        (0..t.len())
            .filter(|&i| t.is_ident(i, "struct"))
            .filter_map(|i| t.ident(i + 1).map(str::to_owned))
            .collect()
    }

    /// Whether `f` binds `name` once, and surely as a type `sure` takes.
    fn once(&self, f: &Func, name: &str, sure: &dyn Fn(usize, usize) -> bool) -> bool {
        let sites = self.bindings(f, name, sure);
        sites.len() == 1 && sites.values().all(|s| *s)
    }

    /// Where `f` binds `name`, each with whether surely as a type `sure` takes: `name: T`, as a
    /// parameter or a closure's, or a struct literal's field; `let name = T::new(…)`, or that in
    /// an `Arc`, or a call of a function the file defines once returning one; a tuple `let`
    /// whose part for `name` is that. Every other mention where a pattern may bind it, not
    /// followed by a `.` or a `(`, is a binding, unsure: in the signature, a `for`'s pattern, a
    /// closure's parameters, a match arm's pattern and guard, or a macro call's arguments.
    fn bindings(
        &self,
        f: &Func,
        name: &str,
        sure: &dyn Fn(usize, usize) -> bool,
    ) -> BTreeMap<usize, bool> {
        let t = self.toks;
        let Some((open, close)) = f.body else {
            return BTreeMap::new();
        };
        let end = close + 1;
        let mut sites = BTreeMap::new();
        let word = |j: usize| t.is_ident(j, name) && !t.blocked(j);
        for j in f.kw..end {
            if word(j) && t.is_punct(j + 1, ':') && !t.is_punct(j + 2, ':') {
                let type_end = t.type_end(j + 2, end);
                sites.insert(j, sure(j + 2, type_end));
            }
        }
        for k in (f.kw..end).filter(|&k| t.is_ident(k, "let")) {
            let at = k + 1;
            let pattern_end = t.pattern_end(at, end, |j| {
                t.is_punct(j, ';')
                    || (t.is_punct(j, '=') && !t.is_punct(j + 1, '=') && !t.is_punct(j + 1, '>'))
            });
            let assigned = t.is_punct(pattern_end, '=');
            let value = pattern_end + 1;
            let single = match pattern_end - at {
                1 => Some(at),
                2 if t.is_ident(at, "mut") => Some(at + 1),
                _ => None,
            }
            .filter(|&n| t.is_ident(n, name));
            if let Some(n) = single {
                sites.entry(n).or_insert_with(|| {
                    assigned
                        && (self.makes(value, end, sure) || self.returns(value, end, None, sure))
                });
                continue;
            }
            let names = t
                .open(at, Delimiter::Parenthesis)
                .filter(|&c| c + 1 == pattern_end)
                .map(|_| t.parts(at));
            let index = names.as_ref().and_then(|parts| {
                parts.iter().position(|&(s, e)| match e - s {
                    1 => t.is_ident(s, name),
                    2 => t.is_ident(s, "mut") && t.is_ident(s + 1, name),
                    _ => false,
                })
            });
            let tuple =
                (assigned && t.open(value, Delimiter::Parenthesis).is_some()).then_some(value);
            for j in at..pattern_end {
                let mention = t.is_ident(j, name) && (j == at || !t.blocked(j));
                if !mention || sites.contains_key(&j) {
                    continue;
                }
                let surely = match (index, tuple) {
                    (Some(index), Some(tuple)) => t
                        .parts(tuple)
                        .get(index)
                        .is_some_and(|&(s, e)| self.makes(s, e, sure)),
                    (Some(index), None) if assigned => self.returns(value, end, Some(index), sure),
                    _ => false,
                };
                sites.insert(j, surely);
            }
        }
        for (start, stop) in self.pattern_regions(f.kw, open, end) {
            for j in start..stop.min(end) {
                let followed =
                    t.is_punct(j + 1, '.') || t.open(j + 1, Delimiter::Parenthesis).is_some();
                let mention = t.is_ident(j, name) && (j == start || !t.blocked(j));
                if mention && !followed {
                    sites.entry(j).or_insert(false);
                }
            }
        }
        sites
    }

    /// The ranges of a function, from `kw` with its body at `open`, to `end`, where a pattern or
    /// a macro may bind a name, besides a `let`'s.
    ///
    /// The closure scan, and so the narrowing it gives, is trusted only in tokens that are Rust
    /// as written. A macro's input is Rust only once expanded, if then: a transcriber's
    /// `$fragment`s and `)?`s read as operands, so the scan can't find a closure after them. So
    /// what of the function lies in a `macro_rules!` body or a macro call's arguments, any
    /// brackets, anywhere in the file, is one whole range, whether the function holds them or
    /// lies in them. That can only make the ranges wider.
    fn pattern_regions(&self, kw: usize, open: usize, end: usize) -> Vec<(usize, usize)> {
        let t = self.toks;
        let mut regions = vec![(kw, open)];
        regions.extend(t.closure_params(open, end));
        for i in kw..end {
            if t.is_ident(i, "for") {
                let stop = t.pattern_end(i + 1, end, |j| t.is_ident(j, "in") || t.is_punct(j, ';'));
                regions.push((i + 1, stop));
            }
            if t.is_ident(i, "match") {
                let block = t.pattern_end(i + 1, end, |j| {
                    matches!(t.kind(j), Some(Kind::Open(Delimiter::Brace)))
                });
                if t.open(block, Delimiter::Brace).is_some() {
                    regions.extend(self.arm_patterns(block));
                }
            }
        }
        let unexpanded = self.unexpanded.iter().filter(|&&(a, b)| a < end && kw < b);
        regions.extend(unexpanded.map(|&(a, b)| (a.max(kw), b)));
        regions
    }

    /// Each arm's pattern and guard in the match block `open` opens: from the block's start or
    /// the end of the arm before, to its `=>`.
    fn arm_patterns(&self, open: usize) -> Vec<(usize, usize)> {
        let t = self.toks;
        let close = t.pair(open);
        let mut out = Vec::new();
        let mut from = Some(open + 1);
        let mut block_body = false;
        let mut i = open + 1;
        while i < close {
            if let Some(start) = from.filter(|_| t.is_punct(i, '=') && t.is_punct(i + 1, '>')) {
                out.push((start, i));
                from = None;
                i += 2;
                block_body = t.open(i, Delimiter::Brace).is_some();
                continue;
            }
            match t.kind(i) {
                Some(Kind::Open(d)) => {
                    let after = t.pair(i);
                    if from.is_none() && block_body && *d == Delimiter::Brace {
                        from = Some(after + 1);
                    }
                    i = after;
                }
                Some(Kind::Punct(',')) if from.is_none() => from = Some(i + 1),
                _ => {}
            }
            i += 1;
        }
        out
    }

    /// Whether the value from `from` makes a type `sure` takes: `T::new(…)`, or that in
    /// `Arc::new(…)`.
    fn makes(&self, from: usize, end: usize, sure: &dyn Fn(usize, usize) -> bool) -> bool {
        let t = self.toks;
        let mut i = from;
        let mut end = end;
        if t.is_ident(i, "Arc")
            && t.path_sep(i + 1)
            && t.is_ident(i + 3, "new")
            && let Some(close) = t.open(i + 4, Delimiter::Parenthesis)
        {
            i += 5;
            end = close;
        }
        let start = i;
        if t.path_sep(i) {
            i += 2;
        }
        while i < end && t.ident(i).is_some() {
            let made = t.path_sep(i + 1)
                && t.is_ident(i + 3, "new")
                && t.open(i + 4, Delimiter::Parenthesis).is_some();
            if made {
                return sure(start, i + 1);
            }
            if !t.path_sep(i + 1) {
                return false;
            }
            i += 3;
        }
        false
    }

    /// Whether the value from `from` is a call of a function the file defines once, declared to
    /// return a type `sure` takes, or a tuple holding one as its part `index`: `f(…)` or
    /// `f(…).await`, then its `;`.
    fn returns(
        &self,
        from: usize,
        end: usize,
        index: Option<usize>,
        sure: &dyn Fn(usize, usize) -> bool,
    ) -> bool {
        let t = self.toks;
        let Some(called) = t.ident(from) else {
            return false;
        };
        let Some(close) = t.open(from + 1, Delimiter::Parenthesis) else {
            return false;
        };
        let mut after = close + 1;
        if t.is_punct(after, '.') && t.is_ident(after + 1, "await") {
            after += 2;
        }
        if after >= end || !t.is_punct(after, ';') {
            return false;
        }
        let defined: Vec<&Func> = self.fns.iter().filter(|f| f.name == called).collect();
        let [f] = defined.as_slice() else {
            return false;
        };
        let Some(arrow) = (f.kw..f.sig_end).find(|&i| t.is_punct(i, '-') && t.is_punct(i + 1, '>'))
        else {
            return false;
        };
        let start = arrow + 2;
        let stop = (start..f.sig_end)
            .find(|&i| t.is_ident(i, "where"))
            .unwrap_or(f.sig_end);
        if start >= stop {
            return false;
        }
        match index {
            None => sure(start, stop),
            Some(index) => t
                .open(start, Delimiter::Parenthesis)
                .filter(|&c| c + 1 == stop)
                .and_then(|_| t.parts(start).get(index).copied())
                .is_some_and(|(s, e)| sure(s, e)),
        }
    }

    /// A type as written, a borrow or an `Arc` around it taken off.
    fn bare_type(&self, from: usize, end: usize) -> String {
        let t = self.toks;
        let mut i = from;
        let mut end = end;
        if t.is_punct(i, '&') {
            i += 1;
            if t.is_punct(i, '\'') && t.ident(i + 1).is_some() {
                i += 2;
            }
            if t.is_ident(i, "mut") {
                i += 1;
            }
        }
        let arc = [
            (vec!["Arc"], 0),
            (vec!["std", "sync", "Arc"], 0),
            (vec!["std", "sync", "Arc"], 2),
        ]
        .into_iter()
        .find_map(|(names, lead)| {
            let mut k = i;
            if lead == 2 {
                if !t.path_sep(k) {
                    return None;
                }
                k += 2;
            }
            for (n, name) in names.iter().enumerate() {
                if !t.is_ident(k, name) {
                    return None;
                }
                k += 1;
                if n + 1 < names.len() {
                    if !t.path_sep(k) {
                        return None;
                    }
                    k += 2;
                }
            }
            Some(k)
        });
        if let Some(k) = arc
            && t.is_punct(k, '<')
            && end > k + 1
            && t.is_punct(end - 1, '>')
        {
            i = k + 1;
            end -= 1;
        }
        let text = t.render(i, end);
        text.strip_prefix("::").map(str::to_owned).unwrap_or(text)
    }

    /// Whether the type from `from` is one of `HARMLESS_CLOSERS`: its full path, or its last name
    /// where every `use` of that name brings in that path, one does, no glob may bring in
    /// another, and no item of the file takes the name.
    fn harmless_type(&self, from: usize, end: usize) -> bool {
        let t = self.toks;
        let bare = self.bare_type(from, end);
        HARMLESS_CLOSERS.iter().any(|path| {
            if bare == *path {
                return true;
            }
            let name = path.rsplit("::").next().unwrap_or_default();
            if bare != name {
                return false;
            }
            let named: Vec<&(String, String)> =
                self.uses.iter().filter(|(_, a)| a == name).collect();
            let globbed = self.uses.iter().any(|(p, a)| {
                a == "*"
                    && p.split("::")
                        .next()
                        .is_none_or(|first| first != "super" && first != "self")
            });
            let item = (0..t.len()).any(|i| {
                matches!(
                    t.ident(i),
                    Some("struct" | "enum" | "union" | "trait" | "type")
                ) && t.is_ident(i + 1, name)
            });
            !named.is_empty() && named.iter().all(|(p, _)| p == path) && !globbed && !item
        })
    }

    /// Whether the file declares the struct `type_name` once, with its one field `field` of a
    /// type `harmless_type` takes.
    fn harmless_field(&self, type_name: Option<&str>, field: &str) -> bool {
        let t = self.toks;
        let Some(type_name) = type_name else {
            return false;
        };
        let decls: Vec<usize> = (0..t.len())
            .filter(|&i| t.is_ident(i, "struct") && t.is_ident(i + 1, type_name))
            .collect();
        let [decl] = decls.as_slice() else {
            return false;
        };
        let Some(open) = (decl + 2..t.len())
            .find(|&i| matches!(t.kind(i), Some(Kind::Open(_) | Kind::Punct(';'))))
            .filter(|&i| t.open(i, Delimiter::Brace).is_some())
        else {
            return false;
        };
        let fields: Vec<(usize, usize)> = t
            .parts(open)
            .into_iter()
            .filter_map(|(s, e)| {
                let mut k = s;
                while t.is_punct(k, '#') && t.open(k + 1, Delimiter::Bracket).is_some() {
                    k = t.pair(k + 1) + 1;
                }
                if t.is_ident(k, "pub") {
                    k += 1;
                    if t.open(k, Delimiter::Parenthesis).is_some() {
                        k = t.pair(k) + 1;
                    }
                }
                (t.is_ident(k, field) && t.is_punct(k + 1, ':')).then_some((k + 2, e))
            })
            .collect();
        matches!(fields.as_slice(), [(s, e)] if self.harmless_type(*s, *e))
    }

    /// The `close` of each stream's `close()` in a function `closes` lists for `file`, and in
    /// `seen`, for each entry found here, whether its function closed one.
    fn listed_closes(
        &self,
        file: &str,
        closes: &Reasons,
        seen: &mut BTreeMap<String, bool>,
    ) -> HashSet<usize> {
        let t = self.toks;
        let mut out = HashSet::new();
        let prefix = format!("{file}::");
        for key in closes.keys() {
            let Some(rest) = key.strip_prefix(&prefix) else {
                continue;
            };
            let path: Vec<&str> = rest.split("::").collect();
            let name = path.last().copied().unwrap_or_default();
            let type_name = path.len().checked_sub(2).and_then(|i| path.get(i)).copied();
            let Some(f) = self
                .fns
                .iter()
                .find(|f| f.name == name && f.impl_type.as_deref() == type_name)
            else {
                continue;
            };
            let mut found = false;
            if let Some((open, close)) = f.body {
                for i in open..close {
                    let empty = t
                        .open(i + 3, Delimiter::Parenthesis)
                        .is_some_and(|c| c == i + 4);
                    if !(t.is_ident(i, "stream")
                        && t.is_punct(i + 1, '.')
                        && t.is_ident(i + 2, "close")
                        && empty)
                    {
                        continue;
                    }
                    let mut start = i;
                    while t.is_punct(start.wrapping_sub(1), '.')
                        && start.checked_sub(2).is_some_and(|p| t.ident(p).is_some())
                    {
                        start -= 2;
                    }
                    if !t.blocked(start) {
                        out.insert(i + 2);
                        found = true;
                    }
                }
            }
            seen.insert(key.clone(), found);
        }
        out
    }

    /// Where each call that signals processes is, but the closes `excluded` passes over.
    fn signal_sites(&self, holder: bool, excluded: &HashSet<usize>) -> Vec<usize> {
        let t = self.toks;
        (0..t.len())
            .filter(|&i| match t.ident(i) {
                Some("close" | "close_step" | "signal" | "respawn") => {
                    (t.is_punct(i.wrapping_sub(1), '.') || t.through_a_type(i))
                        && t.call_follows(i + 1)
                        && !excluded.contains(&i)
                }
                Some("sweep" | "pass_among" | "retire") => t.call_follows(i + 1),
                Some("Ending") => t.path_sep(i + 1) && t.is_ident(i + 3, "start"),
                Some("Session") if holder => {
                    let typed = t.path_sep_before(i)
                        && i.checked_sub(3)
                            .and_then(|p| t.ident(p))
                            .is_some_and(|w| w.starts_with(|c: char| c.is_ascii_uppercase()));
                    !typed
                }
                Some("session") if holder => {
                    t.open(i + 1, Delimiter::Parenthesis)
                        .is_some_and(|c| c == i + 2)
                        && t.is_punct(i + 3, '.')
                }
                _ => false,
            })
            .collect()
    }

    /// The line of each `#[test]` whose test signals processes it didn't start and isn't
    /// ignored as doing so. `whole_binary`: every test of the file's binary does.
    fn unmarked(&self, holder: bool, excluded: &HashSet<usize>, whole_binary: bool) -> Vec<usize> {
        let t = self.toks;
        let sites = self.signal_sites(holder, excluded);
        let signals_in = |from: usize, end: usize| sites.iter().any(|&s| from <= s && s < end);
        // A const or static whose value signals makes each body naming it signal.
        let values: Vec<&str> = (0..t.len())
            .filter(|&i| t.is_ident(i, "const") || t.is_ident(i, "static"))
            .filter_map(|i| {
                let name = t.ident(i + 1)?;
                if !t.is_punct(i + 2, ':') {
                    return None;
                }
                let semi = (i + 3..t.len()).find(|&j| t.is_punct(j, ';'))?;
                signals_in(i + 3, semi).then_some(name)
            })
            .collect();
        let body = |f: &Func| f.reach;
        let mut helpers: BTreeSet<&str> = self
            .fns
            .iter()
            .filter(|f| {
                let (s, e) = body(f);
                signals_in(s, e)
            })
            .map(|f| f.name.as_str())
            .collect();
        let calls_helper = |helpers: &BTreeSet<&str>, from: usize, end: usize| {
            (from..end).any(|i| {
                t.ident(i).is_some_and(|w| {
                    values.contains(&w)
                        || (helpers.contains(w) && t.call_follows(i + 1) && !excluded.contains(&i))
                })
            })
        };
        let mut grew = true;
        while grew {
            grew = false;
            for f in &self.fns {
                let (s, e) = body(f);
                if f.test && !helpers.contains(f.name.as_str()) && calls_helper(&helpers, s, e) {
                    helpers.insert(&f.name);
                    grew = true;
                }
            }
        }
        // A type whose Drop signals, or calls a helper that does, makes each body naming it signal.
        let dropping: Vec<&str> = self
            .impls
            .iter()
            .filter(|b| b.drop && !b.type_name.is_empty())
            .filter(|b| signals_in(b.start, b.close) || calls_helper(&helpers, b.start, b.close))
            .map(|b| b.type_name.as_str())
            .collect();
        // A macro's test body can come from where it is invoked, so a file that signals anywhere
        // makes each test its macros generate a signalling one.
        let file_signals = !sites.is_empty();
        let macros = &self.macros;
        let mut out = Vec::new();
        for i in 0..t.len() {
            let is_test = t.is_punct(i, '#')
                && t.open(i + 1, Delimiter::Bracket) == Some(i + 3)
                && t.is_ident(i + 2, "test");
            if !is_test {
                continue;
            }
            let Some(kw) = (i..t.len()).find(|&k| {
                t.is_ident(k, "fn")
                    && (t.ident(k + 1).is_some()
                        || (t.is_punct(k + 1, '$') && t.ident(k + 2).is_some()))
            }) else {
                continue;
            };
            let name_end = if t.is_punct(kw + 1, '$') {
                kw + 3
            } else {
                kw + 2
            };
            let (sig_end, body) = self.fn_body(name_end);
            let (s, e) = body.map_or((0, 0), |(open, close)| (open + 1, close));
            let signals = whole_binary
                || signals_in(s, e)
                || calls_helper(&helpers, s, e)
                || (s..e).any(|k| t.ident(k).is_some_and(|w| dropping.contains(&w)))
                || (file_signals && macros.iter().any(|&(a, b)| a < i && i < b));
            if signals && !self.marked(i, sig_end) {
                out.push(t.line(i));
            }
        }
        out
    }

    /// The arguments of each macro call, `name!(…)`, `name![…]` or `name! { … }`, by their
    /// brackets.
    fn macro_args(&self) -> Vec<(usize, usize)> {
        let t = self.toks;
        (0..t.len())
            .filter(|&i| {
                t.ident(i).is_some()
                    && t.is_punct(i + 1, '!')
                    && matches!(t.kind(i + 2), Some(Kind::Open(_)))
            })
            .map(|i| (i + 2, t.pair(i + 2)))
            .collect()
    }

    /// The body of each `macro_rules!`, by its brackets.
    fn macro_bodies(&self) -> Vec<(usize, usize)> {
        (0..self.toks.len())
            .filter_map(|i| self.macro_body(i))
            .collect()
    }

    /// The body, by its brackets, of the `macro_rules!` at `i`, if one is there.
    fn macro_body(&self, i: usize) -> Option<(usize, usize)> {
        let t = self.toks;
        if !(t.is_ident(i, "macro_rules") && t.is_punct(i + 1, '!') && t.ident(i + 2).is_some()) {
            return None;
        }
        match t.kind(i + 3) {
            Some(Kind::Open(_)) => Some((i + 3, t.pair(i + 3))),
            _ => None,
        }
    }

    /// Whether the test whose `#[test]` is at `test` is ignored as signalling: by an attribute
    /// of its item, from after the item before it to its signature's end, `sig_end`.
    fn marked(&self, test: usize, sig_end: usize) -> bool {
        let t = self.toks;
        let item_start = (0..test)
            .rev()
            .find(|&k| {
                t.is_punct(k, ';')
                    || (matches!(t.kind(k), Some(Kind::Close))
                        && t.open(t.pair(k), Delimiter::Brace).is_some())
            })
            .map_or(0, |k| k + 1);
        (item_start..sig_end).any(|k| {
            t.is_punct(k, '#')
                && t.open(k + 1, Delimiter::Bracket) == Some(k + 5)
                && t.is_ident(k + 2, "ignore")
                && t.is_punct(k + 3, '=')
                && matches!(t.kind(k + 4), Some(Kind::Lit { value: Some(v), .. }) if v == SIGNALS_IGNORE)
        })
    }
}

fn join(prefix: &str, path: &[String]) -> String {
    let tail = path.join("::");
    match (prefix.is_empty(), tail.is_empty()) {
        (true, _) => tail,
        (false, true) => prefix.to_owned(),
        (false, false) => format!("{prefix}::{tail}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::metadata::tests::{dep, meta, pkg};
    use crate::test_code::test_only_files;
    use crate::tree::MemTree;

    /// The cases under `key` of a cases file, as `signalling_cases.toml` lays them out, held as
    /// data there: in a Rust string here, their closes and sweeps would be this file's own.
    fn cases(text: &str, key: &str) -> Vec<toml::Table> {
        let cases: toml::Table = text.parse().unwrap_or_default();
        cases
            .get(key)
            .and_then(toml::Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|case| case.as_table().cloned())
            .collect()
    }

    fn found(
        files: &[(String, String)],
        closes: &Reasons,
        holder_crates: Option<&BTreeSet<String>>,
    ) -> Vec<String> {
        let tree: MemTree = files
            .iter()
            .map(|(p, t)| (p.as_str(), t.as_str()))
            .collect();
        let sources = Sources::read(&tree);
        let mut out: Vec<String> = sources
            .failures
            .iter()
            .map(|f| format!("{} {f}", f.rule))
            .collect();
        out.extend(
            failures(&sources, &test_only_files(&sources), closes, holder_crates)
                .iter()
                .map(|f| format!("{} {f}", f.rule)),
        );
        out
    }

    /// Each case whose findings aren't those it lists, with what was found.
    fn wrong(cases: &[toml::Table]) -> Vec<String> {
        let mut wrong = Vec::new();
        for case in cases {
            let name = case
                .get("name")
                .and_then(toml::Value::as_str)
                .unwrap_or_default();
            let files: Vec<(String, String)> = case
                .get("files")
                .and_then(toml::Value::as_table)
                .into_iter()
                .flatten()
                .map(|(p, t)| (p.clone(), t.as_str().unwrap_or_default().to_owned()))
                .collect();
            let closes: Reasons = case
                .get("closes")
                .and_then(toml::Value::as_table)
                .into_iter()
                .flatten()
                .map(|(k, v)| (k.clone(), v.as_str().unwrap_or_default().to_owned()))
                .collect();
            let holder: Option<BTreeSet<String>> = case
                .get("holder_crates")
                .and_then(toml::Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(toml::Value::as_str)
                        .map(str::to_owned)
                        .collect()
                });
            let want: Vec<String> = case
                .get("finding")
                .and_then(toml::Value::as_array)
                .into_iter()
                .flatten()
                .map(|f| {
                    let field =
                        |k: &str| f.get(k).and_then(toml::Value::as_str).unwrap_or_default();
                    format!("{} {}", field("rule"), field("text"))
                })
                .collect();
            let mut got = found(&files, &closes, holder.as_ref());
            got.sort();
            let mut want = want;
            want.sort();
            if got != want {
                wrong.push(format!("{name}: found {got:?}, want {want:?}"));
            }
        }
        wrong
    }

    const CLOSURE_CASES: &str = include_str!("signalling_closure_cases.toml");

    #[test]
    fn finds_each_case_s_unmarked_tests_and_stale_entries_as_written() {
        let cases = cases(include_str!("signalling_cases.toml"), "case");
        assert_eq!(cases.len(), 87);
        assert_eq!(wrong(&cases), Vec::<String>::new());
    }

    #[test]
    fn passes_over_a_tracker_s_close_whose_name_no_closure_s_parameters_bind() {
        let cases = cases(CLOSURE_CASES, "passes");
        assert_eq!(cases.len(), 3);
        assert_eq!(wrong(&cases), Vec::<String>::new());
    }

    #[test]
    fn finds_a_closure_that_signals_or_binds_the_name_again_whatever_comes_before_it() {
        let cases = cases(CLOSURE_CASES, "finds");
        assert_eq!(cases.len(), 36);
        assert_eq!(wrong(&cases), Vec::<String>::new());
    }

    #[test]
    fn takes_a_pipe_that_may_be_an_operator_as_opening_a_closure_and_still_reads_one_after_it() {
        let cases = cases(CLOSURE_CASES, "either");
        assert_eq!(cases.len(), 4);
        assert_eq!(wrong(&cases), Vec::<String>::new());
    }

    /// The lines of `text`'s tests found unmarked, as one file of a crate's source.
    fn unmarked_lines(text: &str) -> Vec<usize> {
        let files = [("crates/a/src/t.rs".to_owned(), text.to_owned())];
        let tree: MemTree = files
            .iter()
            .map(|(p, t)| (p.as_str(), t.as_str()))
            .collect();
        let sources = Sources::read(&tree);
        let mut lines: Vec<usize> = sources.failures.iter().filter_map(|f| f.line).collect();
        lines.extend(
            failures(&sources, &BTreeSet::new(), &Reasons::new(), None)
                .iter()
                .filter_map(|f| f.line),
        );
        lines
    }

    #[test]
    fn counts_a_close_or_signal_called_by_its_path_a_trait_or_with_a_turbofish() {
        let text = "#[test]\nfn a() { Child::close(&mut c); }\n\
                    #[test]\nfn b() { <C as Close>::close(c); }\n\
                    #[test]\nfn c() { c.close::<Kill>(group); }\n\
                    #[test]\nfn d() { Leader::signal::<T>(pid, 9); }\n\
                    #[test]\nfn e() { let close = 1; c.closed(); Child::close; }\n\
                    #[test]\nfn f() { bazhen_test_signal::signal(pid, s); libc::signal(9, h); }\n\
                    #[test]\nfn g() { Self::close(&mut c); Child::<C>::respawn(c); }\n";
        assert_eq!(unmarked_lines(text), [1, 3, 5, 7, 13]);
    }

    #[test]
    fn takes_a_close_it_passes_over_for_no_call_of_a_helper_of_that_name() {
        let text = "use tokio::sync::Semaphore;\n\
                    fn close(c: &mut Child) { c.close(); }\n\
                    #[cfg(test)]\nmod t {\n\
                    struct Slow { gate: Semaphore }\n\
                    impl Slow { fn cut(&self) { self.gate.close(); } }\n\
                    #[test]\nfn a() { slow.cut(); }\n\
                    #[test]\nfn b() { close(&mut c); }\n\
                    }\n";
        assert_eq!(unmarked_lines(text), [9]);
    }

    #[test]
    fn takes_a_call_of_a_trait_method_without_a_body_to_reach_its_default_methods() {
        let text = "trait T {\n    fn stop(&mut self);\n    fn hard(&mut self) { self.c.close(now) }\n}\n\
                    trait Q {\n    fn quiet(&mut self);\n    fn calm(&mut self) { self.c.wait() }\n}\n\
                    #[test]\nfn a() { x.stop(); }\n\
                    #[test]\nfn b() { x.quiet(); }\n";
        assert_eq!(unmarked_lines(text), [9]);
    }

    #[test]
    fn reads_a_drop_impl_a_macro_is_handed_in_parentheses_brackets_or_after_a_comma() {
        let text = "m!(impl<T> Drop for A<T> { fn drop(&mut self) { self.c.close(); } });\n\
                    m![impl core::ops::Drop for B { fn drop(&mut self) { sweep(); } }];\n\
                    m!(x, impl<T> Drop for C<T> { fn drop(&mut self) { retire(s); } });\n\
                    m!(y = impl Drop for D { fn drop(&mut self) { self.c.close(); } });\n\
                    m!(z, impl Clone for E { fn clone(&self) -> E { self.c.close(); E } });\n\
                    #[test]\nfn a() { let _a = A; let _b = B; }\n\
                    #[test]\nfn c() { let _c = C; }\n\
                    #[test]\nfn d() { let _d = D; }\n\
                    #[test]\nfn e() { let _e = E; }\n";
        assert_eq!(unmarked_lines(text), [6, 8, 10]);
    }

    #[test]
    fn reads_a_drop_impl_whose_head_holds_braces_or_names_drop_by_its_path() {
        let text = "struct G<const N: usize>;\n\
                    impl<const N: usize> Drop for G<{ N }> { fn drop(&mut self) { self.c.close(); } }\n\
                    struct H;\n\
                    impl core::ops::Drop for H where H: Sized { fn drop(&mut self) { sweep(); } }\n\
                    struct Q;\n\
                    impl Clone for Q { fn clone(&self) -> Q { Q } }\n\
                    #[test]\nfn a() { let _g = G::<{ 1 }>; }\n\
                    #[test]\nfn b() { let _h = H; }\n\
                    #[test]\nfn c() { let _q = Q; }\n";
        assert_eq!(unmarked_lines(text), [7, 9]);
    }

    #[test]
    fn names_the_holders_session_only_in_a_crate_that_can_reach_the_holder() {
        let test_in = |krate: &str, call: &str| {
            (
                format!("crates/{krate}/src/t.rs"),
                format!("#[test]\nfn a() {{ {call} }}\n"),
            )
        };
        let files = [
            test_in("holder", "let s = Session::led_by(pid);"),
            test_in("leader", "leader.session().count();"),
            test_in(
                "harness",
                "assert_eq!(k, Key::Session(s)); codex.session().expect(\"one\");",
            ),
            test_in("core", "child.close();"),
        ];
        let crates = BTreeSet::from(["crates/holder".to_owned(), "crates/leader".to_owned()]);
        let lines = |found: Vec<String>| -> Vec<String> {
            found
                .iter()
                .filter_map(|f| {
                    f.split(": ")
                        .next()
                        .and_then(|r| r.split(' ').nth(1))
                        .map(str::to_owned)
                })
                .collect()
        };
        assert_eq!(
            lines(found(&files, &Reasons::new(), Some(&crates))),
            [
                "crates/core/src/t.rs:1",
                "crates/holder/src/t.rs:1",
                "crates/leader/src/t.rs:1"
            ]
        );
        assert_eq!(
            lines(found(&files, &Reasons::new(), None)),
            [
                "crates/core/src/t.rs:1",
                "crates/harness/src/t.rs:1",
                "crates/holder/src/t.rs:1",
                "crates/leader/src/t.rs:1",
            ]
        );
    }

    #[test]
    fn finds_the_crates_that_reach_the_holder_through_any_dependency_however_deep() {
        let reaching = holder_reaching(&meta(vec![
            pkg("bazhen-holder", vec![], vec![]),
            pkg("tested", vec![], vec![dep("bazhen-holder", Some("dev"))]),
            pkg("deep", vec![], vec![dep("tested", None)]),
            pkg("apart", vec![], vec![dep("serde", None)]),
        ]));
        assert_eq!(
            reaching.map(|c| c.into_iter().collect::<Vec<_>>()),
            Ok(vec![
                "crates/bazhen-holder".to_owned(),
                "crates/deep".to_owned(),
                "crates/tested".to_owned(),
            ])
        );
        let mut rootless = meta(vec![pkg("bazhen-holder", vec![], vec![])]);
        rootless.workspace_root = "/elsewhere".to_owned();
        assert_eq!(
            holder_reaching(&rootless).map_err(|f| f.rule),
            Err("signalling-tests.holder-unfound")
        );
    }
}
