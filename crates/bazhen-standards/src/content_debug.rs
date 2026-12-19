//! No type that holds content derives `Debug`, so `{:?}` of it, in a log line or a panic, never
//! prints what a person, an agent or a terminal program wrote (docs/standards/rust.md § Logging).
//! Content is a field whose type holds bytes or JSON, whatever its name, or one whose name holds
//! a word of `VOCABULARY` and whose type holds text, or a tuple struct of the workspace that
//! derives `Debug` over text. A field that isn't content is listed in `NOT_CONTENT` with why. Read from each product
//! file's types, so a type with a hand-written `Debug` isn't read, and content held as text under
//! a name the vocabulary doesn't know isn't seen: § Logging lists the types redacted by hand for
//! that.

use std::collections::{BTreeMap, BTreeSet};

use proc_macro2::{TokenStream, TokenTree};
use syn::spanned::Spanned;

use crate::finding::Finding;
use crate::lists::Content;
use crate::product::Product;
use crate::rust_source::line;

const LIST: &str = "standards/content.toml";

/// The words that name content: a field, a variant or a tuple struct whose name holds one, split
/// on `_` and on case, and whose type holds text or a type that derives `Debug`, is content. A
/// word with an `s` or an `ies` for its `y` counts.
/// A const and not a list, so loosening it is a change someone reviews. `message` and `title`
/// are left out: a message is mostly error text, and a title is a name. `words` is listed as it
/// is, not as `word`: one word alone names an identifier as often as text (`LabelWord`).
const VOCABULARY: [&str; 25] = [
    "argv",
    "body",
    "brief",
    "buffer",
    "bytes",
    "chunk",
    "data",
    "history",
    "input",
    "instructions",
    "note",
    "out",
    "output",
    "params",
    "payload",
    "prompt",
    "retype",
    "screen",
    "scrollback",
    "snapshot",
    "stderr",
    "stdout",
    "summary",
    "text",
    "words",
];

/// The words that, last in a name, make it name something of content and not content itself:
/// `prompt_id` names a prompt, and `prompt_hash` is a digest of one.
const QUALIFIERS: [&str; 3] = ["hash", "home", "id"];

/// The types that hold text.
const TEXT: [&str; 7] = [
    "CStr", "CString", "OsStr", "OsString", "String", "char", "str",
];

/// The types that hold bytes or JSON, but for a `Vec`, a `VecDeque` or an array of `u8`.
const RAW: [&str; 3] = ["Bytes", "BytesMut", "RawValue"];

/// What a field's type holds, as far as content goes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Holds {
    /// Bytes (`Vec<u8>`, `[u8]`, `[u8; N]`, `VecDeque<u8>`, `Bytes`) or JSON (`serde_json::Value`,
    /// `RawValue`).
    raw: bool,
    /// One of `TEXT`.
    text: bool,
    /// A tuple struct of the workspace that derives `Debug` over text, bytes or JSON, which its
    /// `Debug` prints (`Known`).
    derived: bool,
}

impl Holds {
    const fn with(self, other: Self) -> Self {
        Self {
            raw: self.raw || other.raw,
            text: self.text || other.text,
            derived: self.derived || other.derived,
        }
    }
}

/// What the workspace's product code names, read before any field, each name keyed by the crate
/// that names it: each type alias, with what its type holds, and each tuple struct that derives
/// `Debug` over text, bytes or JSON, which `{:?}` prints under a name, its own, that doesn't say
/// what it holds (`Bounded(String)`). A struct's named field, or an enum's, is read at its own
/// type by its own name or its variant's, so only a tuple struct hides what it holds.
#[derive(Debug, Default)]
struct Known {
    names: BTreeSet<Key>,
    aliases: BTreeMap<Key, Holds>,
    opaque: BTreeSet<Key>,
}

/// What a field's type is read against: its crate, the names its file brings `serde_json`'s
/// `Value` in by, and what the workspace names.
struct Scope<'a> {
    krate: &'a str,
    json: &'a BTreeSet<String>,
    known: &'a Known,
}

