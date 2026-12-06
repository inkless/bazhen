//! Rust source as falsify reads it, with comments and literals out of the way: a port of the
//! TypeScript reader the signal checks once used, less what only they used. An identifier is read
//! as a run of alphanumerics and `_`, not by Unicode's XID classes, which only a non-ASCII
//! identifier beside a literal's prefix would tell apart.

use std::collections::{BTreeMap, BTreeSet};

/// Rust's whitespace, `Pattern_White_Space`.
const RUST_WHITESPACE: [char; 11] = [
    '\t', '\n', '\u{b}', '\u{c}', '\r', ' ', '\u{85}', '\u{200e}', '\u{200f}', '\u{2028}',
    '\u{2029}',
];

fn is_space(c: Option<char>) -> bool {
    c.is_some_and(|c| RUST_WHITESPACE.contains(&c))
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn is_ascii_word(c: Option<char>) -> bool {
    c.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn get(s: &[char], i: usize) -> Option<char> {
    s.get(i).copied()
}

/// Whether `lit` starts at `i`.
fn at(s: &[char], i: usize, lit: &str) -> bool {
    lit.chars()
        .enumerate()
        .all(|(k, c)| get(s, i + k) == Some(c))
}

fn run(s: &[char], i: usize) -> usize {
    s.get(i..)
        .map_or(0, |rest| rest.iter().take_while(|c| is_word(**c)).count())
}

/// How long the word at `i` is: a raw identifier, or a run of word characters.
fn word_at(s: &[char], i: usize) -> usize {
    if at(s, i, "r#") && get(s, i + 2).is_some_and(|c| c.is_alphabetic() || c == '_') {
        return 3 + run(s, i + 3);
    }
    run(s, i)
}

/// `///` and `/**` open doc comments, but `////`, `/***` and `/**/` don't; `//!` and `/*!` do.
fn is_doc_comment(s: &[char], i: usize) -> bool {
    let (second, third, fourth) = (get(s, i + 1), get(s, i + 2), get(s, i + 3));
    third == Some('!')
        || if second == Some('/') {
            third == Some('/') && fourth != Some('/')
        } else {
            third == Some('*') && fourth != Some('*') && fourth != Some('/')
        }
}

/// Just past the block comment, nested ones included, that opens at `start`.
fn block_comment_end(s: &[char], start: usize) -> usize {
    let mut depth = 1;
    let mut i = start + 2;
    while i < s.len() && depth > 0 {
        if at(s, i, "/*") {
            depth += 1;
            i += 2;
        } else if at(s, i, "*/") {
            depth -= 1;
            i += 2;
        } else {
            i += 1;
        }
    }
    i
}

fn line_end(s: &[char], from: usize) -> usize {
    s.get(from..)
        .and_then(|rest| rest.iter().position(|c| *c == '\n'))
        .map_or(s.len(), |p| from + p)
}

/// Where rustc starts lexing: past a byte order mark, then past a first line that starts `#!`
/// unless the next token is `[`, which makes it an inner attribute.
fn code_start(s: &[char]) -> usize {
    let bom = usize::from(get(s, 0) == Some('\u{feff}'));
    if !at(s, bom, "#!") {
        return bom;
    }
    let mut i = bom + 2;
    loop {
        if is_space(get(s, i)) {
            i += 1;
        } else if at(s, i, "//") && !is_doc_comment(s, i) {
            i = line_end(s, i);
        } else if at(s, i, "/*") && !is_doc_comment(s, i) {
            i = block_comment_end(s, i);
        } else {
            break;
        }
    }
    if get(s, i) == Some('[') {
        return bom;
    }
    let end = line_end(s, bom);
    if end > 0 && get(s, end - 1) == Some('\r') {
        end - 1
    } else {
        end
    }
}

/// Rust source with its comments removed and every string and char literal emptied: a string
/// becomes `""` and a char `' '`. Newlines are kept, so a line of the result is that line of the
/// source.
#[must_use]
pub fn rust_code(source: &str) -> String {
    lexed(source, false)
}

/// Rust source with every comment, and the inside of every string and char literal, made spaces,
/// each newline kept: a character for each of the source's, so a place in it is that place in the
/// source. A literal keeps its quotes and prefix, a raw string's `#`s become spaces.
fn masked(source: &str) -> Vec<char> {
    lexed(source, true).chars().collect()
}

/// What [`lexed`] writes of the source `s`, and each string and char literal it read, as the
/// source writes it.
struct Lexed<'a> {
    s: &'a [char],
    in_place: bool,
    text: String,
    literals: Vec<String>,
}

impl Lexed<'_> {
    /// What stands for `s[from..to]`: in place, a space for each character but a newline; else its
    /// newlines alone.
    fn blank(&mut self, from: usize, to: usize) {
        let len = self.s.len();
        let chars = self.s.get(from.min(len)..to.min(len)).unwrap_or_default();
        if self.in_place {
            let spaced = chars.iter().map(|c| if *c == '\n' { '\n' } else { ' ' });
            self.text.extend(spaced);
        } else {
            self.text.extend(chars.iter().filter(|c| **c == '\n'));
        }
    }

    fn verbatim(&mut self, from: usize, to: usize) {
        let len = self.s.len();
        self.text
            .extend(self.s.get(from.min(len)..to.min(len)).unwrap_or_default());
    }

    /// A literal's suffix, from `at`: where it ends.
    fn suffix(&mut self, at: usize) -> usize {
        let n = run(self.s, at);
        self.verbatim(at, at + n);
        at + n
    }

    /// Keeps `s[from..to]` as a literal the source holds.
    fn literal(&mut self, from: usize, to: usize) {
        let len = self.s.len();
        let text = self.s.get(from.min(len)..to.min(len)).unwrap_or_default();
        self.literals.push(text.iter().collect());
    }

    /// The string or char literal from `start`, its `quote` closing it at `close` or the source
    /// ending first: where it ends, suffix and all.
    fn quoted(&mut self, start: usize, close: usize, quote: char) -> usize {
        self.literal(start, close + 1);
        if self.in_place {
            self.text.push(quote);
            self.blank(start + 1, close);
            if close < self.s.len() {
                self.text.push(quote);
            }
        } else if quote == '"' {
            self.text.push_str("\"\"");
            self.blank(start, close + 1);
        } else {
            self.text.push_str("' '");
        }
        self.suffix(close + 1)
    }

    /// The word of `len` characters at `start`, or the raw string it is the prefix of: where it
    /// ends.
    fn word(&mut self, start: usize, len: usize) -> usize {
        let s = self.s;
        let i = start + len;
        let text: String = s.get(start..i).unwrap_or_default().iter().collect();
        let hashes = s
            .get(i..)
            .map_or(0, |r| r.iter().take_while(|c| **c == '#').count());
        if !(matches!(text.as_str(), "r" | "br" | "cr") && get(s, i + hashes) == Some('"')) {
            self.text.push_str(&text);
            return i;
        }
        let from = i + hashes + 1;
        let close = (from..s.len())
            .find(|&k| get(s, k) == Some('"') && (1..=hashes).all(|h| get(s, k + h) == Some('#')));
        let end = close.map_or(s.len(), |k| k + 1 + hashes);
        self.literal(start, end);
        if self.in_place {
            self.text.push_str(&text);
            self.blank(i, from - 1);
            self.text.push('"');
            if let Some(k) = close {
                self.blank(from, k);
                self.text.push('"');
                self.blank(k + 1, end);
            } else {
                self.blank(from, end);
            }
        } else {
            self.text
                .extend(text.chars().take(text.chars().count() - 1));
            self.text.push_str("\"\"");
            self.blank(start, end);
        }
        self.suffix(end)
    }
}

/// Each string and char literal of `source`, in order, as it writes it: from its opening quote,
/// or a raw string's `r`, to its closing quote or `#`s, suffix aside. What [`rust_code`] empties.
#[must_use]
pub fn literals(source: &str) -> Vec<String> {
    lex(source, false).1
}

