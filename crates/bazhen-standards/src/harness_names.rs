//! Product code outside the crates `HARNESS_CRATES` frees names no harness: it asks the harness's
//! adapter, or reads its capabilities, so a harness is added in bazhen-harness alone. A name is an
//! identifier holding `codex`, `claude` or `opencode`, or such a word in a string. A name its
//! file's `HARNESS_NAMED` entry lists may stay, and so may an identifier `HARNESS_VOCABULARY`
//! frees. Each list is held both ways. Comments, test code and test-only modules aren't read.
//! `concat!`, `format!` and indexing `HarnessId::ALL` can still spell a harness, and so can
//! branching on a free name: accepted gaps.

use std::collections::{BTreeMap, BTreeSet};

use proc_macro2::{Delimiter, TokenStream, TokenTree};
use syn::ext::IdentExt as _;

use crate::finding::Finding;
use crate::lists::{Crates, HarnessWord};
use crate::rust_source::{Sources, group, is, is_punct, line};
use crate::test_code::product;
use crate::tree::Tree;

const LIST: &str = "standards/crates.toml";
const PROTOCOL: &str = "crates/bazhen-protocol/";

/// A name found in product code, at the line it is first on.
#[derive(Debug, PartialEq, Eq)]
struct Name {
    word: String,
    line: usize,
    literal: bool,
}

impl Name {
    /// The name as a `HARNESS_NAMED` entry lists it: a string's word with a leading `"`.
    fn entry(&self) -> String {
        if self.literal {
            format!("\"{}", self.word)
        } else {
            self.word.clone()
        }
    }
}

fn names_a_harness(word: &str) -> bool {
    let lower = word.to_ascii_lowercase();
    ["codex", "claude", "opencode"]
        .iter()
        .any(|harness| lower.contains(harness))
}

/// The words of `text` that name a harness: each run of letters, digits, `_` and `-` holding one.
fn harness_words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-'))
        .filter(|word| names_a_harness(word))
}

/// The names in `stream` that name a harness, each once as an identifier and once as a string's
/// word, at its first line, in order.
fn names(stream: TokenStream) -> Vec<Name> {
    let mut out = Vec::new();
    collect(stream, &mut out);
    out
}

fn collect(stream: TokenStream, out: &mut Vec<Name>) {
    let tokens: Vec<TokenTree> = stream.into_iter().collect();
    let mut i = 0;
    let add = |name: &str, line: usize, literal: bool, out: &mut Vec<Name>| {
        if !out.iter().any(|n| n.word == name && n.literal == literal) {
            out.push(Name {
                word: name.to_owned(),
                line,
                literal,
            });
        }
    };
    while let Some(token) = tokens.get(i) {
        if let Some(next) = past_doc(&tokens, i) {
            i = next;
            continue;
        }
        match token {
            TokenTree::Ident(ident) => {
                let name = ident.unraw().to_string();
                if names_a_harness(&name) {
                    add(&name, line(ident.span()), false, out);
                }
            }
            TokenTree::Literal(literal) => {
                if let Some(text) = text_of(literal) {
                    for word in harness_words(&text) {
                        add(word, line(literal.span()), true, out);
                    }
                }
            }
            TokenTree::Group(g) => collect(g.stream(), out),
            TokenTree::Punct(_) => {}
        }
        i += 1;
    }
}

/// Just past the doc comment, `///`, `//!` or `/** */`, that `tokens[i]` begins: a comment, not
/// code. Lexed, one is `#[doc = "…"]` with the comment's span on both its `#` and its `[…]`; a
/// `#[doc …]` written out is code, and read.
fn past_doc(tokens: &[TokenTree], i: usize) -> Option<usize> {
    let Some(TokenTree::Punct(pound)) = tokens.get(i) else {
        return None;
    };
    if pound.as_char() != '#' {
        return None;
    }
    let at = i + 1 + usize::from(is_punct(tokens.get(i + 1), '!'));
    let body = group(tokens.get(at), Delimiter::Bracket)?;
    let first = body.stream().into_iter().next();
    let doc = matches!(first, Some(TokenTree::Ident(doc)) if is(&doc, "doc"));
    (doc && pound.span().byte_range() == body.span().byte_range()).then_some(at + 1)
}