impl Scope<'_> {
    /// The crates whose `name` a field of this scope's crate means: its own crate's, if it names
    /// one, and any crate's if not, since it is brought in by a `use` this doesn't follow.
    fn crates(&self, name: &str) -> Vec<&str> {
        let own = (self.krate.to_owned(), name.to_owned());
        if self.known.names.contains(&own) {
            return vec![self.krate];
        }
        self.known
            .names
            .iter()
            .filter(|(_, n)| n == name)
            .map(|(c, _)| c.as_str())
            .collect()
    }

    fn alias(&self, name: &str) -> Holds {
        self.crates(name)
            .into_iter()
            .fold(Holds::default(), |out, c| {
                let key = (c.to_owned(), name.to_owned());
                out.with(self.known.aliases.get(&key).copied().unwrap_or_default())
            })
    }

    fn opaque(&self, name: &str) -> bool {
        self.crates(name)
            .into_iter()
            .any(|c| self.known.opaque.contains(&(c.to_owned(), name.to_owned())))
    }
}

/// A field of a type that derives `Debug` and holds content, keyed as `NOT_CONTENT` keys it.
#[derive(Debug)]
struct Hit {
    key: String,
    file: String,
    line: usize,
    why: &'static str,
}

/// Each content field of a type that derives `Debug` in a crate `EXEMPT_CRATES` doesn't list, and
/// unlisted; each entry of either list that names nothing; and each entry with no reason.
pub fn failures(product: &Product, lists: &Content) -> Vec<Finding> {
    let known = Known::of(product);
    let hits: Vec<Hit> = product
        .files
        .iter()
        .filter(|(path, _)| !lists.exempt_crates.keys().any(|c| in_crate(path, c)))
        .flat_map(|(path, file)| file_hits(path, file, &known))
        .collect();
    let keys: BTreeSet<&str> = hits.iter().map(|h| h.key.as_str()).collect();
    let mut out: Vec<Finding> = hits
        .iter()
        .filter(|h| !lists.not_content.contains_key(&h.key))
        .map(derived)
        .collect();
    for (key, reason) in &lists.not_content {
        if !keys.contains(key.as_str()) {
            out.push(Finding::new(
                "content-debug.listed-missing",
                LIST,
                format!(
                    "{key} is in NOT_CONTENT, but no type that derives Debug holds such a field \
                     as content: take it out."
                ),
            ));
        }
        out.extend(unexplained(key, reason, "NOT_CONTENT"));
    }
    for (dir, reason) in &lists.exempt_crates {
        if !product.crates.contains(dir) {
            out.push(Finding::new(
                "content-debug.exempt-missing",
                LIST,
                format!("{dir} is in EXEMPT_CRATES, but no such crate has product code."),
            ));
        }
        out.extend(unexplained(dir, reason, "EXEMPT_CRATES"));
    }
    out
}

fn derived(hit: &Hit) -> Finding {
    Finding::new(
        "content-debug.derived",
        &hit.file,
        format!(
            "{} {}, and its type derives Debug, so `{{:?}}` prints it: hand-write Debug to show \
             its length, or list it in NOT_CONTENT with why it isn't content ({LIST}, \
             docs/standards/rust.md § Logging).",
            hit.key, hit.why
        ),
    )
    .at_line(hit.line)
}

fn unexplained(key: &str, reason: &str, table: &str) -> Option<Finding> {
    reason.trim().is_empty().then(|| {
        Finding::new(
            "content-debug.unexplained",
            LIST,
            format!("{key} is in {table} with no reason."),
        )
    })
}

/// Whether `path` is in the crate at `dir` (`crates/<name>`).
fn in_crate(path: &str, dir: &str) -> bool {
    path.strip_prefix(dir)
        .is_some_and(|rest| rest.starts_with('/'))
}

/// The content fields of `file`'s types that derive `Debug`, in its inline modules too.
fn file_hits(path: &str, file: &syn::File, known: &Known) -> Vec<Hit> {
    let json = json_names(&file.items);
    let scope = Scope {
        krate: crate_of(path),
        json: &json,
        known,
    };
    let mut out = Vec::new();
    items_hits(path, &file.items, "", &scope, &mut out);
    out
}

