//! The workspace's Rust source as the rules read it: each file under crates/ lexed into tokens, as
//! rustc lexes it, and parsed by syn. A file that can't be read, lexed or parsed is a finding, and
//! no other rule reads it: a rule can't judge code it can't see.

use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr as _;

use proc_macro2::{Delimiter, Ident, Span, TokenStream, TokenTree};
use syn::ext::IdentExt as _;

use crate::finding::Finding;
use crate::tree::Tree;

/// A file's tokens, and the text they were lexed from, for what they say as written.
#[derive(Debug)]
pub struct Lexed {
    pub tokens: TokenStream,
    code: String,
}

/// A file read whole: its tokens, and the items syn parses from them.
pub struct Source {
    pub lexed: Lexed,
    pub file: syn::File,
}

// syn's own Debug comes only with a feature nothing else needs.
impl fmt::Debug for Source {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Source")
            .field("lexed", &self.lexed)
            .field("items", &self.file.items.len())
            .finish()
    }
}

/// The rust files the rules read, parsed, and why each that couldn't be wasn't.
#[derive(Debug, Default)]
pub struct Sources {
    pub parsed: BTreeMap<String, Source>,
    pub failures: Vec<Finding>,
}

impl Sources {
    /// Every `.rs` file under crates/ in `tree`. Rust source elsewhere is manifests.rs's finding.
    pub fn read(tree: &dyn Tree) -> Self {
        let mut out = Self::default();
        for path in tree.paths().iter().filter(|p| is_source(p)) {
            let Ok(Ok(text)) = tree.read(path).map(String::from_utf8) else {
                out.failures.push(Finding::new(
                    "rust.unreadable",
                    path,
                    "can't be read as UTF-8 text, so no rule reads it.",
                ));
                continue;
            };
            match Source::parse(&text) {
                Ok(source) => {
                    out.parsed.insert(path.clone(), source);
                }
                Err((line, why)) => out.failures.push(
                    Finding::new(
                        "rust.unparsed",
                        path,
                        format!(
                            "doesn't parse as Rust ({why}), so no rule reads it. Write what \
                             rustc and syn both read."
                        ),
                    )
                    .at_line(line),
                ),
            }
        }
        out
    }

    /// Whether `path` is a file the rules read, or one that failed: either way, not missing.
    pub fn holds(&self, path: &str, tree: &dyn Tree) -> bool {
        self.parsed.contains_key(path) || (is_source(path) && tree.paths().contains(path))
    }
}

fn is_source(path: &str) -> bool {
    path.starts_with("crates/")
        && std::path::Path::new(path)
            .extension()
            .is_some_and(|e| e == "rs")
}

impl Source {
    /// `text` lexed and parsed as a whole file.
    ///
    /// # Errors
    ///
    /// The line where lexing or parsing failed, and why.
    pub fn parse(text: &str) -> Result<Self, (usize, String)> {
        let lexed = Lexed::lex(text)?;
        let file = syn::parse2::<syn::File>(lexed.tokens.clone())
            .map_err(|error| (line(error.span()), error.to_string()))?;
        Ok(Self { lexed, file })
    }
}

impl Lexed {
    /// `text`'s tokens, from where rustc starts lexing it (`code_of`).
    ///
    /// # Errors
    ///
    /// The line where lexing failed, and why: an unclosed delimiter, string or comment.
    pub fn lex(text: &str) -> Result<Self, (usize, String)> {
        let code = code_of(text);
        let tokens =
            TokenStream::from_str(code).map_err(|error| (line(error.span()), error.to_string()))?;
        Ok(Self {
            tokens,
            code: code.to_owned(),
        })
    }

    /// The text the tokens were lexed from.
    pub fn source(&self) -> &str {
        &self.code
    }

    /// The text `span` covers, as written.
    pub fn text(&self, span: Span) -> &str {
        self.code.get(span.byte_range()).unwrap_or_default()
    }
}

/// The line `span` starts on, counted from 1.
pub fn line(span: Span) -> usize {
    span.start().line
}

/// Whether `ident` is `word`, written plain or raw: `r#word` names what `word` does wherever
/// `word` isn't a keyword.
pub fn is(ident: &Ident, word: &str) -> bool {
    ident.unraw() == word
}