/// [`rust_code`], or with `in_place`, [`masked`].
fn lexed(source: &str, in_place: bool) -> String {
    lex(source, in_place).0
}

/// [`lexed`], and [`literals`].
fn lex(source: &str, in_place: bool) -> (String, Vec<String>) {
    let s: Vec<char> = source.chars().collect();
    let len = s.len();
    let mut out = Lexed {
        s: &s,
        in_place,
        text: String::new(),
        literals: Vec::new(),
    };
    let mut i = code_start(&s);
    if in_place {
        out.blank(0, i);
    }
    while i < len {
        let (c, next, start) = (get(&s, i), get(&s, i + 1), i);
        let word = word_at(&s, i);
        if c == Some('/') && next == Some('/') {
            i = line_end(&s, i);
            if in_place {
                out.blank(start, i);
            }
        } else if c == Some('/') && next == Some('*') {
            i = block_comment_end(&s, i);
            if !in_place {
                out.text.push(' ');
            }
            out.blank(start, i);
        } else if word > 0 {
            i = out.word(start, word);
        } else if c == Some('"') {
            i += 1;
            while i < len && get(&s, i) != Some('"') {
                i += if get(&s, i) == Some('\\') { 2 } else { 1 };
            }
            i = out.quoted(start, i, '"');
        } else if c == Some('\'') && (next == Some('\\') || get(&s, i + 2) == Some('\'')) {
            i += if next == Some('\\') { 3 } else { 1 };
            while i < len && get(&s, i) != Some('\'') {
                i += 1;
            }
            i = out.quoted(start, i, '\'');
        } else if c == Some('\'') {
            let name = word_at(&s, i + 1);
            out.verbatim(i, i + 1 + name);
            i += 1 + name;
        } else {
            out.text.extend(c);
            i += 1;
        }
    }
    (out.text, out.literals)
}

/// Just past the item starting at `start` in `code`: past its `{ … }` body, or its `;`. Only `(`
/// and `[` are counted on the way, since a `<` in an item may be a comparison.
#[must_use]
pub fn item_end(code: &[char], start: usize) -> usize {
    let mut depth = 0_i64;
    let mut i = start;
    while i < code.len() {
        match get(code, i) {
            Some('(' | '[') => depth += 1,
            Some(')' | ']') => depth -= 1,
            Some(';') if depth <= 0 => return i + 1,
            Some('{') if depth <= 0 => {
                let mut braces = 0;
                while i < code.len() {
                    match get(code, i) {
                        Some('{') => braces += 1,
                        Some('}') => {
                            braces -= 1;
                            if braces == 0 {
                                return i + 1;
                            }
                        }
                        _ => {}
                    }
                    i += 1;
                }
            }
            _ => {}
        }
        i += 1;
    }
    code.len()
}

/// Whether an outer attribute (`#[…]`, not a file's `#![…]`) ends just before `at` in `code`.
fn outer_attribute_before(code: &[char], at: usize) -> bool {
    let mut i = at;
    while i > 0 && is_space(get(code, i - 1)) {
        i -= 1;
    }
    if i == 0 || get(code, i - 1) != Some(']') {
        return false;
    }
    let mut depth = 0;
    let mut open = None;
    for k in (0..i).rev() {
        match get(code, k) {
            Some(']') => depth += 1,
            Some('[') => {
                depth -= 1;
                if depth == 0 {
                    open = Some(k);
                    break;
                }
            }
            _ => {}
        }
    }
    let Some(mut k) = open else {
        return false;
    };
    while k > 0 && is_space(get(code, k - 1)) {
        k -= 1;
    }
    k > 0 && get(code, k - 1) == Some('#')
}

fn spaces(code: &[char], mut i: usize) -> usize {
    while get(code, i).is_some_and(char::is_whitespace) {
        i += 1;
    }
    i
}

fn ascii_word(code: &[char], i: usize) -> usize {
    code.get(i..).map_or(0, |rest| {
        rest.iter()
            .take_while(|c| c.is_ascii_alphanumeric() || **c == '_')
            .count()
    })
}

/// `lit`, then any spaces: where that leaves off.
fn token(code: &[char], i: usize, lit: &str) -> Option<usize> {
    at(code, i, lit).then(|| spaces(code, i + lit.chars().count()))
}

/// `mod <name>` and the spaces after it, from `i`: the name, and where it leaves off.
fn mod_named(code: &[char], i: usize) -> Option<(String, usize)> {
    let after = i + 3;
    let named = spaces(code, after);
    let name = ascii_word(code, named);
    if !at(code, i, "mod") || named == after || name == 0 {
        return None;
    }
    let text = code.get(named..named + name)?.iter().collect();
    Some((text, spaces(code, named + name)))
}

/// A `#[cfg(test)] [pub[(…)]] mod <name>;` at `i`: its name.
fn declared_at(code: &[char], i: usize) -> Option<(String, usize)> {
    let mut j = token(code, i, "#")?;
    for lit in ["[", "cfg", "(", "test", ")", "]"] {
        j = token(code, j, lit)?;
    }
    let public = || {
        let mut k = i_after(code, j, "pub")?;
        if get(code, k) == Some('(') {
            k += code.get(k..)?.iter().position(|c| *c == ')')? + 1;
        }
        let spaced = spaces(code, k);
        (spaced > k).then_some(spaced)
    };
    let (name, end) = public()
        .and_then(|k| mod_named(code, k))
        .or_else(|| mod_named(code, j))?;
    (get(code, end) == Some(';')).then_some((name, end + 1))
}

fn i_after(code: &[char], i: usize, lit: &str) -> Option<usize> {
    at(code, i, lit).then(|| i + lit.chars().count())
}

/// Each inline `mod <name> {`: its name, where it starts, and where it ends.
fn inline_mods(code: &[char]) -> Vec<(String, usize, usize)> {
    let mut found = Vec::new();
    let mut i = 0;
    while i < code.len() {
        if !is_ascii_word(i.checked_sub(1).and_then(|p| get(code, p)))
            && let Some((name, end)) = mod_named(code, i)
            && get(code, end) == Some('{')
        {
            found.push((name, i, item_end(code, i)));
            i = end + 1;
        } else {
            i += 1;
        }
    }
    found
}

/// The files among `sources`, each Rust file's text by its path, that hold a module compiled only
/// under test: one declared out of line by a bare `#[cfg(test)] mod name;`, directly on the
/// declaration, and every module inside it. A declaration inside an inline `mod outer { … }` names
/// `outer/name.rs`. A declaration with any other outer attribute, such as a `#[path]` that moves
/// its file, is left alone.
#[must_use]
pub fn test_module_files(sources: &BTreeMap<String, String>) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for (file, source) in sources {
        // A bin, example or fuzz target's root holds its modules beside it, not in a folder named
        // for it, so a test module declared there is read as product code, never the reverse.
        let root = ["lib.rs", "main.rs", "mod.rs"]
            .iter()
            .any(|name| file == name || file.ends_with(&format!("/{name}")));
        let dir = if root {
            file.rfind('/').map_or(String::new(), |slash| {
                file.get(..=slash).unwrap_or_default().to_owned()
            })
        } else {
            format!("{}/", file.strip_suffix(".rs").unwrap_or(file))
        };
        let code: Vec<char> = rust_code(source).chars().collect();
        let inline = inline_mods(&code);
        let mut i = 0;
        while i < code.len() {
            let Some((name, end)) = declared_at(&code, i) else {
                i += 1;
                continue;
            };
            let declared = i;
            i = end;
            if outer_attribute_before(&code, declared) {
                continue;
            }
            let mut held = dir.clone();
            for (outer, ..) in inline
                .iter()
                .filter(|(_, start, end)| *start < declared && declared < *end)
            {
                held.push_str(outer);
                held.push('/');
            }
            held.push_str(&name);
            for path in sources.keys() {
                if *path == format!("{held}.rs") || path.starts_with(&format!("{held}/")) {
                    out.insert(path.clone());
                }
            }
        }
    }
    out
}