fn items_hits(
    path: &str,
    items: &[syn::Item],
    module: &str,
    scope: &Scope<'_>,
    out: &mut Vec<Hit>,
) {
    for item in items {
        match item {
            syn::Item::Struct(s) if derives_debug(&s.attrs) => {
                let owner = format!("{path}::{module}{}", s.ident);
                fields_hits(path, &owner, &s.ident.to_string(), &s.fields, scope, out);
            }
            syn::Item::Enum(e) if derives_debug(&e.attrs) => {
                for v in &e.variants {
                    let owner = format!("{path}::{module}{}::{}", e.ident, v.ident);
                    fields_hits(path, &owner, &v.ident.to_string(), &v.fields, scope, out);
                }
            }
            syn::Item::Mod(m) => {
                if let Some((_, inner)) = &m.content {
                    let module = format!("{module}{}::", m.ident);
                    items_hits(path, inner, &module, scope, out);
                }
            }
            _ => {}
        }
    }
}

/// The hits of `fields`, of a struct or a variant keyed `owner`. A named field is read by its own
/// name, and a tuple field by `tuple_name`, its struct's or its variant's.
fn fields_hits(
    path: &str,
    owner: &str,
    tuple_name: &str,
    fields: &syn::Fields,
    scope: &Scope<'_>,
    out: &mut Vec<Hit>,
) {
    for (i, f) in fields.iter().enumerate() {
        let (name, key) = match &f.ident {
            Some(ident) => {
                let name = ident.to_string();
                let key = format!("{owner}.{}", name.trim_start_matches("r#"));
                (name, key)
            }
            None => (tuple_name.to_owned(), format!("{owner}.{i}")),
        };
        let holds = holds(&f.ty, scope);
        let why = if holds.raw {
            "holds bytes or JSON"
        } else if !names_content(&name) {
            continue;
        } else if holds.text {
            "holds text under a name that says it is content"
        } else if holds.derived {
            "holds a tuple struct that derives Debug over text, under a name that says it is content"
        } else {
            continue;
        };
        out.push(Hit {
            key,
            file: path.to_owned(),
            line: line(f.span()),
            why,
        });
    }
}

/// Whether `attrs` derive `Debug`, by any path that ends in it, written plain or under a
/// `cfg_attr` of any predicate.
fn derives_debug(attrs: &[syn::Attribute]) -> bool {
    attrs.iter().any(|a| {
        let path = a.path();
        let tokens = match &a.meta {
            syn::Meta::List(list) => list.tokens.clone(),
            _ => return false,
        };
        (path.is_ident("derive") && names_debug(tokens.clone()))
            || (path.is_ident("cfg_attr") && derive_in(tokens))
    })
}

/// Whether a derive's list names `Debug`, as a path's last segment.
fn names_debug(list: TokenStream) -> bool {
    let tokens: Vec<TokenTree> = list.into_iter().collect();
    tokens.iter().enumerate().any(|(i, t)| {
        matches!(t, TokenTree::Ident(id) if id == "Debug")
            && !matches!(tokens.get(i + 1), Some(TokenTree::Punct(p)) if p.as_char() == ':')
    })
}

/// Whether a `cfg_attr`'s tokens hold a `derive(…)` that names `Debug`, nested `cfg_attr`s too.
fn derive_in(tokens: TokenStream) -> bool {
    let tokens: Vec<TokenTree> = tokens.into_iter().collect();
    tokens.iter().enumerate().any(|(i, t)| match t {
        TokenTree::Ident(id) if id == "derive" => {
            matches!(tokens.get(i + 1), Some(TokenTree::Group(g)) if names_debug(g.stream()))
        }
        TokenTree::Group(g) => derive_in(g.stream()),
        _ => false,
    })
}

/// Whether `name` holds a word of `VOCABULARY`, split on `_` and on case, and doesn't end in one
/// of `QUALIFIERS`. A plural counts: `notes`, `bodies`.
fn names_content(name: &str) -> bool {
    let words = words(name);
    let qualified = words
        .last()
        .is_some_and(|w| QUALIFIERS.contains(&w.as_str()));
    !qualified
        && words.iter().any(|w| {
            let one = w
                .strip_suffix("ies")
                .map(|stem| format!("{stem}y"))
                .or_else(|| w.strip_suffix('s').map(str::to_owned));
            VOCABULARY.contains(&w.as_str())
                || one.is_some_and(|one| VOCABULARY.contains(&one.as_str()))
        })
}

