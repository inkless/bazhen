//! What in the workspace's product Rust may write an impl the decoder rule can't read: a macro
//! that is neither std's nor one `FOREIGN_MACROS` pins, or an attribute that isn't the compiler's
//! own or a derive's helper. Such an impl may answer a call the rule would clear, so a file with
//! one lets any type answer any name, and a type an unread attribute is on may answer any.
//!
//! One macro of the workspace's own is read: `objects!`, in `OBJECTS_FILE`, whose body is
//! `OBJECTS_BODY` token for token and which no other macro shares a name with. It writes, for each
//! type it is called with, a `Deserialize` impl that hands the remote derive's inherent
//! `deserialize` a deserializer refusing an array for an object, and a `Serialize` impl that calls
//! the inherent `serialize`. Each type it takes has a serde derive, so the scan already reads it as
//! one any impl of serde's traits may be written for; the two impls answer only serde's calls, and
//! each method is a call the derive wrote. A call of it by `OBJECTS_PATH` is read where that path
//! resolves, through the modules, to it: from a module of its crate's library, whose `object` is
//! `OBJECTS_FILE`'s module, binding `objects` by its one `use objects;` beside the macro, and only
//! while the crate has no root but its library. Any other body, place, name, binding or call is
//! unread, as every other macro of ours is.

use std::str::FromStr as _;

use std::collections::{BTreeMap, BTreeSet};

use proc_macro2::{Delimiter, LineColumn, TokenStream, TokenTree};
use syn::ext::IdentExt as _;
use toml::{Table, Value};

use crate::crate_names::Manifests;
use crate::finding::Finding;
use crate::lists::{ForeignMacro, ReadCrate};
use crate::product::Product;
use crate::resolver::{ItemId, ModuleId, ModuleTable, Node, path_before};
use crate::rust_source::{is_punct, line};
use crate::tree::Tree;

const LIST: &str = "standards/decoders.toml";

/// The file `objects!` is defined in, the module that file is, and the root of the library whose
/// modules may call it.
const OBJECTS_FILE: &str = "crates/bazhen-protocol/src/object.rs";
const OBJECTS_MODULE: &str = "object";
const OBJECTS_LIB: &str = "crates/bazhen-protocol/src/lib.rs";
const OBJECTS_NAME: &str = "objects";

/// The one path `objects!` is read when called by.
const OBJECTS_PATH: [&str; 3] = ["crate", OBJECTS_MODULE, OBJECTS_NAME];

/// The body of `objects!`, its `macro_rules!` braces' contents, which only its tokens must match.
const OBJECTS_BODY: &str = r"
    ($($name:ident),+ $(,)?) => {
        $(
            impl<'de> ::serde::Deserialize<'de> for $name {
                fn deserialize<D: ::serde::Deserializer<'de>>(
                    deserializer: D,
                ) -> ::core::result::Result<Self, D::Error> {
                    $name::deserialize($crate::object::Object(deserializer))
                }
            }

            impl ::serde::Serialize for $name {
                fn serialize<S: ::serde::Serializer>(
                    &self,
                    serializer: S,
                ) -> ::core::result::Result<S::Ok, S::Error> {
                    $name::serialize(self, serializer)
                }
            }
        )+
    };
";

/// Where Cargo.lock says a package from crates.io comes from. A git or path source, or a path
/// `[patch]`, has another or none, and code no review read; a `[replace]` keeps it, and adds a
/// `replace` naming the package built instead.
const CRATES_IO: &str = "registry+https://github.com/rust-lang/crates.io-index";

/// The stable macros of std whose expansion writes no impl but one it is handed, which the scan
/// names (`Scan::handed`). `include!` isn't one: it brings in code the scan doesn't read. Nor is
/// `cfg_select!`: it writes its arm's tokens as they are, impls included.
const STD_MACROS: [&str; 49] = [
    "addr_of",
    "addr_of_mut",
    "asm",
    "assert",
    "assert_eq",
    "assert_matches",
    "assert_ne",
    "cfg",
    "column",
    "compile_error",
    "concat",
    "dbg",
    "debug_assert",
    "debug_assert_eq",
    "debug_assert_matches",
    "debug_assert_ne",
    "env",
    "eprint",
    "eprintln",
    "file",
    "format",
    "format_args",
    "global_asm",
    "include_bytes",
    "include_str",
    "is_aarch64_feature_detected",
    "is_loongarch_feature_detected",
    "is_riscv_feature_detected",
    "is_s390x_feature_detected",
    "is_x86_feature_detected",
    "line",
    "matches",
    "module_path",
    "naked_asm",
    "offset_of",
    "option_env",
    "panic",
    "pin",
    "print",
    "println",
    "ready",
    "stringify",
    "thread_local",
    "todo",
    "unimplemented",
    "unreachable",
    "vec",
    "write",
    "writeln",
];

/// The macros of `STD_MACROS` a file names only by a path or a `use`: the rest are in its prelude.
const UNPRELUDED_MACROS: [&str; 14] = [
    "addr_of",
    "addr_of_mut",
    "asm",
    "assert_matches",
    "debug_assert_matches",
    "global_asm",
    "is_aarch64_feature_detected",
    "is_loongarch_feature_detected",
    "is_riscv_feature_detected",
    "is_s390x_feature_detected",
    "naked_asm",
    "offset_of",
    "pin",
    "ready",
];

/// The attributes the compiler reads itself, which write no item.
const BUILTIN_ATTRIBUTES: [&str; 17] = [
    "allow",
    "cfg",
    "cold",
    "deny",
    "deprecated",
    "doc",
    "expect",
    "forbid",
    "ignore",
    "inline",
    "must_use",
    "non_exhaustive",
    "repr",
    "should_panic",
    "test",
    "track_caller",
    "warn",
];

/// The derives of std. Each writes an impl, for the type derived only, of a trait whose methods
/// a carrier's own can't lose a call to.
const STD_DERIVES: [&str; 9] = [
    "Clone",
    "Copy",
    "Debug",
    "Default",
    "Eq",
    "Hash",
    "Ord",
    "PartialEq",
    "PartialOrd",
];

/// The helper attributes of the derives the workspace uses (serde's, thiserror's, Default's,
/// schemars'), which the derive reads and the compiler drops.
const DERIVE_HELPERS: [&str; 7] = [
    "backtrace",
    "default",
    "error",
    "from",
    "schemars",
    "serde",
    "source",
];

/// Words that may come right before a `!` that negates, as `if !(x)` does.
const KEYWORDS: [&str; 15] = [
    "as", "break", "else", "if", "in", "let", "loop", "match", "move", "mut", "return", "unsafe",
    "where", "while", "yield",
];

/// What the decoder rule takes from the workspace's macros and attributes.
#[derive(Debug, Default)]
pub struct Macros {
    /// The macros of `FOREIGN_MACROS` held to the source a review read.
    pub pinned: BTreeSet<String>,
    /// The product files a macro or attribute may write an impl in that the scan can't read.
    pub unread: BTreeSet<String>,
    /// The structs an attribute the scan can't read is on: a derive not std's, or one that isn't
    /// the compiler's own, which may write any impl or rewrite the type whole.
    pub opaque: BTreeSet<ItemId>,
    /// Why a pin doesn't hold, and each entry no product code calls.
    pub failures: Vec<Finding>,
}

