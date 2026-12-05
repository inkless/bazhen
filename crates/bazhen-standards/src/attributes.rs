//! Every `#` in Rust source begins an attribute written out in full, so a macro can't build one
//! from tokens no rule reads; no attribute allows or expects a lint but an unsafe module's
//! `#![expect(unsafe_code)]`; no test is skipped but one that signals, which refuses to run off a
//! sandbox; no cfg names what no gate builds; and no code comes from a file the rules don't read
//! (`include!`, `#[path]`). Read from tokens, so a comment, a string or a raw identifier is what
//! rustc takes it for, and a macro's body is read too.

use std::collections::{BTreeMap, BTreeSet};

use proc_macro2::{Delimiter, Group, Span, TokenStream, TokenTree};

use crate::finding::Finding;
use crate::lists::{Crates, Reasons};
use crate::rust_source::{Lexed, Sources, flat, group, is, is_punct, line, string};

const SEE_RUST_MD: &str = "(docs/standards/rust.md § Lints).";

/// The reason a test that signals processes it didn't start is ignored with: skipped on the
/// host, and run in a sandbox by `cargo xtask gate test-all`. bazhen-xtask's gate.rs holds the
/// same text.
pub const SIGNALS_IGNORE: &str = "signals processes; runs in make test-real ARGS=rust";

/// What the attributes may name: the cfgs the gates build, and the values they build each with.
#[derive(Debug, Clone, Copy)]
pub struct Allowed<'a> {
    pub cfgs: &'a Reasons,
    pub cfg_values: &'a BTreeMap<String, Vec<String>>,
}

pub fn failures(sources: &Sources, crates: &Crates) -> Vec<Finding> {
    let allowed = Allowed {
        cfgs: &crates.cfg_allowed,
        cfg_values: &crates.cfg_values,
    };
    sources
        .parsed
        .iter()
        .flat_map(|(path, source)| {
            let unsafe_module = crates.unsafe_modules.contains_key(path);
            file_failures(path, &source.lexed, unsafe_module, allowed)
        })
        .collect()
}

/// Why `file`'s attributes break the rules; `unsafe_module` if `UNSAFE_MODULES` lists it.
pub fn file_failures(
    file: &str,
    lexed: &Lexed,
    unsafe_module: bool,
    allowed: Allowed<'_>,
) -> Vec<Finding> {
    let mut scan = Scan {
        file,
        lexed,
        unsafe_module,
        allowed,
        out: Vec::new(),
    };
    scan.stream(lexed.tokens.clone(), true);
    scan.out
}

struct Scan<'a> {
    file: &'a str,
    lexed: &'a Lexed,
    unsafe_module: bool,
    allowed: Allowed<'a>,
    out: Vec<Finding>,
}