/// Rust's item keywords, any of which may start an item after its attributes.
const ITEM_WORDS: [&str; 16] = [
    "pub",
    "fn",
    "struct",
    "enum",
    "union",
    "impl",
    "trait",
    "type",
    "mod",
    "use",
    "const",
    "static",
    "extern",
    "macro_rules",
    "unsafe",
    "async",
];

/// The `]` that closes the `[` at `open` in `code`, counting brackets only.
fn bracket_close(code: &[char], open: usize) -> Option<usize> {
    let mut depth = 0_usize;
    for (k, c) in code.iter().enumerate().skip(open) {
        match c {
            '[' => depth += 1,
            ']' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Some(k);
                }
            }
            _ => {}
        }
    }
    None
}

/// The closer of the `(`, `[` or `{` at `open` in `code`, counting all three, or the end.
fn group_close(code: &[char], open: usize) -> usize {
    let mut depth = 0_usize;
    for (k, c) in code.iter().enumerate().skip(open) {
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return k;
                }
            }
            _ => {}
        }
    }
    code.len()
}

/// The word at `i` in `code`, if a word starts there.
fn word_from(code: &[char], i: usize) -> Option<String> {
    let starts = !is_ascii_word(i.checked_sub(1).and_then(|p| get(code, p)));
    let len = ascii_word(code, i);
    (starts && len > 0).then(|| code.get(i..i + len).unwrap_or_default().iter().collect())
}

/// Whether the `cfg(…)` predicate in `masked[from..to]` holds only where `test`, or one of
/// `dev_features`, is on: it names `test` or `feature = "<one of them>"`, read from `source`, other
/// than under a `not(…)`. `any(test, x)` counts, as it holds under test.
fn gates(masked: &[char], source: &[char], range: (usize, usize), dev: &[String]) -> bool {
    names_gate(masked, source, range, dev, false)
}

/// Whether the `cfg(…)` predicate in `masked[from..to]` names `test` or `feature = "<one of
/// dev>"`, read from `source`: anywhere with `through_not`, else other than under a `not(…)`.
fn names_gate(
    masked: &[char],
    source: &[char],
    (from, to): (usize, usize),
    dev: &[String],
    through_not: bool,
) -> bool {
    // For each `(` open: whether it is a `not(`.
    let mut opened: Vec<bool> = Vec::new();
    let mut after_not = false;
    let mut k = from;
    while k < to {
        let c = get(masked, k);
        if let Some(word) = word_from(masked, k) {
            let negated = !through_not && opened.iter().filter(|not| **not).count() % 2 == 1;
            after_not = word == "not";
            if !negated && word == "test" {
                return true;
            }
            if !negated && word == "feature" {
                let eq = spaces(masked, k + word.len());
                let quote = spaces(masked, eq + 1);
                if get(masked, eq) == Some('=') && get(masked, quote) == Some('"') {
                    let end = (quote + 1..to).find(|&q| get(masked, q) == Some('"'));
                    let name: String = end
                        .and_then(|e| source.get(quote + 1..e))
                        .unwrap_or_default()
                        .iter()
                        .collect();
                    if dev.contains(&name) {
                        return true;
                    }
                }
            }
            k += word.len();
            continue;
        }
        match c {
            Some('(') => opened.push(std::mem::take(&mut after_not)),
            Some(')') => {
                opened.pop();
            }
            Some(c) if !c.is_whitespace() => after_not = false,
            _ => {}
        }
        k += 1;
    }
    false
}

/// The range of the predicate of the `cfg(…)` that `masked[from..to]`, an attribute's inside,
/// holds, if it is one.
fn cfg_predicate(masked: &[char], from: usize, to: usize) -> Option<(usize, usize)> {
    let at_cfg = spaces(masked, from);
    if word_from(masked, at_cfg).as_deref() != Some("cfg") {
        return None;
    }
    let open = spaces(masked, at_cfg + 3);
    (get(masked, open) == Some('(') && open < to).then(|| (open + 1, group_close(masked, open)))
}

/// Just past the end of what an outer attribute ending before `from` is on, in `masked`: an item,
/// to its `;` or past its `{ … }`; anything else, such as a statement, field, variant or match
/// arm, to its `;` or `,`, or up to the closer of the group it is in, a `{ … }` taking an `else`,
/// `.` or `?` after it.
fn gated_end(masked: &[char], from: usize) -> usize {
    let mut attrs = spaces(masked, from);
    while get(masked, attrs) == Some('#') {
        let open = spaces(masked, attrs + 1);
        match bracket_close(masked, open) {
            Some(close) if get(masked, open) == Some('[') => attrs = spaces(masked, close + 1),
            _ => break,
        }
    }
    let item = word_from(masked, attrs).is_some_and(|w| ITEM_WORDS.contains(&w.as_str()));
    let mut depth = 0_usize;
    let mut k = attrs;
    while k < masked.len() {
        match get(masked, k) {
            Some('(' | '[') => depth += 1,
            Some(')' | ']' | '}') if depth == 0 => return k,
            Some(')' | ']') => depth -= 1,
            Some(';') if depth == 0 => return k + 1,
            Some(',') if depth == 0 && !item => return k + 1,
            Some('{') if depth == 0 => {
                let after = group_close(masked, k) + 1;
                let next = spaces(masked, after);
                let goes_on = matches!(get(masked, next), Some('.' | '?'))
                    || word_from(masked, next).as_deref() == Some("else");
                if !item && goes_on {
                    k = next;
                    continue;
                }
                let ends = matches!(get(masked, next), Some(';' | ','));
                return if ends && (!item || get(masked, next) == Some(';')) {
                    next + 1
                } else {
                    after.min(masked.len())
                };
            }
            _ => {}
        }
        k += 1;
    }
    masked.len()
}

/// The `{` of the brace group around `at` in `masked`, if it is in one.
fn enclosing_brace(masked: &[char], at: usize) -> Option<usize> {
    let mut depth = 0_usize;
    for k in (0..at).rev() {
        match get(masked, k) {
            Some('}') => depth += 1,
            Some('{') if depth == 0 => return Some(k),
            Some('{') => depth -= 1,
            _ => {}
        }
    }
    None
}

/// Where each `cfg!(…)` in `masked` that names `test` or a feature of `dev`, read from `source`,
/// under a `not(…)` or not, decides what runs, as ranges of `masked`: an `if`, `while` or `match`
/// whose condition or scrutinee holds it, whole, from its keyword through its last block and every
/// `else if` and `else` after it; else the `cfg!(…)` alone. Whatever the condition joins it to,
/// `&&`, `||` or `!`, one of the blocks runs only under that cfg, or which one can't be told, so
/// each counts. A value the `cfg!` leaves in a binding, or a function only such a block calls,
/// isn't followed.
fn cfg_macro_ranges(masked: &[char], source: &[char], dev: &[String]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < masked.len() {
        let bang = spaces(masked, i + 3);
        let open = spaces(masked, bang + 1);
        let is_cfg = word_from(masked, i).as_deref() == Some("cfg")
            && get(masked, bang) == Some('!')
            && get(masked, open) == Some('(');
        if !is_cfg {
            i += 1;
            continue;
        }
        let close = group_close(masked, open);
        if names_gate(masked, source, (open + 1, close), dev, true) {
            out.push(match deciding_keyword(masked, i) {
                Some((start, word)) => (start, decided_end(masked, close + 1, &word)),
                None => (i, close + 1),
            });
        }
        i = close + 1;
    }
    out
}