/// `name`'s words, lowercase: split on `_`, and before an upper-case letter that follows a
/// lower-case one or begins a word after an acronym (`VTBytes` is `vt`, `bytes`).
fn words(name: &str) -> Vec<String> {
    let mut out = Vec::new();
    for part in name.trim_start_matches("r#").split('_') {
        let chars: Vec<char> = part.chars().collect();
        let mut word = String::new();
        for (i, c) in chars.iter().enumerate() {
            let prev = i.checked_sub(1).and_then(|p| chars.get(p));
            let next = chars.get(i + 1);
            let starts = c.is_uppercase()
                && (prev.is_some_and(|p| p.is_lowercase() || p.is_ascii_digit())
                    || (prev.is_some_and(|p| p.is_uppercase())
                        && next.is_some_and(|n| n.is_lowercase())));
            if starts && !word.is_empty() {
                out.push(std::mem::take(&mut word));
            }
            word.extend(c.to_lowercase());
        }
        if !word.is_empty() {
            out.push(word);
        }
    }
    out
}

/// The names `items` bring `serde_json`'s `Value` in by, at the file's top or any module of it,
/// by name, by a rename or by a glob.
fn json_names(items: &[syn::Item]) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for item in items {
        match item {
            syn::Item::Use(u) => use_names(&u.tree, false, &mut out),
            syn::Item::Mod(m) => {
                if let Some((_, inner)) = &m.content {
                    out.extend(json_names(inner));
                }
            }
            _ => {}
        }
    }
    out
}

fn use_names(tree: &syn::UseTree, in_json: bool, out: &mut BTreeSet<String>) {
    match tree {
        syn::UseTree::Path(p) => use_names(&p.tree, in_json || p.ident == "serde_json", out),
        syn::UseTree::Name(n) if in_json && n.ident == "Value" => {
            out.insert("Value".to_owned());
        }
        syn::UseTree::Rename(r) if in_json && r.ident == "Value" => {
            out.insert(r.rename.to_string());
        }
        syn::UseTree::Glob(_) if in_json => {
            out.insert("Value".to_owned());
        }
        syn::UseTree::Group(g) => {
            for t in &g.items {
                use_names(t, in_json, out);
            }
        }
        _ => {}
    }
}

impl Known {
    /// Every product file's aliases and opaque types. An alias of an alias, or a tuple struct
    /// over another, is read once the one it names is.
    fn of(product: &Product) -> Self {
        let files: Vec<(&str, &syn::File, BTreeSet<String>)> = product
            .files
            .iter()
            .map(|(path, file)| (crate_of(path), file, json_names(&file.items)))
            .collect();
        let mut read = Read::default();
        let mut known = Self::default();
        for (krate, file, json) in &files {
            read.items(krate, &file.items, json, &mut known.names);
        }
        for _ in 0..=read.aliases.len() + read.tuples.len() {
            let aliases: Vec<(Key, Holds)> = read
                .aliases
                .iter()
                .map(|(key, ty, json)| (key.clone(), holds(ty, &scope(key, json, &known))))
                .collect();
            let opaque: Vec<Key> = read
                .tuples
                .iter()
                .filter(|(key, fields, json)| {
                    fields.iter().any(|ty| {
                        let h = holds(ty, &scope(key, json, &known));
                        h.raw || h.text || h.derived
                    })
                })
                .map(|(key, _, _)| key.clone())
                .collect();
            let changed = aliases
                .iter()
                .any(|(key, h)| known.aliases.get(key) != Some(h))
                || opaque.iter().any(|key| !known.opaque.contains(key));
            known.aliases.extend(aliases);
            known.opaque.extend(opaque);
            if !changed {
                break;
            }
        }
        known
    }
}

fn scope<'a>(key: &'a Key, json: &'a BTreeSet<String>, known: &'a Known) -> Scope<'a> {
    Scope {
        krate: &key.0,
        json,
        known,
    }
}

/// The crate `path` is in: `crates/<name>`, or the path itself outside one.
fn crate_of(path: &str) -> &str {
    path.match_indices('/')
        .nth(1)
        .map_or(path, |(at, _)| path.split_at(at).0)
}

