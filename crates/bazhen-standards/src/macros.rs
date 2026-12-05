//! A file outside `MACRO_MODULES` defines no macro: clippy doesn't lint inside one, so a macro can
//! hide what it would flag. Read from tokens, so a macro defined inside another's body counts.

use proc_macro2::{TokenStream, TokenTree};

use crate::finding::Finding;
use crate::lists::Reasons;
use crate::rust_source::{Lexed, Sources, is, is_punct, line};
use crate::tree::Tree;

pub fn failures(tree: &dyn Tree, sources: &Sources, macro_modules: &Reasons) -> Vec<Finding> {
    let mut out: Vec<Finding> = sources
        .parsed
        .iter()
        .filter(|(path, _)| !macro_modules.contains_key(*path))
        .flat_map(|(path, source)| file_failures(path, &source.lexed))
        .collect();
    for file in macro_modules.keys().filter(|f| !sources.holds(f, tree)) {
        out.push(Finding::new(
            "macros.listed-missing",
            "standards/crates.toml",
            format!("MACRO_MODULES lists missing {file}."),
        ));
    }
    out
}

/// Each `macro_rules!` in `file`, at its line.
pub fn file_failures(file: &str, lexed: &Lexed) -> Vec<Finding> {
    let mut lines = Vec::new();
    definitions(lexed.tokens.clone(), &mut lines);
    lines
        .into_iter()
        .map(|at| {
            Finding::new(
                "macros.defines-macro",
                file,
                "defines a macro, inside which clippy doesn't lint, so a macro can hide what it \
                 would flag. Write the code out, or list the module in MACRO_MODULES in \
                 standards/crates.toml with why (docs/standards/rust.md § Lints).",
            )
            .at_line(at)
        })
        .collect()
}

fn definitions(stream: TokenStream, out: &mut Vec<usize>) {
    let tokens: Vec<TokenTree> = stream.into_iter().collect();
    for (i, token) in tokens.iter().enumerate() {
        match token {
            TokenTree::Ident(name)
                if is(name, "macro_rules") && is_punct(tokens.get(i + 1), '!') =>
            {
                out.push(line(name.span()));
            }
            TokenTree::Group(g) => definitions(g.stream(), out),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rust_source::tests::lexed;
    use crate::tree::MemTree;

    fn lines(text: &str) -> Vec<usize> {
        file_failures("crates/a/src/lib.rs", &lexed(text))
            .iter()
            .filter_map(|f| f.line)
            .collect()
    }

    #[test]
    fn names_each_macro_defined_however_it_is_written_and_nothing_quoted() {
        let text = "// macro_rules! in a comment\nlet s = \"macro_rules!\";\nmacro_rules! a { () => {} }\nfn f() {\n    r#macro_rules ! b { () => {} }\n    m! { macro_rules! c {} }\n}\nlet t = macro_rules;\n";
        assert_eq!(lines(text), [3, 5, 6]);
    }

    #[test]
    fn takes_a_listed_module_and_names_a_listed_one_thats_gone() {
        let tree: MemTree = [
            ("crates/a/src/lib.rs", "macro_rules! a { () => {} }\n"),
            ("crates/a/src/b.rs", "macro_rules! b { () => {} }\n"),
        ]
        .into_iter()
        .collect();
        let listed: Reasons = [
            ("crates/a/src/lib.rs", "why"),
            ("crates/a/src/gone.rs", "why"),
        ]
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .into();
        let found = failures(&tree, &Sources::read(&tree), &listed);
        assert_eq!(
            found.iter().map(ToString::to_string).collect::<Vec<_>>(),
            [
                "crates/a/src/b.rs:1: defines a macro, inside which clippy doesn't lint, so a \
                 macro can hide what it would flag. Write the code out, or list the module in \
                 MACRO_MODULES in standards/crates.toml with why (docs/standards/rust.md § Lints).",
                "standards/crates.toml: MACRO_MODULES lists missing crates/a/src/gone.rs.",
            ]
        );
    }
}
