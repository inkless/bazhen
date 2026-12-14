//! Each type of bazhen-protocol's product code that serde reads as a JSON object refuses an array
//! for it. serde's derive reads a struct with named fields from an array of its fields too, and an
//! tagged enum, internally or adjacently, from its tag and fields in an array; the schema says
//! object, and the derive only refuses an array when called through `object::Object`. So each such
//! type is derived with `#[serde(remote = "<its own name>")]`, and `objects!` writes the trait impls
//! that call it through `Object`; a type the macro isn't called with has no `Deserialize`, which the
//! compiler names, and the macro is called only with types its file derives so. An enum that holds
//! fields and has no tag can't be guarded that way. The remote derive's own `deserialize` is an
//! inherent function that takes the array, so no product code calls it by its type's name, but
//! handing it the deserializer through `crate::object::Object`, as `objects!` does.

use std::collections::BTreeSet;

use proc_macro2::{TokenStream, TokenTree};
use syn::{Attribute, Fields, Item, Meta};

use crate::finding::Finding;
use crate::rust_source::{Sources, line};

const PROTOCOL: &str = "crates/bazhen-protocol/src/";

pub fn failures(sources: &Sources, test_only: &BTreeSet<String>) -> Vec<Finding> {
    let mut out = Vec::new();
    let mut guarded = BTreeSet::new();
    for (file, source) in &sources.parsed {
        if file.starts_with(PROTOCOL) && !test_only.contains(file) {
            let mut types = Types::default();
            items(file, &source.file.items, &mut out, &mut types);
            for (name, at) in &types.called {
                if !types.guarded.contains(name) {
                    out.push(
                        Finding::new(
                            RULE,
                            file,
                            format!(
                                "objects! is called with {name}, which this file doesn't derive \
                                 Deserialize for with #[serde(remote = \"{name}\")]: the impls it \
                                 writes call that derive's own functions."
                            ),
                        )
                        .at_line(*at),
                    );
                }
            }
            guarded.extend(types.guarded);
        }
    }
    for (file, source) in &sources.parsed {
        if is_product(file) && !test_only.contains(file) {
            inherent(file, source.lexed.tokens.clone(), &guarded, false, &mut out);
        }
    }
    out
}

const RULE: &str = "protocol.object-remote";

/// What a file of the protocol crate derives and calls `objects!` with.
#[derive(Default)]
struct Types {
    /// Each type derived with `Deserialize` and its own name as its remote.
    guarded: BTreeSet<String>,
    /// Each name `objects!` is called with, and the call's line.
    called: Vec<(String, usize)>,
}

/// Whether `file` is a crate's product code, under its `src/`.
fn is_product(file: &str) -> bool {
    file.starts_with("crates/") && file.split('/').nth(2) == Some("src")
}

/// Each call in `stream` of a guarded type's inherent `deserialize`, which the remote derive wrote
/// and which reads it from an array too: `Grant::deserialize`, as code or as a path serde is given,
/// and serde's `with = "Grant"`, which calls it. `serde` is set inside a `serde(…)`.
fn inherent(
    file: &str,
    stream: TokenStream,
    guarded: &BTreeSet<String>,
    serde: bool,
    out: &mut Vec<Finding>,
) {
    let tokens: Vec<TokenTree> = stream.into_iter().collect();
    for (i, token) in tokens.iter().enumerate() {
        let called = match token {
            TokenTree::Group(g) => {
                let opens_serde = i
                    .checked_sub(1)
                    .and_then(|j| tokens.get(j))
                    .is_some_and(|t| matches!(t, TokenTree::Ident(w) if w == "serde"));
                inherent(file, g.stream(), guarded, opens_serde, out);
                continue;
            }
            TokenTree::Ident(name)
                if guarded.contains(&name.to_string())
                    && !matches!(i.checked_sub(1).and_then(|j| tokens.get(j)), Some(TokenTree::Punct(p)) if p.as_char() == '$')
                    && matches!(
                        tokens.get(i + 1..i + 4),
                        Some([TokenTree::Punct(a), TokenTree::Punct(b), TokenTree::Ident(f)])
                            if a.as_char() == ':' && b.as_char() == ':' && f == "deserialize"
                    )
                    && !through_object(tokens.get(i + 4)) =>
            {
                Some(name.to_string())
            }
            TokenTree::Literal(literal) => {
                let with = serde
                    && matches!(
                        i.checked_sub(2).and_then(|j| tokens.get(j..i)),
                        Some([TokenTree::Ident(k), TokenTree::Punct(eq)])
                            if k == "with" && eq.as_char() == '='
                    );
                syn::parse2::<syn::LitStr>(TokenTree::Literal(literal.clone()).into())
                    .ok()
                    .and_then(|text| {
                        let text = text.value();
                        let path = if with {
                            text
                        } else {
                            text.strip_suffix("::deserialize")?.to_owned()
                        };
                        let name = path.rsplit("::").next().unwrap_or_default().to_owned();
                        guarded.contains(&name).then_some(name)
                    })
            }
            _ => None,
        };
        if let Some(name) = called {
            out.push(
                Finding::new(
                    RULE,
                    file,
                    format!(
                        "this calls {name}::deserialize, the remote derive's own function, which \
                         reads {name} from a JSON array too: read it through serde's trait, as \
                         a field of type {name} or <{name} as Deserialize>::deserialize."
                    ),
                )
                .at_line(line(token.span())),
            );
        }
    }
}