/// The `if`, `while` or `match` whose condition or scrutinee holds `at` in `masked`, if one does:
/// where it starts, and which it is. Read back to the `;`, `{` or `}` that ends what comes before.
fn deciding_keyword(masked: &[char], at: usize) -> Option<(usize, String)> {
    let mut depth = 0_usize;
    let mut k = at;
    while k > 0 {
        k -= 1;
        match get(masked, k) {
            Some(')' | ']') => depth += 1,
            Some('(' | '[') => depth = depth.saturating_sub(1),
            Some(';' | '{' | '}') if depth == 0 => return None,
            Some(_) if depth == 0 => {
                if let Some(word) =
                    word_from(masked, k).filter(|w| matches!(w.as_str(), "if" | "while" | "match"))
                {
                    return Some((k, word));
                }
            }
            _ => {}
        }
    }
    None
}

/// Just past the last block of the `if`, `while` or `match` (`word`) whose condition goes on at
/// `from` in `masked`: its first `{ … }` outside any `(…)` or `[…]`, and for an `if`, each `else`
/// and `else if` after it.
fn decided_end(masked: &[char], from: usize, word: &str) -> usize {
    let mut k = from;
    loop {
        let mut depth = 0_usize;
        while k < masked.len() {
            match get(masked, k) {
                Some('(' | '[') => depth += 1,
                Some(')' | ']') => depth = depth.saturating_sub(1),
                Some('{') if depth == 0 => break,
                _ => {}
            }
            k += 1;
        }
        let after = (group_close(masked, k) + 1).min(masked.len());
        let next = spaces(masked, after);
        if word != "if" || word_from(masked, next).as_deref() != Some("else") {
            return after;
        }
        k = next + 4;
    }
}

/// The lines of `source`, each span from its first line to its last, both counted from 1, that
/// compile only under test: what a `cfg` attribute whose predicate names `test`, or a feature of
/// `dev_features`, other than under a `not(…)`, is on, at any depth. An outer attribute covers its
/// item, statement, field, variant or arm and the attributes after it; an inner `#![cfg(…)]` the
/// brace group it is in, or the whole file. A span is whole lines, so code that shares a line with
/// gated code counts as gated. The end of something that isn't an item is found without reading
/// `<…>`, so a `,` in a type's generic arguments ends it there, often on the same line. A module
/// declared out of line under such an attribute spans its declaration, not its file. Code a
/// `cfg!(…)` naming `test` or such a feature decides counts too (`cfg_macro_ranges`). A
/// `cfg_attr(test, …)` doesn't: what it adds is checked where it matters, as a
/// `#[track_caller]` is.
#[must_use]
pub fn cfg_test_spans(source: &str, dev_features: &[String]) -> Vec<(usize, usize)> {
    let s: Vec<char> = source.chars().collect();
    let m = masked(source);
    let line_of = |at: usize| {
        1 + m
            .get(..at.min(m.len()))
            .map_or(0, |before| before.iter().filter(|c| **c == '\n').count())
    };
    let mut spans = Vec::new();
    let mut i = 0;
    while i < m.len() {
        if get(&m, i) != Some('#') {
            i += 1;
            continue;
        }
        let mut open = spaces(&m, i + 1);
        let inner = get(&m, open) == Some('!');
        if inner {
            open = spaces(&m, open + 1);
        }
        let close = match bracket_close(&m, open) {
            Some(close) if get(&m, open) == Some('[') => close,
            _ => {
                i += 1;
                continue;
            }
        };
        let gated = cfg_predicate(&m, open + 1, close)
            .is_some_and(|predicate| gates(&m, &s, predicate, dev_features));
        if gated {
            spans.push(if inner {
                enclosing_brace(&m, i).map_or((1, line_of(m.len())), |brace| {
                    (line_of(brace), line_of(group_close(&m, brace)))
                })
            } else {
                let end = gated_end(&m, close + 1).max(close + 1);
                (line_of(i), line_of(end - 1))
            });
        }
        i = close + 1;
    }
    for (from, to) in cfg_macro_ranges(&m, &s, dev_features) {
        spans.push((line_of(from), line_of(to.saturating_sub(1).max(from))));
    }
    spans
}

/// The folder a module file's out-of-line modules are in: its own for a crate root, a `mod.rs`,
/// or a file a `#[path]` loads, else the folder named for it.
fn child_dir(file: &str, path_loaded: &BTreeSet<String>) -> String {
    let root = ["lib.rs", "main.rs", "mod.rs"]
        .iter()
        .any(|name| file == *name || file.ends_with(&format!("/{name}")));
    if root || path_loaded.contains(file) {
        file.rfind('/').map_or(String::new(), |slash| {
            file.get(..=slash).unwrap_or_default().to_owned()
        })
    } else {
        format!("{}/", file.strip_suffix(".rs").unwrap_or(file))
    }
}

/// `path` with each `.` and `<folder>/..` taken out.
fn normalized(path: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." if parts.last().is_some_and(|p| *p != "..") => {
                parts.pop();
            }
            _ => parts.push(part),
        }
    }
    parts.join("/")
}

/// The value of a `#[path = "…"]` among the outer attributes just before `item` in `masked`, read
/// from `source`, which `masked` blanks in place.
fn path_attribute(masked: &[char], source: &[char], item: usize) -> Option<String> {
    let mut end = item;
    loop {
        let mut i = end;
        while i > 0 && is_space(get(masked, i - 1)) {
            i -= 1;
        }
        if i == 0 || get(masked, i - 1) != Some(']') {
            return None;
        }
        let open = (0..i - 1)
            .rev()
            .find(|&k| get(masked, k) == Some('[') && bracket_close(masked, k) == Some(i - 1))?;
        let hash = (0..open)
            .rev()
            .find(|&k| !is_space(get(masked, k)))
            .filter(|&k| get(masked, k) == Some('#'))?;
        let inner = spaces(masked, open + 1);
        if at(masked, inner, "path") && !is_ascii_word(get(masked, inner + 4)) {
            let eq = spaces(masked, inner + 4);
            let quote = spaces(masked, eq + 1);
            if get(masked, eq) == Some('=') && get(masked, quote) == Some('"') {
                let close = (quote + 1..i).find(|&q| get(masked, q) == Some('"'))?;
                return Some(source.get(quote + 1..close)?.iter().collect());
            }
        }
        end = hash;
    }
}

/// What a module is compiled only under: tests, or a feature only a dev-dependency turns on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Gate {
    Test,
    DevFeature(String),
}

/// A module `file` declares out of line: the files it may be, and the gate it is compiled under
/// there, if any.
struct Declared {
    parent: String,
    files: Vec<String>,
    by_path: bool,
    gate: Option<Gate>,
}