impl Scan<'_> {
    fn at(&mut self, span: Span, rule: &'static str, message: String) {
        self.out
            .push(Finding::new(rule, self.file, message).at_line(line(span)));
    }

    /// Reads `stream`; with `attributes`, each `#` in it must begin one, and each is read.
    fn stream(&mut self, stream: TokenStream, attributes: bool) {
        let tokens: Vec<TokenTree> = stream.into_iter().collect();
        let mut i = 0;
        while let Some(token) = tokens.get(i) {
            match token {
                TokenTree::Punct(p) if attributes && p.as_char() == '#' => {
                    let inner = is_punct(tokens.get(i + 1), '!');
                    let at = i + 1 + usize::from(inner);
                    if let Some(body) = group(tokens.get(at), Delimiter::Bracket) {
                        let after = tokens.get(at + 1..).unwrap_or_default();
                        self.attribute(p.span(), inner, body, after);
                        self.stream(body.stream(), false);
                        i = at + 1;
                        continue;
                    }
                    self.at(
                        p.span(),
                        "attributes.bare-hash",
                        format!(
                            "a `#` that doesn't begin an attribute, as a macro building one from \
                             tokens writes it. Write the attribute out in full {SEE_RUST_MD}"
                        ),
                    );
                }
                TokenTree::Group(g) => self.stream(g.stream(), attributes),
                TokenTree::Ident(ident) if is(ident, "include") => {
                    self.unread(ident.span(), "include");
                }
                TokenTree::Punct(p) if p.as_char() == '$' => {
                    if let Some(TokenTree::Ident(name)) = tokens.get(i + 1)
                        && is_punct(tokens.get(i + 2), '!')
                        && matches!(tokens.get(i + 3), Some(TokenTree::Group(_)))
                    {
                        self.unread(p.span(), &format!("${name}!"));
                    }
                }
                _ => {}
            }
            i += 1;
        }
    }

    fn unread(&mut self, span: Span, what: &str) {
        self.at(
            span,
            "attributes.unread-code",
            format!(
                "`{what}` brings in code the checks don't read, or a macro the scan can't name. \
                 Write the code in a module of the crate."
            ),
        );
    }

    /// The attribute `#[…]`, or `#![…]` if `inner`, whose `#` is at `hash`, with `after` the
    /// tokens that follow it.
    fn attribute(&mut self, hash: Span, inner: bool, body: &Group, after: &[TokenTree]) {
        let written = self.lexed.text(body.span());
        let inside = written
            .strip_prefix('[')
            .and_then(|w| w.strip_suffix(']'))
            .unwrap_or(written);
        let shown = format!(
            "#{}[{}]",
            if inner { "!" } else { "" },
            inside.split_whitespace().collect::<Vec<_>>().join(" ")
        );
        let attribute = Attribute {
            inner,
            tokens: body.stream().into_iter().collect(),
            all: flat(body.stream()),
            after,
        };
        if let Some((rule, message)) = self.verdict(&attribute, &shown) {
            self.at(hash, rule, message);
        }
    }

    /// The rule `attribute`, `shown` as written, breaks, and why; the first, in this order.
    fn verdict(&self, attribute: &Attribute<'_>, shown: &str) -> Option<(&'static str, String)> {
        let Attribute {
            inner,
            tokens,
            all,
            after,
        } = attribute;
        let named = |word: &str| all.iter().any(|t| ident_is(Some(t), word));
        let (atoms, values) = match cfg_predicate(tokens) {
            Some(predicate) => (
                atoms_outside(&predicate, self.allowed.cfgs),
                values_outside(all, self.allowed.cfg_values),
            ),
            None => (Vec::new(), Vec::new()),
        };
        Some(if all.iter().any(|t| is_punct(Some(t), '$')) {
            (
                "attributes.built-attribute",
                format!(
                    "{shown} is built by a macro, so it could carry a lint suppression no check \
                     sees. Write the attribute out {SEE_RUST_MD}"
                ),
            )
        } else if all
            .windows(2)
            .any(|w| ident_is(w.first(), "path") && is_punct(w.get(1), '='))
        {
            (
                "attributes.module-path",
                format!(
                    "{shown} loads a module from a path the checks don't read. Put the module \
                     where Rust looks for it by default."
                ),
            )
        } else if named("allow") || named("expect") {
            if self.unsafe_module && *inner && is_unsafe_expect(tokens) {
                return None;
            }
            (
                "attributes.suppression",
                format!(
                    "{shown} suppresses a lint. Fix the code instead; the only exceptions are the \
                     workspace allow-list in Cargo.toml and an unsafe module's \
                     #![expect(unsafe_code)] (UNSAFE_MODULES in standards/crates.toml, \
                     docs/standards/rust.md)."
                ),
            )
        } else if !atoms.is_empty() {
            (
                "attributes.unbuilt-cfg",
                format!(
                    "{shown} compiles code only under {}, which the gates never build, so no \
                     lint or test reads it. Use a cfg in CFG_ALLOWED in standards/crates.toml, \
                     or add one there with why {SEE_RUST_MD}",
                    atoms.join(", ")
                ),
            )
        } else if !values.is_empty() {
            (
                "attributes.unbuilt-cfg-value",
                format!(
                    "{shown} compiles code only under {}, which no gate builds. Use a value in \
                     CFG_VALUES in standards/crates.toml, or add a gate that builds it \
                     {SEE_RUST_MD}",
                    values.join(", ")
                ),
            )
        } else if !inner && ignored_as_signalling(tokens) {
            if starts_in_sandbox(after) {
                return None;
            }
            (
                "attributes.sandbox-first",
                format!(
                    "a test ignored as \"{SIGNALS_IGNORE}\" must start with \
                     `bazhen_test_signal::require_sandbox().unwrap();`, so a run off a sandbox \
                     fails instead of signalling anything (docs/standards/testing.md)."
                ),
            )
        } else if skips_a_test(all) {
            (
                "attributes.skipped-test",
                format!(
                    "{shown} skips a test, or passes it when it fails. A test runs, and fails on \
                     what it asserts; check an error with a Result, not a panic. The one \
                     exception is #[ignore = \"{SIGNALS_IGNORE}\"] (docs/standards/testing.md)."
                ),
            )
        } else if named("clippy") {
            (
                "attributes.hidden-from-clippy",
                format!(
                    "{shown} hides code from clippy or changes how it lints. Clippy reads all of \
                     the code, under the workspace's lints {SEE_RUST_MD}"
                ),
            )
        } else {
            return None;
        })
    }
}

