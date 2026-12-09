//! What of the workspace's Rust only its tests compile: a module declared under `#[cfg(test)]`,
//! with every module in it, and in any file an item or field under `#[cfg(test)]`. The rules on
//! product code read neither.

use std::collections::BTreeSet;

use proc_macro2::{Delimiter, Group, Spacing, TokenStream, TokenTree};
use syn::ext::IdentExt as _;

use crate::rust_source::{Sources, group, is, is_punct};

/// The files among `sources` that hold a module only tests compile: one declared under
/// `#[cfg(test)]`, or inside an inline module that is, and every module declared in it.
pub fn test_only_files(sources: &Sources) -> BTreeSet<String> {
    let mut modules = Vec::new();
    for (file, source) in &sources.parsed {
        declared(
            source.lexed.tokens.clone(),
            &module_dir(file),
            false,
            &mut modules,
        );
    }
    sources
        .parsed
        .keys()
        .filter(|path| {
            modules.iter().any(|module| {
                path.strip_prefix(module.as_str())
                    .is_some_and(|rest| rest == ".rs" || rest.starts_with('/'))
            })
        })
        .cloned()
        .collect()
}

/// Where the modules `file` declares live: beside it for a crate root or a `mod.rs`, in the
/// folder named for it otherwise. A bin's root, `src/bin/x.rs`, holds its modules beside it, so
/// one it declares is looked for in `x/`, and missed: read as product code, never the reverse.
fn module_dir(file: &str) -> String {
    let (dir, name) = file.rsplit_once('/').unwrap_or(("", file));
    if matches!(name, "lib.rs" | "main.rs" | "mod.rs") {
        format!("{dir}/")
    } else {
        format!("{}/", file.strip_suffix(".rs").unwrap_or(file))
    }
}

/// Each module declared `mod name;` in `stream`, at `at`, that only tests compile: under
/// `#[cfg(test)]`, or anywhere inside a module that is, when `under_test`.
fn declared(stream: TokenStream, at: &str, under_test: bool, out: &mut Vec<String>) {
    let tokens: Vec<TokenTree> = stream.into_iter().collect();
    let mut gated = false;
    let mut i = 0;
    while let Some(token) = tokens.get(i) {
        if let Some(test) = outer_attribute(&tokens, i) {
            gated |= test;
            i += 2;
            continue;
        }
        match token {
            TokenTree::Ident(kw) if *kw == "mod" => {
                if let Some(TokenTree::Ident(name)) = tokens.get(i + 1) {
                    let path = format!("{at}{}", name.unraw());
                    let test = under_test || gated;
                    if is_punct(tokens.get(i + 2), ';') {
                        if test {
                            out.push(path);
                        }
                    } else if let Some(body) = group(tokens.get(i + 2), Delimiter::Brace) {
                        declared(body.stream(), &format!("{path}/"), test, out);
                    }
                    gated = false;
                    i += 3;
                    continue;
                }
            }
            TokenTree::Punct(p) if p.as_char() == ';' => gated = false,
            TokenTree::Group(g) if g.delimiter() == Delimiter::Brace => gated = false,
            _ => {}
        }
        i += 1;
    }
}

/// Whether `tokens[i]` begins an outer attribute, `#[…]`, and if so whether it is `#[cfg(test)]`.
fn outer_attribute(tokens: &[TokenTree], i: usize) -> Option<bool> {
    if !is_punct(tokens.get(i), '#') {
        return None;
    }
    let body = group(tokens.get(i + 1), Delimiter::Bracket)?;
    let parts: Vec<TokenTree> = body.stream().into_iter().collect();
    let cfg_test = match parts.as_slice() {
        [TokenTree::Ident(cfg), TokenTree::Group(args)] => {
            let args: Vec<TokenTree> = args.stream().into_iter().collect();
            is(cfg, "cfg")
                && args.len() == 1
                && matches!(args.first(), Some(TokenTree::Ident(test)) if is(test, "test"))
        }
        _ => false,
    };
    Some(cfg_test)
}

/// `stream` without what only tests compile: each item, field, variant or element under
/// `#[cfg(test)]`, its attributes before and after with it, in every group. The tokens kept keep their spans, so
/// their lines.
pub fn product(stream: TokenStream) -> TokenStream {
    product_in(stream, Delimiter::None, false)
}

