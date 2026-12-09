//! No function body is longer than clippy's `too_many_lines` allows, counted as clippy counts it
//! but reading what each token is as rustc does. Clippy reads source text, and takes a `/*` inside
//! a string for the start of a block comment: it stops counting at it, so a function of any length
//! passes. Lines with code in the body count; comments, blank lines and lines of only the body's
//! own braces don't.

use std::collections::BTreeSet;

use proc_macro2::{Ident, TokenStream, TokenTree};
use quote::ToTokens as _;
use syn::visit::{self, Visit};

use crate::finding::Finding;
use crate::rust_source::{Lexed, Source, Sources, line};
use crate::tree::Tree;

const CLIPPY_CONFIG: &str = "clippy.toml";
const THRESHOLD_KEY: &str = "too-many-lines-threshold";
/// What clippy allows where `clippy.toml` doesn't say.
const CLIPPY_DEFAULT: usize = 100;

pub fn failures(tree: &dyn Tree, sources: &Sources) -> Vec<Finding> {
    let limit = threshold(tree);
    sources
        .parsed
        .iter()
        .flat_map(|(path, source)| file_failures(path, source, limit))
        .collect()
}

/// The longest body clippy lets pass: `clippy.toml`'s `too-many-lines-threshold`, or its default.
fn threshold(tree: &dyn Tree) -> usize {
    tree.read(CLIPPY_CONFIG)
        .ok()
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .and_then(|text| text.parse::<toml::Table>().ok())
        .and_then(|table| table.get(THRESHOLD_KEY)?.as_integer())
        .and_then(|n| usize::try_from(n).ok())
        .unwrap_or(CLIPPY_DEFAULT)
}

/// The functions of `source` whose bodies have more than `limit` lines of code.
pub fn file_failures(file: &str, source: &Source, limit: usize) -> Vec<Finding> {
    let mut fns = Fns {
        file,
        lexed: &source.lexed,
        limit,
        out: Vec::new(),
    };
    fns.visit_file(&source.file);
    fns.out
}

struct Fns<'a> {
    file: &'a str,
    lexed: &'a Lexed,
    limit: usize,
    out: Vec<Finding>,
}

impl Fns<'_> {
    fn check(&mut self, name: &Ident, body: &syn::Block) {
        let lines = self.code_lines(body);
        if lines > self.limit {
            self.out.push(
                Finding::new(
                    "rust.fn-length",
                    self.file,
                    format!(
                        "`{name}` has {lines} lines of code, past the {} clippy's too_many_lines \
                         allows. This rule counts them as clippy does, but reads a string as \
                         rustc does: clippy takes a \"/*\" inside one for a block comment and \
                         stops counting there, so it can pass a function this long. Split it \
                         into steps with names of their own (docs/standards/rust.md § Lints).",
                        self.limit
                    ),
                )
                .at_line(line(name.span())),
            );
        }
    }

    /// The lines of `body` that hold a token, but not its own braces, a comment or a blank line.
    fn code_lines(&self, body: &syn::Block) -> usize {
        let mut lines = BTreeSet::new();
        if let Some(TokenTree::Group(braces)) = body.to_token_stream().into_iter().next() {
            self.collect(braces.stream(), &mut lines);
        }
        let source: Vec<&str> = self.lexed.source().lines().collect();
        lines
            .into_iter()
            .filter(|n| {
                source
                    .get(n - 1)
                    .is_some_and(|text| !text.trim().is_empty())
            })
            .count()
    }

    fn collect(&self, stream: TokenStream, lines: &mut BTreeSet<usize>) {
        for token in stream {
            let span = token.span();
            if self.is_comment(&token) {
                continue;
            }
            match &token {
                TokenTree::Group(group) => {
                    lines.insert(line(group.span_open()));
                    lines.insert(group.span_close().end().line);
                    self.collect(group.stream(), lines);
                }
                _ => lines.extend(line(span)..=span.end().line),
            }
        }
    }

    /// Whether `token` is what a doc comment became: tokens whose text is the comment's.
    fn is_comment(&self, token: &TokenTree) -> bool {
        let text = self.lexed.text(token.span());
        text.starts_with("//") || text.starts_with("/*")
    }
}