/// The text of a string or byte string literal.
fn text_of(literal: &proc_macro2::Literal) -> Option<String> {
    match syn::Lit::new(literal.clone()) {
        syn::Lit::Str(s) => Some(s.value()),
        syn::Lit::ByteStr(b) => Some(String::from_utf8_lossy(&b.value()).into_owned()),
        syn::Lit::CStr(c) => Some(c.value().to_string_lossy().into_owned()),
        _ => None,
    }
}

/// The crate `path` is in, if it is a file of a crate's `src/`.
pub(crate) fn src_crate(path: &str) -> Option<&str> {
    let (name, within) = path.strip_prefix("crates/")?.split_once('/')?;
    let rust = std::path::Path::new(within)
        .extension()
        .is_some_and(|e| e == "rs");
    (!name.is_empty() && within.starts_with("src/") && rust).then_some(name)
}

pub fn failures(
    tree: &dyn Tree,
    sources: &Sources,
    test_only: &BTreeSet<String>,
    crates: &Crates,
) -> Vec<Finding> {
    let product_names: BTreeMap<&str, Vec<Name>> = sources
        .parsed
        .iter()
        .filter(|(path, _)| src_crate(path).is_some() && !test_only.contains(*path))
        .map(|(path, source)| (path.as_str(), names(product(source.lexed.tokens.clone()))))
        .collect();
    let free = |file: &str| src_crate(file).is_some_and(|c| crates.harness_crates.contains_key(c));
    let mut out = vocabulary_failures(&product_names, &crates.harness_vocabulary);
    for (file, found) in product_names.iter().filter(|(file, _)| !free(file)) {
        out.extend(file_failures(file, found, crates));
    }
    out.extend(list_failures(tree, sources, &product_names, crates, free));
    out
}

/// The protocol's identifiers that `HARNESS_VOCABULARY` doesn't list, and what it lists that the
/// protocol doesn't name.
fn vocabulary_failures(
    product_names: &BTreeMap<&str, Vec<Name>>,
    vocabulary: &BTreeMap<String, HarnessWord>,
) -> Vec<Finding> {
    let protocol: BTreeSet<&str> = product_names
        .iter()
        .filter(|(path, _)| path.starts_with(PROTOCOL))
        .flat_map(|(_, names)| names.iter().filter(|n| !n.literal))
        .map(|n| n.word.as_str())
        .collect();
    let unlisted = protocol
        .iter()
        .filter(|n| !vocabulary.contains_key(**n))
        .map(|name| {
            Finding::new(
                "harness-names.vocabulary-unlisted",
                LIST,
                format!(
                    "bazhen-protocol names {name}, which HARNESS_VOCABULARY doesn't list. List it, \
                 free only if harness-blind code may name it, with why."
                ),
            )
        });
    let unused = vocabulary
        .keys()
        .filter(|n| !protocol.contains(n.as_str()))
        .map(|name| {
            Finding::new(
                "harness-names.vocabulary-unused",
                LIST,
                format!(
                    "HARNESS_VOCABULARY lists {name}, which bazhen-protocol's product code doesn't \
                 name. Drop it."
                ),
            )
        });
    unlisted.chain(unused).collect()
}