/// `stream`, the contents of a group in `delimiter`, without what only tests compile. `types`:
/// the group is where types are written, so a `<` in it opens a generic.
fn product_in(stream: TokenStream, delimiter: Delimiter, types: bool) -> TokenStream {
    let tokens: Vec<TokenTree> = stream.into_iter().collect();
    let list = matches!(delimiter, Delimiter::Parenthesis | Delimiter::Bracket);
    let mut out = Vec::new();
    // Where in `out` the outer attributes just before `i` start.
    let mut attributes: Option<usize> = None;
    let mut i = 0;
    while let Some(token) = tokens.get(i) {
        match outer_attribute(&tokens, i) {
            Some(true) => {
                if let Some(start) = attributes.take() {
                    out.truncate(start);
                }
                i = test_item_end(&tokens, i + 2, list, types);
                continue;
            }
            Some(false) => {
                attributes.get_or_insert(out.len());
            }
            // The attribute's `[…]` continues the run its `#` began.
            None if i > 0 && outer_attribute(&tokens, i - 1).is_some() => {}
            None => attributes = None,
        }
        out.push(match token {
            TokenTree::Group(g) => {
                let inner = types || writes_types(&tokens, i);
                let mut kept =
                    Group::new(g.delimiter(), product_in(g.stream(), g.delimiter(), inner));
                kept.set_span(g.span());
                TokenTree::Group(kept)
            }
            other => other.clone(),
        });
        i += 1;
    }
    out.into_iter().collect()
}

/// Whether the group at `tokens[at]` is where types are written: the body of a `struct`, `enum` or
/// `union`, the fields of a tuple struct, or a function's parameters. Back to the item's start
/// (the last `;` or `{…}`), the keyword names it, and a function's body is no parameter list.
fn writes_types(tokens: &[TokenTree], at: usize) -> bool {
    let Some(TokenTree::Group(group)) = tokens.get(at) else {
        return false;
    };
    let mut first_paren = true;
    // How deep in a generic's `<…>`, which may hold groups of its own (`Fn()`, `{1}`), going back.
    let mut angles = 0usize;
    for (k, token) in tokens
        .get(..at)
        .unwrap_or_default()
        .iter()
        .enumerate()
        .rev()
    {
        let before = k.checked_sub(1).and_then(|b| tokens.get(b));
        match token {
            TokenTree::Punct(p)
                if p.as_char() == '>' && !is_punct(before, '-') && !is_punct(before, '=') =>
            {
                angles += 1;
            }
            TokenTree::Punct(p) if p.as_char() == '<' && angles > 0 => angles -= 1,
            _ if angles > 0 => {}
            TokenTree::Punct(p) if p.as_char() == ';' => return false,
            TokenTree::Group(g) if g.delimiter() == Delimiter::Brace => return false,
            TokenTree::Group(g) if g.delimiter() == Delimiter::Parenthesis => first_paren = false,
            TokenTree::Ident(word) => match word.to_string().as_str() {
                "struct" => {
                    return matches!(group.delimiter(), Delimiter::Brace | Delimiter::Parenthesis);
                }
                "enum" => return group.delimiter() == Delimiter::Brace,
                // `union` is a keyword only before the name it declares: `if union > 0` is a variable.
                "union" if matches!(tokens.get(k + 1), Some(TokenTree::Ident(_))) => {
                    return group.delimiter() == Delimiter::Brace;
                }
                "fn" => return group.delimiter() == Delimiter::Parenthesis && first_paren,
                _ => {}
            },
            _ => {}
        }
    }
    false
}

/// Where what starts at `from`, past any more attributes, ends. An element of a list, in `(…)`
/// or `[…]` when `list`, or a field, variant or bare expression (`is_element`), ends just past
/// its `,` or `;`, or at the group's end; a `,` inside a type's `<…>` is the type's. An item ends
/// just past its first `;` or `{ … }`.
fn test_item_end(tokens: &[TokenTree], from: usize, list: bool, types: bool) -> usize {
    let mut start = from;
    while outer_attribute(tokens, start).is_some() {
        start += 2;
    }
    let element = list || is_element(tokens.get(start..).unwrap_or_default());
    let to_semicolon = ends_at_semicolon(tokens.get(start..).unwrap_or_default());
    let mut angles = 0usize;
    let mut previous: Option<&TokenTree> = None;
    let mut i = start;
    while let Some(token) = tokens.get(i) {
        i += 1;
        match token {
            TokenTree::Punct(p)
                if element
                    && p.as_char() == '<'
                    && (types || turbofish(tokens, i - 1) || starts_operand(previous)) =>
            {
                angles += 1;
            }
            TokenTree::Punct(p)
                if element
                    && p.as_char() == '>'
                    && !is_punct(previous, '-')
                    && !is_punct(previous, '=') =>
            {
                angles = angles.saturating_sub(1);
            }
            TokenTree::Punct(p) if element && angles == 0 && p.as_char() == ',' => break,
            TokenTree::Punct(p) if p.as_char() == ';' => break,
            TokenTree::Group(g)
                if !element && !to_semicolon && g.delimiter() == Delimiter::Brace =>
            {
                break;
            }
            _ => {}
        }
        previous = Some(token);
    }
    i
}