/// Whether `token` is the punctuation `c`.
pub fn is_punct(token: Option<&TokenTree>, c: char) -> bool {
    matches!(token, Some(TokenTree::Punct(p)) if p.as_char() == c)
}

/// Whether `token` is a group in `delimiter`.
pub fn group(token: Option<&TokenTree>, delimiter: Delimiter) -> Option<&proc_macro2::Group> {
    match token {
        Some(TokenTree::Group(g)) if g.delimiter() == delimiter => Some(g),
        _ => None,
    }
}

/// `stream`'s tokens, each group's in place of the group: idents, punctuation and literals, in
/// order.
pub fn flat(stream: TokenStream) -> Vec<TokenTree> {
    let mut out = Vec::new();
    for token in stream {
        match token {
            TokenTree::Group(g) => out.extend(flat(g.stream())),
            other => out.push(other),
        }
    }
    out
}

/// The value of `token` if it is a string literal, plain or raw.
pub fn string(token: Option<&TokenTree>) -> Option<String> {
    match token {
        Some(TokenTree::Literal(literal)) => match syn::Lit::new(literal.clone()) {
            syn::Lit::Str(s) => Some(s.value()),
            _ => None,
        },
        _ => None,
    }
}

/// `text` from where rustc starts lexing it: past a byte order mark, then past a first line that
/// starts `#!`, unless the next token is `[`, which makes it an inner attribute. The `\n` ending
/// that line stays, so each line keeps its number. As syn's `parse_file` reads it.
fn code_of(text: &str) -> &str {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let Some(rest) = text.strip_prefix("#!") else {
        return text;
    };
    if past_trivia(rest).starts_with('[') {
        return text;
    }
    text.find('\n')
        .and_then(|i| text.get(i..))
        .unwrap_or_default()
}

/// `s` past whitespace and comments that are no doc comment, which is a token.
fn past_trivia(mut s: &str) -> &str {
    loop {
        s = s.trim_start_matches(|c: char| c.is_whitespace() || c == '\u{200e}' || c == '\u{200f}');
        let doc_line = s.starts_with("///") && !s.starts_with("////") || s.starts_with("//!");
        let doc_block = s.starts_with("/**") && !s.starts_with("/***") && !s.starts_with("/**/")
            || s.starts_with("/*!");
        if s.starts_with("//") && !doc_line {
            s = s.find('\n').and_then(|i| s.get(i..)).unwrap_or_default();
        } else if s.starts_with("/*") && !doc_block {
            match block_comment_end(s) {
                Some(end) => s = s.get(end..).unwrap_or_default(),
                None => return s,
            }
        } else {
            return s;
        }
    }
}