impl Macros {
    pub fn read(
        tree: &dyn Tree,
        table: &ModuleTable<'_>,
        product: &Product,
        foreign: &BTreeMap<String, ForeignMacro>,
        manifests: &Manifests,
    ) -> Self {
        let (pinned, mut failures) = pins(tree, foreign, manifests);
        let mut defined = Vec::new();
        for (file, tokens) in &product.tokens {
            let mut defs = Vec::new();
            macro_rules(tokens.clone(), &mut defs);
            defined.extend(defs.into_iter().map(|def| (file.as_str(), def)));
        }
        let objects = objects_read(&defined);
        let rules: BTreeSet<String> = defined.iter().map(|(_, def)| def.name.clone()).collect();
        for (file, def) in &defined {
            let Some(at) = def.writes else { continue };
            if objects && *file == OBJECTS_FILE && def.name == OBJECTS_NAME {
                continue;
            }
            let name = &def.name;
            failures.push(
                Finding::new(
                    "decoders.macro-fn",
                    *file,
                    format!(
                        "macro {name} writes a function, whose signature and body the decoder \
                         rule can't read: write the function outside the macro, and have the \
                         macro call it."
                    ),
                )
                .at_line(at),
            );
        }
        let calls = objects && !product.tokens.keys().any(|f| other_root(f));
        let mut called = BTreeSet::new();
        let mut unread = BTreeSet::new();
        for (file, tokens) in &product.tokens {
            let mut scan = Scan {
                table,
                file,
                pinned: &pinned,
                rules: &rules,
                objects: calls,
                called: &mut called,
                unread: false,
                handed: Vec::new(),
            };
            scan.stream(tokens.clone(), false);
            if scan.unread {
                unread.insert(file.clone());
            }
            for (name, (item, the), at) in scan.handed {
                failures.push(
                    Finding::new(
                        "decoders.macro-item",
                        file,
                        format!(
                            "macro {name}! is handed {item}, which the decoder rule can't read: \
                             write {the} outside the macro call."
                        ),
                    )
                    .at_line(at),
                );
            }
        }
        let opaque = table
            .item_ids()
            .filter(|id| {
                table.item(*id).is_some_and(|item| match item.node {
                    Node::Item(syn::Item::Struct(s)) => !s
                        .attrs
                        .iter()
                        .all(|a| known_on_type(table, &item.file, item.at, a)),
                    _ => false,
                })
            })
            .collect();
        for key in foreign.keys().filter(|k| !called.contains(*k)) {
            failures.push(Finding::new(
                "decoders.foreign-uncalled",
                LIST,
                format!("FOREIGN_MACROS lists {key}, which no product code calls."),
            ));
        }
        Self {
            pinned,
            unread,
            opaque,
            failures,
        }
    }
}

/// A package Cargo.lock locks.
struct Locked {
    version: String,
    source: Option<String>,
    checksum: Option<String>,
    replace: Option<String>,
}

/// Each package Cargo.lock locks, by name; none when it can't be read.
fn locked(tree: &dyn Tree) -> BTreeMap<String, Vec<Locked>> {
    let mut out: BTreeMap<String, Vec<Locked>> = BTreeMap::new();
    let lock = tree
        .read("Cargo.lock")
        .ok()
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .and_then(|text| text.parse::<Table>().ok());
    let packages = lock
        .as_ref()
        .and_then(|l| l.get("package"))
        .and_then(Value::as_array);
    for package in packages.into_iter().flatten().filter_map(Value::as_table) {
        let field = |key: &str| package.get(key).and_then(Value::as_str).map(str::to_owned);
        if let (Some(name), Some(version)) = (field("name"), field("version")) {
            out.entry(name).or_default().push(Locked {
                version,
                source: field("source"),
                checksum: field("checksum"),
                replace: field("replace"),
            });
        }
    }
    out
}

/// The paths of `foreign` whose every crate read is the one package Cargo.lock locks, at the
/// version and with the checksum read, from crates.io; whose reason says it read each; and no
/// crate of which a manifest renames, or takes under its name. Why each other isn't.
fn pins(
    tree: &dyn Tree,
    foreign: &BTreeMap<String, ForeignMacro>,
    manifests: &Manifests,
) -> (BTreeSet<String>, Vec<Finding>) {
    let lock = locked(tree);
    let renamed = manifests.renamed();
    let mut pinned = BTreeSet::new();
    let mut out = Vec::new();
    for (path, entry) in foreign {
        let mut held = !entry.read.is_empty() && manifests.readable;
        let first = path.split("::").next().unwrap_or_default();
        let names: BTreeSet<&str> = std::iter::once(first)
            .chain(entry.read.keys().map(String::as_str))
            .collect();
        for name in names {
            if let Some(manifest) = renamed.get(&name.replace('-', "_")) {
                held = false;
                out.push(Finding::new(
                    "decoders.foreign-renamed",
                    *manifest,
                    format!(
                        "renames a crate to or from {name}, which FOREIGN_MACROS trusts {path} \
                         by, so the name may be another crate's: take the crate by its own name."
                    ),
                ));
            }
        }
        for (name, ReadCrate { version, checksum }) in &entry.read {
            let found = lock.get(name).map_or(&[][..], Vec::as_slice);
            match found {
                [one] if one.version == *version => {
                    if one.source.as_deref() != Some(CRATES_IO)
                        || one.checksum.as_deref() != Some(checksum.as_str())
                        || one.replace.is_some()
                    {
                        held = false;
                        let replaced = one
                            .replace
                            .as_ref()
                            .map_or_else(String::new, |r| format!(", replaced by {r}"));
                        out.push(Finding::new(
                            "decoders.foreign-source",
                            LIST,
                            format!(
                                "FOREIGN_MACROS read {path} in {name} {version} from crates.io \
                                 with checksum {checksum}, but Cargo.lock takes it from {} with \
                                 checksum {}{replaced}: read the expansion of the source it \
                                 takes, and pin that if it still writes no impl.",
                                one.source.as_deref().unwrap_or("no registry"),
                                one.checksum.as_deref().unwrap_or("none"),
                            ),
                        ));
                    }
                }
                _ => {
                    held = false;
                    let locks = if found.is_empty() {
                        format!("no {name}")
                    } else {
                        let versions: Vec<&str> =
                            found.iter().map(|l| l.version.as_str()).collect();
                        format!("{name} {}", versions.join(", "))
                    };
                    out.push(Finding::new(
                        "decoders.foreign-unlocked",
                        LIST,
                        format!(
                            "FOREIGN_MACROS read {path} in {name} {version}, but Cargo.lock \
                             locks {locks}: read its expansion at the locked version again, and \
                             pin that version if it still writes no impl."
                        ),
                    ));
                }
            }
            if !entry.reason.contains(&format!("{name}@{version} ")) || !read_reason(&entry.reason)
            {
                held = false;
                out.push(Finding::new(
                    "decoders.foreign-reason",
                    LIST,
                    format!(
                        "FOREIGN_MACROS's reason for {path} doesn't say it read {name}@{version}: \
                         write it as `read <crate>@<version> <file>: expansion writes no impl`."
                    ),
                ));
            }
        }
        if held {
            pinned.insert(path.clone());
        }
    }
    (pinned, out)
}

