//! A Rust file's code as text, for the patterns `standards/signals.toml` writes against it: its
//! comments, doc comments included, taken out, each string literal as `""` and each char literal
//! as `' '`, its prefix and suffix kept. A block comment leaves a space and its newlines, so each
//! line keeps its number; a line comment leaves nothing.

use std::collections::HashMap;
use std::ops::Range;

use proc_macro2::{Delimiter, Span, TokenStream, TokenTree};

use crate::rust_source::{Lexed, group, is_punct};

/// The code text, and where in it each token the file was lexed into starts and ends.
#[derive(Debug, Default)]
pub struct Code {
    pub text: String,
    at: HashMap<usize, Range<usize>>,
}

impl Code {
    pub fn of(lexed: &Lexed) -> Self {
        let source = lexed.source();
        let mut pieces = Vec::new();
        pieces_of(lexed.tokens.clone(), source, &mut pieces);
        let mut code = Self::default();
        let mut from = 0;
        for (range, piece) in pieces {
            code.text
                .push_str(&blank(source.get(from..range.start).unwrap_or_default()));
            let start = code.text.len();
            code.text.push_str(&piece);
            code.at.insert(range.start, start..code.text.len());
            from = range.end.max(from);
        }
        code.text
            .push_str(&blank(source.get(from..).unwrap_or_default()));
        code
    }

    /// Where the token at `span` sits in the text, if it is one of the file's own.
    pub fn range(&self, span: Span) -> Option<Range<usize>> {
        self.at.get(&span.byte_range().start).cloned()
    }

    /// The line, counted from 1, that `at` in the text is on.
    pub fn line(&self, at: usize) -> usize {
        1 + self
            .text
            .get(..at)
            .unwrap_or_default()
            .bytes()
            .filter(|&b| b == b'\n')
            .count()
    }
}

/// Each token of `stream` as the code text gives it, by where it was in `source`: a doc comment
/// as a comment, a literal as above, a group as its delimiters around its tokens.
fn pieces_of(stream: TokenStream, source: &str, out: &mut Vec<(Range<usize>, String)>) {
    let tokens: Vec<TokenTree> = stream.into_iter().collect();
    let mut i = 0;
    while let Some(token) = tokens.get(i) {
        if let Some((range, next)) = doc_comment(&tokens, i) {
            let text = source.get(range.clone()).unwrap_or_default();
            out.push((range, blank(text)));
            i = next;
            continue;
        }
        match token {
            TokenTree::Group(g) => {
                let open = g.span_open().byte_range();
                let close = g.span_close().byte_range();
                let delimited = g.delimiter() != Delimiter::None;
                if delimited {
                    out.push((open.clone(), text(source, &open)));
                }
                pieces_of(g.stream(), source, out);
                if delimited {
                    out.push((close.clone(), text(source, &close)));
                }
            }
            TokenTree::Literal(l) => {
                let range = l.span().byte_range();
                out.push((range.clone(), literal(&text(source, &range))));
            }
            other => {
                let range = other.span().byte_range();
                out.push((range.clone(), text(source, &range)));
            }
        }
        i += 1;
    }
}

fn text(source: &str, range: &Range<usize>) -> String {
    source.get(range.clone()).unwrap_or_default().to_owned()
}

/// The source range of the doc comment `tokens[i]` begins, and the token past it: lexed, one is
/// `#[doc = "…"]` or `#![doc = "…"]`, its `#` and its `[…]` both spanning the comment.
pub fn doc_comment(tokens: &[TokenTree], i: usize) -> Option<(Range<usize>, usize)> {
    let Some(TokenTree::Punct(pound)) = tokens.get(i) else {
        return None;
    };
    if pound.as_char() != '#' {
        return None;
    }
    let at = i + 1 + usize::from(is_punct(tokens.get(i + 1), '!'));
    let body = group(tokens.get(at), Delimiter::Bracket)?;
    let range = pound.span().byte_range();
    (range == body.span().byte_range()).then_some((range, at + 1))
}