/// Whether what comes just after `previous`, the token before it, starts an operand rather than
/// follows one: a `<` there opens a qualified path (`<T as Trait<u8, u8>>::f()`), where after an
/// operand it compares. A `<` after another `<` is half of a shift.
fn starts_operand(previous: Option<&TokenTree>) -> bool {
    match previous {
        None => true,
        Some(TokenTree::Punct(p)) => p.as_char() != '<',
        Some(_) => false,
    }
}

/// Whether the `<` at `tokens[at]` follows `::`, which a generic of an expression does.
fn turbofish(tokens: &[TokenTree], at: usize) -> bool {
    at.checked_sub(2).is_some_and(|colons| {
        is_punct(tokens.get(colons), ':') && is_punct(tokens.get(colons + 1), ':')
    })
}

/// Whether `tokens` start an item or statement that ends only at its `;`, whatever `{…}` it
/// holds before: `use a::{b};`, `const C: S = S {};`, `static`, `type` or `let`, but not a
/// `const fn`.
fn ends_at_semicolon(tokens: &[TokenTree]) -> bool {
    let mut words = tokens.iter().filter_map(|t| match t {
        TokenTree::Ident(word) => Some(word.to_string()),
        _ => None,
    });
    let mut first = words.next();
    if first.as_deref() == Some("pub") {
        // `pub(crate)`'s `crate` is in its group, so the next word is the item's.
        first = words.next();
    }
    match first.as_deref() {
        Some("use" | "static" | "type" | "let") => true,
        Some("const") => !matches!(
            words.next().as_deref(),
            Some("fn" | "unsafe" | "async" | "extern")
        ),
        _ => false,
    }
}