/// The names `file`, of a harness-blind crate, holds that its entry doesn't list, and the names
/// its entry lists that it no longer holds.
fn file_failures(file: &str, found: &[Name], crates: &Crates) -> Vec<Finding> {
    let listed: BTreeSet<&str> = crates
        .harness_named
        .get(file)
        .map_or_else(BTreeSet::new, |entry| {
            entry.names.iter().map(String::as_str).collect()
        });
    let mut out = Vec::new();
    for name in found {
        let vocabulary = crates.harness_vocabulary.get(&name.word);
        let freed = !name.literal && vocabulary.is_some_and(|w| w.free);
        if freed || listed.contains(name.entry().as_str()) {
            continue;
        }
        let shown = if name.literal {
            format!("\"{}\"", name.word)
        } else {
            name.word.clone()
        };
        out.push(
            Finding::new(
                "harness-names.names-harness",
                file,
                format!(
                    "names a harness (`{shown}`). Code outside the crates in HARNESS_CRATES asks \
                     the harness's adapter, or reads its capabilities; a name it must hold goes \
                     in its file's HARNESS_NAMED entry in standards/crates.toml, with why."
                ),
            )
            .at_line(name.line),
        );
    }
    for name in listed
        .iter()
        .filter(|l| !found.iter().any(|n| n.entry() == **l))
    {
        out.push(Finding::new(
            "harness-names.named-not-held",
            LIST,
            format!(
                "HARNESS_NAMED lists {name} for {file}, which no longer holds it. Drop the name."
            ),
        ));
    }
    out
}

