//! What a crate has that only one other may name, as `NAMED_BY_ONE` in standards/crates.toml lists
//! it: who may make a caller. In any other crate's product code, a path from the listed crate that
//! reaches such a name is refused, and so is one that would bring it in unnamed: a glob, the module
//! it is in, or the crate itself. The crate that may name it hands it on by no `pub use` or
//! `pub type`. The list is held both ways. Test code isn't read. A public function, field or
//! constant of the crate that may, which gives another what the name gives, is for the reviewer to
//! see.

use std::collections::{BTreeMap, BTreeSet};

use proc_macro2::{Delimiter, TokenStream, TokenTree};
use syn::ext::IdentExt as _;

use crate::crate_names::Manifests;
use crate::finding::Finding;
use crate::harness_names::src_crate;
use crate::lists::NamedByOne;
use crate::rust_source::{Sources, is_punct, line};
use crate::test_code::product;
use crate::tree::Tree;

const LIST: &str = "standards/crates.toml";

/// A path in product code, a `use`'s or any other. A glob is the path it takes every name from.
#[derive(Debug)]
struct Written {
    segments: Vec<String>,
    line: usize,
    /// Whether a `pub use`, `pub type` or `pub extern crate` hands it on to other crates.
    handed_on: bool,
}

pub fn failures(
    tree: &dyn Tree,
    sources: &Sources,
    test_only: &BTreeSet<String>,
    listed: &BTreeMap<String, NamedByOne>,
) -> Vec<Finding> {
    let written: Vec<(&str, &str, Vec<Written>)> = sources
        .parsed
        .iter()
        .filter(|(file, _)| !test_only.contains(*file))
        .filter_map(|(file, source)| {
            let mut out = Vec::new();
            collect(product(source.lexed.tokens.clone()), &[], false, &mut out);
            Some((src_crate(file)?, file.as_str(), out))
        })
        .collect();
    let dirs: BTreeSet<String> = written
        .iter()
        .map(|(krate, ..)| format!("crates/{krate}"))
        .collect();
    let crates = Manifests::read(tree).crates(&dirs.into_iter().collect::<Vec<_>>());
    let mut out = Vec::new();
    for (owner, entry) in listed {
        let dir = format!("crates/{owner}");
        let called: Vec<String> = crates
            .iter()
            .filter(|c| c.dir == dir)
            .flat_map(|c| c.idents.clone())
            .collect();
        let names: Vec<Vec<&str>> = entry
            .names
            .iter()
            .map(|n| n.split("::").collect())
            .collect();
        for name in names.iter().filter(|name| !declared(sources, owner, name)) {
            out.push(Finding::new(
                "one-names.missing",
                LIST,
                format!(
                    "NAMED_BY_ONE lists {} of {owner}, which has no such name. Drop it, or list \
                     the name it goes by now.",
                    name.join("::")
                ),
            ));
        }
        for (krate, file, paths) in written.iter().filter(|(krate, ..)| krate != owner) {
            let may = *krate == entry.by;
            for path in paths.iter().filter(|path| path.handed_on || !may) {
                let found = names
                    .iter()
                    .find(|name| reaches(path, &called, name) || (may && passes_on(path, name)));
                if let Some(name) = found {
                    out.push(refused(file, path, (owner, entry), name, may));
                }
            }
        }
    }
    out
}

/// Whether `path` starts at the crate `called` names and reaches `name`, or stops on the way to it.
fn reaches(path: &Written, called: &[String], name: &[&str]) -> bool {
    path.segments.split_first().is_some_and(|(first, rest)| {
        called.contains(first) && rest.iter().zip(name).all(|(a, b)| a == b)
    })
}

/// Whether `path`, from wherever it starts, goes through the last word of `name`: how a crate that
/// took it under a module of its own would hand it on.
fn passes_on(path: &Written, name: &[&str]) -> bool {
    name.last()
        .is_some_and(|last| path.segments.iter().any(|segment| segment == last))
}

fn refused(
    file: &str,
    path: &Written,
    (owner, entry): (&str, &NamedByOne),
    name: &[&str],
    may: bool,
) -> Finding {
    let (path_text, name, by, why) = (
        path.segments.join("::"),
        name.join("::"),
        &entry.by,
        &entry.why,
    );
    let (rule, message) = if may {
        (
            "one-names.handed-on",
            format!(
                "hands on `{path_text}`, by which another crate could name {name} of {owner}: \
                 {why}. Make it `pub(crate)`."
            ),
        )
    } else {
        (
            "one-names.named",
            format!(
                "`{path_text}` reaches {name} of {owner}, which only {by} may name: {why}. Name \
                 what the code uses, one by one; if it needs this one, it goes in {by} \
                 (docs/standards/rust.md § Crates)."
            ),
        )
    };
    Finding::new(rule, file, message).at_line(path.line)
}