/// An attribute's parts: its own tokens, them with each group's in its place, and what follows.
struct Attribute<'a> {
    inner: bool,
    tokens: Vec<TokenTree>,
    all: Vec<TokenTree>,
    after: &'a [TokenTree],
}

fn ident_is(token: Option<&TokenTree>, word: &str) -> bool {
    matches!(token, Some(TokenTree::Ident(i)) if is(i, word))
}

/// `expect(unsafe_code, reason = "…")`, the one suppression an unsafe module may hold.
fn is_unsafe_expect(tokens: &[TokenTree]) -> bool {
    let [TokenTree::Ident(expect), TokenTree::Group(args)] = tokens else {
        return false;
    };
    let args: Vec<TokenTree> = args.stream().into_iter().collect();
    let plain = |t: Option<&TokenTree>, w: &str| matches!(t, Some(TokenTree::Ident(i)) if *i == w);
    *expect == "expect"
        && (args.len() == 5 || args.len() == 6 && is_punct(args.get(5), ','))
        && plain(args.first(), "unsafe_code")
        && is_punct(args.get(1), ',')
        && plain(args.get(2), "reason")
        && is_punct(args.get(3), '=')
        && string(args.get(4)).is_some()
}

/// The predicate of a `cfg(…)` attribute, or of a `cfg_attr(…, …)`'s first part; none for any
/// other attribute.
fn cfg_predicate(tokens: &[TokenTree]) -> Option<Vec<TokenTree>> {
    let kind = match tokens.first() {
        Some(TokenTree::Ident(i)) if is(i, "cfg") => false,
        Some(TokenTree::Ident(i)) if is(i, "cfg_attr") => true,
        _ => return None,
    };
    let args = group(tokens.get(1), Delimiter::Parenthesis)?.stream();
    let mut predicate: Vec<TokenTree> = args.into_iter().collect();
    if kind && let Some(comma) = predicate.iter().position(|t| is_punct(Some(t), ',')) {
        predicate.truncate(comma);
    }
    Some(predicate)
}

/// The names in `predicate` that aren't in `CFG_ALLOWED`, `all` and `any` aside, once each.
fn atoms_outside(predicate: &[TokenTree], allowed: &Reasons) -> Vec<String> {
    let mut seen = BTreeSet::new();
    flat(predicate.iter().cloned().collect())
        .iter()
        .filter_map(|t| match t {
            TokenTree::Ident(i) => Some(syn::ext::IdentExt::unraw(i).to_string()),
            _ => None,
        })
        .filter(|a| a != "all" && a != "any" && !allowed.contains_key(a))
        .filter(|a| seen.insert(a.clone()))
        .collect()
}