/// Whether `args`, a call's arguments, hand it the deserializer wrapped in
/// `crate::object::Object`, which refuses an array, as `objects!` does: `(crate::object::Object(d))`,
/// by that path alone, so no other type named `Object` passes.
fn through_object(args: Option<&TokenTree>) -> bool {
    let parenthesis = proc_macro2::Delimiter::Parenthesis;
    let Some(TokenTree::Group(args)) = args else {
        return false;
    };
    let tokens: Vec<TokenTree> = args.stream().into_iter().collect();
    let Some((TokenTree::Group(inner), path)) = tokens.split_last() else {
        return false;
    };
    let path: String = path.iter().map(ToString::to_string).collect();
    args.delimiter() == parenthesis
        && inner.delimiter() == parenthesis
        && path == "crate::object::Object"
}

fn items(file: &str, items: &[Item], out: &mut Vec<Finding>, types: &mut Types) {
    for item in items {
        let (name, attrs, shape) = match item {
            Item::Mod(m) => {
                if let Some((_, inner)) = m.content.as_ref().filter(|_| !cfg_test(&m.attrs)) {
                    self::items(file, inner, out, types);
                }
                continue;
            }
            Item::Macro(m)
                if m.mac
                    .path
                    .segments
                    .last()
                    .is_some_and(|s| s.ident == "objects")
                    && !cfg_test(&m.attrs) =>
            {
                let at = line(m.mac.bang_token.span);
                types
                    .called
                    .extend(m.mac.tokens.clone().into_iter().filter_map(|t| match t {
                        TokenTree::Ident(i) => Some((i.to_string(), at)),
                        _ => None,
                    }));
                continue;
            }
            Item::Struct(s) if matches!(s.fields, Fields::Named(_)) => {
                (&s.ident, &s.attrs, Shape::Object)
            }
            Item::Enum(e) => {
                let named = e
                    .variants
                    .iter()
                    .any(|v| matches!(v.fields, Fields::Named(_)));
                (&e.ident, &e.attrs, Shape::Enum { named })
            }
            _ => continue,
        };
        if !cfg_test(attrs) && derives_deserialize(attrs) {
            let serde = serde_args(attrs);
            if arg(&serde, "remote").is_some_and(|given| *name == given) {
                types.guarded.insert(name.to_string());
            }
            out.extend(judge(file, name, &serde, shape));
        }
    }
}

#[derive(Clone, Copy)]
enum Shape {
    /// A struct with named fields.
    Object,
    /// An enum, and whether a variant of it has named fields.
    Enum { named: bool },
}