/// The byte just past the block comment, nested ones included, that `s` opens with.
fn block_comment_end(s: &str) -> Option<usize> {
    let mut depth = 0usize;
    let mut chars = s.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        let next = chars.peek().map(|&(_, n)| n);
        if c == '/' && next == Some('*') {
            depth += 1;
            chars.next();
        } else if c == '*' && next == Some('/') {
            depth -= 1;
            chars.next();
            if depth == 0 {
                return Some(i + 2);
            }
        }
    }
    None
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::tree::MemTree;

    /// `text` lexed, for a rule's test: a fragment needn't parse as a file.
    pub(crate) fn lexed(text: &str) -> Lexed {
        Lexed::lex(text).unwrap_or_else(|(line, why)| Lexed {
            tokens: TokenStream::new(),
            code: format!("line {line}: {why}"),
        })
    }

    fn rules(files: &[(&str, &str)]) -> Vec<String> {
        let tree: MemTree = files.iter().copied().collect();
        let read = Sources::read(&tree);
        let mut out: Vec<String> = read
            .failures
            .iter()
            .map(|f| format!("{} {}:{}", f.rule, f.file, f.line.unwrap_or(0)))
            .collect();
        out.extend(read.parsed.keys().map(|p| format!("parsed {p}")));
        out
    }

    #[test]
    fn parses_each_crates_rust_file_and_names_one_it_cant() {
        assert_eq!(
            rules(&[
                ("crates/a/src/lib.rs", "pub fn f() {}\n"),
                ("crates/a/src/b.rs", "fn f() {\n  let x = ;\n}\n"),
                ("crates/a/src/c.rs", "fn f() {\n\n"),
                ("crates/a/src/d.rs", "fn f() {}\nlet x = 1;\n"),
                ("scripts/a.rs", "not rust"),
                ("crates/a/notes.txt", "not rust"),
            ]),
            [
                "rust.unparsed crates/a/src/b.rs:2",
                "rust.unparsed crates/a/src/c.rs:1",
                "rust.unparsed crates/a/src/d.rs:2",
                "parsed crates/a/src/lib.rs",
            ]
        );
        let tree: MemTree = [("crates/a/src/e.rs", &b"\xff"[..])].into_iter().collect();
        assert_eq!(
            Sources::read(&tree)
                .failures
                .iter()
                .map(|f| f.rule)
                .collect::<Vec<_>>(),
            ["rust.unreadable"]
        );
    }

    #[test]
    fn starts_past_a_byte_order_mark_and_a_shebang_line_but_not_an_inner_attribute() {
        for (text, code) in [
            ("\u{feff}fn f() {}", "fn f() {}"),
            ("#!/usr/bin/env run\nfn f() {}", "\nfn f() {}"),
            ("#!/usr/bin/env run", ""),
            ("#![no_std]\nfn f() {}", "#![no_std]\nfn f() {}"),
            (
                "#! // c\n /* d /* e */ */ [no_std]",
                "#! // c\n /* d /* e */ */ [no_std]",
            ),
            ("#! /// doc\n[no_std]\nfn f() {}", "\n[no_std]\nfn f() {}"),
            ("#! /** doc */ [x]\n", "\n"),
            ("#! /*", ""),
        ] {
            assert_eq!(code_of(text), code, "{text:?}");
        }
        let after = Source::parse("#!/usr/bin/env run\n\nfn f() {}\n")
            .map(|s| s.lexed.tokens.into_iter().next().map(|t| line(t.span())));
        assert_eq!(after, Ok(Some(3)));
    }

    #[test]
    fn refuses_frontmatter_which_rustc_would_skip_once_stable() {
        let text = "---\n[package]\nedition = \"2024\"\n---\nfn main() {}\n";
        assert!(
            Source::parse(text).is_err(),
            "frontmatter must fail the parse, not be read as code"
        );
        assert!(Source::parse(&format!("#!/usr/bin/env cargo\n{text}")).is_err());
    }

    #[test]
    fn names_a_file_with_frontmatter_unparsed_whether_or_not_a_shebang_precedes_it() {
        let frontmatter = "---\n[package]\nedition = \"2024\"\n---\nfn main() {}\n";
        assert_eq!(
            rules(&[
                ("crates/a/src/bare.rs", frontmatter),
                (
                    "crates/a/src/shebang.rs",
                    &format!("#!/usr/bin/env cargo\n{frontmatter}")
                ),
                ("crates/a/src/plain.rs", "fn main() {}\n"),
            ]),
            [
                "rust.unparsed crates/a/src/bare.rs:1",
                "rust.unparsed crates/a/src/shebang.rs:2",
                "parsed crates/a/src/plain.rs",
            ]
        );
    }

    #[test]
    fn reads_raw_identifiers_as_their_names_and_strings_as_their_values() {
        let tokens: Vec<TokenTree> = lexed(r#"r#allow allow r#é é r"a\n" "b\n" b"c" 1"#)
            .tokens
            .into_iter()
            .collect();
        let idents: Vec<bool> = tokens
            .iter()
            .filter_map(|t| match t {
                TokenTree::Ident(i) => Some(is(i, "allow")),
                _ => None,
            })
            .collect();
        assert_eq!(idents, [true, true, false, false]);
        let strings: Vec<_> = tokens.iter().map(|t| string(Some(t))).collect();
        assert_eq!(
            strings.get(4..),
            Some(&[Some(r"a\n".to_owned()), Some("b\n".to_owned()), None, None][..])
        );
    }
}