/// Whether `tokens` start an element of a list in braces, or of a file, not an item: a named
/// field, `name:` after any visibility, where a path's `name::` isn't one; or a name alone, then
/// `,`, `=`, `(…)` or the group's end, as a variant, a field's shorthand or a bare expression.
fn is_element(tokens: &[TokenTree]) -> bool {
    let mut at = 0;
    if matches!(tokens.first(), Some(TokenTree::Ident(v)) if *v == "pub") {
        at = if group(tokens.get(1), Delimiter::Parenthesis).is_some() {
            2
        } else {
            1
        };
    }
    if !matches!(tokens.get(at), Some(TokenTree::Ident(_))) {
        return false;
    }
    match tokens.get(at + 1) {
        Some(TokenTree::Punct(p)) => {
            (p.as_char() == ':' && p.spacing() == Spacing::Alone)
                || p.as_char() == ','
                || (p.as_char() == '=' && p.spacing() == Spacing::Alone)
        }
        Some(TokenTree::Group(g)) => at == 0 && g.delimiter() == Delimiter::Parenthesis,
        Some(TokenTree::Ident(_) | TokenTree::Literal(_)) => false,
        None => at == 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rust_source::tests::lexed;
    use crate::tree::MemTree;

    fn test_only(files: &[(&str, &str)]) -> Vec<String> {
        let tree: MemTree = files.iter().copied().collect();
        test_only_files(&Sources::read(&tree)).into_iter().collect()
    }

    /// The identifiers and literals of `text`'s product code, each as written.
    fn kept(text: &str) -> String {
        crate::rust_source::flat(product(lexed(text).tokens))
            .iter()
            .filter(|t| !matches!(t, TokenTree::Punct(_)))
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(" ")
    }

    #[test]
    fn finds_each_module_declared_under_test_and_every_module_inside_it() {
        assert_eq!(
            test_only(&[
                (
                    "crates/a/src/lib.rs",
                    "#[cfg(test)]\nmod tests;\n#[cfg(test)]\n/// helpers\npub(crate) mod r#fixture;\nmod outer {\n    #[cfg(test)]\n    mod inner;\n}\n#[cfg(test)]\nmod t {\n    mod deep;\n}\n#[cfg(test)]\nfn f() {}\nmod product;\n"
                ),
                ("crates/a/src/tests.rs", ""),
                ("crates/a/src/tests/more.rs", ""),
                ("crates/a/src/fixture.rs", ""),
                ("crates/a/src/outer/inner.rs", ""),
                ("crates/a/src/t/deep.rs", ""),
                ("crates/a/src/product.rs", "#[cfg(test)]\nmod checks;\n"),
                ("crates/a/src/product/checks.rs", ""),
                ("crates/a/src/tests_too.rs", ""),
                ("crates/a/src/fn_test.rs", ""),
            ]),
            [
                "crates/a/src/fixture.rs",
                "crates/a/src/outer/inner.rs",
                "crates/a/src/product/checks.rs",
                "crates/a/src/t/deep.rs",
                "crates/a/src/tests.rs",
                "crates/a/src/tests/more.rs",
            ]
        );
    }

    #[test]
    fn takes_no_other_cfg_for_a_test_one() {
        assert_eq!(
            test_only(&[
                (
                    "crates/a/src/main.rs",
                    "#[cfg(not(test))]\nmod a;\n#[cfg(any(test))]\nmod b;\n#[cfg(test)] fn f() {}\nmod c;\n// #[cfg(test)]\nmod d;\n"
                ),
                ("crates/a/src/a.rs", ""),
                ("crates/a/src/b.rs", ""),
                ("crates/a/src/c.rs", ""),
                ("crates/a/src/d.rs", ""),
            ]),
            Vec::<String>::new()
        );
    }

    #[test]
    fn leaves_out_each_item_and_field_under_test_and_nothing_after_it() {
        let text = "#[cfg(test)]\nuse a::Codex;\nfn keep() {}\n#[cfg(test)]\n#[derive(Debug)]\nstruct T { x: u8 }\nstruct S {\n    #[cfg(test)]\n    pub(crate) seen: HashMap<String, Vec<u8>>,\n    kept: u8,\n}\nfn g() -> S {\n    S { #[cfg(test)] seen: f::<u8, u8>(), kept: 1 }\n}\n#[cfg(test)]\nmod tests { fn t() { \"x\" } }\n#[cfg(test)] const C: [u8; 2] = [0; 2];\nconst D: u8 = 1;\n";
        assert_eq!(
            kept(text),
            "fn keep struct S kept u8 fn g S S kept 1 const D u8 1"
        );
    }

    /// An attribute before `#[cfg(test)]` is the item's as much as one after it, and a `{…}` in a
    /// `use`, `const` or `static` doesn't end it: either left behind would leave what is kept
    /// unparseable, or put the attribute on the next item.
    #[test]
    fn leaves_out_the_attributes_before_a_test_item_and_reads_a_use_to_its_end() {
        let text = "/// Doc.\n#[derive(Debug)]\n#[cfg(test)]\nstruct T;\nfn keep() {}\n\
            #[cfg(test)]\nuse a::{B, C};\n#[cfg(test)]\npub(crate) const S: X = X { a: 1 };\n\
            #[cfg(test)]\nconst fn f() {}\nfn g() { #[cfg(test)] let s = S { a }; kept(); }\n\
            #[cfg(test)]\nstatic Z: u8 = { 1 };\nimpl I {\n    #![allow(x)]\n    /// Doc.\n    \
            #[cfg(test)]\n    fn t(&self) {}\n}\n/// Last.\n#[cfg(test)]\nfn last() {}\n";
        assert_eq!(kept(text), "fn keep fn g kept impl I allow x");
        let file = syn::parse2::<syn::File>(product(lexed(text).tokens));
        assert!(file.is_ok(), "what is kept parses");
    }

    #[test]
    fn leaves_out_a_variant_shorthand_field_or_list_element_under_test_and_reads_what_follows() {
        let text = "enum Source { #[cfg(test)] Fixture, Codex }\nenum Id { #[cfg(test)] Fake(u8), #[cfg(test)] One = 1, Claude }\nenum Last { A, #[cfg(test)] Fake }\nfn d() -> Deps { Deps { #[cfg(test)] clock, harnesses: compiled(d) } }\nstruct T(#[cfg(test)] Vec<u8>, ClaudeThing);\nconst L: [u8; 2] = [#[cfg(test)] 9, 2];\nfn f() { #[cfg(test)] x = 1; kept(); #[cfg(test)] y }\n";
        assert_eq!(
            kept(text),
            "enum Source Codex enum Id Claude enum Last A fn d Deps Deps harnesses compiled d struct T ClaudeThing const L u8 2 2 fn f kept"
        );
    }

    /// A `<` in an initialiser, an argument or an array is a comparison, not a generic: reading it
    /// as one skips the `,` that ends the test-only element and leaves out what follows, which may
    /// be code that reads from outside.
    #[test]
    fn ends_a_test_element_at_its_comma_where_a_less_than_is_a_comparison() {
        let text = "fn f() { S { #[cfg(test)] ok: a<b, n: g() } }\nfn h() { c(#[cfg(test)] a<b, d) }\nfn i() { [#[cfg(test)] a < b, e] }\nfn j() { (#[cfg(test)] a<b, k) }\n";
        assert_eq!(kept(text), "fn f S n g fn h c d fn i e fn j k");
        // What an earlier item was doesn't make a later initialiser a type's body.
        let text = "struct A;\nconst X: S = S { #[cfg(test)] ok: a<b, n: 1 };\n";
        assert_eq!(kept(text), "struct A const X S S n 1");
        let text = "struct A { x: u8 }\nconst X: S = S { #[cfg(test)] ok: a<b, n: 1 };\n";
        assert_eq!(kept(text), "struct A x u8 const X S S n 1");
        // A variable named `union` isn't a union's body.
        let text = "fn f() { if union > 0 { S { #[cfg(test)] ok: a<b, n: g() } } }\n";
        assert_eq!(kept(text), "fn f if union 0 S n g");
    }

    /// Where a `<` can only open a generic, in a type's body or a function's parameters, and after
    /// a turbofish's `::`, a `,` inside it doesn't end the element.
    #[test]
    fn keeps_a_generic_whole_in_a_test_element_of_a_declaration_or_after_a_turbofish() {
        let text = "struct S { #[cfg(test)] seen: HashMap<String, Vec<u8>>, kept: u8 }\nstruct T(#[cfg(test)] Map<u8, u8>, U);\nenum E { A { #[cfg(test)] m: Map<u8, u8>, k: u8 }, #[cfg(test)] B(Map<u8, u8>), C }\nunion V { #[cfg(test)] m: Map<u8, u8>, k: u8 }\nfn f(#[cfg(test)] m: Map<u8, u8>, k: u8) {}\nfn g() { c(#[cfg(test)] f::<u8, u8>(), d); [#[cfg(test)] f::<u8, u8>(), e]; }\n";
        assert_eq!(
            kept(text),
            "struct S kept u8 struct T U enum E A k u8 C union V k u8 fn f k u8 fn g c d e"
        );
    }

    /// A generic's own groups (`Fn()`, `{1}`) don't end the search back for the item that makes a
    /// group where types are written, and a qualified path's `<` opens a generic.
    #[test]
    fn keeps_a_generic_whole_past_a_generics_groups_and_in_a_qualified_path() {
        let text = "fn f<T: Fn()>(#[cfg(test)] m: Map<u8, u8>, k: u8) {}\nstruct S<const N: usize = {1}> { #[cfg(test)] hidden: Map<u8, u8>, kept: u8 }\nstruct U<T: Fn()>(#[cfg(test)] Map<u8, u8>, V);\nfn g() { S { #[cfg(test)] x: <T as Trait<u8, u8>>::f(), kept: 1 }; c(#[cfg(test)] <T as Trait<u8, u8>>::f(), d); }\n";
        assert_eq!(
            kept(text),
            "fn f T Fn k u8 struct S const N usize 1 kept u8 struct U T Fn V fn g S kept 1 c d"
        );
        let file = syn::parse2::<syn::File>(product(lexed(text).tokens));
        assert!(file.is_ok(), "what is kept parses");
        // A `<` after an operand, or half of a shift, still compares.
        let text = "fn h() { S { #[cfg(test)] a: x << 3, #[cfg(test)] b: y(1) < z, n: g() } }\n";
        assert_eq!(kept(text), "fn h S n g");
    }
}