/// A type's or an alias's crate and name.
type Key = (String, String);

/// The product files' aliases and tuple structs that derive `Debug`, each keyed by its crate and
/// with the names its file brings `serde_json`'s `Value` in by.
#[derive(Default)]
struct Read<'f> {
    aliases: Vec<(Key, &'f syn::Type, &'f BTreeSet<String>)>,
    tuples: Vec<(Key, Vec<&'f syn::Type>, &'f BTreeSet<String>)>,
}

impl<'f> Read<'f> {
    /// Reads `items`, of `krate`, and adds each type and alias they name to `names`.
    fn items(
        &mut self,
        krate: &str,
        items: &'f [syn::Item],
        json: &'f BTreeSet<String>,
        names: &mut BTreeSet<Key>,
    ) {
        for item in items {
            let key = |ident: &syn::Ident| (krate.to_owned(), ident.to_string());
            match item {
                syn::Item::Struct(s) => {
                    names.insert(key(&s.ident));
                    if derives_debug(&s.attrs) && matches!(s.fields, syn::Fields::Unnamed(_)) {
                        let fields = s.fields.iter().map(|f| &f.ty).collect();
                        self.tuples.push((key(&s.ident), fields, json));
                    }
                }
                syn::Item::Enum(e) => {
                    names.insert(key(&e.ident));
                }
                syn::Item::Type(t) => {
                    names.insert(key(&t.ident));
                    self.aliases.push((key(&t.ident), &t.ty, json));
                }
                syn::Item::Mod(m) => {
                    if let Some((_, inner)) = &m.content {
                        self.items(krate, inner, json, names);
                    }
                }
                _ => {}
            }
        }
    }
}

/// What `ty` holds, read through its generics, references, slices, arrays and tuples.
fn holds(ty: &syn::Type, scope: &Scope<'_>) -> Holds {
    let bytes = Holds {
        raw: true,
        ..Holds::default()
    };
    match ty {
        syn::Type::Slice(s) if is_u8(&s.elem) => bytes,
        syn::Type::Array(a) if is_u8(&a.elem) => bytes,
        syn::Type::Path(p) => path_holds(&p.path, scope),
        _ => children(ty)
            .into_iter()
            .fold(Holds::default(), |out, inner| out.with(holds(inner, scope))),
    }
}

fn children(ty: &syn::Type) -> Vec<&syn::Type> {
    match ty {
        syn::Type::Slice(s) => vec![&s.elem],
        syn::Type::Array(a) => vec![&a.elem],
        syn::Type::Reference(r) => vec![&r.elem],
        syn::Type::Ptr(p) => vec![&p.elem],
        syn::Type::Paren(p) => vec![&p.elem],
        syn::Type::Group(g) => vec![&g.elem],
        syn::Type::Tuple(t) => t.elems.iter().collect(),
        _ => Vec::new(),
    }
}