/// Each module declared out of line (`mod name;`) in `file`, whose text is `source`, resolved as
/// rustc does with `path_loaded` the files a `#[path]` loads, and gated by `test` or one of `dev`.
fn declared_modules(
    file: &str,
    source: &str,
    dev: &[String],
    path_loaded: &BTreeSet<String>,
) -> Vec<Declared> {
    let chars: Vec<char> = source.chars().collect();
    let m = masked(source);
    let line_of = |at: usize| {
        1 + m
            .get(..at)
            .map_or(0, |b| b.iter().filter(|c| **c == '\n').count())
    };
    let within = |spans: &[(usize, usize)], line: usize| {
        spans.iter().any(|(a, b)| (*a..=*b).contains(&line))
    };
    let under_test = cfg_test_spans(source, &[]);
    let under_feature: Vec<(&String, Vec<(usize, usize)>)> = dev
        .iter()
        .map(|f| (f, cfg_test_spans(source, std::slice::from_ref(f))))
        .collect();
    let inline = inline_mods(&m);
    let dir = child_dir(file, path_loaded);
    let file_dir = file.rfind('/').map_or(String::new(), |slash| {
        file.get(..=slash).unwrap_or_default().to_owned()
    });
    let mut out = Vec::new();
    let mut i = 0;
    while i < m.len() {
        let declared = (!is_ascii_word(i.checked_sub(1).and_then(|p| get(&m, p))))
            .then(|| mod_named(&m, i))
            .flatten()
            .filter(|(_, end)| get(&m, *end) == Some(';'));
        let Some((name, end)) = declared else {
            i += 1;
            continue;
        };
        let mut start = i;
        // A visibility before `mod`: `pub`, and any `(…)` after it.
        let before = (0..i).rev().find(|&k| !is_space(get(&m, k)));
        if let Some(k) = before {
            let mut vis = k;
            if get(&m, k) == Some(')') {
                vis = (0..k).rev().find(|&o| get(&m, o) == Some('(')).unwrap_or(k);
                vis = (0..vis)
                    .rev()
                    .find(|&o| !is_space(get(&m, o)))
                    .unwrap_or(vis);
            }
            if vis >= 2
                && at(&m, vis - 2, "pub")
                && !is_ascii_word(vis.checked_sub(3).and_then(|p| get(&m, p)))
            {
                start = vis - 2;
            }
        }
        let mut inside = String::new();
        for (outer, ..) in inline.iter().filter(|(_, from, to)| *from < i && i < *to) {
            inside.push_str(outer);
            inside.push('/');
        }
        let path = path_attribute(&m, &chars, start);
        let files = match &path {
            // Inside an inline module a `#[path]` is relative to that module's folder, else to the
            // declaring file's own.
            Some(p) if inside.is_empty() => vec![normalized(&format!("{file_dir}{p}"))],
            Some(p) => vec![normalized(&format!("{dir}{inside}{p}"))],
            None => vec![
                format!("{dir}{inside}{name}.rs"),
                format!("{dir}{inside}{name}/mod.rs"),
            ],
        };
        let line = line_of(i);
        let gate = if within(&under_test, line) {
            Some(Gate::Test)
        } else {
            under_feature
                .iter()
                .find(|(_, spans)| within(spans, line))
                .map(|(f, _)| Gate::DevFeature((*f).clone()))
        };
        out.push(Declared {
            parent: file.to_owned(),
            files,
            by_path: path.is_some(),
            gate,
        });
        i = end + 1;
    }
    out
}

