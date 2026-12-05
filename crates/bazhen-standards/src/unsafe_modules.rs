//! An unsafe module's `#![expect(unsafe_code)]` covers only its own file: it is no crate root,
//! whose would cover the whole crate, and declares no child module, which it would cover too.

use proc_macro2::{Delimiter, TokenStream, TokenTree};

use crate::finding::Finding;
use crate::lists::Reasons;
use crate::rust_source::{Lexed, Sources, group, is_punct, line};
use crate::tree::Tree;

const LIST: &str = "standards/crates.toml";

pub fn failures(tree: &dyn Tree, sources: &Sources, unsafe_modules: &Reasons) -> Vec<Finding> {
    let mut out = Vec::new();
    for file in unsafe_modules.keys() {
        if let Some(source) = sources.parsed.get(file) {
            out.extend(file_failures(file, &source.lexed));
        } else if !sources.holds(file, tree) {
            out.push(Finding::new(
                "unsafe-modules.listed-missing",
                LIST,
                format!("UNSAFE_MODULES lists missing {file}."),
            ));
        }
    }
    out
}

/// Whether `path` is a crate root: its lib, a bin or a build script.
fn is_crate_root(path: &str) -> bool {
    let Some(rest) = path.strip_prefix("crates/") else {
        return false;
    };
    let Some((name, within)) = rest.split_once('/') else {
        return false;
    };
    !name.is_empty()
        && (matches!(within, "src/lib.rs" | "src/main.rs" | "build.rs")
            || within
                .strip_prefix("src/bin/")
                .is_some_and(|b| !b.is_empty()))
}

/// Why the unsafe module `file` could let its `unsafe` reach past its own code.
pub fn file_failures(file: &str, lexed: &Lexed) -> Vec<Finding> {
    let mut out = Vec::new();
    if is_crate_root(file) {
        out.push(Finding::new(
            "unsafe-modules.crate-root",
            file,
            "is a crate root, so its #![expect(unsafe_code)] would cover the whole crate. Keep the \
             unsafe code in a module of its own (docs/standards/rust.md § Unsafe).",
        ));
    }
    let mut children = Vec::new();
    modules(lexed.tokens.clone(), &mut children);
    for (at, declared) in children {
        out.push(
            Finding::new(
                "unsafe-modules.child-module",
                file,
                format!(
                    "`{declared}` declares a child module, which its #![expect(unsafe_code)] \
                     would cover too. An unsafe module has no child modules \
                     (docs/standards/rust.md § Unsafe)."
                ),
            )
            .at_line(at),
        );
    }
    out
}

/// Each `mod name;` and `mod name { … }` in `stream`, a macro's body's included.
fn modules(stream: TokenStream, out: &mut Vec<(usize, String)>) {
    let tokens: Vec<TokenTree> = stream.into_iter().collect();
    for (i, token) in tokens.iter().enumerate() {
        match token {
            TokenTree::Ident(kw) if *kw == "mod" => {
                if let Some(TokenTree::Ident(name)) = tokens.get(i + 1) {
                    if is_punct(tokens.get(i + 2), ';') {
                        out.push((line(kw.span()), format!("mod {name};")));
                    } else if group(tokens.get(i + 2), Delimiter::Brace).is_some() {
                        out.push((line(kw.span()), format!("mod {name} {{")));
                    }
                }
            }
            TokenTree::Group(g) => modules(g.stream(), out),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rust_source::tests::lexed;
    use crate::tree::MemTree;

    fn rules(file: &str, text: &str) -> Vec<String> {
        file_failures(file, &lexed(text))
            .iter()
            .map(|f| format!("{} {}", f.rule, f.line.unwrap_or(0)))
            .collect()
    }

    #[test]
    fn refuses_a_crate_root_of_any_kind() {
        for root in [
            "crates/a/src/lib.rs",
            "crates/a/src/main.rs",
            "crates/a/src/bin/b.rs",
            "crates/a/build.rs",
        ] {
            assert_eq!(rules(root, ""), ["unsafe-modules.crate-root 0"], "{root}");
        }
        assert_eq!(rules("crates/a/src/sys.rs", ""), Vec::<String>::new());
        assert_eq!(rules("crates/a/src/bin/x/y.rs", "").len(), 1);
    }

    #[test]
    fn refuses_each_child_module_however_declared_and_nothing_quoted() {
        let text = "// mod a;\nconst S: &str = \"mod b;\";\nmod c;\npub(crate) mod d {\n}\nfn f() {\n    m! { mod e; }\n}\nlet r#mod = 1;\nuse x::mod_f;\n";
        assert_eq!(
            rules("crates/a/src/sys.rs", text),
            [
                "unsafe-modules.child-module 3",
                "unsafe-modules.child-module 4",
                "unsafe-modules.child-module 7"
            ]
        );
    }

    #[test]
    fn names_a_listed_module_thats_gone_and_leaves_one_that_doesnt_parse() {
        let tree: MemTree = [
            ("crates/a/src/sys.rs", "mod x;\n"),
            ("crates/a/src/bad.rs", "fn (\n"),
        ]
        .into_iter()
        .collect();
        let listed: Reasons = [
            "crates/a/src/sys.rs",
            "crates/a/src/bad.rs",
            "crates/a/src/gone.rs",
        ]
        .map(|k| (k.to_owned(), "why".to_owned()))
        .into();
        let found = failures(&tree, &Sources::read(&tree), &listed);
        assert_eq!(
            found.iter().map(ToString::to_string).collect::<Vec<_>>(),
            [
                "standards/crates.toml: UNSAFE_MODULES lists missing crates/a/src/gone.rs.",
                "crates/a/src/sys.rs:1: `mod x;` declares a child module, which its \
                 #![expect(unsafe_code)] would cover too. An unsafe module has no child modules \
                 (docs/standards/rust.md § Unsafe).",
            ]
        );
    }
}