/// Whether the crate `owner` declares `name`, a path from its root.
fn declared(sources: &Sources, owner: &str, name: &[&str]) -> bool {
    let Some((last, modules)) = name.split_last() else {
        return false;
    };
    let within = modules.join("/");
    let files = if modules.is_empty() {
        vec![format!("crates/{owner}/src/lib.rs")]
    } else {
        ["", "/mod"]
            .map(|end| format!("crates/{owner}/src/{within}{end}.rs"))
            .to_vec()
    };
    files
        .iter()
        .filter_map(|f| sources.parsed.get(f))
        .any(|source| {
            let tokens: Vec<TokenTree> = product(source.lexed.tokens.clone()).into_iter().collect();
            tokens.windows(2).any(|pair| {
                matches!(pair, [TokenTree::Ident(kind), TokenTree::Ident(item)]
                if ["mod", "fn", "struct", "enum", "trait", "type"].iter().any(|k| kind == k)
                    && item.unraw() == last)
            })
        })
}

/// Every path in `stream`. `within` is the path before the group of a `use` that `stream` is, and
/// empty in any other code; `handed_on` whether a `pub use` or a `pub type` holds `stream`.
fn collect(stream: TokenStream, within: &[String], handed_on: bool, out: &mut Vec<Written>) {
    let tokens: Vec<TokenTree> = stream.into_iter().collect();
    let word = |i: usize, is: &str| matches!(tokens.get(i), Some(TokenTree::Ident(w)) if w == is);
    let mut handed_on = handed_on;
    let mut i = 0;
    while let Some(token) = tokens.get(i) {
        let next = i + 1;
        i = match token {
            TokenTree::Ident(_) if word(i, "pub") => {
                handed_on = word(next, "use")
                    || word(next, "type")
                    || (word(next, "extern") && word(next + 1, "crate"));
                next
            }
            // The name a `use` gives what it takes in a group, which is no path.
            TokenTree::Ident(_) if word(i, "as") && !within.is_empty() => next + 1,
            TokenTree::Ident(ident) if starts_a_path(ident) => {
                path_at(&tokens, i, (within, handed_on), out)
            }
            TokenTree::Punct(star) if star.as_char() == '*' && !within.is_empty() => {
                out.push(Written {
                    segments: within.to_vec(),
                    line: line(star.span()),
                    handed_on,
                });
                next
            }
            TokenTree::Punct(end) if end.as_char() == ';' => {
                handed_on = false;
                next
            }
            TokenTree::Group(group) => {
                collect(group.stream(), &[], handed_on, out);
                next
            }
            _ => next,
        };
    }
}

/// Reads the path that begins at `tokens[i]`, and each one of the group it may end in: where the
/// code after it begins.
fn path_at(
    tokens: &[TokenTree],
    mut i: usize,
    (within, handed_on): (&[String], bool),
    out: &mut Vec<Written>,
) -> usize {
    let mut segments = within.to_vec();
    let mut at = 0;
    while let Some(TokenTree::Ident(ident)) = tokens.get(i) {
        let segment = ident.unraw().to_string();
        // In a group, `self` is the path before it.
        if segment != "self" || segments.is_empty() {
            segments.push(segment);
        }
        at = line(ident.span());
        i += 1;
        if !(is_punct(tokens.get(i), ':') && is_punct(tokens.get(i + 1), ':')) {
            break;
        }
        i += 2;
        match tokens.get(i) {
            Some(TokenTree::Group(group)) if group.delimiter() == Delimiter::Brace => {
                collect(group.stream(), &segments, handed_on, out);
                return i + 1;
            }
            // A glob, which is the path before it.
            Some(TokenTree::Punct(star)) if star.as_char() == '*' => {
                i += 1;
                break;
            }
            _ => {}
        }
    }
    out.push(Written {
        segments,
        line: at,
        handed_on,
    });
    i
}