/// The values a cfg attribute's `all` tokens give a `CFG_VALUES` key that aren't on its list, and a
/// use of a key written other than `key = "value"`.
fn values_outside(all: &[TokenTree], lists: &BTreeMap<String, Vec<String>>) -> Vec<String> {
    let mut out = Vec::new();
    for (key, allowed) in lists {
        let uses = all.iter().filter(|t| ident_is(Some(t), key)).count();
        let given: Vec<String> = all
            .windows(3)
            .filter(|w| ident_is(w.first(), key) && is_punct(w.get(1), '='))
            .filter_map(|w| string(w.get(2)))
            .collect();
        out.extend(
            given
                .iter()
                .filter(|v| !allowed.contains(v))
                .map(|v| format!("{key} = \"{v}\"")),
        );
        if given.len() != uses {
            out.push(format!("{key} written other than as {key} = \"...\""));
        }
    }
    out
}

/// `ignore = "<SIGNALS_IGNORE>"`.
fn ignored_as_signalling(tokens: &[TokenTree]) -> bool {
    tokens.len() == 3
        && ident_is(tokens.first(), "ignore")
        && is_punct(tokens.get(1), '=')
        && string(tokens.get(2)).as_deref() == Some(SIGNALS_IGNORE)
}

/// `ignore` or `should_panic`, first or after a comma.
fn skips_a_test(all: &[TokenTree]) -> bool {
    let skips = |t: Option<&TokenTree>| ident_is(t, "ignore") || ident_is(t, "should_panic");
    skips(all.first())
        || all
            .windows(2)
            .any(|w| is_punct(w.first(), ',') && skips(w.get(1)))
}