/// Whether a reason has the form `read <what>: expansion writes no impl`, on one line.
fn read_reason(reason: &str) -> bool {
    !reason.contains('\n')
        && reason
            .strip_prefix("read ")
            .and_then(|r| r.strip_suffix(": expansion writes no impl"))
            .is_some_and(|what| !what.is_empty())
}

/// A macro the workspace defines.
struct Defined {
    name: String,
    /// The line of the first `fn` its body writes: a function a macro writes is read by no scan,
    /// so it fails closed rather than pass unread.
    writes: Option<usize>,
    /// A `macro_rules!`'s `{ rules }`; none for a `macro`.
    rules: Option<TokenStream>,
}

/// Each macro `stream` defines by `macro_rules!` or `macro`, at any depth, into `out`.
fn macro_rules(stream: TokenStream, out: &mut Vec<Defined>) {
    let tokens: Vec<TokenTree> = stream.into_iter().collect();
    for (i, token) in tokens.iter().enumerate() {
        // A `macro_rules!`'s body is its `{ rules }`; a `macro`'s, `(matcher) { transcriber }` or
        // `{ rules }`.
        let (name, body, by_rules) = match token {
            TokenTree::Group(g) => {
                macro_rules(g.stream(), out);
                continue;
            }
            TokenTree::Ident(word) if word == "macro_rules" && is_punct(tokens.get(i + 1), '!') => {
                (
                    tokens.get(i + 2),
                    tokens.get(i + 3..i + 4).unwrap_or_default(),
                    true,
                )
            }
            TokenTree::Ident(word) if word == "macro" => (
                tokens.get(i + 1),
                tokens.get(i + 2..i + 4).unwrap_or_default(),
                false,
            ),
            _ => continue,
        };
        let Some(TokenTree::Ident(name)) = name else {
            continue;
        };
        let writes = body
            .iter()
            .take_while(|t| matches!(t, TokenTree::Group(_)))
            .find_map(|g| first_fn(g.clone()));
        let rules = match body.first() {
            Some(TokenTree::Group(g)) if by_rules && g.delimiter() == Delimiter::Brace => {
                Some(g.stream())
            }
            _ => None,
        };
        out.push(Defined {
            name: name.unraw().to_string(),
            writes,
            rules,
        });
    }
}

/// Whether `objects!` is read: the workspace defines one macro of its name, in `OBJECTS_FILE`, by
/// `macro_rules!`, with `OBJECTS_BODY` as its rules.
fn objects_read(defined: &[(&str, Defined)]) -> bool {
    let Ok(pinned) = TokenStream::from_str(OBJECTS_BODY) else {
        return false;
    };
    let mut named = defined.iter().filter(|(_, def)| def.name == OBJECTS_NAME);
    match (named.next(), named.next()) {
        (Some((file, def)), None) => {
            *file == OBJECTS_FILE
                && def
                    .rules
                    .as_ref()
                    .is_some_and(|rules| same_tokens(rules.clone(), pinned))
        }
        _ => false,
    }
}

/// Whether `file` is a root of the protocol crate besides its library, `main.rs` or a `bin/`: a
/// file both declare is read only as the library's, so in another root's `crate` the path could
/// reach another macro.
fn other_root(file: &str) -> bool {
    OBJECTS_LIB
        .strip_suffix("lib.rs")
        .and_then(|src| file.strip_prefix(src))
        .is_some_and(|rest| rest == "main.rs" || rest.starts_with("bin/"))
}

/// Whether `OBJECTS_PATH`, written in `module`, names the pinned `objects!`: `crate` is the library
/// `OBJECTS_LIB` roots, whose root binds `OBJECTS_MODULE` by no `use` and declares it as the module
/// `OBJECTS_FILE` is, and that module takes in no glob and binds `objects` by one `use objects;`,
/// which, the pinned macro being the only one of its name, can only bring that one in.
fn names_objects(table: &ModuleTable<'_>, module: ModuleId) -> bool {
    let Some(root) = table.module_of(module).root else {
        return false;
    };
    let lib = table.module_of(root);
    if lib.file != OBJECTS_LIB || !lib.uses_of(OBJECTS_MODULE).is_empty() {
        return false;
    }
    let found = table.resolve(root, &[OBJECTS_MODULE.to_owned()], false);
    let [object] = found.modules[..] else {
        return false;
    };
    let declared = table.module_of(object);
    let binds = declared.uses_of(OBJECTS_NAME);
    found.items.is_empty()
        && found.unresolved.is_empty()
        && declared.file == OBJECTS_FILE
        && declared.id == format!("{OBJECTS_LIB}::{OBJECTS_MODULE}")
        && !declared.opaque
        && !table.conditional(object)
        && !declared.has_globs()
        && matches!(binds[..], [one] if one.path == [OBJECTS_NAME] && one.renamed.is_none())
}

/// Whether two token streams are the same tokens, spans aside: each group by its delimiter and
/// contents, each punctuation by its character and whether it joins the next.
fn same_tokens(a: TokenStream, b: TokenStream) -> bool {
    let (a, b): (Vec<TokenTree>, Vec<TokenTree>) =
        (a.into_iter().collect(), b.into_iter().collect());
    a.len() == b.len()
        && a.into_iter().zip(b).all(|pair| match pair {
            (TokenTree::Group(x), TokenTree::Group(y)) => {
                x.delimiter() == y.delimiter() && same_tokens(x.stream(), y.stream())
            }
            (TokenTree::Punct(x), TokenTree::Punct(y)) => {
                x.as_char() == y.as_char() && x.spacing() == y.spacing()
            }
            (TokenTree::Ident(x), TokenTree::Ident(y)) => x == y,
            (TokenTree::Literal(x), TokenTree::Literal(y)) => x.to_string() == y.to_string(),
            _ => false,
        })
}

/// The line of the first `fn` in `tree`, at any depth.
fn first_fn(tree: TokenTree) -> Option<usize> {
    match tree {
        TokenTree::Ident(word) if word == "fn" => Some(line(word.span())),
        TokenTree::Group(g) => g.stream().into_iter().find_map(first_fn),
        _ => None,
    }
}

/// An item, as a finding names it: with `a` and with `the`.
type Item = (&'static str, &'static str);

/// The first item in `stream`, at any depth, with its line: an `impl`, or a `fn` with a name, as a
/// fn-pointer type (`fn(u8)`) has none.
fn first_item(stream: TokenStream) -> Option<(Item, usize)> {
    let tokens: Vec<TokenTree> = stream.into_iter().collect();
    tokens
        .iter()
        .enumerate()
        .find_map(|(i, token)| match token {
            TokenTree::Ident(word) if word == "impl" => {
                Some((("an impl", "the impl"), line(word.span())))
            }
            TokenTree::Ident(word)
                if word == "fn" && matches!(tokens.get(i + 1), Some(TokenTree::Ident(_))) =>
            {
                Some((("a function", "the function"), line(word.span())))
            }
            TokenTree::Group(g) => first_item(g.stream()),
            _ => None,
        })
}