/// Whether a path can begin with `ident`: any name, and of the keywords those that name a module.
fn starts_a_path(ident: &proc_macro2::Ident) -> bool {
    ["crate", "self", "super", "Self"]
        .iter()
        .any(|k| ident == k)
        || syn::parse2::<syn::Ident>(TokenTree::from(ident.clone()).into()).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_code::test_only_files;
    use crate::tree::MemTree;

    /// What is refused of `file` in a workspace where `door` has `keys` and `who::called`, which
    /// only `house` may name: each by its rule and the path it names.
    fn found(file: &str, text: &str) -> Vec<String> {
        found_of(&["keys", "who::called"], "", file, text)
    }

    fn found_of(names: &[&str], manifest: &str, file: &str, text: &str) -> Vec<String> {
        let mut tree = MemTree::default();
        for (path, text) in [
            ("crates/door/Cargo.toml", "[package]\nname = \"door\"\n"),
            ("crates/door/src/lib.rs", "pub mod keys;\npub mod who;\n"),
            ("crates/door/src/keys.rs", "pub struct Key;\n"),
            (
                "crates/door/src/who.rs",
                "pub struct Caller;\npub fn called() {}\nfn f() { crate::keys::Key; }\n",
            ),
            ("crates/guest/Cargo.toml", manifest),
            (file, text),
        ] {
            tree.insert(path, text);
        }
        let sources = Sources::read(&tree);
        let entry = NamedByOne {
            by: "house".to_owned(),
            names: names.iter().map(|&n| n.to_owned()).collect(),
            why: "it opens the door".to_owned(),
        };
        failures(
            &tree,
            &sources,
            &test_only_files(&sources),
            &BTreeMap::from([("door".to_owned(), entry)]),
        )
        .into_iter()
        .map(|f| {
            let path = f.message.split('`').nth(1).unwrap_or(&f.message);
            format!("{} {}", f.rule, path)
        })
        .collect()
    }

    const GUEST: &str = "crates/guest/src/lib.rs";

    #[test]
    fn refuses_a_listed_name_wherever_another_crate_names_it() {
        for (text, path) in [
            ("use door::keys::Key;", "door::keys::Key"),
            (
                "use door::{who::{Caller, called as c}};",
                "door::who::called",
            ),
            ("fn f() { ::door::who::called() }", "door::who::called"),
            ("fn f(k: &mut door::keys::Key) {}", "door::keys::Key"),
            ("fn f() { run!(door::r#keys::Key) }", "door::keys::Key"),
        ] {
            assert_eq!(
                found(GUEST, text),
                [format!("one-names.named {path}")],
                "{text}"
            );
        }
    }

    #[test]
    fn refuses_what_would_bring_a_listed_name_in_unnamed() {
        for (text, path) in [
            ("use door::*;", "door"),
            ("use door as d;", "door"),
            ("extern crate door as d;", "door"),
            ("use door::who;", "door::who"),
            ("use door::who::*;", "door::who"),
            ("use door::who::{self, Caller};", "door::who"),
            ("use door::{who::{*}};", "door::who"),
        ] {
            assert_eq!(
                found(GUEST, text),
                [format!("one-names.named {path}")],
                "{text}"
            );
        }
    }

    #[test]
    fn refuses_a_listed_name_of_a_crate_taken_under_another_name() {
        let manifest = "[package]\nname = \"guest\"\n[dependencies]\ngate = { path = \"../door\", package = \"door\" }\n";
        assert_eq!(
            found_of(&["keys"], manifest, GUEST, "use gate::keys::Key;"),
            ["one-names.named gate::keys::Key"]
        );
    }

    #[test]
    fn lets_the_one_crate_name_it_and_hand_it_on_to_no_other() {
        let house = "crates/house/src/lib.rs";
        for text in [
            "pub(crate) use door::{keys, who::called};",
            "use door::keys::Key; pub use door::who::Caller;",
            "pub fn f() { door::who::called() }",
            "pub(crate) type Key = door::keys::Key;",
            "pub type Caller = door::who::Caller; use door::keys;",
        ] {
            assert_eq!(found(house, text), Vec::<String>::new(), "{text}");
        }
        for (text, path) in [
            ("pub use door::keys::Key;", "door::keys::Key"),
            (
                "pub use door::{who::{Caller, called}};",
                "door::who::called",
            ),
            ("pub use door::who::*;", "door::who"),
            ("pub extern crate door;", "door"),
            ("pub use {door::keys::Key};", "door::keys::Key"),
            ("pub type Key = door::keys::Key;", "door::keys::Key"),
            (
                "pub type Keys = (u8, Vec<door::keys::Key>);",
                "door::keys::Key",
            ),
            ("pub use crate::keys::Key;", "crate::keys::Key"),
        ] {
            assert_eq!(
                found(house, text),
                [format!("one-names.handed-on {path}")],
                "{text}"
            );
        }
    }

    #[test]
    fn takes_every_other_name_and_what_only_tests_build() {
        for text in [
            "use door::who::Caller;",
            "pub(crate) use door::{accept, who::{Caller as called, caller_of}};",
            "fn called(keys: u8) { keys.called(); who::called(); }",
            "#[cfg(test)]\nmod tests { use door::keys::Key; }",
            "/// As `door::keys` does.\nfn f() {}",
        ] {
            assert_eq!(found(GUEST, text), Vec::<String>::new(), "{text}");
        }
    }

    #[test]
    fn refuses_a_listed_name_its_crate_doesnt_have() {
        let missing = |names| {
            found_of(names, "", GUEST, "")
                .iter()
                .map(|f| f.split(" of ").next().unwrap_or_default().to_owned())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            [
                missing(&["keys", "who::called"]),
                missing(&["locks", "who::asked"]),
            ],
            [
                vec![],
                vec![
                    "one-names.missing NAMED_BY_ONE lists locks".to_owned(),
                    "one-names.missing NAMED_BY_ONE lists who::asked".to_owned(),
                ],
            ]
        );
    }
}