/// Whether the first function in `after` starts
/// `bazhen_test_signal::require_sandbox().unwrap();`, or with `?` for the unwrap. A function a
/// macro names, `fn $name`, counts.
fn starts_in_sandbox(after: &[TokenTree]) -> bool {
    let Some(fn_at) = after.windows(3).position(|w| match w {
        [TokenTree::Ident(f), TokenTree::Ident(_), _] => *f == "fn",
        [
            TokenTree::Ident(f),
            TokenTree::Punct(p),
            TokenTree::Ident(_),
        ] => *f == "fn" && p.as_char() == '$',
        _ => false,
    }) else {
        return false;
    };
    let mut angles = 0i32;
    let mut previous_dash = false;
    let mut body = None;
    for token in after.get(fn_at..).unwrap_or_default() {
        match token {
            TokenTree::Punct(p) if p.as_char() == '<' => angles += 1,
            TokenTree::Punct(p) if p.as_char() == '>' && !previous_dash => angles -= 1,
            TokenTree::Punct(p) if p.as_char() == ';' && angles <= 0 => break,
            TokenTree::Group(g) if g.delimiter() == Delimiter::Brace && angles <= 0 => {
                body = Some(g.stream());
                break;
            }
            _ => {}
        }
        previous_dash = is_punct(Some(token), '-');
    }
    let Some(body) = body else {
        return false;
    };
    let tokens: Vec<TokenTree> = body.into_iter().take(9).collect();
    let empty = |t: Option<&TokenTree>| {
        group(t, Delimiter::Parenthesis).is_some_and(|g| g.stream().is_empty())
    };
    let call = ident_is(tokens.first(), "bazhen_test_signal")
        && is_punct(tokens.get(1), ':')
        && is_punct(tokens.get(2), ':')
        && ident_is(tokens.get(3), "require_sandbox")
        && empty(tokens.get(4));
    let unwrapped = is_punct(tokens.get(5), '.')
        && ident_is(tokens.get(6), "unwrap")
        && empty(tokens.get(7))
        && is_punct(tokens.get(8), ';');
    let tried = is_punct(tokens.get(5), '?') && is_punct(tokens.get(6), ';');
    call && (unwrapped || tried)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rust_source::tests::lexed;

    /// Each finding in `text` as `<rule> <line>`, the file an unsafe module if `unsafe_module`.
    fn found(text: &str, unsafe_module: bool) -> Vec<String> {
        let cfgs: Reasons = ["test", "feature", "target_os"]
            .map(|c| (c.to_owned(), "why".to_owned()))
            .into();
        let values = [
            ("target_os", &["linux", "macos"][..]),
            ("feature", &["schema"]),
        ]
        .map(|(k, v)| (k.to_owned(), v.iter().map(|&s| s.to_owned()).collect()))
        .into();
        let allowed = Allowed {
            cfgs: &cfgs,
            cfg_values: &values,
        };
        file_failures("crates/a/src/x.rs", &lexed(text), unsafe_module, allowed)
            .iter()
            .map(|f| {
                let rule = f.rule.trim_start_matches("attributes.");
                format!("{rule} {}", f.line.unwrap_or(0))
            })
            .collect()
    }

    #[test]
    fn refuses_each_suppression_however_written_but_an_unsafe_modules_own() {
        let text = "#![allow(clippy::pedantic)]\n#[expect(dead_code, reason = \"x\")]\n# [ allow ( unused ) ]\n#[cfg_attr(test, cfg_attr(unix, allow(dead_code)))]\n#[r#allow(dead_code)]\n#[\n  expect(\n    unused,\n  )\n]\n#[warn(missing_docs)] #[derive(Debug)] #[must_use]\n";
        assert_eq!(
            found(text, false),
            [
                "suppression 1",
                "suppression 2",
                "suppression 3",
                "suppression 4",
                "suppression 5",
                "suppression 6"
            ]
        );
        let own = "#![expect(unsafe_code, reason = \"the FFI\")]\n";
        assert_eq!(found(own, true), Vec::<String>::new());
        assert_eq!(found(own, false), ["suppression 1"]);
        for other in [
            "#[expect(unsafe_code, reason = \"the FFI\")]",
            "#![expect(unsafe_code, dead_code, reason = \"x\")]",
            "#![expect(unsafe_code)]",
            "#![r#expect(unsafe_code, reason = \"x\")]",
            "#![expect(unsafe_code, reason = b\"x\")]",
        ] {
            assert_eq!(found(other, true), ["suppression 1"], "{other}");
        }
    }

    #[test]
    fn refuses_a_hash_that_begins_no_attribute_or_one_a_macro_builds() {
        let text = "macro_rules! m {\n    ($a:meta) => { #[$a] fn f() {} };\n    () => { # x };\n}\n#!\nlet r#x = r#é + é;\nconst S: &str = \"#\";\nconst C: char = '#';\n// # in a comment\nlet raw = r#\"#\"#;\n";
        assert_eq!(
            found(text, false),
            ["built-attribute 2", "bare-hash 3", "bare-hash 5"]
        );
    }

    #[test]
    fn refuses_code_from_a_file_the_rules_dont_read_however_it_is_reached() {
        let text = "include!(\"a.rs\");\nstd::include! { \"b.rs\" }\nuse std::include as i;\nmacro_rules! n { ($m:ident) => { $m!(\"c.rs\"); } }\n#[path = \"d.rs\"] mod d;\n#[cfg_attr(unix, path = \"e.rs\")] mod e;\nconst T: &str = include_str!(\"f.txt\");\nlet x = $y != 1;\n";
        assert_eq!(
            found(text, false),
            [
                "unread-code 1",
                "unread-code 2",
                "unread-code 3",
                "unread-code 4",
                "module-path 5",
                "module-path 6"
            ]
        );
    }

    #[test]
    fn refuses_a_cfg_or_value_no_gate_builds_however_written() {
        let text = "#[cfg(all(test, any(target_os = \"linux\", target_os = \"macos\")))]\n#[cfg(feature = \"schema\")]\n#[cfg(debug_assertions)]\n#[cfg(not(test))]\n#[cfg_attr(miri, derive(Debug))]\n#[cfg_attr(test, cfg(target_os = r\"windows\"))]\n#[cfg(r#feature = \"slow\")]\n#[cfg(target_os)]\n#[cfg(target_os = b\"linux\")]\n#[cfg_attr(test, derive(Debug))]\n#[derive(debug_assertions)]\n";
        assert_eq!(
            found(text, false),
            [
                "unbuilt-cfg 3",
                "unbuilt-cfg 4",
                "unbuilt-cfg 5",
                "unbuilt-cfg-value 6",
                "unbuilt-cfg-value 7",
                "unbuilt-cfg-value 8",
                "unbuilt-cfg-value 9"
            ]
        );
    }

    #[test]
    fn refuses_a_skipped_test_and_clippy_but_a_signalling_test_that_starts_in_a_sandbox() {
        let ignored = format!("#[ignore = \"{SIGNALS_IGNORE}\"]");
        let text = format!(
            "#[ignore]\n#[ignore = \"slow\"]\n#[should_panic(expected = \"x\")]\n#[cfg_attr(test, r#ignore)]\n#[clippy::msrv = \"1.0\"]\n\
             {ignored}\nfn a() {{\n    bazhen_test_signal::require_sandbox().unwrap();\n}}\n\
             {ignored}\nfn b<T: Fn() -> u8>() -> Result<(), E> where T: Copy {{\n    bazhen_test_signal :: require_sandbox ( ) ?;\n}}\n\
             {ignored}\nfn c() {{\n    let _ = 1;\n    bazhen_test_signal::require_sandbox().unwrap();\n}}\n\
             {ignored}\nfn d();\n\
             #![ignore = \"{SIGNALS_IGNORE}\"]\n\
             {ignored}\n"
        );
        assert_eq!(
            found(&text, false),
            [
                "skipped-test 1",
                "skipped-test 2",
                "skipped-test 3",
                "skipped-test 4",
                "hidden-from-clippy 5",
                "sandbox-first 14",
                "sandbox-first 19",
                "skipped-test 21",
                "sandbox-first 22"
            ]
        );
    }

    #[test]
    fn reads_a_signalling_test_a_macro_names_by_its_own_body() {
        let ignored = format!("#[ignore = \"{SIGNALS_IGNORE}\"]");
        let text = format!(
            "macro_rules! m {{ ($name:ident) => {{\n\
             {ignored}\nfn $name() {{\n    bazhen_test_signal::require_sandbox().unwrap();\n}}\n\
             {ignored}\nfn $name() {{\n    let _ = 1;\n}}\n\
             fn other() {{\n    bazhen_test_signal::require_sandbox().unwrap();\n}}\n\
             }} }}\n"
        );
        assert_eq!(found(&text, false), ["sandbox-first 6"]);
    }

    #[test]
    fn shows_the_attribute_as_written_on_one_line_where_its_hash_is() {
        let lexed = lexed("fn f() {}\n#[ allow(\n  dead_code, reason = \"a \\\"b\\\"\" ) ]\n");
        let allowed = Allowed {
            cfgs: &Reasons::new(),
            cfg_values: &BTreeMap::new(),
        };
        let found = file_failures("crates/a/src/x.rs", &lexed, false, allowed);
        assert_eq!(
            found.iter().map(ToString::to_string).collect::<Vec<_>>(),
            [
                "crates/a/src/x.rs:2: #[allow( dead_code, reason = \"a \\\"b\\\"\" )] suppresses a \
                 lint. Fix the code instead; the only exceptions are the workspace allow-list in \
                 Cargo.toml and an unsafe module's #![expect(unsafe_code)] (UNSAFE_MODULES in \
                 standards/crates.toml, docs/standards/rust.md)."
            ]
        );
    }

    #[test]
    fn ignores_a_signalling_test_by_the_reason_the_test_gate_runs() {
        let gate = include_str!("../../bazhen-xtask/src/gate.rs");
        assert!(gate.contains(&format!(
            "const SIGNALS_IGNORE: &str = \"{SIGNALS_IGNORE}\";"
        )));
    }
}