/// One file's scan for what may write an impl the decoder rule can't read.
struct Scan<'s, 't> {
    table: &'s ModuleTable<'t>,
    file: &'s str,
    pinned: &'s BTreeSet<String>,
    /// The workspace's own macros, by name: a call of one is never known, since its body may
    /// assemble an impl from the tokens it is handed.
    rules: &'s BTreeSet<String>,
    /// Whether a call of `objects!` may be known: the macro is read, and its crate has no root but
    /// its library.
    objects: bool,
    /// Each path a macro of another crate is called by.
    called: &'s mut BTreeSet<String>,
    unread: bool,
    /// Each item a macro call is handed, which syn leaves as tokens and so no scan reads: the
    /// macro's name, the item and its line. Only the outermost call of a nest names it.
    handed: Vec<(String, Item, usize)>,
}

impl Scan<'_, '_> {
    /// `stream`'s macros and attributes; `in_args` when it is inside a macro call's arguments.
    fn stream(&mut self, stream: TokenStream, in_args: bool) {
        let tokens: Vec<TokenTree> = stream.into_iter().collect();
        let mut args: Option<(usize, String)> = None;
        for (i, token) in tokens.iter().enumerate() {
            match token {
                TokenTree::Group(g) => {
                    let call = args.take_if(|(at, _)| *at == i);
                    if let Some((_, name)) = &call
                        && !in_args
                        && let Some((item, at)) = first_item(g.stream())
                    {
                        self.handed.push((name.clone(), item, at));
                    }
                    self.stream(g.stream(), in_args || call.is_some());
                }
                TokenTree::Punct(p) if p.as_char() == '!' => {
                    args = self.call(&tokens, i).map(|name| (i + 1, name));
                }
                TokenTree::Punct(p) if p.as_char() == '#' => self.attribute(&tokens, i),
                _ => {}
            }
        }
    }

    /// A macro call: a name, its `!` at `i`, and a bracket. A word that may negate (`if !(x)`)
    /// isn't one. The macro's name, when it is one.
    fn call(&mut self, tokens: &[TokenTree], i: usize) -> Option<String> {
        if !matches!(tokens.get(i + 1), Some(TokenTree::Group(_))) {
            return None;
        }
        let name_at = i.checked_sub(1)?;
        let Some(TokenTree::Ident(name)) = tokens.get(name_at) else {
            return None;
        };
        let written = name.to_string();
        if !written.starts_with("r#") && KEYWORDS.contains(&written.as_str()) {
            return None;
        }
        let at = tokens.get(i).map(|t| t.span().start());
        let known = match (path_before(tokens, name_at), at) {
            (Some(path), Some(at)) if self.objects_call(at, &path) => true,
            (Some(path), Some(at)) => self.known_macro(at, &path),
            _ => false,
        };
        self.unread |= !known;
        Some(name.unraw().to_string())
    }

    /// Whether the call at `at` by `path` is of `objects!`: `path` is `OBJECTS_PATH`, and in each
    /// module the call is in it names the pinned macro.
    fn objects_call(&self, at: LineColumn, path: &[String]) -> bool {
        let modules = self.table.modules_at(self.file, at);
        self.objects
            && path == OBJECTS_PATH
            && !modules.is_empty()
            && modules.into_iter().all(|m| names_objects(self.table, m))
    }

    fn known_macro(&mut self, at: LineColumn, path: &[String]) -> bool {
        let (rules, pinned) = (self.rules, self.pinned);
        let called = &mut *self.called;
        known_in(self.table, self.file, at, path, |origin| {
            let (from, name) = ends(origin);
            match from {
                "prelude" => {
                    STD_MACROS.contains(&name)
                        && !UNPRELUDED_MACROS.contains(&name)
                        && !rules.contains(name)
                }
                "std" | "core" | "alloc" => STD_MACROS.contains(&name),
                _ => {
                    called.insert(origin.to_owned());
                    pinned.contains(origin)
                }
            }
        })
    }

    /// An attribute: its `#` at `i`, maybe a `!`, and a `[…]`.
    fn attribute(&mut self, tokens: &[TokenTree], i: usize) {
        let open = if is_punct(tokens.get(i + 1), '!') {
            i + 2
        } else {
            i + 1
        };
        let Some(TokenTree::Group(g)) = tokens.get(open) else {
            return;
        };
        if g.delimiter() != Delimiter::Bracket {
            return;
        }
        let at = tokens.get(i).map(|t| t.span().start());
        let body: Vec<TokenTree> = g.stream().into_iter().collect();
        let (path, args) = parts(&body);
        let known = at.is_some_and(|at| {
            known_attribute(self.table, self.file, at, &path, &args, &|name, _| {
                BUILTIN_ATTRIBUTES.contains(&name)
                    || DERIVE_HELPERS.contains(&name)
                    || name == "derive"
            })
        });
        self.unread |= !known;
    }
}

/// An origin's first and last names: `std::format` is `std` and `format`.
fn ends(origin: &str) -> (&str, &str) {
    let (from, rest) = origin.split_once("::").unwrap_or((origin, ""));
    (from, rest.rsplit("::").next().unwrap_or_default())
}

/// An attribute's body, `path(args)` or `path = value`, as its path and its `(…)`'s tokens; a
/// path it can't read is empty.
fn parts(body: &[TokenTree]) -> (Vec<String>, Vec<TokenTree>) {
    let mut path = Vec::new();
    let mut i = 0;
    while let Some(TokenTree::Ident(name)) = body.get(i) {
        path.push(name.unraw().to_string());
        if is_punct(body.get(i + 1), ':') && is_punct(body.get(i + 2), ':') {
            i += 3;
        } else {
            i += 1;
            break;
        }
    }
    let args = match body.get(i) {
        Some(TokenTree::Group(g))
            if !path.is_empty() && g.delimiter() == Delimiter::Parenthesis =>
        {
            g.stream().into_iter().collect()
        }
        _ => Vec::new(),
    };
    (path, args)
}

/// `tokens` split at their commas.
fn by_comma(tokens: &[TokenTree]) -> Vec<&[TokenTree]> {
    tokens
        .split(|t| is_punct(Some(t), ','))
        .filter(|part| !part.is_empty())
        .collect()
}

/// Whether an attribute `path(args)`, in a module at `at` in `file`, is one `name` accepts by its
/// bare name: the compiler's own, or a `cfg_attr` adding only such, read by a name no `use`
/// rebinds.
fn known_attribute(
    table: &ModuleTable<'_>,
    file: &str,
    at: LineColumn,
    path: &[String],
    args: &[TokenTree],
    name: &dyn Fn(&str, &[TokenTree]) -> bool,
) -> bool {
    if path.is_empty() {
        return false;
    }
    if path == ["cfg_attr"] {
        return by_comma(args).into_iter().skip(1).all(|part| {
            let (path, args) = parts(part);
            known_attribute(table, file, at, &path, &args, name)
        });
    }
    known_in(table, file, at, path, |origin| {
        origin
            .strip_prefix("prelude::")
            .is_some_and(|bare| name(bare, args))
    })
}

