//! Each type of bazhen-protocol's product code that serde reads as a JSON object refuses an array
//! for it. serde's derive reads a struct with named fields from an array of its fields too, and an
//! internally tagged enum from its tag and fields in an array; the schema says object, and the
//! derive only refuses an array when called through `object::Object`. So each such type is derived
//! with `#[serde(remote = "<its own name>")]`, and `objects!` writes the trait impls that call it
//! through `Object`; a type the macro isn't called with has no `Deserialize`, which the compiler
//! names. An enum that holds fields and isn't internally tagged can't be guarded that way.

use std::collections::BTreeSet;

use proc_macro2::{TokenStream, TokenTree};
use syn::{Attribute, Fields, Item, Meta};

use crate::finding::Finding;
use crate::rust_source::{Sources, line};

const PROTOCOL: &str = "crates/bazhen-protocol/src/";

pub fn failures(sources: &Sources, test_only: &BTreeSet<String>) -> Vec<Finding> {
    let mut out = Vec::new();
    for (file, source) in &sources.parsed {
        if file.starts_with(PROTOCOL) && !test_only.contains(file) {
            items(file, &source.file.items, &mut out);
        }
    }
    out
}

fn items(file: &str, items: &[Item], out: &mut Vec<Finding>) {
    for item in items {
        let (name, attrs, shape) = match item {
            Item::Mod(m) => {
                if let Some((_, inner)) = m.content.as_ref().filter(|_| !cfg_test(&m.attrs)) {
                    self::items(file, inner, out);
                }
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
            out.extend(judge(file, name, &serde_args(attrs), shape));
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
    let tagged = arg(serde, "tag").is_some() && arg(serde, "content").is_none();
    let message = match (shape, arg(serde, "remote")) {
        (Shape::Enum { named: false }, _) if !tagged => return None,
        (Shape::Enum { named: true }, _) if !tagged => format!(
            "serde's derive reads {want}'s variants with named fields from a JSON array, and \
             only an internally tagged enum can be made to refuse it: give it \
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
    Some(Finding::new("protocol.object-remote", file, message).at_line(line(name.span())))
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
            .map(|f| (f.line, f.message.contains("only an internally tagged enum")))
            .collect();
        assert_eq!(found, [(Some(2), true), (Some(5), true)]);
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