/// What a path's type holds: the type its last segment names, an alias's type, and each of its
/// type arguments.
fn path_holds(path: &syn::Path, scope: &Scope<'_>) -> Holds {
    let Some(last) = path.segments.last() else {
        return Holds::default();
    };
    let name = last.ident.to_string();
    let args: Vec<&syn::Type> = match &last.arguments {
        syn::PathArguments::AngleBracketed(a) => a
            .args
            .iter()
            .filter_map(|g| match g {
                syn::GenericArgument::Type(t) => Some(t),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    };
    let from_json = path.segments.iter().any(|s| s.ident == "serde_json");
    let bare = path.segments.len() == 1;
    let own = Holds {
        raw: RAW.contains(&name.as_str())
            || (from_json && name == "Value")
            || (bare && scope.json.contains(&name))
            || (matches!(name.as_str(), "Vec" | "VecDeque")
                && args.first().is_some_and(|t| is_u8(t))),
        text: TEXT.contains(&name.as_str()),
        derived: scope.opaque(&name),
    };
    let alias = scope.alias(&name);
    args.into_iter()
        .fold(own.with(alias), |out, t| out.with(holds(t, scope)))
}

fn is_u8(ty: &syn::Type) -> bool {
    matches!(ty, syn::Type::Path(p) if p.qself.is_none() && p.path.is_ident("u8"))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::rust_source::{Source, Sources};

    fn product(files: &[(&str, &str)]) -> Product {
        let mut sources = Sources::default();
        for (path, text) in files {
            let source = Source::parse(text).unwrap_or_else(|e| panic!("{e:?}"));
            sources.parsed.insert((*path).to_owned(), source);
        }
        Product::read(&sources, &BTreeSet::new())
    }

    fn lists(not_content: &[&str], exempt: &[&str]) -> Content {
        let reasons = |keys: &[&str]| -> BTreeMap<String, String> {
            keys.iter()
                .map(|k| ((*k).to_owned(), "why".to_owned()))
                .collect()
        };
        Content {
            not_content: reasons(not_content),
            exempt_crates: reasons(exempt),
        }
    }

    /// Each finding as `rule file:line what`, the key or entry it is about first.
    fn found(files: &[(&str, &str)], lists: &Content) -> Vec<String> {
        failures(&product(files), lists)
            .iter()
            .map(|f| {
                let what = f.message.split(' ').next().unwrap_or_default();
                format!("{} {}:{} {what}", f.rule, f.file, f.line.unwrap_or(0))
            })
            .collect()
    }

    const LIB: &str = "crates/a/src/lib.rs";

    #[test]
    fn flags_a_derived_debug_over_text_a_content_name_holds() {
        let code = "#[derive(Debug, Clone)]\npub struct Mail {\n    pub to: String,\n    pub \
                    body: String,\n    pub retries: u32,\n}\n";
        assert_eq!(
            found(&[(LIB, code)], &lists(&[], &[])),
            ["content-debug.derived crates/a/src/lib.rs:4 crates/a/src/lib.rs::Mail.body"]
        );
    }

    #[test]
    fn flags_bytes_or_json_whatever_the_field_is_called() {
        let code = "use serde_json::Value as Json;\n#[derive(Debug)]\nstruct Hook {\n    raw: \
                    Vec<u8>,\n    held: std::collections::VecDeque<u8>,\n    params: \
                    Option<Json>,\n    reply: Box<serde_json::value::RawValue>,\n    tail: \
                    Bytes,\n    view: &'static [u8],\n    seen: serde_json::Value,\n    digest: \
                    [u8; 32],\n    id: u64,\n}\n";
        let keys: Vec<String> = found(&[(LIB, code)], &lists(&[], &[]))
            .iter()
            .map(|f| f.rsplit("::").next().unwrap_or_default().to_owned())
            .collect();
        assert_eq!(
            keys,
            [
                "Hook.raw",
                "Hook.held",
                "Hook.params",
                "Hook.reply",
                "Hook.tail",
                "Hook.view",
                "Hook.seen",
                "Hook.digest"
            ]
        );
    }

    #[test]
    fn reads_a_name_s_words_split_on_underscores_and_case() {
        for (name, content) in [
            ("body", true),
            ("prompt_text", true),
            ("VTBytes", true),
            ("notes", true),
            ("summaryLen", true),
            ("textual", false),
            ("message", false),
            ("title", false),
            ("context", false),
            ("notebook", false),
            ("bodies", true),
            ("summaries", true),
            ("histories", true),
            ("parties", false),
            ("prompt_id", false),
            ("promptHash", false),
            ("xdg_data_home", false),
            ("id_text", true),
            ("words", true),
            ("typed_words", true),
            ("word_count", false),
            ("words_hash", false),
            ("out", true),
            ("timeout", false),
            ("outbox", false),
        ] {
            assert_eq!(names_content(name), content, "{name}");
        }
    }

    #[test]
    fn flags_typed_words_and_text_being_written_out() {
        let code = "#[derive(Debug)]\nstruct Problem {\n    words: String,\n    served: \
                    String,\n}\n#[derive(Debug)]\nstruct Lines<'a> {\n    out: &'a mut \
                    String,\n    open: bool,\n}\n#[derive(Debug)]\nstruct Parsed {\n    words: \
                    Vec<String>,\n}\n";
        assert_eq!(
            found(&[(LIB, code)], &lists(&[], &[])),
            [
                "content-debug.derived crates/a/src/lib.rs:3 crates/a/src/lib.rs::Problem.words",
                "content-debug.derived crates/a/src/lib.rs:8 crates/a/src/lib.rs::Lines.out",
                "content-debug.derived crates/a/src/lib.rs:13 crates/a/src/lib.rs::Parsed.words",
            ]
        );
    }

    /// `word` alone isn't content yet: it names a label's key or value as often as text, and
    /// counting it would flag `LabelWord`. A change that counts it fails here, so it is seen.
    #[test]
    fn reads_no_single_word_and_no_words_that_hold_no_text() {
        let code = "#[derive(Debug)]\nstruct Label {\n    word: String,\n}\n#[derive(Debug)]\n\
                    struct LabelWord(String);\n#[derive(Debug)]\nstruct Counted {\n    words: \
                    usize,\n    word_count: usize,\n    words_hash: String,\n}\n";
        assert_eq!(
            found(&[(LIB, code)], &lists(&[], &[])),
            Vec::<String>::new()
        );
    }

    #[test]
    fn reads_no_content_name_whose_type_holds_neither_text_nor_bytes() {
        let code = "#[derive(Debug)]\nstruct Size {\n    screen: (u16, u16),\n    history: \
                    History,\n    output_len: usize,\n}\n";
        assert_eq!(
            found(&[(LIB, code)], &lists(&[], &[])),
            Vec::<String>::new()
        );
    }

    #[test]
    fn reads_a_tuple_field_by_its_variant_s_or_struct_s_name() {
        let code = "#[derive(Debug)]\nenum Event {\n    Input(String),\n    Resize(u16, \
                    u16),\n    Exit { code: i32, stderr: Option<String> },\n}\n#[derive(Debug)]\n\
                    struct Prompt(String);\n#[derive(Debug)]\nstruct Name(String);\n";
        assert_eq!(
            found(&[(LIB, code)], &lists(&[], &[])),
            [
                "content-debug.derived crates/a/src/lib.rs:3 crates/a/src/lib.rs::Event::Input.0",
                "content-debug.derived crates/a/src/lib.rs:5 \
                 crates/a/src/lib.rs::Event::Exit.stderr",
                "content-debug.derived crates/a/src/lib.rs:8 crates/a/src/lib.rs::Prompt.0",
            ]
        );
    }

    #[test]
    fn reads_debug_by_any_path_and_under_any_cfg_attr_but_not_a_hand_written_impl() {
        let code = "#[derive(std::fmt::Debug)]\nstruct A { body: String }\n#[cfg_attr(test, \
                    derive(Debug))]\nstruct B { body: String }\n#[cfg_attr(unix, cfg_attr(test, \
                    derive(Clone, Debug)))]\nstruct C { body: String }\n#[derive(Clone)]\nstruct \
                    D { body: String }\nimpl std::fmt::Debug for D {\n    fn fmt(&self, f: &mut \
                    std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str(\"D\") }\n}\n\
                    #[derive(Debug::Other)]\nstruct E { body: String }\n";
        let keys: Vec<String> = found(&[(LIB, code)], &lists(&[], &[]))
            .iter()
            .map(|f| f.rsplit("::").next().unwrap_or_default().to_owned())
            .collect();
        assert_eq!(keys, ["A.body", "B.body", "C.body"]);
    }

    #[test]
    fn reads_inline_modules_but_no_test_code() {
        let code = "mod wire {\n    #[derive(Debug)]\n    pub struct Note { pub text: String \
                    }\n}\n#[cfg(test)]\nmod tests {\n    #[derive(Debug)]\n    struct Fake { body: \
                    String }\n}\n";
        assert_eq!(
            found(&[(LIB, code)], &lists(&[], &[])),
            ["content-debug.derived crates/a/src/lib.rs:3 crates/a/src/lib.rs::wire::Note.text"]
        );
    }

    #[test]
    fn clears_a_listed_field_and_flags_one_added_beside_it() {
        let code = "#[derive(Debug)]\nstruct Page {\n    body: &'static str,\n    text: \
                    String,\n}\n";
        assert_eq!(
            found(
                &[(LIB, code)],
                &lists(&["crates/a/src/lib.rs::Page.body"], &[])
            ),
            ["content-debug.derived crates/a/src/lib.rs:4 crates/a/src/lib.rs::Page.text"]
        );
    }

    #[test]
    fn flags_an_entry_that_names_no_content_field_and_one_with_no_reason() {
        let code = "#[derive(Debug)]\nstruct Page {\n    body: &'static str,\n}\n";
        let mut lists = lists(&["crates/a/src/lib.rs::Page.gone"], &["crates/z"]);
        lists
            .not_content
            .insert("crates/a/src/lib.rs::Page.body".to_owned(), " ".to_owned());
        assert_eq!(
            found(&[(LIB, code)], &lists),
            [
                "content-debug.unexplained standards/content.toml:0 \
                 crates/a/src/lib.rs::Page.body",
                "content-debug.listed-missing standards/content.toml:0 \
                 crates/a/src/lib.rs::Page.gone",
                "content-debug.exempt-missing standards/content.toml:0 crates/z",
            ]
        );
    }

    #[test]
    fn reads_no_crate_listed_as_exempt() {
        let code = "#[derive(Debug)]\nstruct Mail { body: String }\n";
        let files = [(LIB, code), ("crates/ab/src/lib.rs", code)];
        assert_eq!(
            found(&files, &lists(&[], &["crates/a"])),
            ["content-debug.derived crates/ab/src/lib.rs:2 crates/ab/src/lib.rs::Mail.body"]
        );
    }

    #[test]
    fn reads_os_and_c_strings_and_a_char_as_text() {
        let code = "#[derive(Debug)]\nstruct Seen<'a> {\n    argv: Vec<OsString>,\n    prompt: \
                    Box<std::ffi::OsStr>,\n    stdout: CString,\n    input: char,\n    note: &'a \
                    CStr,\n    count: u32,\n}\n";
        let keys: Vec<String> = found(&[(LIB, code)], &lists(&[], &[]))
            .iter()
            .map(|f| f.rsplit("::").next().unwrap_or_default().to_owned())
            .collect();
        assert_eq!(
            keys,
            [
                "Seen.argv",
                "Seen.prompt",
                "Seen.stdout",
                "Seen.input",
                "Seen.note"
            ]
        );
    }

    #[test]
    fn reads_a_content_name_over_a_tuple_struct_of_its_crate_that_derives_debug_over_text() {
        let types = "#[derive(Debug)]\npub struct Bounded(String);\npub struct Hidden(String);\n\
                     impl std::fmt::Debug for Hidden {\n    fn fmt(&self, f: &mut \
                     std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str(\"Hidden\") }\n}\n";
        let task = "#[derive(Debug)]\nstruct Task {\n    brief: Bounded,\n    notes: \
                    Vec<Bounded>,\n    kind: Bounded,\n    body: Hidden,\n    input: Named,\n    \
                    output: Lines,\n}\n#[derive(Debug)]\npub struct Named {\n    name: String,\n}\n\
                    #[derive(Debug)]\npub struct Lines(u32);\n";
        let other = "#[derive(Debug)]\npub struct Lines(String);\n";
        let files = [
            ("crates/a/src/types.rs", types),
            (LIB, task),
            ("crates/b/src/lib.rs", other),
        ];
        assert_eq!(
            found(&files, &lists(&[], &[])),
            [
                "content-debug.derived crates/a/src/lib.rs:3 crates/a/src/lib.rs::Task.brief",
                "content-debug.derived crates/a/src/lib.rs:4 crates/a/src/lib.rs::Task.notes",
            ]
        );
    }

    #[test]
    fn reads_json_through_a_glob_and_an_alias_of_an_alias() {
        let aliases = "pub type Json = serde_json::Value;\npub type Params = Option<Json>;\n\
                       pub type Words = Vec<String>;\n";
        let glob = "use serde_json::*;\n#[derive(Debug)]\nstruct Call {\n    seen: Value,\n    \
                    sent: Params,\n    text: Words,\n    names: Words,\n}\n";
        let files = [("crates/a/src/json.rs", aliases), (LIB, glob)];
        let keys: Vec<String> = found(&files, &lists(&[], &[]))
            .iter()
            .map(|f| f.rsplit("::").next().unwrap_or_default().to_owned())
            .collect();
        assert_eq!(keys, ["Call.seen", "Call.sent", "Call.text"]);
    }
}