/// Each file among `sources`, each Rust file's text by its path, that holds a module compiled only
/// under a gate, with the gate: tests, or a feature of `dev_features(file)`, the features only
/// a dev-dependency turns on in the crate of the file that declares it. That is a module declared
/// out of line (`mod name;`, or with `#[path]`) inside code `cfg_test_spans` finds gated, as rustc
/// resolves its file, and every module declared in that file, at any depth, under the outermost
/// gate.
#[must_use]
pub fn gated_module_files(
    sources: &BTreeMap<String, String>,
    dev_features: &dyn Fn(&str) -> Vec<String>,
) -> BTreeMap<String, Gate> {
    let dev: BTreeMap<&String, Vec<String>> =
        sources.keys().map(|f| (f, dev_features(f))).collect();
    // A file a `#[path]` loads holds its modules beside it, which changes where they resolve, and
    // so which files `#[path]` loads: resolved again until that settles.
    let mut path_loaded = BTreeSet::new();
    let mut declared = Vec::new();
    for _ in 0..=sources.len() {
        declared = sources
            .iter()
            .flat_map(|(file, source)| {
                let features = dev.get(file).map_or(&[][..], Vec::as_slice);
                declared_modules(file, source, features, &path_loaded)
            })
            .collect::<Vec<_>>();
        let loaded: BTreeSet<String> = declared
            .iter()
            .filter(|d| d.by_path)
            .flat_map(|d| d.files.iter().filter(|f| sources.contains_key(*f)).cloned())
            .collect();
        if loaded == path_loaded {
            break;
        }
        path_loaded = loaded;
    }
    let mut gated: BTreeMap<String, Gate> = BTreeMap::new();
    // Each pass takes the gates one level deeper, a parent's over a module's own.
    for _ in 0..=sources.len() {
        let mut next = gated.clone();
        for d in &declared {
            let gate = gated.get(&d.parent).or(d.gate.as_ref());
            for f in d.files.iter().filter(|f| sources.contains_key(*f)) {
                if let Some(gate) = gate {
                    next.insert(f.clone(), gate.clone());
                }
            }
        }
        if next == gated {
            break;
        }
        gated = next;
    }
    gated
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn empties_comments_and_literals_and_keeps_each_line_where_it_was() {
        let source = "let a = \"x // y\"; // gone\n/* one\ntwo */ let b = r#\"a \" b\"#;\nlet c = '\"'; let d: &'static str = br\"z\"suffix;\n";
        assert_eq!(
            rust_code(source),
            "let a = \"\"; \n \n let b = \"\";\nlet c = ' '; let d: &'static str = b\"\"suffix;\n"
        );
    }

    #[test]
    fn drops_a_shebang_line_but_reads_an_inner_attribute() {
        assert_eq!(
            [
                rust_code("#!/usr/bin/env x\nfn a() {}"),
                rust_code("#![allow(x)]\nfn a() {}")
            ],
            ["\nfn a() {}", "#![allow(x)]\nfn a() {}"]
        );
    }

    #[test]
    fn empties_a_char_literal_whatever_its_char_so_no_quote_after_it_opens_a_string() {
        let source = [
            r#"let a = vec!{'😀','"', close(1), '"'};"#,
            r#"assert!{['𝔸','"'] != [close(2), '"'], "{}"};"#,
            r#"m!{'😀''"' close(3) '"'};"#,
            r#"let c = ['é', b'x', b'"', b'\'', '"']; close(4);"#,
            r#"let d = ['\'', '\\', '\u{1F600}', '\x41', '\n', '"']; close(5);"#,
            "fn f<'a,'b>(x: &'a str, y: &'static str, z: &'r#a u8) { 'outer: loop { break 'outer; } close(6); }",
            "let e = (\"q\\\"t\", b\"\\\"\", c\"x\", r\"a\\\", r#\"a\"b\"#, br##\"x\"#\"##, cr\"y\"); close(7);",
        ]
        .join("\n");
        assert_eq!(
            rust_code(&source).split('\n').collect::<Vec<_>>(),
            [
                "let a = vec!{' ',' ', close(1), ' '};",
                r#"assert!{[' ',' '] != [close(2), ' '], ""};"#,
                "m!{' '' ' close(3) ' '};",
                "let c = [' ', b' ', b' ', b' ', ' ']; close(4);",
                "let d = [' ', ' ', ' ', ' ', ' ', ' ']; close(5);",
                "fn f<'a,'b>(x: &'a str, y: &'static str, z: &'r#a u8) { 'outer: loop { break 'outer; } close(6); }",
                r#"let e = ("", b"", c"", "", "", b"", c""); close(7);"#,
            ]
        );
    }

    #[test]
    fn starts_a_raw_string_only_where_a_token_starts_never_in_a_lifetime_a_suffix_or_an_identifier()
    {
        let cases = [
            (r#"'r"\" ""#, r#"'r"""#),
            (r#"'br"\" ""#, r#"'br"""#),
            (r#"'cr"\" ""#, r#"'cr"""#),
            (r#"'r#r"\" ""#, r#"'r#r"""#),
            (r#"'ér"\" ""#, r#"'ér"""#),
            (r#"'a'r"\" ""#, r#"' 'r"""#),
            (r#"b'a'r"\" ""#, r#"b' 'r"""#),
            (r#""a"r"\" ""#, r#"""r"""#),
            (r#"b"a"r"\" ""#, r#"b""r"""#),
            (r#"c"a"r"\" ""#, r#"c""r"""#),
            (r#"r"a"r"\" ""#, r#"""r"""#),
            (r##"r#"a"#r"\" ""##, r#"""r"""#),
            (r#""a"ér"\" ""#, r#"""ér"""#),
            (r#"r#r"\" ""#, r#"r#r"""#),
            (r#"1r"\" ""#, r#"1r"""#),
            (r#"0xbr"\" ""#, r#"0xbr"""#),
            ("'r: loop", "'r: loop"),
            ("'r#a", "'r#a"),
            (r##"r#"a"b"#"##, r#""""#),
            ("br##\"x\"#\"##", r#"b"""#),
            (r#"cr"y""#, r#"c"""#),
        ];
        let line = |body: &str, n: usize| format!("m!({body}); close({n});");
        let source: Vec<String> = cases
            .iter()
            .enumerate()
            .map(|(n, (form, _))| line(form, n))
            .collect();
        let want: Vec<String> = cases
            .iter()
            .enumerate()
            .map(|(n, (_, code))| line(code, n))
            .collect();
        assert_eq!(
            rust_code(&source.join("\n"))
                .split('\n')
                .collect::<Vec<_>>(),
            want
        );
    }

    #[test]
    fn drops_a_first_line_rustc_reads_as_a_shebang_and_keeps_one_it_reads_as_an_inner_attribute() {
        let cases = [
            // Stripped.
            ("#!/** x */[] \"", ""),
            ("#!/usr/bin/env run-cargo-script", ""),
            ("#!", ""),
            ("#! /// d\n[a]", "\n[a]"),
            ("#! //! d\n[a]", "\n[a]"),
            ("#!/*! d */[a]", ""),
            ("#! /* unterminated", ""),
            ("#!\u{a0}[a]", ""),
            ("#!\u{3000}[a]", ""),
            ("#!x\r", "\r"),
            ("\u{feff}#!/** x */[] \"", ""),
            // Kept.
            ("#![a]", "#![a]"),
            ("#! [a]", "#! [a]"),
            ("#!\n[a]", "#!\n[a]"),
            ("#! /* c */ [a]", "#!   [a]"),
            ("#! // c\n[a]", "#! \n[a]"),
            ("#! //// c\n[a]", "#! \n[a]"),
            ("#!/**/[a]", "#! [a]"),
            ("#!/***/[a]", "#! [a]"),
            ("#!/* /** */ */[a]", "#! [a]"),
            ("#!\u{200e}[a]", "#!\u{200e}[a]"),
            ("#!\u{85}[a]", "#!\u{85}[a]"),
            ("\u{feff}#![a]", "#![a]"),
            (" #!/** x */[]", " #! []"),
            ("\n#!/** x */[]", "\n#! []"),
        ];
        let got: Vec<String> = cases
            .iter()
            .enumerate()
            .map(|(n, (form, _))| rust_code(&format!("{form}\nclose({n});")))
            .collect();
        let want: Vec<String> = cases
            .iter()
            .enumerate()
            .map(|(n, (_, code))| format!("{code}\nclose({n});"))
            .collect();
        assert_eq!(got, want);
    }

    #[test]
    fn ends_an_item_at_its_body_or_its_semicolon() {
        let code: Vec<char> = "mod a { fn b() { } } mod c; struct D([u8; 2]);"
            .chars()
            .collect();
        assert_eq!(
            [item_end(&code, 0), item_end(&code, 21), item_end(&code, 28)],
            [20, 27, 46]
        );
    }

    #[test]
    fn masks_comments_and_the_inside_of_literals_leaving_each_character_in_place() {
        let source =
            "let a = \"x // y\"; // gone\n/* one\ntwo */ let b = br#\"a\"#; c('\\'', 'd');";
        assert_eq!(
            masked(source).iter().collect::<String>(),
            "let a = \"      \";        \n      \n       let b = br \" \" ; c('  ', ' ');"
        );
    }

    #[test]
    fn spans_the_lines_compiled_only_under_test_at_any_depth_and_none_of_a_literal_or_comment() {
        let source = [
            "fn product() -> u8 {",
            "    1",
            "}",
            "impl A {",
            "    #[cfg(test)]",
            "    #[allow(dead_code)]",
            "    fn helper<A, B>() -> u8 {",
            "        2",
            "    }",
            "    fn other() -> Result<(), E> {",
            "        #[cfg(not(test))]",
            "        let x = 1;",
            "        #[cfg(any(unix, test))]",
            "        let y = \"#[cfg(test)] {\";",
            "        // #[cfg(test)]",
            "        #[cfg(feature = \"sandbox-tripwire\")]",
            "        tripwire()?;",
            "        #[cfg(feature = \"schema\")]",
            "        schema();",
            "        match x {",
            "            #[cfg(test)]",
            "            1 => {}",
            "            _ => {}",
            "        }",
            "        #[cfg(test)]",
            "        if x {",
            "        } else {",
            "        }",
            "        Ok(())",
            "    }",
            "}",
            "mod inner {",
            "    #![cfg(test)]",
            "    fn t() {}",
            "}",
        ]
        .join("\n");
        assert_eq!(
            cfg_test_spans(&source, &["sandbox-tripwire".to_owned()]),
            [(5, 9), (13, 14), (16, 17), (21, 22), (25, 28), (32, 35)]
        );
    }

    #[test]
    fn spans_each_if_while_or_match_a_cfg_macro_naming_test_or_a_dev_only_feature_decides() {
        let source = [
            "fn start() -> Result<(), E> {",
            "    if cfg!(feature = \"sandbox-tripwire\") {",
            "        crate::guard::tripwire_at(\"start\")?;",
            "    }",
            "    let ready = ok && cfg!(test);",
            "    if ready && !cfg!(not(test)) {",
            "        a();",
            "    } else if b {",
            "        c();",
            "    } else {",
            "        d();",
            "    }",
            "    if cfg!(unix) || cfg!(feature = \"schema\") {",
            "        e();",
            "    }",
            "    if x {",
            "        f();",
            "    } else if cfg!(any(unix, test)) {",
            "        g(\"cfg!(test) {\");",
            "    }",
            "    match cfg!(test) {",
            "        true => h(),",
            "        false => {}",
            "    }",
            "    // if cfg!(test) {",
            "    while (cfg!(test)) {",
            "        i();",
            "    }",
            "    Ok(())",
            "}",
        ]
        .join("\n");
        assert_eq!(
            cfg_test_spans(&source, &["sandbox-tripwire".to_owned()]),
            [(2, 4), (5, 5), (6, 12), (18, 20), (21, 24), (26, 28)]
        );
    }

    /// A piece of a generated source, which [`render`] writes out line by line.
    #[derive(Debug, Clone)]
    enum Piece {
        Product,
        /// An item under a cfg that holds only under test, by the predicate of that index.
        Gated(usize),
        /// An item under a cfg that may hold outside test.
        Ungated(usize),
        /// `cfg(test)` written where no attribute is: in a literal or a comment.
        Decoy(usize),
        /// A function with a statement under `cfg(test)`, then one with none.
        Statement,
        /// A function with an `if … else` on the condition of that index.
        CfgIf(usize),
        /// A function that keeps a `cfg!(test)` in a binding.
        CfgValue,
        Mod(Wrap, Vec<Piece>),
    }

    #[derive(Debug, Clone, Copy)]
    enum Wrap {
        Plain,
        Outer,
        Inner,
    }

    const GATING: [&str; 5] = [
        "test",
        "all(test, unix)",
        "any(unix, test)",
        "feature = \"dev\"",
        "not(not(test))",
    ];
    const UNGATING: [&str; 4] = [
        "not(test)",
        "feature = \"product\"",
        "unix",
        "not(any(test, unix))",
    ];
    const DECOYS: [&str; 10] = [
        "const D: &str = \"#[cfg(test)] fn x() {\";",
        "// #[cfg(test)]",
        "const R: &str = r#\"#[cfg(test)] }\"#; /* #![cfg(test)] */",
        r##"const Q: char = '"'; const S: &str = "#[cfg(test)] \" if cfg!(test) {";"##,
        r"const A: char = '\''; fn l<'a>(x: &'a str) -> &'a str { x } // if cfg!(test) {",
        r"/* outer /* #[cfg(test)] nested */ if cfg!(test) { */ const N: u8 = 1;",
        r###"const R2: &str = r##"#[cfg(test)] "# if cfg!(test) {"##;"###,
        r##"const B: &[u8] = b"cfg!(test) {"; const BR: &[u8] = br#"#[cfg(test)] {"#; const C: &CStr = c"if cfg!(test) {";"##,
        r#"const BC: u8 = b'"'; fn r#match() -> u8 { 1 }"#,
        r"#[cfg_attr(test, derive(Debug))] struct S;",
    ];
    /// The condition of an `if`, and whether it decides by a `cfg!` naming `test` or `dev`.
    const CFG_IFS: [(&str, bool); 6] = [
        ("cfg!(test)", true),
        ("ready && cfg!(feature = \"dev\")", true),
        ("!cfg!(not(test))", true),
        ("cfg!(any(unix, test)) || ready", true),
        ("cfg!(unix)", false),
        ("cfg!(feature = \"product\")", false),
    ];

    /// Each line of `piece`, with whether it compiles only under test, inside a parent that is
    /// `gated` or not.
    fn render(piece: &Piece, gated: bool, out: &mut Vec<(String, bool)>) {
        let mut push = |line: &str, on: bool| out.push((line.to_owned(), on));
        match piece {
            Piece::Product => {
                for line in ["fn p() -> u8 {", "    1", "}"] {
                    push(line, gated);
                }
            }
            Piece::Gated(k) => {
                push(&format!("#[cfg({})]", GATING[*k % GATING.len()]), true);
                for line in ["fn t<A, B>() {", "    assert!(true);", "}"] {
                    push(line, true);
                }
            }
            Piece::Ungated(k) => {
                push(&format!("#[cfg({})]", UNGATING[*k % UNGATING.len()]), gated);
                push("fn n() {}", gated);
            }
            Piece::Decoy(k) => push(DECOYS[*k % DECOYS.len()], gated),
            Piece::Statement => {
                push("fn s() {", gated);
                push("    #[cfg(test)]", true);
                push("    let a = 1;", true);
                push("    let b = 2;", gated);
                push("}", gated);
            }
            Piece::CfgIf(k) => {
                let (condition, decides) = CFG_IFS[*k % CFG_IFS.len()];
                let on = gated || decides;
                push("fn c() {", gated);
                push("    let ready = true;", gated);
                push(&format!("    if {condition} {{"), on);
                push("        let a = 1;", on);
                push("    } else {", on);
                push("        let b = 2;", on);
                push("    }", on);
                push("    let z = 3;", gated);
                push("}", gated);
            }
            Piece::CfgValue => {
                push("fn v() {", gated);
                push("    let t = cfg!(test);", true);
                push("    let u = t;", gated);
                push("}", gated);
            }
            Piece::Mod(wrap, inside) => {
                let on = gated || !matches!(wrap, Wrap::Plain);
                if matches!(wrap, Wrap::Outer) {
                    push("#[cfg(test)]", true);
                }
                push("mod m {", on);
                if matches!(wrap, Wrap::Inner) {
                    push("#![cfg(test)]", true);
                }
                for p in inside {
                    render(p, on, out);
                }
                out.push(("}".to_owned(), on));
            }
        }
    }

    fn pieces() -> impl Strategy<Value = Vec<Piece>> {
        let leaf = prop_oneof![
            Just(Piece::Product),
            (0..GATING.len()).prop_map(Piece::Gated),
            (0..UNGATING.len()).prop_map(Piece::Ungated),
            (0..DECOYS.len()).prop_map(Piece::Decoy),
            Just(Piece::Statement),
            (0..CFG_IFS.len()).prop_map(Piece::CfgIf),
            Just(Piece::CfgValue),
        ];
        let piece = leaf.prop_recursive(3, 24, 4, |inner| {
            (
                prop_oneof![Just(Wrap::Plain), Just(Wrap::Outer), Just(Wrap::Inner)],
                proptest::collection::vec(inner, 0..4),
            )
                .prop_map(|(wrap, inside)| Piece::Mod(wrap, inside))
        });
        proptest::collection::vec(piece, 0..6)
    }

    #[test]
    fn finds_each_module_file_a_test_or_dev_only_gate_compiles_and_the_modules_in_it() {
        let sources: BTreeMap<String, String> = [
            (
                "crates/x/src/lib.rs",
                "mod product;\n#[cfg(test)]\nmod helpers;\n#[cfg(feature = \"tripwire\")]\n\
                 #[path = \"trip/wire.rs\"]\npub(crate) mod wire;\n#[cfg(feature = \"shipped\")]\n\
                 mod shipped;\n#[cfg(test)]\nmod tests {\n    mod inner;\n}\n",
            ),
            (
                "crates/x/src/product.rs",
                "mod sub;\n#[cfg(test)]\nmod t {\n    #[path = \"x.rs\"]\n    mod y;\n}\n",
            ),
            ("crates/x/src/product/sub.rs", "fn s() {}\n"),
            ("crates/x/src/product/t/x.rs", "fn x() {}\n"),
            ("crates/x/src/helpers/mod.rs", "mod deep;\n"),
            ("crates/x/src/helpers/deep.rs", "fn d() {}\n"),
            ("crates/x/src/trip/wire.rs", "mod child;\n"),
            ("crates/x/src/trip/child.rs", "fn c() {}\n"),
            ("crates/x/src/shipped.rs", "fn s() {}\n"),
            ("crates/x/src/tests/inner.rs", "fn i() {}\n"),
        ]
        .into_iter()
        .map(|(file, text)| (file.to_owned(), text.to_owned()))
        .collect();
        let dev = |file: &str| -> Vec<String> {
            if file.starts_with("crates/x/") {
                vec!["tripwire".to_owned()]
            } else {
                Vec::new()
            }
        };
        let tripwire = Gate::DevFeature("tripwire".to_owned());
        assert_eq!(
            gated_module_files(&sources, &dev),
            BTreeMap::from(
                [
                    ("crates/x/src/helpers/deep.rs", Gate::Test),
                    ("crates/x/src/helpers/mod.rs", Gate::Test),
                    ("crates/x/src/product/t/x.rs", Gate::Test),
                    ("crates/x/src/tests/inner.rs", Gate::Test),
                    ("crates/x/src/trip/child.rs", tripwire.clone()),
                    ("crates/x/src/trip/wire.rs", tripwire),
                ]
                .map(|(file, gate)| (file.to_owned(), gate))
            )
        );
    }

    /// What may gate a module, in a generated crate, and whether it is compiled only under test
    /// or the dev-only feature `dev` there.
    const MOD_GATES: [(&str, bool); 5] = [
        ("", false),
        ("#[cfg(test)]", true),
        ("#[cfg(all(unix, feature = \"dev\"))]", true),
        ("#[cfg(feature = \"shipped\")]", false),
        ("#[cfg(not(test))]", false),
    ];

    /// A module declared out of line: its gate, an inline module around the declaration and that
    /// one's gate, whether `#[path]` names its file, whether its file is a `mod.rs`, whether it is
    /// `pub(crate)`, and the modules it declares.
    #[derive(Debug, Clone)]
    struct Module {
        gate: usize,
        wrap: Option<usize>,
        by_path: bool,
        mod_rs: bool,
        public: bool,
        children: Vec<Module>,
    }

    /// The folder `file` is in.
    fn folder_of(file: &str) -> String {
        file.rfind('/').map_or(String::new(), |slash| {
            file.get(..=slash).unwrap_or_default().to_owned()
        })
    }

    /// Writes `m`'s file and its modules' into `sources`, each compiled only under a gate into
    /// `gated`, for a module declared in `parent`, whose modules' folder is `dir`: its
    /// declaration, as `parent` holds it.
    fn lay_out(
        m: &Module,
        (parent, dir, under_gate): (&str, &str, bool),
        next: &mut usize,
        sources: &mut BTreeMap<String, String>,
        gated: &mut BTreeSet<String>,
    ) -> String {
        let id = *next;
        *next += 1;
        let (attr, on) = MOD_GATES[m.gate % MOD_GATES.len()];
        let wrap = m.wrap.map(|w| MOD_GATES[w % MOD_GATES.len()]);
        let inside = if wrap.is_some() {
            format!("w{id}/")
        } else {
            String::new()
        };
        let (file, children_dir, path_attr) = if m.by_path {
            let base = if wrap.is_some() {
                format!("{dir}{inside}")
            } else {
                folder_of(parent)
            };
            let file = format!("{base}p{id}.rs");
            let children = folder_of(&file);
            (file, children, format!("#[path = \"p{id}.rs\"]\n"))
        } else {
            let base = format!("{dir}{inside}m{id}");
            let file = if m.mod_rs {
                format!("{base}/mod.rs")
            } else {
                format!("{base}.rs")
            };
            (file, format!("{base}/"), String::new())
        };
        let here = under_gate || on || wrap.is_some_and(|(_, wrapped)| wrapped);
        if here {
            gated.insert(file.clone());
        }
        let mut text = String::from("fn f() {}\n");
        for child in &m.children {
            text.push_str(&lay_out(
                child,
                (&file, &children_dir, here),
                next,
                sources,
                gated,
            ));
        }
        sources.insert(file, text);
        let public = if m.public { "pub(crate) " } else { "" };
        let declaration = format!("{attr}\n{path_attr}{public}mod m{id};\n");
        match wrap {
            Some((wrap_attr, _)) => format!("{wrap_attr}\nmod w{id} {{\n{declaration}}}\n"),
            None => declaration,
        }
    }

    fn modules() -> impl Strategy<Value = Vec<Module>> {
        let fields = (
            0..MOD_GATES.len(),
            proptest::option::of(0..MOD_GATES.len()),
            any::<bool>(),
            any::<bool>(),
            any::<bool>(),
        );
        let leaf = fields
            .clone()
            .prop_map(|(gate, wrap, by_path, mod_rs, public)| Module {
                gate,
                wrap,
                by_path,
                mod_rs,
                public,
                children: Vec::new(),
            });
        let module = leaf.prop_recursive(3, 16, 3, move |inner| {
            (fields.clone(), proptest::collection::vec(inner, 0..3)).prop_map(
                |((gate, wrap, by_path, mod_rs, public), children)| Module {
                    gate,
                    wrap,
                    by_path,
                    mod_rs,
                    public,
                    children,
                },
            )
        });
        proptest::collection::vec(module, 0..4)
    }

    /// A literal as the source writes it, and as [`literals`] reads it.
    fn literal() -> impl Strategy<Value = (String, String)> {
        let text = "[a-z #{}()/*!\\[\\]']{0,8}";
        prop_oneof![
            (text, prop_oneof![Just(""), Just("\\\""), Just("\\\\")]).prop_map(|(t, e)| {
                let quoted = format!("\"{t}{e}\"");
                (quoted.clone(), quoted)
            }),
            (prop_oneof![Just("b"), Just("c")], text).prop_map(|(p, t)| {
                let quoted = format!("\"{t}\"");
                (format!("{p}{quoted}"), quoted)
            }),
            (
                prop_oneof![Just("r"), Just("br")],
                0..3_usize,
                "[a-z \"]{0,8}"
            )
                .prop_map(|(p, hashes, t)| {
                    let h = "#".repeat(hashes + 1);
                    let raw = format!("{p}{h}\"{t}\"{h}");
                    (raw.clone(), raw)
                }),
            prop_oneof![Just("'a'"), Just("'\"'"), Just("'\\''"), Just("b'\"'")].prop_map(|c| {
                let read = c.trim_start_matches('b').to_owned();
                (c.to_owned(), read)
            }),
        ]
    }

    /// Code, perhaps a literal as written and as read, then a gap of layout or a comment.
    type LiteralPart = (String, Option<(String, String)>, String);

    fn literal_parts() -> impl Strategy<Value = Vec<LiteralPart>> {
        let code = prop_oneof![
            Just("let x = "),
            Just("f::<'a>("),
            Just("r#match + "),
            Just("x."),
        ];
        let gap = prop_oneof![
            Just(" "),
            Just("\n"),
            Just(" /* \"no\" /* 'x' */ */ "),
            Just(" // \"no\"\n"),
        ];
        proptest::collection::vec(
            (code, proptest::option::of(literal()), gap)
                .prop_map(|(c, l, g)| (c.to_owned(), l, g.to_owned())),
            0..6,
        )
    }

    proptest! {
        /// However items, statements, literals, comments and modules nest, the spans cover the
        /// lines a cfg holding only under test is on, and no other.
        #[test]
        fn spans_exactly_the_lines_compiled_only_under_test(pieces in pieces()) {
            let mut lines = Vec::new();
            for piece in &pieces {
                render(piece, false, &mut lines);
            }
            let source: Vec<&str> = lines.iter().map(|(line, _)| line.as_str()).collect();
            let spans = cfg_test_spans(&source.join("\n"), &["dev".to_owned()]);
            let covered: Vec<bool> = (1..=lines.len())
                .map(|n| spans.iter().any(|(from, to)| (*from..=*to).contains(&n)))
                .collect();
            let gated: Vec<bool> = lines.iter().map(|(_, on)| *on).collect();
            prop_assert_eq!(covered, gated, "{}", source.join("\n"));
        }

        /// However modules declared out of line nest, gated, wrapped in inline modules, or moved
        /// by `#[path]`, the files found compiled only under a gate are those rustc would compile
        /// only under test or the dev-only feature, and no other.
        #[test]
        fn finds_exactly_the_module_files_a_gate_compiles(roots in modules()) {
            let mut sources = BTreeMap::new();
            let mut gated = BTreeSet::new();
            let mut next = 0;
            let mut lib = String::from("fn root() {}\n");
            for m in &roots {
                let root = ("crates/x/src/lib.rs", "crates/x/src/", false);
                lib.push_str(&lay_out(m, root, &mut next, &mut sources, &mut gated));
            }
            sources.insert("crates/x/src/lib.rs".to_owned(), lib);
            let found: BTreeSet<String> =
                gated_module_files(&sources, &|_| vec!["dev".to_owned()]).into_keys().collect();
            prop_assert_eq!(found, gated, "{:#?}", sources);
        }

        /// However literals of each kind sit among code and comments, the literals are each one
        /// as written, in order, and no comment's text or code is one.
        #[test]
        fn reads_each_literal_as_written_and_nothing_else(parts in literal_parts()) {
            let mut source = String::new();
            let mut expected = Vec::new();
            for (code, literal, gap) in &parts {
                source.push_str(code);
                if let Some((written, read)) = literal {
                    source.push_str(written);
                    expected.push(read.clone());
                }
                source.push_str(gap);
            }
            prop_assert_eq!(literals(&source), expected, "{}", source);
        }

        /// Whatever the source, the mask has a character for each of its characters and keeps
        /// each newline in place, so a place in one is that place in the other.
        #[test]
        fn masks_every_source_in_place(source in "[a-z#!\\[\\]\"'/*\\\\ \n{}()r]{0,60}") {
            let mask = masked(&source);
            let newlines = |chars: &[char]| -> Vec<usize> {
                chars.iter().enumerate().filter(|(_, c)| **c == '\n').map(|(i, _)| i).collect()
            };
            let chars: Vec<char> = source.chars().collect();
            prop_assert_eq!(mask.len(), chars.len());
            prop_assert_eq!(newlines(&mask), newlines(&chars));
        }
    }
}