impl<'ast> Visit<'ast> for Fns<'_> {
    fn visit_item_fn(&mut self, item: &'ast syn::ItemFn) {
        self.check(&item.sig.ident, &item.block);
        visit::visit_item_fn(self, item);
    }

    fn visit_impl_item_fn(&mut self, item: &'ast syn::ImplItemFn) {
        self.check(&item.sig.ident, &item.block);
        visit::visit_impl_item_fn(self, item);
    }

    fn visit_trait_item_fn(&mut self, item: &'ast syn::TraitItemFn) {
        if let Some(block) = &item.default {
            self.check(&item.sig.ident, block);
        }
        visit::visit_trait_item_fn(self, item);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::MemTree;

    fn found(text: &str, limit: usize) -> Vec<String> {
        let source = Source::parse(text).unwrap_or_else(|(line, why)| {
            panic!("the test's source doesn't parse, at {line}: {why}")
        });
        file_failures("crates/a/src/b.rs", &source, limit)
            .iter()
            .map(|f| {
                let lines = f.message.split(' ').nth(2).unwrap_or_default();
                format!("{} {lines} at {}", f.rule, f.line.unwrap_or(0))
            })
            .collect()
    }

    fn code(n: usize) -> String {
        "    step();\n".repeat(n)
    }

    #[test]
    fn counts_the_lines_of_code_in_a_body_and_fails_one_past_the_limit() {
        for (lines, want) in [(3, false), (4, true)] {
            let text = format!("fn f() {{\n{}}}\n", code(lines));
            let got = found(&text, 3);
            assert_eq!(!got.is_empty(), want, "{lines} lines: {got:?}");
        }
        assert_eq!(
            found(&format!("\n\nfn long() {{\n{}}}\n", code(4)), 3),
            ["rust.fn-length 4 at 3"]
        );
    }

    #[test]
    fn counts_the_lines_after_a_slash_star_in_a_string_which_clippy_doesnt() {
        let text = format!(
            "fn f() {{\n    let glob = \"crates/*.rs\";\n{}}}\n",
            code(3)
        );
        assert_eq!(found(&text, 3), ["rust.fn-length 4 at 1"]);
        let char_text = format!(
            "fn f() {{\n    let c = '/'; let g = \"/*\";\n{}}}\n",
            code(3)
        );
        assert_eq!(found(&char_text, 3), ["rust.fn-length 4 at 1"]);
    }

    #[test]
    fn doesnt_count_comments_blank_lines_or_the_bodys_own_braces() {
        let text = format!(
            "fn f() {{\n\n    // a comment\n{}\n    /* a block\n       comment */\n    /// a doc comment\n    step();\n}}\n",
            code(2)
        );
        assert_eq!(found(&text, 3), Vec::<String>::new());
        assert_eq!(found(&text, 2), ["rust.fn-length 3 at 1"]);
        assert_eq!(
            found("fn f() { a(); b(); }\n", 0),
            ["rust.fn-length 1 at 1"]
        );
    }

    #[test]
    fn counts_a_line_of_code_with_a_comment_after_it_and_a_line_of_only_an_inner_brace() {
        let text = "fn f() {\n    if x {\n        a(); // why\n    }\n    /* c */ b();\n}\n";
        assert_eq!(found(text, 3), ["rust.fn-length 4 at 1"]);
    }

    #[test]
    fn counts_the_lines_of_a_string_that_spans_lines_but_not_its_blank_ones() {
        let text = "fn f() {\n    let s = \"a\n\n    b\n    // c\";\n}\n";
        assert_eq!(found(text, 3), Vec::<String>::new());
        assert_eq!(found(text, 2), ["rust.fn-length 3 at 1"]);
    }

    #[test]
    fn counts_each_method_default_method_and_nested_fn_by_its_own_body() {
        let text = format!(
            "impl A {{\n    fn m() {{\n{}    }}\n}}\ntrait T {{\n    fn d() {{\n{}    }}\n    fn n();\n}}\nfn outer() {{\n    fn inner() {{\n{}    }}\n{}}}\n",
            code(4),
            code(4),
            code(4),
            code(1)
        );
        assert_eq!(
            found(&text, 3),
            [
                "rust.fn-length 4 at 2",
                "rust.fn-length 4 at 10",
                "rust.fn-length 7 at 18",
                "rust.fn-length 4 at 19",
            ]
        );
    }

    #[test]
    fn reads_the_limit_from_clippys_config_and_defaults_it_to_clippys() {
        let text = format!("fn f() {{\n{}}}\n", code(101));
        let at_default = failures_in("", &text);
        assert_eq!(at_default, ["rust.fn-length 101 at 1"]);
        let fits = format!("fn f() {{\n{}}}\n", code(100));
        assert_eq!(failures_in("", &fits), Vec::<String>::new());
        assert_eq!(
            failures_in("too-many-lines-threshold = 50\n", &fits),
            ["rust.fn-length 100 at 1"]
        );
        assert_eq!(
            failures_in("too-many-lines-threshold = 101\n", &text),
            Vec::<String>::new()
        );
    }

    fn failures_in(config: &str, text: &str) -> Vec<String> {
        let tree: MemTree = [("clippy.toml", config), ("crates/a/src/b.rs", text)]
            .into_iter()
            .collect();
        failures(&tree, &Sources::read(&tree))
            .iter()
            .map(|f| {
                let lines = f.message.split(' ').nth(2).unwrap_or_default();
                format!("{} {lines} at {}", f.rule, f.line.unwrap_or(0))
            })
            .collect()
    }
}