/// The finding for a type named `name` that derives `Deserialize` with `serde` as its serde
/// arguments.
fn judge(file: &str, name: &syn::Ident, serde: &[TokenTree], shape: Shape) -> Option<Finding> {
    let want = name.to_string();
    let tagged = arg(serde, "tag").is_some();
    let message = match (shape, arg(serde, "remote")) {
        (Shape::Enum { named: false }, _) if !tagged => return None,
        (Shape::Enum { named: true }, _) if !tagged => format!(
            "serde's derive reads {want}'s variants with named fields from a JSON array, and \
             only a tagged enum, internally or adjacently, can be made to refuse it: give it \
             #[serde(tag = \"…\")], or move each variant's fields into a struct of their own."
        ),
        (_, Some(given)) if given == want => return None,
        (_, Some(given)) => format!(
            "{want} is derived with remote = \"{given}\": name the type itself, \
             remote = \"{want}\", so the derive's functions are its own and its schema keeps its \
             name."
        ),
        (_, None) => format!(
            "serde's derive reads {want} from a JSON array as well as an object: derive it with \
             #[serde(remote = \"{want}\")] and add it to its module's crate::object::objects! \
             call, which refuses the array."
        ),
    };
    Some(Finding::new(RULE, file, message).at_line(line(name.span())))
}

/// Whether `attrs` hold `#[cfg(test)]`.
fn cfg_test(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|a| {
        a.path().is_ident("cfg")
            && matches!(&a.meta, Meta::List(l) if words(l.tokens.clone()) == ["test"])
    })
}

/// Whether `attrs` hold a `#[derive(…)]` naming `Deserialize` by any path, under a `cfg_attr` too.
fn derives_deserialize(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|a| {
        let Meta::List(list) = &a.meta else {
            return false;
        };
        let words = words(list.tokens.clone());
        let deserialize = words.iter().any(|w| w == "Deserialize");
        if a.path().is_ident("derive") {
            deserialize
        } else {
            a.path().is_ident("cfg_attr") && deserialize && words.iter().any(|w| w == "derive")
        }
    })
}

/// The top-level tokens of every `#[serde(…)]` in `attrs`.
fn serde_args(attrs: &[Attribute]) -> Vec<TokenTree> {
    attrs
        .iter()
        .filter(|a| a.path().is_ident("serde"))
        .filter_map(|a| match &a.meta {
            Meta::List(l) => Some(l.tokens.clone()),
            _ => None,
        })
        .flat_map(TokenStream::into_iter)
        .collect()
}

/// The string given to `key = "…"` in `args`.
fn arg(args: &[TokenTree], key: &str) -> Option<String> {
    args.windows(3).find_map(|w| match w {
        [
            TokenTree::Ident(k),
            TokenTree::Punct(eq),
            TokenTree::Literal(value),
        ] if k == key && eq.as_char() == '=' => {
            syn::parse2::<syn::LitStr>(TokenTree::Literal(value.clone()).into())
                .ok()
                .map(|text| text.value())
        }
        _ => None,
    })
}