/// The crates `HARNESS_CRATES` lists that are missing, and the files `HARNESS_NAMED` lists that
/// aren't product code or whose crate is freed.
fn list_failures(
    tree: &dyn Tree,
    sources: &Sources,
    product_names: &BTreeMap<&str, Vec<Name>>,
    crates: &Crates,
    free: impl Fn(&str) -> bool,
) -> Vec<Finding> {
    let mut out = Vec::new();
    for crate_name in crates.harness_crates.keys() {
        let prefix = format!("crates/{crate_name}/");
        if !tree.paths().iter().any(|p| p.starts_with(&prefix)) {
            out.push(Finding::new(
                "harness-names.crate-missing",
                LIST,
                format!("HARNESS_CRATES lists missing {crate_name}."),
            ));
        }
    }
    for file in crates.harness_named.keys() {
        if !product_names.contains_key(file.as_str()) {
            // A file that failed to parse is rust.unparsed's finding, not this list's.
            if sources.parsed.contains_key(file) || !sources.holds(file, tree) {
                out.push(Finding::new(
                    "harness-names.named-not-product",
                    LIST,
                    format!("HARNESS_NAMED lists {file}, which isn't product code."),
                ));
            }
        } else if free(file) {
            out.push(Finding::new(
                "harness-names.named-freed",
                LIST,
                format!("HARNESS_NAMED lists {file}, whose crate HARNESS_CRATES frees already."),
            ));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lists::{HarnessNamed, Reasons};
    use crate::rust_source::tests::lexed;
    use crate::test_code::test_only_files;
    use crate::tree::MemTree;

    const PROTOCOL_LIB: &str = "pub enum HarnessId { ClaudeCode, Codex }\nimpl HarnessId { fn as_str(self) -> &str { match self { Self::Codex => \"codex\" } } }\npub enum MailboxState { QueuedInCodex }\npub enum ExternalRefKind { #[serde(rename = \"codex-thread\")] CodexThread }\npub struct DaemonDoctor { pub codex: Option<u8> }\n";

    fn crates(vocabulary: &[(&str, bool)], named: &[(&str, &[&str])]) -> Crates {
        let harness_vocabulary = vocabulary
            .iter()
            .map(|&(n, free)| {
                let word = HarnessWord {
                    free,
                    why: "w".to_owned(),
                };
                (n.to_owned(), word)
            })
            .collect();
        let harness_named = named
            .iter()
            .map(|&(file, names)| {
                let entry = HarnessNamed {
                    names: names.iter().map(|&n| n.to_owned()).collect(),
                    why: "w".to_owned(),
                };
                (file.to_owned(), entry)
            })
            .collect();
        Crates {
            heavy_crates: Vec::new(),
            unsafe_modules: Reasons::new(),
            cfg_allowed: Reasons::new(),
            cfg_values: BTreeMap::new(),
            macro_modules: Reasons::new(),
            panic_hook_exempt: Reasons::new(),
            rust_flag_exempt: Reasons::new(),
            heavy_allowed: Reasons::new(),
            harness_crates: [("bazhen-protocol".to_owned(), "the wire".to_owned())].into(),
            harness_vocabulary,
            harness_named,
            core_crates: Reasons::new(),
            outside_core: Reasons::new(),
            crate_deps: BTreeMap::new(),
            named_by_one: BTreeMap::new(),
            crate_lines_default: usize::MAX,
            crate_lines_max: BTreeMap::new(),
            workflow_words: Reasons::new(),
            workflow_named: BTreeMap::new(),
            workflow_free: BTreeMap::new(),
            workflow_tables: BTreeMap::new(),
            workflow_renamed: BTreeMap::new(),
        }
    }

    const VOCABULARY: &[(&str, bool)] = &[
        ("ClaudeCode", false),
        ("Codex", false),
        ("CodexThread", false),
        ("QueuedInCodex", true),
        ("codex", false),
    ];

    /// Each finding as `<rule> <file>:<line>`, the protocol's lib beside `files`.
    fn found(files: &[(&str, &str)], lists: &Crates) -> Vec<String> {
        let mut tree: MemTree = files.iter().copied().collect();
        if !files.iter().any(|(p, _)| p.starts_with(PROTOCOL)) {
            tree = files
                .iter()
                .copied()
                .chain([("crates/bazhen-protocol/src/lib.rs", PROTOCOL_LIB)])
                .collect();
        }
        let sources = Sources::read(&tree);
        let test_only = test_only_files(&sources);
        failures(&tree, &sources, &test_only, lists)
            .iter()
            .map(|f| {
                let rule = f.rule.trim_start_matches("harness-names.");
                format!("{rule} {}:{}", f.file, f.line.unwrap_or(0))
            })
            .collect()
    }

    #[test]
    fn reads_each_identifier_and_each_strings_words_once_and_no_comment() {
        let text = "/// Codex\n//! claude\n// codex\n/* Claude */\nfn as_codex(r#codex: u8) -> &str {\n    let _ = as_codex;\n    \"bazhen-codex-thread, CLAUDE_x\"\n}\nconst B: &[u8] = b\"codex\";\nconst N: u8 = 1;\n#[doc = \"Claude\"]\n#[doc(alias = \"codex_alias\")]\nfn f() {}\n";
        let shown: Vec<String> = names(lexed(text).tokens)
            .iter()
            .map(|n| format!("{} {}", n.entry(), n.line))
            .collect();
        assert_eq!(
            shown,
            [
                "as_codex 5",
                "codex 5",
                "\"bazhen-codex-thread 7",
                "\"CLAUDE_x 7",
                "\"codex 9",
                "\"Claude 11",
                "\"codex_alias 12"
            ]
        );
    }

    #[test]
    fn reads_each_harness_s_name_whatever_its_case_and_what_it_is_part_of() {
        let text = "fn f() { OpencodeSession; \"an opencode-session\"; ClaudeCode; CODEX_HOME; open_code; }";
        let shown: Vec<String> = names(lexed(text).tokens).iter().map(Name::entry).collect();
        let named = [
            "OpencodeSession",
            "\"opencode-session",
            "ClaudeCode",
            "CODEX_HOME",
        ];
        assert_eq!(shown, named);
    }

    #[test]
    fn frees_only_a_free_vocabulary_identifier_never_a_bound_one_a_string_or_a_field_name() {
        let files = [
            (
                "crates/bazhen-daemon/src/route.rs",
                "fn a() -> bool { s == MailboxState::QueuedInCodex }\nfn b() -> bool { h == \"codex\" }\nmod codex;\nfn c() -> bool { k == ExternalRefKind::CodexThread }\nfn d() -> &str { \"QueuedInCodex\" }\n",
            ),
            (
                "crates/bazhen-store/src/sql.rs",
                "const Q: &str = \"SELECT id WHERE harness = 'codex'\";\n",
            ),
        ];
        assert_eq!(
            found(&files, &crates(VOCABULARY, &[])),
            [
                "names-harness crates/bazhen-daemon/src/route.rs:2",
                "names-harness crates/bazhen-daemon/src/route.rs:3",
                "names-harness crates/bazhen-daemon/src/route.rs:4",
                "names-harness crates/bazhen-daemon/src/route.rs:5",
                "names-harness crates/bazhen-store/src/sql.rs:1",
            ]
        );
    }

    #[test]
    fn holds_the_vocabulary_to_the_protocols_identifiers_both_ways_its_strings_aside() {
        let files = [(
            "crates/bazhen-protocol/src/lib.rs",
            "pub enum A { CodexNew, Codex }\nconst S: &str = \"claude-only\";\n#[cfg(test)]\nconst T: u8 = ClaudeTest;\n",
        )];
        let lists = crates(&[("Codex", false), ("ClaudeGone", true)], &[]);
        let found = failures_of(&files, &lists);
        assert_eq!(
            found,
            [
                "standards/crates.toml: bazhen-protocol names CodexNew, which HARNESS_VOCABULARY \
                 doesn't list. List it, free only if harness-blind code may name it, with why.",
                "standards/crates.toml: HARNESS_VOCABULARY lists ClaudeGone, which \
                 bazhen-protocol's product code doesn't name. Drop it.",
            ]
        );
    }

    fn failures_of(files: &[(&str, &str)], lists: &Crates) -> Vec<String> {
        let tree: MemTree = files.iter().copied().collect();
        let sources = Sources::read(&tree);
        failures(&tree, &sources, &test_only_files(&sources), lists)
            .iter()
            .map(ToString::to_string)
            .collect()
    }

    #[test]
    fn reads_neither_comments_test_code_tests_nor_a_test_only_module() {
        let files = [
            (
                "crates/bazhen-daemon/src/route.rs",
                "// Codex\n/** claude */\nfn a() {}\n#[cfg(test)]\nmod tests { const C: &str = \"codex\"; }\nstruct S { #[cfg(test)] codex: u8, n: u8 }\n",
            ),
            (
                "crates/bazhen-daemon/src/lib.rs",
                "#[cfg(test)]\nmod fixture;\n",
            ),
            ("crates/bazhen-daemon/src/fixture.rs", "fn codex() {}\n"),
            ("crates/bazhen-daemon/tests/codex.rs", "fn codex() {}\n"),
        ];
        assert_eq!(
            found(&files, &crates(VOCABULARY, &[])),
            Vec::<String>::new()
        );
    }

    #[test]
    fn takes_the_names_an_entry_lists_holding_each_entry_and_each_kind_apart() {
        let files = [
            (
                "crates/bazhen-daemon/src/route.rs",
                "fn as_codex() { \"bazhen-codex-thread\"; Codex }\nfn codex() { \"as_codex\"; }\n",
            ),
            ("crates/bazhen-daemon/src/bad.rs", "fn (\n"),
        ];
        let lists = crates(
            VOCABULARY,
            &[
                (
                    "crates/bazhen-daemon/src/route.rs",
                    &["as_codex", "\"bazhen-codex-thread", "codex_gone"],
                ),
                ("crates/bazhen-daemon/src/bad.rs", &[]),
                ("crates/bazhen-core/src/g.rs", &[]),
                ("crates/bazhen-protocol/src/lib.rs", &["Codex"]),
            ],
        );
        assert_eq!(
            found(&files, &lists),
            [
                "names-harness crates/bazhen-daemon/src/route.rs:1",
                "names-harness crates/bazhen-daemon/src/route.rs:2",
                "names-harness crates/bazhen-daemon/src/route.rs:2",
                "named-not-held standards/crates.toml:0",
                "named-not-product standards/crates.toml:0",
                "named-freed standards/crates.toml:0",
            ]
        );
    }

    #[test]
    fn refuses_a_freed_crate_that_doesnt_exist() {
        let files = [("crates/bazhen-peer/src/lib.rs", "")];
        assert_eq!(
            failures_of(&files, &crates(&[], &[])),
            ["standards/crates.toml: HARNESS_CRATES lists missing bazhen-protocol."]
        );
    }
}