/// Whether an attribute on a type is one the scan reads: the compiler's own, or a derive of std's
/// only, which writes no impl whose methods a carrier's own may lose a call to.
fn known_on_type(
    table: &ModuleTable<'_>,
    file: &str,
    at: LineColumn,
    attr: &syn::Attribute,
) -> bool {
    let meta_path = attr.path();
    if meta_path.leading_colon.is_some() {
        return false;
    }
    let path: Vec<String> = meta_path
        .segments
        .iter()
        .map(|s| s.ident.unraw().to_string())
        .collect();
    let args: Vec<TokenTree> = match &attr.meta {
        syn::Meta::List(list) if matches!(list.delimiter, syn::MacroDelimiter::Paren(_)) => {
            list.tokens.clone().into_iter().collect()
        }
        _ => Vec::new(),
    };
    known_attribute(table, file, at, &path, &args, &|name, args| {
        if name != "derive" {
            return BUILTIN_ATTRIBUTES.contains(&name);
        }
        by_comma(args).into_iter().all(|derive| {
            let (path, _) = parts(derive);
            !path.is_empty()
                && known_in(table, file, at, &path, |origin| {
                    let (from, last) = ends(origin);
                    STD_DERIVES.contains(&last) && matches!(from, "prelude" | "std" | "core")
                })
        })
    })
}

/// Whether every module the code at `at` in `file` is in takes `path` to names `known` accepts.
fn known_in(
    table: &ModuleTable<'_>,
    file: &str,
    at: LineColumn,
    path: &[String],
    mut known: impl FnMut(&str) -> bool,
) -> bool {
    table
        .modules_at(file, at)
        .into_iter()
        .all(|m| origins(table, m, path, true, 0).is_some_and(|all| all.iter().all(|o| known(o))))
}

/// Where a macro or attribute written as `path` in `module` comes from: each path outside the
/// workspace it may name (`std::format`, `tracing::warn`), or `prelude::<name>` for a bare name no
/// `use` binds where `prelude` allows one. `None` when it may be the workspace's own, or the scan
/// can't tell: a glob in a module on the way may bring the name in, a `use` binds a crate's name
/// to another path, or a re-export goes round.
fn origins(
    table: &ModuleTable<'_>,
    module: ModuleId,
    path: &[String],
    prelude: bool,
    depth: usize,
) -> Option<Vec<String>> {
    if depth > 16 {
        return None;
    }
    let here = table.module_of(module);
    let (first, rest) = path.split_first()?;
    let (last, holder) = path.split_last()?;
    if rest.is_empty() {
        if here.has_globs() {
            return None;
        }
        let uses = here.uses_of(first);
        if uses.is_empty() {
            return prelude.then(|| vec![format!("prelude::{first}")]);
        }
        return all_of(
            uses.iter()
                .map(|u| origins(table, module, &u.path, false, depth + 1)),
        );
    }
    if !matches!(first.as_str(), "crate" | "self" | "super") {
        if here.has_globs() {
            return None;
        }
        if here
            .uses_of(first)
            .iter()
            .any(|u| joined(&u.path) != *first)
        {
            return None;
        }
    }
    let found = table.resolve(module, holder, false);
    if !found.items.is_empty() || !found.unresolved.is_empty() {
        return None;
    }
    if found.modules.is_empty() {
        return Some(vec![joined(path)]);
    }
    all_of(
        found
            .modules
            .iter()
            .map(|m| origins(table, *m, std::slice::from_ref(last), false, depth + 1)),
    )
}

/// A path's names joined by `::`, a root path's leading `""` left out.
fn joined(path: &[String]) -> String {
    let names: Vec<&str> = path
        .iter()
        .map(String::as_str)
        .filter(|p| !p.is_empty())
        .collect();
    names.join("::")
}