/// The identifiers of `stream`, at any depth.
fn words(stream: TokenStream) -> Vec<String> {
    let mut out = Vec::new();
    for token in stream {
        match token {
            TokenTree::Ident(i) => out.push(i.to_string()),
            TokenTree::Group(g) => out.extend(words(g.stream())),
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_code::test_only_files;
    use crate::tree::MemTree;

    const DERIVE: &str = "#[derive(Serialize, Deserialize)]\n";

    fn found(files: &[(&str, &str)]) -> Vec<String> {
        let tree: MemTree = files.iter().copied().collect();
        let sources = Sources::read(&tree);
        failures(&sources, &test_only_files(&sources))
            .iter()
            .map(|f| format!("{}:{}", f.file, f.line.unwrap_or(0)))
            .collect()
    }

    fn protocol(code: &str) -> Vec<String> {
        found(&[("crates/bazhen-protocol/src/a.rs", code)])
    }

    #[test]
    fn names_a_protocol_object_derived_without_its_own_remote_name() {
        assert_eq!(
            protocol(&format!(
                "{DERIVE}pub struct Grant {{ a: u8 }}\n\
                 {DERIVE}#[serde(remote = \"Grant\")]\npub struct Role {{ a: u8 }}\n\
                 {DERIVE}#[serde(tag = \"on\")]\npub enum Wait {{ A {{ a: u8 }} }}\n\
                 {DERIVE}#[serde(tag = \"on\", remote = \"Self\")]\npub enum Mode {{ A, B }}\n\
                 #[derive(serde::Deserialize)]\n#[serde(rename_all = \"camelCase\")]\nstruct P {{ a: u8 }}\n\
                 mod inner {{\n{DERIVE}struct Q {{ a: u8 }}\n}}\n\
                 #[cfg_attr(feature = \"x\", derive(serde::Deserialize))]\nstruct R {{ a: u8 }}\n"
            )),
            [
                "crates/bazhen-protocol/src/a.rs:2",
                "crates/bazhen-protocol/src/a.rs:5",
                "crates/bazhen-protocol/src/a.rs:8",
                "crates/bazhen-protocol/src/a.rs:11",
                "crates/bazhen-protocol/src/a.rs:14",
                "crates/bazhen-protocol/src/a.rs:17",
                "crates/bazhen-protocol/src/a.rs:20",
            ]
        );
    }

    #[test]
    fn names_an_enum_with_named_fields_that_no_tag_lets_refuse_an_array() {
        let tree: MemTree = [(
            "crates/bazhen-protocol/src/a.rs",
            format!(
                "{DERIVE}pub enum A {{ X {{ a: u8 }} }}\n\
                 {DERIVE}#[serde(tag = \"t\", content = \"c\", remote = \"B\")]\npub enum B {{ X {{ a: u8 }} }}\n"
            )
            .as_str(),
        )]
        .into_iter()
        .collect();
        let sources = Sources::read(&tree);
        let found: Vec<(Option<usize>, bool)> = failures(&sources, &BTreeSet::new())
            .iter()
            .map(|f| (f.line, f.message.contains("only a tagged enum")))
            .collect();
        assert_eq!(found, [(Some(2), true)]);
    }

    #[test]
    fn names_an_adjacently_tagged_enum_derived_without_its_own_remote_name() {
        assert_eq!(
            protocol(&format!(
                "{DERIVE}#[serde(tag = \"t\", content = \"c\")]\npub enum A {{ X, Y }}\n\
                 {DERIVE}#[serde(tag = \"t\", content = \"c\")]\npub enum B {{ X {{ a: u8 }} }}\n\
                 {DERIVE}#[serde(remote = \"C\", tag = \"t\", content = \"c\")]\npub enum C {{ X {{ a: u8 }}, Y }}\n"
            )),
            [
                "crates/bazhen-protocol/src/a.rs:3",
                "crates/bazhen-protocol/src/a.rs:6",
            ]
        );
    }

    #[test]
    fn names_each_type_objects_is_called_with_that_its_file_derives_without_its_own_remote() {
        let code = format!(
            "{DERIVE}#[serde(remote = \"Grant\")]\npub struct Grant {{ a: u8 }}\n\
             #[derive(Serialize)]\npub struct Hand {{ a: u8 }}\n\
             crate::object::objects!(Grant, Hand, Elsewhere,);\n\
             mod inner {{\n    crate::object::objects!(Grant);\n}}\n"
        );
        let tree: MemTree = [("crates/bazhen-protocol/src/a.rs", code.as_str())]
            .into_iter()
            .collect();
        let sources = Sources::read(&tree);
        let found: Vec<(Option<usize>, String)> = failures(&sources, &BTreeSet::new())
            .into_iter()
            .map(|f| (f.line, f.message))
            .collect();
        assert_eq!(found.len(), 2, "{found:?}");
        for ((line, message), name) in found.iter().zip(["Hand", "Elsewhere"]) {
            assert_eq!(*line, Some(6), "{message}");
            assert!(
                message.starts_with(&format!("objects! is called with {name},")),
                "{message}"
            );
        }
    }

    #[test]
    fn names_a_call_of_a_guarded_types_own_deserialize_from_any_crate() {
        let protocol = format!(
            "{DERIVE}#[serde(remote = \"Grant\")]\npub struct Grant {{ a: u8 }}\n\
             crate::object::objects!(Grant);\n"
        );
        let daemon = "fn f<D>(d: D) {\n    let _ = Grant::deserialize(d);\n}\n\
             fn g<D>(d: D) {\n    let _ = <Grant as serde::Deserialize>::deserialize(d);\n}\n\
             #[derive(serde::Deserialize)]\nstruct S {\n\
             #[serde(deserialize_with = \"bazhen_protocol::Grant::deserialize\")]\n    a: Grant,\n\
             #[serde(default, with = \"Grant\")]\n    b: Grant,\n\
             #[schemars(with = \"Grant\")]\n    c: Other,\n\
             #[serde(with = \"Other\")]\n    d: Other,\n}\n\
             fn h<D>(d: D) {\n    let _ = Other::deserialize(d);\n}\n";
        assert_eq!(
            found(&[
                ("crates/bazhen-protocol/src/a.rs", &protocol),
                ("crates/bazhen-daemon/src/x.rs", daemon),
                ("crates/bazhen-daemon/tests/t.rs", daemon),
            ]),
            [
                "crates/bazhen-daemon/src/x.rs:2",
                "crates/bazhen-daemon/src/x.rs:9",
                "crates/bazhen-daemon/src/x.rs:11",
            ]
        );
    }

    #[test]
    fn lets_be_a_call_of_a_guarded_types_own_deserialize_handed_the_deserializer_through_object() {
        let code = format!(
            "{DERIVE}#[serde(remote = \"Grant\")]\npub struct Grant {{ a: u8 }}\n\
             crate::object::objects!(Grant);\n\
             fn f<D>(d: D) {{\n    let _ = Grant::deserialize(crate::object::Object(d));\n}}\n\
             fn g<D>(d: D) {{\n    let _ = Grant::deserialize(Object(d));\n}}\n\
             fn h<D>(d: D) {{\n    let _ = Grant::deserialize(Object(d), x);\n}}\n\
             fn i<D>(d: D) {{\n    let _ = Grant::deserialize(NotObject(d));\n}}\n\
             fn j<D>(d: D) {{\n    let _ = Grant::deserialize(Object);\n}}\n\
             fn k<D>(d: D) {{\n    let _ = Grant::deserialize(Object[d]);\n}}\n\
             fn l<D>(d: D) {{\n    let _ = Grant::deserialize(other::object::Object(d));\n}}\n"
        );
        assert_eq!(
            protocol(&code),
            [
                "crates/bazhen-protocol/src/a.rs:9",
                "crates/bazhen-protocol/src/a.rs:12",
                "crates/bazhen-protocol/src/a.rs:15",
                "crates/bazhen-protocol/src/a.rs:18",
                "crates/bazhen-protocol/src/a.rs:21",
                "crates/bazhen-protocol/src/a.rs:24",
            ]
        );
    }

    #[test]
    fn lets_be_a_type_with_its_own_remote_name_one_read_from_no_object_tests_and_other_crates() {
        let guarded = format!(
            "{DERIVE}#[serde(remote = \"Grant\", rename_all = \"camelCase\")]\npub struct Grant {{ a: u8 }}\n\
             {DERIVE}#[serde(rename_all = \"camelCase\", remote = r\"Wait\", tag = \"on\")]\npub enum Wait {{ A {{ a: u8 }}, B }}\n\
             {DERIVE}#[serde(rename_all = \"lowercase\")]\npub enum Kind {{ A, B, #[serde(untagged)] U(String) }}\n\
             {DERIVE}pub struct Id(String);\n\
             #[derive(Serialize)]\npub struct Out {{ a: u8 }}\n\
             #[cfg(test)]\nmod tests {{\n{DERIVE}struct T {{ a: u8 }}\n}}\n\
             #[cfg(test)]\n{DERIVE}struct U {{ a: u8 }}\n"
        );
        let unguarded = format!("{DERIVE}pub struct Grant {{ a: u8 }}\n");
        assert_eq!(
            found(&[
                (
                    "crates/bazhen-protocol/src/lib.rs",
                    "mod a;\n#[cfg(test)]\nmod t;\n"
                ),
                ("crates/bazhen-protocol/src/a.rs", &guarded),
                ("crates/bazhen-protocol/src/t.rs", &unguarded),
                ("crates/bazhen-protocol/tests/x.rs", &unguarded),
                ("crates/bazhen-holder-proto/src/lib.rs", &unguarded),
            ]),
            Vec::<String>::new()
        );
    }
}