/// A literal as the code text gives it: a string as `""` and a char as `' '`, each with its `b`
/// or `c` prefix and its suffix, a string's newlines after it; any other as written.
fn literal(written: &str) -> String {
    let prefix: String = written
        .chars()
        .take_while(|c| matches!(c, 'b' | 'c' | 'r'))
        .collect();
    let rest = written.get(prefix.len()..).unwrap_or_default();
    let kept = prefix.trim_end_matches('r');
    if rest.starts_with('"') || rest.starts_with('#') {
        let hashes = rest.chars().take_while(|&c| c == '#').count();
        let end = written.rfind('"').map_or(written.len(), |i| i + 1 + hashes);
        let newlines = "\n".repeat(written.matches('\n').count());
        format!(
            "{kept}\"\"{newlines}{}",
            written.get(end..).unwrap_or_default()
        )
    } else if rest.starts_with('\'') {
        let end = written.rfind('\'').map_or(written.len(), |i| i + 1);
        format!("{kept}' '{}", written.get(end..).unwrap_or_default())
    } else {
        written.to_owned()
    }
}

/// Whitespace and comments as the code text gives them: a line comment as nothing, a block
/// comment as a space and its newlines.
fn blank(gap: &str) -> String {
    let mut out = String::new();
    let mut rest = gap;
    while let Some(c) = rest.chars().next() {
        if rest.starts_with("//") {
            let end = rest.find('\n').unwrap_or(rest.len());
            rest = rest.get(end..).unwrap_or_default();
        } else if rest.starts_with("/*") {
            let end = block_end(rest);
            let comment = rest.get(..end).unwrap_or_default();
            out.push(' ');
            out.push_str(&"\n".repeat(comment.matches('\n').count()));
            rest = rest.get(end..).unwrap_or_default();
        } else {
            out.push(c);
            rest = rest.get(c.len_utf8()..).unwrap_or_default();
        }
    }
    out
}

/// The length of the block comment, nested ones included, that `s` opens with.
fn block_end(s: &str) -> usize {
    let mut depth = 0usize;
    let mut i = 0;
    while let Some(two) = s.get(i..i + 2) {
        if two == "/*" {
            depth += 1;
            i += 2;
        } else if two == "*/" {
            depth = depth.saturating_sub(1);
            i += 2;
            if depth == 0 {
                return i;
            }
        } else {
            i += s
                .get(i..)
                .and_then(|r| r.chars().next())
                .map_or(1, char::len_utf8);
        }
    }
    s.len()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rust_source::tests::lexed;

    #[test]
    fn gives_code_without_comments_with_each_literal_emptied_and_each_line_kept() {
        let text = "/// doc \"x\"\n//! inner\nfn f() { // note\n    let s = \"a;\n b\"; /* c\n */ let r = r#\"x\"#;\n    let b = br\"y\"; let c = b'z'; let d = '\\n'; let n = 1u8;\n    /** block\n doc */ g(c\"q\", \"s\"suffix);\n}\n";
        let code = Code::of(&lexed(text));
        assert_eq!(
            code.text,
            "\n\nfn f() { \n    let s = \"\"\n;  \n let r = \"\";\n    let b = b\"\"; let c = b' '; let d = ' '; let n = 1u8;\n     \n g(c\"\", \"\"suffix);\n}\n"
        );
        assert_eq!(code.text.lines().count(), text.lines().count());
    }

    #[test]
    fn places_each_token_where_the_code_text_has_it() {
        let lexed = lexed("// x\nfn f() { g(\"long string\", h) }\n");
        let code = Code::of(&lexed);
        let shown: Vec<String> = crate::rust_source::flat(lexed.tokens.clone())
            .iter()
            .map(|t| {
                let at = code.range(t.span()).unwrap_or_default();
                format!(
                    "{}@{}",
                    code.text.get(at.clone()).unwrap_or("?"),
                    code.line(at.start)
                )
            })
            .collect();
        assert_eq!(shown, ["fn@2", "f@2", "g@2", "\"\"@2", ",@2", "h@2"]);
    }
}