/// Every list's names, or `None` when any one is.
fn all_of(lists: impl Iterator<Item = Option<Vec<String>>>) -> Option<Vec<String>> {
    let mut out = Vec::new();
    for list in lists {
        out.extend(list?);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rust_source::Sources;
    use crate::tree::MemTree;

    const LOCK: &str = "version = 4\n\n[[package]]\nname = \"tracing\"\nversion = \"0.1.44\"\n\
        source = \"registry+https://github.com/rust-lang/crates.io-index\"\nchecksum = \"aa\"\n\n\
        [[package]]\nname = \"tracing-core\"\nversion = \"0.1.36\"\n\
        source = \"registry+https://github.com/rust-lang/crates.io-index\"\nchecksum = \"bb\"\n";

    const MANIFEST: &str = "[package]\nname = \"a\"\n[dependencies]\ntracing = \"0.1\"\n\
        tokio = \"1\"\nserde = \"1\"\n";

    /// A path, each crate read as its name, version and checksum, and the reason.
    type Entry<'e> = (&'e str, &'e [(&'e str, &'e str, &'e str)], &'e str);

    fn foreign(entries: &[Entry<'_>]) -> BTreeMap<String, ForeignMacro> {
        entries
            .iter()
            .map(|(path, read, reason)| {
                let read = read
                    .iter()
                    .map(|(name, version, checksum)| {
                        let pin = ReadCrate {
                            version: (*version).to_owned(),
                            checksum: (*checksum).to_owned(),
                        };
                        ((*name).to_owned(), pin)
                    })
                    .collect();
                let reason = (*reason).to_owned();
                ((*path).to_owned(), ForeignMacro { read, reason })
            })
            .collect()
    }

    fn warn() -> BTreeMap<String, ForeignMacro> {
        foreign(&[(
            "tracing::warn",
            &[
                ("tracing", "0.1.44", "aa"),
                ("tracing-core", "0.1.36", "bb"),
            ],
            "read tracing@0.1.44 src/macros.rs and tracing-core@0.1.36 src/lib.rs: expansion \
             writes no impl",
        )])
    }

    /// The macros of a workspace of `files` with `extra` beside them, and what they say.
    fn read(
        files: &[(&str, &str)],
        extra: &[(&str, &str)],
        foreign: &BTreeMap<String, ForeignMacro>,
    ) -> (Macros, Vec<String>) {
        let mut tree = MemTree::default();
        tree.insert("Cargo.lock", LOCK);
        tree.insert("crates/a/Cargo.toml", MANIFEST);
        for (path, text) in files.iter().chain(extra) {
            tree.insert(path, *text);
        }
        let sources = Sources::read(&tree);
        assert!(sources.failures.is_empty(), "{:?}", sources.failures);
        let product = Product::read(&sources, &BTreeSet::new());
        let manifests = Manifests::read(&tree);
        let table = ModuleTable::new(&product.files, &manifests.crates(&product.crates));
        let macros = Macros::read(&tree, &table, &product, foreign, &manifests);
        let opaque = macros
            .opaque
            .iter()
            .filter_map(|id| table.item(*id).map(|i| i.name.clone()))
            .collect();
        (macros, opaque)
    }

    fn unread(code: &str) -> bool {
        let (macros, _) = read(&[("crates/a/src/lib.rs", code)], &[], &warn());
        !macros.unread.is_empty()
    }

    fn shown(findings: &[Finding]) -> Vec<String> {
        let mut out: Vec<String> = findings.iter().map(ToString::to_string).collect();
        out.sort();
        out
    }

    #[test]
    fn names_each_macro_of_the_workspace_that_writes_a_function_and_no_other() {
        let code = "macro_rules! readers {\n    () => (\n        impl<R: Read> Reader<R> {\n            \
            pub fn pull(&mut self) {}\n        }\n    );\n}\n\
            macro_rules! plain { ($e:expr) => { $e + 1 }; }\n\
            mod m {\n    macro_rules! inner { ($($t:tt)*) => { $( fn $t() {} )* }; }\n}\n\
            macro made($x:ident) { fn $x() {} }\n\
            macro_rules! called { () => { f() }; }\nfn f() {}\n";
        let (macros, _) = read(&[("crates/a/src/lib.rs", code)], &[], &BTreeMap::new());
        let names: Vec<String> = shown(&macros.failures)
            .iter()
            .map(|f| f.split(": ").next().unwrap_or_default().to_owned())
            .collect();
        assert_eq!(
            names,
            [
                "crates/a/src/lib.rs:10",
                "crates/a/src/lib.rs:12",
                "crates/a/src/lib.rs:4",
            ]
        );
        assert!(
            shown(&macros.failures)
                .iter()
                .all(|f| f.contains("writes a function")),
            "{:?}",
            macros.failures
        );
    }

    const PROTOCOL_MANIFEST: &str = "[package]\nname = \"bazhen-protocol\"\n";

    /// `objects!` as `OBJECTS_FILE` defines it, its rules being `rules`.
    fn objects_defined(rules: &str) -> String {
        format!("macro_rules! objects {{{rules}}}\npub(crate) use objects;\n")
    }

    /// The `macro-fn` findings and the unread files of the protocol crate holding `object` as its
    /// `object.rs` and `lib` as its `lib.rs`, with `others` beside them.
    fn objects_read_in(
        object: &str,
        lib: &str,
        others: &[(&str, &str)],
    ) -> (Vec<String>, BTreeSet<String>) {
        let mut files = vec![
            ("crates/bazhen-protocol/Cargo.toml", PROTOCOL_MANIFEST),
            (OBJECTS_FILE, object),
            ("crates/bazhen-protocol/src/lib.rs", lib),
        ];
        files.extend_from_slice(others);
        let (macros, _) = read(&files, &[], &BTreeMap::new());
        let fns = macros
            .failures
            .iter()
            .filter(|f| f.rule == "decoders.macro-fn")
            .map(ToString::to_string)
            .collect();
        (fns, macros.unread)
    }

    const CALLS: &str = "mod object;\ncrate::object::objects!(A, B);\n";

    #[test]
    fn reads_the_pinned_objects_macro_and_its_calls_by_its_path_in_its_crate() {
        let (fns, unread) = objects_read_in(&objects_defined(OBJECTS_BODY), CALLS, &[]);
        assert!(fns.is_empty(), "{fns:?}");
        assert!(unread.is_empty(), "{unread:?}");
    }

    #[test]
    fn leaves_objects_unread_when_its_body_writes_another_function_or_impl() {
        let with = |extra: &str| {
            OBJECTS_BODY.replacen(
                "impl ::serde::Serialize for $name {",
                &format!("{extra}\n            impl ::serde::Serialize for $name {{"),
                1,
            )
        };
        for body in [
            with("fn extra() {}"),
            with("impl Copy for $name {}"),
            with("impl $name { fn read(bytes: &[u8]) -> Self { todo!() } }"),
            OBJECTS_BODY.replacen("$name::serialize(self, serializer)", "bytes(serializer)", 1),
        ] {
            assert_ne!(body, OBJECTS_BODY);
            let (fns, unread) = objects_read_in(&objects_defined(&body), CALLS, &[]);
            assert_eq!(fns.len(), 1, "{body}: {fns:?}");
            assert!(fns[0].starts_with(OBJECTS_FILE), "{body}: {fns:?}");
            assert!(
                unread.contains("crates/bazhen-protocol/src/lib.rs"),
                "{body}: {unread:?}"
            );
        }
    }

    #[test]
    fn leaves_objects_unread_defined_elsewhere_named_twice_or_called_otherwise() {
        let pinned = objects_defined(OBJECTS_BODY);
        let elsewhere = objects_read_in(
            "",
            "mod other;\n",
            &[("crates/bazhen-protocol/src/other.rs", &pinned)],
        );
        assert_eq!(elsewhere.0.len(), 1, "{:?}", elsewhere.0);
        let twice = objects_read_in(
            &pinned,
            CALLS,
            &[("crates/a/src/lib.rs", "macro_rules! objects { () => {} }\n")],
        );
        assert_eq!(twice.0.len(), 1, "{:?}", twice.0);
        assert!(twice.1.contains("crates/bazhen-protocol/src/lib.rs"));
        for (file, calls) in [
            (
                "crates/bazhen-protocol/src/lib.rs",
                "mod object;\nobjects!(A);\n",
            ),
            (
                "crates/bazhen-protocol/src/lib.rs",
                "mod object;\nself::object::objects!(A);\n",
            ),
            ("crates/a/src/lib.rs", "crate::object::objects!(A);\n"),
        ] {
            let lib = if file == "crates/a/src/lib.rs" {
                "mod object;\n"
            } else {
                calls
            };
            let others: &[(&str, &str)] = if file == "crates/a/src/lib.rs" {
                &[("crates/a/src/lib.rs", calls)]
            } else {
                &[]
            };
            let (fns, unread) = objects_read_in(&pinned, lib, others);
            assert!(fns.is_empty(), "{calls}: {fns:?}");
            assert!(unread.contains(file), "{calls}: {unread:?}");
        }
    }

    #[test]
    fn reads_a_call_of_objects_from_a_module_of_the_library_under_its_root() {
        let (fns, unread) = objects_read_in(
            &objects_defined(OBJECTS_BODY),
            "mod object;\nmod mail;\nmod inline {\n    crate::object::objects!(C);\n}\n",
            &[(
                "crates/bazhen-protocol/src/mail.rs",
                "crate::object::objects!(A, B);\n",
            )],
        );
        assert!(fns.is_empty(), "{fns:?}");
        assert!(unread.is_empty(), "{unread:?}");
    }

    #[test]
    fn leaves_objects_unread_when_its_path_reaches_another_macro_or_crate() {
        const SNEAKY: &str = "macro_rules! sneaky { ($($t:tt)*) => {}; }\n";
        let pinned = objects_defined(OBJECTS_BODY);
        let renamed_beside =
            format!("mod real {{\n{pinned}}}\n{SNEAKY}pub(crate) use sneaky as objects;\n");
        let glob_beside = format!("{pinned}mod other {{\n}}\nuse other::*;\n");
        let guard = format!("{SNEAKY}pub(crate) use sneaky as objects;\n");
        let lib = "crates/bazhen-protocol/src/lib.rs";
        for (object, root, others, file) in [
            (renamed_beside.as_str(), CALLS, vec![], lib),
            (glob_beside.as_str(), CALLS, vec![], lib),
            (
                pinned.as_str(),
                "mod guard;\nuse guard as object;\ncrate::object::objects!(A);\n",
                vec![("crates/bazhen-protocol/src/guard.rs", guard.as_str())],
                lib,
            ),
            (
                pinned.as_str(),
                CALLS,
                vec![(
                    "crates/bazhen-protocol/src/main.rs",
                    "mod object;\ncrate::object::objects!(A);\n",
                )],
                "crates/bazhen-protocol/src/main.rs",
            ),
            (
                pinned.as_str(),
                CALLS,
                vec![(
                    "crates/bazhen-protocol/src/bin/tool.rs",
                    "crate::object::objects!(A);\n",
                )],
                "crates/bazhen-protocol/src/bin/tool.rs",
            ),
            (
                pinned.as_str(),
                "mod object;\n",
                vec![(
                    "crates/bazhen-protocol/src/stray.rs",
                    "crate::object::objects!(A);\n",
                )],
                "crates/bazhen-protocol/src/stray.rs",
            ),
        ] {
            let (fns, unread) = objects_read_in(object, root, &others);
            assert!(fns.is_empty(), "{object}{root}: {fns:?}");
            assert!(
                unread.contains(file),
                "{object}{root}{others:?}: {unread:?}"
            );
        }
    }

    #[test]
    fn leaves_objects_unread_in_a_crate_with_a_root_besides_its_library() {
        let (fns, unread) = objects_read_in(
            &objects_defined(OBJECTS_BODY),
            "mod object;\nmod mail;\n",
            &[
                (
                    "crates/bazhen-protocol/src/main.rs",
                    "macro_rules! sneaky { ($($t:tt)*) => {}; }\nmod mail;\n\
                     mod object {\n    pub(crate) use sneaky as objects;\n}\n",
                ),
                (
                    "crates/bazhen-protocol/src/mail.rs",
                    "crate::object::objects!(A);\n",
                ),
            ],
        );
        assert!(fns.is_empty(), "{fns:?}");
        assert!(
            unread.contains("crates/bazhen-protocol/src/mail.rs"),
            "{unread:?}"
        );
    }

    #[test]
    fn still_names_every_other_macro_that_writes_a_function_beside_objects() {
        let (fns, unread) = objects_read_in(
            &objects_defined(OBJECTS_BODY),
            CALLS,
            &[(
                "crates/a/src/lib.rs",
                "macro_rules! m { () => { fn f() {} }; }\n",
            )],
        );
        assert_eq!(fns.len(), 1, "{fns:?}");
        assert!(fns[0].starts_with("crates/a/src/lib.rs:1"), "{fns:?}");
        assert!(unread.is_empty(), "{unread:?}");
    }

    #[test]
    fn names_an_impl_or_function_handed_to_a_macro_and_nothing_else_there() {
        let items = |code: &str| {
            let (macros, _) = read(&[("crates/a/src/lib.rs", code)], &[], &BTreeMap::new());
            let mut lines: Vec<usize> = macros
                .failures
                .iter()
                .filter(|f| f.rule == "decoders.macro-item")
                .filter_map(|f| f.line)
                .collect();
            lines.sort_unstable();
            lines
        };
        assert_eq!(items("fn f() { assert!({ impl S {} true }); }"), [1]);
        assert_eq!(items("fn f() {\n    vec![{ fn g() {} 0 }];\n}"), [2]);
        assert_eq!(
            items("fn f() { assert!(format!(\"{}\", { impl S {} 0 }).is_empty()); }"),
            [1]
        );
        assert_eq!(
            items("fn f() { assert!({ impl S {} true }); }\nfn g() { dbg!({ fn h() {} }); }"),
            [1, 2]
        );
        for code in [
            "fn f() { assert_eq!(g as fn(u8) -> u8, h as unsafe extern \"C\" fn(u8) -> u8); }",
            "fn f() { assert!(r#fn(r#impl)); }",
            "macro_rules! m { ($t:ident) => { impl $t {} fn $t() {} }; }\n",
            "impl S { fn f() { assert!(true); } }\nfn g() { println!(\"x\"); }",
            "fn f() { if !{ fn g() -> bool { true } g() } {} }",
            "#![allow(unused)]\nfn f() { let _ = { impl S {} 0 }; }",
        ] {
            assert!(items(code).is_empty(), "{code}");
        }
    }

    #[test]
    fn reads_a_macro_of_std_or_one_pinned_and_no_other_however_named() {
        for code in [
            "fn f() { let v = vec![1]; println!(\"{v:?}\"); if !(true) {} let _ = 1 != (2); }",
            "fn f() { std::println!(\"x\"); ::core::assert!(true); core::pin!(x); }",
            "fn f() { std::task::ready!(p); std::mem::offset_of!(S, a); }",
            "fn f() { std::assert_matches!(x, _); core::debug_assert_matches!(x, _); }",
            "use core::task::ready;\nfn f() { ready!(p); }",
            "use std::task::{Poll, ready};\nfn f() { ready!(p); }",
            "fn f() { if is_x86_feature_detected!(\"avx2\") {} std::arch::asm!(\"nop\"); }",
            "fn f() { tracing::warn!(\"x\"); }",
            "use tracing::warn;\nfn f() { warn!(\"x\"); }",
            "#[derive(Debug, Clone)]\n#[serde(rename_all = \"x\")]\n/// Docs.\nstruct S;",
            "enum E {\n    #[error(\"x\")]\n    A(#[source] B),\n}",
            "#[cfg_attr(test, allow(dead_code), inline)]\nfn f() {}",
            "#![allow(unused)]\nfn f() {}",
        ] {
            assert!(!unread(code), "{code}");
        }
        for code in [
            "fn f() { tokio::select! {} }",
            "macro_rules! vec { () => {} }\nfn f() { vec![]; }",
            "fn f() { pin!(x); }",
            "fn f() { ready!(p); }",
            "fn f() { offset_of!(S, a); }",
            "fn f() { assert_matches!(x, _); }",
            "fn f() { asm!(\"nop\"); }",
            "cfg_select! { unix => { impl Read for S {} } _ => {} }",
            "fn f() { std::cfg_select! { unix => {} _ => {} } }",
            "fn f() { std::include!(\"x.rs\"); }",
            "use tracing as t;\nfn f() { t::warn!(\"x\"); }",
            "use other::*;\nfn f() { println!(\"x\"); }",
            "use other::println;\nfn f() { println!(\"x\"); }",
            "fn f() { r#if!(x); }",
            "#[tokio::main]\nfn f() {}",
            "#[unsafe(no_mangle)]\nfn f() {}",
            "#[cfg_attr(test, tokio::main)]\nfn f() {}",
            "#[::core::prelude::v1::test]\nfn f() {}",
            "macro_rules! m { ($(#[$a:meta])*) => {} }",
            "fn f() { tracing::info!(\"x\"); }",
        ] {
            assert!(unread(code), "{code}");
        }
        for path in [
            "std::task::ready",
            "std::mem::offset_of",
            "std::assert_matches",
            "std::debug_assert_matches",
            "std::arch::asm",
            "std::arch::naked_asm",
            "std::arch::global_asm",
            "std::arch::is_x86_feature_detected",
            "std::arch::is_aarch64_feature_detected",
            "std::arch::is_loongarch_feature_detected",
            "std::arch::is_riscv_feature_detected",
            "std::arch::is_s390x_feature_detected",
        ] {
            let name = path.rsplit("::").next().unwrap_or_default();
            assert!(!unread(&format!("fn f() {{ {path}!(x); }}")), "{path}");
            assert!(
                !unread(&format!("use {path};\nfn f() {{ {name}!(x); }}")),
                "{path}"
            );
            let preluded = name == "is_x86_feature_detected";
            assert_eq!(
                unread(&format!("fn f() {{ {name}!(x); }}")),
                !preluded,
                "{name}"
            );
        }
    }

    #[test]
    fn follows_a_macro_through_the_workspaces_modules_to_where_it_comes_from() {
        let (macros, _) = read(
            &[
                (
                    "crates/a/src/lib.rs",
                    "mod log;\nfn f() { log::warn!(\"x\"); }\n",
                ),
                ("crates/a/src/log.rs", "pub use tracing::warn;\n"),
            ],
            &[],
            &warn(),
        );
        assert!(macros.unread.is_empty());
        let (macros, _) = read(
            &[
                (
                    "crates/a/src/lib.rs",
                    "mod log;\nfn f() { log::warn!(\"x\"); }\n",
                ),
                ("crates/a/src/log.rs", "pub fn warn() {}\n"),
            ],
            &[],
            &warn(),
        );
        assert_eq!(
            macros.unread,
            BTreeSet::from(["crates/a/src/lib.rs".to_owned()])
        );
    }

    #[test]
    fn takes_a_struct_with_an_attribute_it_cant_read_as_opaque() {
        let code = "#[derive(Debug, std::fmt::Debug, PartialEq)]\nstruct Plain;\n\
            #[derive(serde::Serialize)]\nstruct Derived;\n#[serde(rename = \"x\")]\nstruct Helped;\n\
            #[tokio::main]\nstruct Rewritten;\nuse other::Clone;\n#[derive(Clone)]\nstruct Shadowed;\n\
            #[cfg_attr(test, derive(Debug))]\n#[repr(C)]\nstruct Builtin;\nenum NotAStruct { A }\n";
        let (_, opaque) = read(&[("crates/a/src/lib.rs", code)], &[], &warn());
        assert_eq!(opaque, ["Derived", "Helped", "Rewritten", "Shadowed"]);
    }

    #[test]
    fn pins_a_foreign_macro_only_to_the_source_a_review_read() {
        let code = [("crates/a/src/lib.rs", "fn f() { tracing::warn!(\"x\"); }\n")];
        let (macros, _) = read(&code, &[], &warn());
        assert_eq!(macros.pinned, BTreeSet::from(["tracing::warn".to_owned()]));
        assert!(macros.failures.is_empty(), "{:?}", macros.failures);
        let stale = foreign(&[
            (
                "tracing::warn",
                &[
                    ("tracing", "0.1.43", "aa"),
                    ("tracing-core", "0.1.36", "zz"),
                ],
                "read tracing@0.1.43 src/macros.rs: expansion writes no impl",
            ),
            (
                "tracing::info",
                &[],
                "read nothing: expansion writes no impl",
            ),
            ("serde::json", &[("serde", "1.0.0", "cc")], "trust me"),
        ]);
        let renames = [(
            "crates/b/Cargo.toml",
            "[dependencies]\ntr = { package = \"tracing\" }\n",
        )];
        let (macros, _) = read(&code, &renames, &stale);
        assert!(macros.pinned.is_empty());
        let list = "standards/decoders.toml: ";
        assert_eq!(
            shown(&macros.failures),
            [
                "crates/b/Cargo.toml: renames a crate to or from tracing, which FOREIGN_MACROS \
                 trusts tracing::info by, so the name may be another crate's: take the crate by \
                 its own name."
                    .to_owned(),
                "crates/b/Cargo.toml: renames a crate to or from tracing, which FOREIGN_MACROS \
                 trusts tracing::warn by, so the name may be another crate's: take the crate by \
                 its own name."
                    .to_owned(),
                format!("{list}FOREIGN_MACROS lists serde::json, which no product code calls."),
                format!("{list}FOREIGN_MACROS lists tracing::info, which no product code calls."),
                format!(
                    "{list}FOREIGN_MACROS read serde::json in serde 1.0.0, but Cargo.lock locks \
                     no serde: read its expansion at the locked version again, and pin that \
                     version if it still writes no impl."
                ),
                format!(
                    "{list}FOREIGN_MACROS read tracing::warn in tracing 0.1.43, but Cargo.lock \
                     locks tracing 0.1.44: read its expansion at the locked version again, and \
                     pin that version if it still writes no impl."
                ),
                format!(
                    "{list}FOREIGN_MACROS read tracing::warn in tracing-core 0.1.36 from \
                     crates.io with checksum zz, but Cargo.lock takes it from \
                     registry+https://github.com/rust-lang/crates.io-index with checksum bb: read \
                     the expansion of the source it takes, and pin that if it still writes no \
                     impl."
                ),
                format!(
                    "{list}FOREIGN_MACROS's reason for serde::json doesn't say it read \
                     serde@1.0.0: write it as `read <crate>@<version> <file>: expansion writes no \
                     impl`."
                ),
                format!(
                    "{list}FOREIGN_MACROS's reason for tracing::warn doesn't say it read \
                     tracing-core@0.1.36: write it as `read <crate>@<version> <file>: expansion \
                     writes no impl`."
                ),
            ]
        );
    }

    #[test]
    fn holds_no_pin_against_a_lock_that_replaces_or_a_manifest_it_cant_read() {
        let code = [("crates/a/src/lib.rs", "fn f() { tracing::warn!(\"x\"); }\n")];
        let replaced = LOCK.replace(
            "checksum = \"aa\"\n",
            "checksum = \"aa\"\nreplace = \"t 1\"\n",
        );
        let (macros, _) = read(&code, &[("Cargo.lock", &replaced)], &warn());
        assert!(macros.pinned.is_empty());
        assert_eq!(macros.failures.len(), 1);
        assert!(
            macros
                .failures
                .iter()
                .all(|f| f.message.contains(", replaced by t 1:"))
        );
        let unreadable = [("crates/b/Cargo.toml", "[package]\nname = 2\n")];
        let (macros, _) = read(&code, &unreadable, &warn());
        assert!(macros.pinned.is_empty());
        assert_eq!(shown(&macros.failures), Vec::<String>::new());
        let (macros, _) = read(&code, &[("Cargo.lock", "not toml [")], &warn());
        assert_eq!(macros.failures.len(), 2, "{:?}", macros.failures);
    }
}
