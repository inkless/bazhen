//! The decoder rule's byte types: the types of the workspace's product Rust that carry bytes from
//! outside, which fields of each hold them, and the items that hide one from the rule. A carrier is
//! a type holding bytes, by a field of a byte type or of another carrier: an enum, whose variants
//! are read by `match self`, holds them in any use of `self`, as does a struct whose bytes come by
//! a type parameter bounded by a byte trait (`struct R<T: Read>`).

use std::collections::{BTreeMap, BTreeSet};

use proc_macro2::{Delimiter, LineColumn, TokenStream, TokenTree};
use quote::ToTokens;
use syn::ext::IdentExt as _;
use syn::visit::Visit;

use crate::finding::Finding;
use crate::lists::Reasons;
use crate::product::Product;
use crate::resolver::{
    ItemId, ItemKind, ModuleId, ModuleTable, Named, Node, Resolution, UseBinding, path_before,
    type_paths,
};
use crate::rust_source::is_punct;

const LIST: &str = "standards/decoders.toml";

/// The names a `use … as` may not rename: each byte type, and the containers that hold u8s.
const BYTE_TYPE_NAMES: [&str; 17] = [
    "u8",
    "Read",
    "BufRead",
    "AsyncRead",
    "AsyncBufRead",
    "Reader",
    "BufReader",
    "Buf",
    "Bytes",
    "BytesMut",
    "Stdin",
    "StdinLock",
    "ChildStdout",
    "ChildStderr",
    "WebSocket",
    "Vec",
    "VecDeque",
];

/// The fields of a carrier that hold its bytes; `None` when any use of `self` may reach them.
pub type Fields = Option<BTreeSet<String>>;

/// Each byte field, by name, of a struct carrier whose type names struct carriers only by a plain
/// path, behind at most a reference, `Box`, `Arc` or `Rc`: the carriers it may be. A use of such a
/// field may be shown not to reach their bytes; any other byte field's can't.
pub type Views = BTreeMap<String, Vec<ItemId>>;

/// An enum's variants that carry bytes, each with the fields that hold them, by name and by place
/// from the end (`-1` is the last), as a pattern with `..` binds them.
pub type Variants = BTreeMap<String, Fields>;

/// A carrier's byte fields, and the views of those that have one.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Carrier {
    pub fields: Fields,
    pub views: Views,
}

/// A type of the table: an item, or the associated type at its place in `assocs`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Ty {
    Item(ItemId),
    Assoc(usize),
}

/// The workspace's carriers, and by name, for a name that can't be resolved to its type.
#[derive(Debug, Default)]
pub struct Carriers {
    pub fields: BTreeMap<Ty, Fields>,
    pub variants: BTreeMap<ItemId, Variants>,
    pub by_name: BTreeMap<String, Fields>,
    pub variants_by_name: BTreeMap<String, Variants>,
    pub views: BTreeMap<ItemId, Views>,
    /// Each struct carrier's fields, by name.
    pub named: BTreeMap<ItemId, BTreeSet<String>>,
}

/// `node`'s tokens, with their spans.
fn tokens(node: &impl ToTokens) -> TokenStream {
    node.to_token_stream()
}

/// Whether `stream` writes a type that carries bytes from outside the process: anything holding
/// u8s, a reader of any kind, a handle that can only be read (stdin, a child's output), or a
/// WebSocket, whose `read()` takes nothing to read into. A socket, a file or an fd isn't one,
/// since holding it isn't reading it. A u8 is one however its path is written:
/// `::core::primitive::u8` too.
pub fn bytes_in(stream: TokenStream) -> bool {
    bytes_in_with(stream, &|_| false)
}

/// `bytes_in`, but a `Read` or `Reader` that `ours` says is a type of the workspace's own isn't
/// one by its name: such a type carries bytes only if its own fields do, which the carriers find.
pub fn bytes_in_with(stream: TokenStream, ours: &dyn Fn(&Named) -> bool) -> bool {
    let tokens: Vec<TokenTree> = stream.into_iter().collect();
    tokens.iter().enumerate().any(|(i, token)| match token {
        TokenTree::Group(g) => {
            let inner: Vec<TokenTree> = g.stream().into_iter().collect();
            (g.delimiter() == Delimiter::Bracket && u8_at(&inner, 0).is_some())
                || bytes_in_with(g.stream(), ours)
        }
        TokenTree::Ident(word) => {
            let word = word.unraw().to_string();
            (reader(&word) && !own_reader(&tokens, i, &word, ours))
                || (matches!(word.as_str(), "Vec" | "VecDeque")
                    && is_punct(tokens.get(i + 1), '<')
                    && u8_at(&tokens, i + 2).is_some_and(|end| is_punct(tokens.get(end), '>')))
                || (word == "Item"
                    && is_punct(tokens.get(i + 1), '=')
                    && !is_punct(tokens.get(i + 2), '=')
                    && u8_at(&tokens, i + 2).is_some())
        }
        TokenTree::Punct(p) if p.as_char() == '*' => {
            matches!(tokens.get(i + 1), Some(TokenTree::Ident(k)) if k == "const" || k == "mut")
                && u8_at(&tokens, i + 2).is_some()
        }
        _ => false,
    })
}

/// Whether the `Read` or `Reader` at `tokens[i]` is a type of the workspace's own, by its path.
fn own_reader(tokens: &[TokenTree], i: usize, word: &str, ours: &dyn Fn(&Named) -> bool) -> bool {
    matches!(word, "Read" | "Reader")
        && ours(&Named {
            name: word.to_owned(),
            path: path_before(tokens, i),
        })
}

/// Whether every name `r` may be is a struct, enum or union of the workspace: it resolves, to
/// nothing else and no module, and leaves nothing open.
fn only_types(table: &ModuleTable<'_>, r: &Resolution) -> bool {
    r.unresolved.is_empty()
        && !r.external
        && r.modules.is_empty()
        && !r.items.is_empty()
        && r.items.iter().all(|id| {
            table.item(*id).is_some_and(|i| {
                matches!(i.kind, ItemKind::Struct | ItemKind::Enum | ItemKind::Union)
            })
        })
}

/// Whether `word` names a reader, a buffer of bytes, a handle that can only be read, or a
/// WebSocket.
fn reader(word: &str) -> bool {
    let rest = word.strip_prefix("Async").unwrap_or(word);
    let rest = rest.strip_prefix("Buf").unwrap_or(rest);
    matches!(rest, "Read" | "Reader")
        || matches!(
            word,
            "Buf" | "Bytes" | "BytesMut" | "ChildStdout" | "ChildStderr" | "WebSocket"
        )
        || word.starts_with("Stdin")
}

/// Where the path of u8 starting at `i` ends: `u8`, or `core::primitive::u8` or std's, from the
/// root or not.
fn u8_at(tokens: &[TokenTree], i: usize) -> Option<usize> {
    let colons = |at: usize| is_punct(tokens.get(at), ':') && is_punct(tokens.get(at + 1), ':');
    let word = |at: usize| match tokens.get(at) {
        Some(TokenTree::Ident(w)) => Some(w.unraw().to_string()),
        _ => None,
    };
    let mut at = if colons(i) { i + 2 } else { i };
    if matches!(word(at).as_deref(), Some("core" | "std"))
        && colons(at + 1)
        && word(at + 3).as_deref() == Some("primitive")
        && colons(at + 4)
    {
        at += 6;
    } else if at != i {
        return None;
    }
    (word(at).as_deref() == Some("u8")).then_some(at + 1)
}

/// What `named`, written in `module`, names.
pub(crate) fn resolve_named(
    table: &ModuleTable<'_>,
    module: ModuleId,
    named: &Named,
) -> Resolution {
    match &named.path {
        Some(path) => table.resolve(module, path, false),
        None => Resolution {
            unresolved: BTreeSet::from([named.name.clone()]),
            ..Resolution::default()
        },
    }
}

fn union_fields(a: &Fields, b: &Fields) -> Fields {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.union(b).cloned().collect()),
        _ => None,
    }
}

/// A struct's fields, each by name, or by place in a tuple struct, with its type and whether it
/// is `pub` to other crates.
fn fields_of(fields: &syn::Fields) -> Vec<(String, &syn::Type, bool)> {
    fields
        .iter()
        .enumerate()
        .map(|(i, f)| {
            let name = f
                .ident
                .as_ref()
                .map_or_else(|| i.to_string(), |n| n.unraw().to_string());
            (name, &f.ty, matches!(f.vis, syn::Visibility::Public(_)))
        })
        .collect()
}

/// A type's generics and `where` clause.
fn head(generics: &syn::Generics) -> TokenStream {
    let mut out = tokens(generics);
    out.extend(tokens(&generics.where_clause));
    out
}

/// What the decoder rule reads a type's bytes from: its head and its fields' types, an alias's
/// type, an associated type's bounds and type (`type R: Read`, `type Item = Frame`). An impl's
/// associated type takes too the bounds the impl gives each of its parameters it names
/// (`impl<R: Read> … { type Item = R; }`).
fn item_types(node: Node<'_>) -> TokenStream {
    let mut out = TokenStream::new();
    match node {
        Node::Item(syn::Item::Struct(s)) => {
            out.extend(head(&s.generics));
            for f in &s.fields {
                out.extend(tokens(&f.ty));
            }
        }
        Node::Item(syn::Item::Union(u)) => {
            out.extend(head(&u.generics));
            for f in &u.fields.named {
                out.extend(tokens(&f.ty));
            }
        }
        Node::Item(syn::Item::Enum(e)) => {
            out.extend(head(&e.generics));
            for v in &e.variants {
                for f in &v.fields {
                    out.extend(tokens(&f.ty));
                }
            }
        }
        Node::Item(syn::Item::Type(t)) => out.extend(tokens(&t.ty)),
        Node::ImplType(t, imp) => {
            out.extend(head(&t.generics));
            out.extend(tokens(&t.ty));
            let named: BTreeSet<String> = type_paths(tokens(&t.ty))
                .into_iter()
                .filter(|n| n.path.as_ref().is_some_and(|p| p.len() == 1))
                .map(|n| n.name)
                .collect();
            out.extend(param_bounds(&imp.generics, &named));
        }
        Node::TraitType(t) => {
            out.extend(head(&t.generics));
            out.extend(tokens(&t.bounds));
            if let Some((_, ty)) = &t.default {
                out.extend(tokens(ty));
            }
        }
        Node::Item(_) => {}
    }
    out
}

/// The bounds `generics` gives each type parameter of `named`, in its list and its `where`.
fn param_bounds(generics: &syn::Generics, named: &BTreeSet<String>) -> TokenStream {
    let mut out = TokenStream::new();
    for param in generics.type_params() {
        if named.contains(&param.ident.unraw().to_string()) {
            out.extend(tokens(&param.bounds));
        }
    }
    for predicate in generics.where_clause.iter().flat_map(|w| &w.predicates) {
        if let syn::WherePredicate::Type(p) = predicate
            && let syn::Type::Path(bounded) = &p.bounded_ty
            && bounded.qself.is_none()
            && bounded
                .path
                .get_ident()
                .is_some_and(|i| named.contains(&i.unraw().to_string()))
        {
            out.extend(tokens(&p.bounds));
        }
    }
    out
}

/// The carriers found, and what a type must name to hold their bytes.
struct Holds<'s, 't> {
    table: &'s ModuleTable<'t>,
    found: BTreeSet<Ty>,
    names: BTreeSet<String>,
}

impl<'t> Holds<'_, 't> {
    fn item(&self, ty: Ty) -> Option<&crate::resolver::Item<'t>> {
        item_of(self.table, ty)
    }

    /// Whether a type written as `stream` in `module` holds bytes: a byte type, or a carrier.
    fn holds(&self, stream: TokenStream, module: ModuleId) -> bool {
        bytes_in_with(stream.clone(), &|n| {
            only_types(self.table, &resolve_named(self.table, module, n))
        }) || type_paths(stream).iter().any(|n| {
            carries(
                &resolve_named(self.table, module, n),
                &self.found,
                &self.names,
            )
        })
    }
}

fn item_of<'s, 't>(table: &'s ModuleTable<'t>, ty: Ty) -> Option<&'s crate::resolver::Item<'t>> {
    match ty {
        Ty::Item(id) => table.item(id),
        Ty::Assoc(i) => table.assocs.get(i),
    }
}

/// The types of `types` that carry bytes: those whose types write a byte type, and those naming
/// one of them, however deep.
fn found_of(table: &ModuleTable<'_>, types: &[Ty]) -> BTreeSet<Ty> {
    let resolutions: BTreeMap<Ty, Vec<Resolution>> = types
        .iter()
        .filter_map(|ty| item_of(table, *ty).map(|i| (*ty, i)))
        .map(|(ty, i)| {
            let resolved = type_paths(item_types(i.node))
                .iter()
                .map(|n| resolve_named(table, i.module, n))
                .collect();
            (ty, resolved)
        })
        .collect();
    let mut found: BTreeSet<Ty> = types
        .iter()
        .filter(|ty| {
            item_of(table, **ty).is_some_and(|i| {
                bytes_in_with(item_types(i.node), &|n| {
                    only_types(table, &resolve_named(table, i.module, n))
                })
            })
        })
        .copied()
        .collect();
    // A type holding a carrier carries bytes too, however deep: repeat until nothing is added.
    loop {
        let names = names_of(table, &found);
        let grown: Vec<Ty> = types
            .iter()
            .filter(|ty| !found.contains(*ty))
            .filter(|ty| {
                resolutions
                    .get(*ty)
                    .is_some_and(|rs| rs.iter().any(|r| carries(r, &found, &names)))
            })
            .copied()
            .collect();
        if grown.is_empty() {
            return found;
        }
        found.extend(grown);
    }
}

fn names_of(table: &ModuleTable<'_>, found: &BTreeSet<Ty>) -> BTreeSet<String> {
    found
        .iter()
        .filter_map(|ty| item_of(table, *ty).map(|i| i.name.clone()))
        .collect()
}

impl Carriers {
    /// The carriers among the workspace's types, found by resolving each name in a type from the
    /// module it is written in. A name that can't be resolved is taken for every carrier of that
    /// name, so what resolution can't settle counts as it would by name alone. An associated type
    /// is one of them, since only such a name reaches it: `Self::Item`, whatever impl sets it, is
    /// every `Item`.
    pub fn of(table: &ModuleTable<'_>) -> Self {
        let types: Vec<Ty> = table
            .item_ids()
            .filter(|id| table.item(*id).is_some_and(|i| i.kind != ItemKind::Trait))
            .map(Ty::Item)
            .chain((0..table.assocs.len()).map(Ty::Assoc))
            .collect();
        let found = found_of(table, &types);
        let names = names_of(table, &found);
        let holds = Holds {
            table,
            found,
            names,
        };
        let mut out = Self::default();
        out.read_fields(&holds);
        out.read_views(&holds);
        for (ty, fields) in &out.fields {
            let Some(i) = holds.item(*ty) else { continue };
            let merged = match out.by_name.get(&i.name) {
                Some(known) => union_fields(known, fields),
                None => fields.clone(),
            };
            out.by_name.insert(i.name.clone(), merged);
        }
        for ty in &types {
            if let Ty::Item(id) = ty {
                out.read_variants(&holds, *id);
            }
        }
        out
    }

    /// Each carrier's byte fields: a struct's that hold bytes, unless its head does; any other's
    /// in any use of `self`.
    fn read_fields(&mut self, holds: &Holds<'_, '_>) {
        for ty in &holds.found {
            let Some(i) = holds.item(*ty) else { continue };
            let readable = match (ty, i.node) {
                (Ty::Item(id), Node::Item(syn::Item::Struct(s)))
                    if !holds.holds(head(&s.generics), i.module) =>
                {
                    Some((*id, s))
                }
                _ => None,
            };
            let Some((id, s)) = readable else {
                self.fields.insert(*ty, None);
                continue;
            };
            let fields = fields_of(&s.fields);
            let held = fields
                .iter()
                .filter(|(_, t, _)| holds.holds(tokens(*t), i.module))
                .map(|(n, _, _)| n.clone())
                .collect();
            self.fields.insert(*ty, Some(held));
            self.named
                .insert(id, fields.iter().map(|(n, _, _)| n.clone()).collect());
        }
    }

    /// Each struct carrier's byte fields that view struct carriers only.
    fn read_views(&mut self, holds: &Holds<'_, '_>) {
        let structs: Vec<ItemId> = self.named.keys().copied().collect();
        for id in structs {
            let Some(i) = holds.table.item(id) else {
                continue;
            };
            let Node::Item(syn::Item::Struct(s)) = i.node else {
                continue;
            };
            let mut by_field = Views::new();
            for (name, ty, _) in fields_of(&s.fields) {
                if !holds.holds(tokens(ty), i.module) {
                    continue;
                }
                if let Some(viewed) = view_of(holds.table, i.module, ty)
                    && viewed.iter().all(|v| self.named.contains_key(v))
                {
                    by_field.insert(name, viewed);
                }
            }
            self.views.insert(id, by_field);
        }
    }

    /// The variants of the enum `id` that carry bytes, if it is one: each field of every
    /// variant when its head holds bytes, else each field that does.
    fn read_variants(&mut self, holds: &Holds<'_, '_>, id: ItemId) {
        let Some(i) = holds.table.item(id) else {
            return;
        };
        let Node::Item(syn::Item::Enum(e)) = i.node else {
            return;
        };
        let whole = holds.holds(head(&e.generics), i.module);
        let mut by_variant = Variants::new();
        for v in &e.variants {
            let fields = fields_of(&v.fields);
            let count = fields.len();
            let held: BTreeSet<String> = fields
                .iter()
                .enumerate()
                .filter(|(_, (_, t, _))| whole || holds.holds(tokens(*t), i.module))
                .flat_map(|(at, (name, _, _))| [name.clone(), from_end(at, count)])
                .collect();
            if !held.is_empty() {
                by_variant.insert(v.ident.unraw().to_string(), Some(held));
            }
        }
        if by_variant.is_empty() {
            return;
        }
        let merged = merge_variants(self.variants_by_name.get(&i.name), &by_variant);
        self.variants_by_name.insert(i.name.clone(), merged);
        self.variants.insert(id, by_variant);
    }
}

/// A field's place counted from the end, `-1` for the last.
fn from_end(at: usize, count: usize) -> String {
    format!("-{}", count.saturating_sub(at))
}

/// Whether a resolution names a carrier of `found`, or leaves open a name one of them has.
fn carries(r: &Resolution, found: &BTreeSet<Ty>, names: &BTreeSet<String>) -> bool {
    r.items.iter().any(|i| found.contains(&Ty::Item(*i)))
        || r.unresolved.iter().any(|n| names.contains(n))
}

pub(crate) fn from_std(path: &[String]) -> bool {
    matches!(
        path.first().map(String::as_str),
        Some("std" | "core" | "alloc")
    )
}

/// A path's names, without arguments; `None` when a segment has some, or the path a `<T as Trait>`.
fn plain(path: &syn::TypePath) -> Option<Vec<String>> {
    if path.qself.is_some() {
        return None;
    }
    let mut out = Vec::new();
    if path.path.leading_colon.is_some() {
        out.push(String::new());
    }
    for segment in &path.path.segments {
        if !segment.arguments.is_none() {
            return None;
        }
        out.push(segment.ident.unraw().to_string());
    }
    Some(out)
}

/// The items a field's type, written in `module`, names when it names one type by a plain path,
/// behind at most a reference or std's `Arc`, `Rc` or `Box` (written by a std path, or brought in
/// by a `use` of one, `Box` needing none), whose methods a call on the field reaches by auto-deref
/// with none of the wrapper's own in the way. `None` for anything else (a `Mutex`, an `Option`, a
/// generic), which answers calls with methods of its own, or when a name in it can't be resolved.
fn view_of(table: &ModuleTable<'_>, module: ModuleId, ty: &syn::Type) -> Option<Vec<ItemId>> {
    let ty = match ty {
        syn::Type::Reference(r) => &*r.elem,
        other => other,
    };
    let syn::Type::Path(outer) = ty else {
        return None;
    };
    let last = outer.path.segments.last()?;
    let wrapper = last.ident.unraw().to_string();
    let inner = match &last.arguments {
        syn::PathArguments::AngleBracketed(args)
            if matches!(wrapper.as_str(), "Arc" | "Rc" | "Box") =>
        {
            if outer.qself.is_some() || outer.path.leading_colon.is_some() {
                return None;
            }
            let args: Vec<&syn::GenericArgument> = args.args.iter().collect();
            let [syn::GenericArgument::Type(syn::Type::Path(inner))] = args.as_slice() else {
                return None;
            };
            let before = outer.path.segments.len().saturating_sub(1);
            let prefix: Vec<String> = outer
                .path
                .segments
                .iter()
                .take(before)
                .map(|s| s.ident.unraw().to_string())
                .collect();
            let here = table.module_of(module);
            let bound = here.uses_of(&wrapper);
            let std = if !prefix.is_empty() {
                from_std(&prefix)
            } else if !bound.is_empty() {
                bound.iter().all(|b| from_std(&b.path))
            } else {
                wrapper == "Box" && !here.has_globs()
            };
            if !std {
                return None;
            }
            inner
        }
        _ => outer,
    };
    let path = plain(inner)?;
    let name = path.last()?.clone();
    let r = resolve_named(
        table,
        module,
        &Named {
            name,
            path: Some(path),
        },
    );
    (r.unresolved.is_empty() && !r.items.is_empty()).then_some(r.items)
}

/// Two carriers' views, as one: a field keeps its view only where every carrier holding bytes in
/// it gives it one.
fn merge_views(a: &Carrier, b: &Carrier) -> Views {
    let holds = |c: &Carrier, field: &str| c.fields.as_ref().is_none_or(|f| f.contains(field));
    let mut out = Views::new();
    let fields: BTreeSet<&String> = a.views.keys().chain(b.views.keys()).collect();
    for field in fields {
        let (va, vb) = (a.views.get(field), b.views.get(field));
        if (va.is_none() && holds(a, field)) || (vb.is_none() && holds(b, field)) {
            continue;
        }
        let both = va.into_iter().chain(vb).flatten().copied().collect();
        out.insert(field.clone(), both);
    }
    out
}

/// Two enums' byte-carrying variants, as one: either's fields may be the one a pattern binds.
fn merge_variants(a: Option<&Variants>, b: &Variants) -> Variants {
    let mut out = a.cloned().unwrap_or_default();
    for (v, f) in b {
        let merged = match out.get(v) {
            Some(known) => union_fields(known, f),
            None => f.clone(),
        };
        out.insert(v.clone(), merged);
    }
    out
}

/// What the names written in one file mean to the decoder rule, each resolved from the module it
/// is written in.
#[derive(Debug, Clone, Copy)]
pub struct Scope<'s, 't> {
    pub table: &'s ModuleTable<'t>,
    pub carriers: &'s Carriers,
    pub file: &'s str,
}

impl Scope<'_, '_> {
    fn resolutions(&self, named: &Named, at: LineColumn) -> Vec<Resolution> {
        let modules = self.table.modules_at(self.file, at);
        if modules.is_empty() {
            return vec![Resolution {
                unresolved: BTreeSet::from([named.name.clone()]),
                ..Resolution::default()
            }];
        }
        modules
            .into_iter()
            .map(|m| resolve_named(self.table, m, named))
            .collect()
    }

    /// Whether `named`, written at `at`, is a struct, enum or union of the workspace's own on every
    /// reading of it.
    pub fn ours(&self, named: &Named, at: LineColumn) -> bool {
        self.resolutions(named, at)
            .iter()
            .all(|r| only_types(self.table, r))
    }

    /// The fields holding the bytes of the type `named`, at `at`, names; `None` if not a carrier.
    pub fn carrier(&self, named: &Named, at: LineColumn) -> Option<Carrier> {
        let mut out: Option<Carrier> = None;
        let mut add = |fields: &Fields, views: Views| {
            let next = Carrier {
                fields: fields.clone(),
                views,
            };
            out = Some(match out.take() {
                None => next,
                Some(known) => Carrier {
                    fields: union_fields(&known.fields, &next.fields),
                    views: merge_views(&known, &next),
                },
            });
        };
        for r in self.resolutions(named, at) {
            for id in &r.items {
                if let Some(fields) = self.carriers.fields.get(&Ty::Item(*id)) {
                    add(
                        fields,
                        self.carriers.views.get(id).cloned().unwrap_or_default(),
                    );
                }
            }
            for name in &r.unresolved {
                if let Some(fields) = self.carriers.by_name.get(name) {
                    add(fields, Views::new());
                }
            }
        }
        out
    }

    /// Whether a type written as `stream`, at `at`, names a carrier.
    pub fn names(&self, stream: TokenStream, at: LineColumn) -> bool {
        type_paths(stream)
            .iter()
            .any(|n| self.carrier(n, at).is_some())
    }

    /// The byte-carrying variants of the enum `named`, at `at`, names, each with its byte fields.
    pub fn variants(&self, named: &Named, at: LineColumn) -> Option<Variants> {
        let mut out: Option<Variants> = None;
        for r in self.resolutions(named, at) {
            let found = r
                .items
                .iter()
                .filter_map(|id| self.carriers.variants.get(id))
                .chain(
                    r.unresolved
                        .iter()
                        .filter_map(|n| self.carriers.variants_by_name.get(n)),
                );
            for v in found {
                out = Some(merge_variants(out.as_ref(), v));
            }
        }
        out
    }
}

/// The structs, aliases and `use` statements of a file, at any depth but inside an impl, whose
/// items are the impl's type's.
#[derive(Default)]
struct Items<'a> {
    structs: Vec<&'a syn::ItemStruct>,
    aliases: Vec<&'a syn::ItemType>,
    uses: BTreeMap<LineColumn, &'a syn::ItemUse>,
}

impl<'a> Visit<'a> for Items<'a> {
    fn visit_item_struct(&mut self, node: &'a syn::ItemStruct) {
        self.structs.push(node);
    }

    fn visit_item_type(&mut self, node: &'a syn::ItemType) {
        self.aliases.push(node);
    }

    fn visit_item_use(&mut self, node: &'a syn::ItemUse) {
        self.uses.insert(node.use_token.span.start(), node);
    }

    fn visit_item_impl(&mut self, node: &'a syn::ItemImpl) {
        for item in &node.items {
            if let syn::ImplItem::Fn(f) = item {
                let mut uses = Items::default();
                uses.visit_block(&f.block);
                self.uses.extend(uses.uses);
            }
        }
    }
}

/// The `use` statements of `file`, in order, each with its bindings, once each however many crate
/// roots reach the file.
fn use_statements(table: &ModuleTable<'_>, file: &str) -> Vec<(LineColumn, Vec<UseBinding>)> {
    let mut out: BTreeMap<LineColumn, Vec<UseBinding>> = BTreeMap::new();
    for module in table.modules_in(file) {
        for binding in &table.module_of(module).bindings {
            let known = out.entry(binding.at).or_default();
            if !known.contains(binding) {
                known.push(binding.clone());
            }
        }
    }
    out.into_iter().collect()
}

/// What hides a carrier from the decoder rule in the workspace's product files, and each pub byte
/// field `PUBLIC_BYTE_FIELDS` doesn't list, or lists without one or without a reason.
pub fn item_failures(
    table: &ModuleTable<'_>,
    carriers: &Carriers,
    product: &Product,
    public_byte_fields: &Reasons,
) -> Vec<Finding> {
    let mut out = Vec::new();
    let mut public = BTreeSet::new();
    for (file, parsed) in &product.files {
        let scope = Scope {
            table,
            carriers,
            file,
        };
        let code = product.code.get(file).map_or("", String::as_str);
        let mut items = Items::default();
        items.visit_file(parsed);
        for (at, bindings) in use_statements(table, file) {
            let statement = items.uses.get(&at).map_or("", |u| {
                let start = u.use_token.span.byte_range().start;
                let end = u.semi_token.span.byte_range().end;
                code.get(start..end).unwrap_or_default()
            });
            out.extend(use_failures(&scope, at, &bindings, statement));
        }
        for s in &items.structs {
            for (field, ty, is_pub) in fields_of(&s.fields) {
                if !is_pub || !bytes_in(tokens(ty)) {
                    continue;
                }
                let key = format!("{file}::{}::{field}", s.ident.unraw());
                if !public_byte_fields.contains_key(&key) {
                    out.push(Finding::new(
                        "decoders.pub-byte-field",
                        &key,
                        "a pub byte field, which another crate can read where the decoder rule \
                         doesn't look: make it private and read it in a method of its type, or \
                         list it in PUBLIC_BYTE_FIELDS with why its bytes aren't from outside.",
                    ));
                }
                public.insert(key);
            }
        }
        for alias in &items.aliases {
            let ty = tokens(&alias.ty);
            if bytes_in(ty.clone()) || scope.names(ty, alias.ident.span().start()) {
                out.push(Finding::new(
                    "decoders.byte-type-alias",
                    format!("{file}::{}", alias.ident.unraw()),
                    "names a byte type, which hides it from the decoder rule. Write the byte \
                     type in each signature instead.",
                ));
            }
        }
    }
    for (key, reason) in public_byte_fields {
        if !public.contains(key) {
            out.push(Finding::new(
                "decoders.public-listed-missing",
                LIST,
                format!("{key} is listed, but no such pub byte field exists."),
            ));
        } else if reason.trim().is_empty() {
            out.push(Finding::new(
                "decoders.public-unexplained",
                LIST,
                format!(
                    "{key} is in PUBLIC_BYTE_FIELDS with no reason its bytes aren't from outside."
                ),
            ));
        }
    }
    out
}

/// What a `use` statement at `at`, `statement` as written, hides: a byte type it renames, or an
/// enum whose byte-carrying variant it brings in by its own name.
fn use_failures(
    scope: &Scope<'_, '_>,
    at: LineColumn,
    bindings: &[UseBinding],
    statement: &str,
) -> Vec<Finding> {
    let mut out = Vec::new();
    for b in bindings {
        let Some(renamed) = &b.renamed else { continue };
        if b.name == "_" {
            continue;
        }
        let from = b.path.last().cloned().unwrap_or_default();
        let named = Named {
            name: from.clone(),
            path: Some(b.path.clone()),
        };
        if BYTE_TYPE_NAMES.contains(&from.as_str()) || scope.carrier(&named, at).is_some() {
            out.push(Finding::new(
                "decoders.renamed-byte-type",
                scope.file,
                format!(
                    "`{renamed}` renames a byte type, which hides it from the decoder rule. Use \
                     the type's own name."
                ),
            ));
        }
    }
    let mut enums: Vec<&String> = Vec::new();
    for b in bindings {
        let enum_path = if b.name == "*" {
            &b.path[..]
        } else {
            b.path.split_last().map_or(&[][..], |(_, rest)| rest)
        };
        let Some(name) = enum_path.last().filter(|n| !n.is_empty()) else {
            continue;
        };
        let named = Named {
            name: name.clone(),
            path: Some(enum_path.to_vec()),
        };
        let variant = b.path.last().map_or("", String::as_str);
        if scope
            .variants(&named, at)
            .is_some_and(|v| b.name == "*" || v.contains_key(variant))
            && !enums.contains(&name)
        {
            enums.push(name);
        }
    }
    for name in enums {
        out.push(Finding::new(
            "decoders.variant-import",
            scope.file,
            format!(
                "`{statement}` brings in a variant of {name} that carries bytes by its own name, \
                 which hides a match on it from the decoder rule. Name it as `{name}::Variant`."
            ),
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crate_names::Manifests;
    use crate::rust_source::Sources;
    use crate::tree::MemTree;

    fn lexed(text: &str) -> TokenStream {
        text.parse().unwrap_or_else(|e| panic!("{e:?}"))
    }

    /// What the decoder rule makes of a crate `a` of `files`: each carrier's name with its fields,
    /// each enum's byte variants, and its findings with `public` listed.
    struct Read {
        carriers: Vec<String>,
        variants: Vec<String>,
        views: Vec<String>,
        failures: Vec<String>,
    }

    fn read(files: &[(&str, &str)], public: &[(&str, &str)]) -> Read {
        let mut tree = MemTree::default();
        tree.insert("crates/a/Cargo.toml", "[package]\nname = \"a\"\n");
        for (path, text) in files {
            tree.insert(path, *text);
        }
        let sources = Sources::read(&tree);
        assert_eq!(sources.failures, Vec::<Finding>::new());
        let product = Product::read(&sources, &BTreeSet::new());
        let manifests = Manifests::read(&tree);
        let table = ModuleTable::new(&product.files, &manifests.crates(&product.crates));
        let carriers = Carriers::of(&table);
        let name = |ty: &Ty| item_of(&table, *ty).map_or_else(String::new, |i| i.name.clone());
        let shown = |fields: &Fields| {
            fields.as_ref().map_or_else(
                || "*".to_owned(),
                |f| f.iter().cloned().collect::<Vec<_>>().join(" "),
            )
        };
        let public: Reasons = public
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        let mut failures: Vec<String> = item_failures(&table, &carriers, &product, &public)
            .iter()
            .map(ToString::to_string)
            .collect();
        failures.sort();
        Read {
            carriers: carriers
                .fields
                .iter()
                .map(|(ty, f)| format!("{}: {}", name(ty), shown(f)))
                .collect(),
            variants: carriers
                .variants_by_name
                .iter()
                .flat_map(|(e, vs)| {
                    vs.iter()
                        .map(move |(v, f)| format!("{e}::{v}: {}", shown(f)))
                })
                .collect(),
            views: carriers
                .views
                .iter()
                .flat_map(|(id, vs)| {
                    vs.iter().map(move |(f, items)| {
                        let viewed: Vec<String> =
                            items.iter().map(|i| name(&Ty::Item(*i))).collect();
                        format!("{}.{f}: {}", name(&Ty::Item(*id)), viewed.join(" "))
                    })
                })
                .collect(),
            failures,
        }
    }

    fn lib(code: &str) -> Read {
        read(&[("crates/a/src/lib.rs", code)], &[])
    }

    #[test]
    fn finds_bytes_in_a_type_however_its_u8_is_written() {
        for ty in [
            "[u8]",
            "&[u8; 4]",
            "Vec<u8>",
            "VecDeque < r#u8 >",
            "*const u8",
            "*mut ::core::primitive::u8",
            "Box<[std :: primitive :: u8]>",
            "dyn Iterator<Item = u8>",
            "impl io::Read",
            "BufReader<File>",
            "&mut dyn AsyncBufRead",
            "bytes::Bytes",
            "StdinLock<'static>",
            "Option<ChildStdout>",
            "WebSocket",
            "Vec<Vec<u8>>",
        ] {
            assert!(bytes_in(lexed(ty)), "{ty}");
        }
        for ty in [
            "u8",
            "Vec<u16>",
            "Vec<u8, A>",
            "[u16]",
            "*const u16",
            "Readers",
            "MyRead",
            "File",
            "TcpStream",
            "[x::u8]",
            "[core::u8]",
            "Item == u8",
        ] {
            assert!(!bytes_in(lexed(ty)), "{ty}");
        }
    }

    #[test]
    fn finds_each_carrier_through_the_types_it_holds_however_deep() {
        let got = lib("pub struct Frame { body: Vec<u8>, id: u32 }\n\
             pub struct Held { frame: Frame, n: u8 }\n\
             pub struct Deep(Option<Held>, u64);\n\
             pub struct Generic<R: Read> { r: R, n: u8 }\n\
             pub enum Either { A(Frame), B }\n\
             pub type Alias = Deep;\n\
             pub struct Plain { n: u8 }\n\
             pub union U { a: [u8; 2] }\n\
             pub trait T { type R: Read; type N; }\n\
             pub struct Open { x: elsewhere::Frame }\n");
        assert_eq!(
            got.carriers,
            [
                "Frame: body",
                "Held: frame",
                "Deep: 0",
                "Generic: *",
                "Either: *",
                "Alias: *",
                "U: *",
                "Open: x",
                "R: *",
            ]
        );
        assert_eq!(got.variants, ["Either::A: -1 0"]);
    }

    #[test]
    fn reads_an_alias_type_whole_and_an_assoc_type_with_the_bounds_its_impl_gives_it() {
        let got = lib("pub type A<T = Vec<u8>> = Box<T>;\n\
             pub type B<T = u32> = Vec<u8>;\n\
             pub struct S<R>(R);\n\
             impl<R: Read, Q> Iterator for S<R> where Q: Clone { type Item = R; type Other = Q; }\n\
             impl<R> X for S<R> where R: BufRead { type Inner = Wrapped<R>; type Plain = u32; }\n");
        assert_eq!(got.carriers, ["B: *", "Item: *", "Inner: *"]);
    }

    #[test]
    fn views_a_field_that_names_one_carrier_behind_at_most_a_reference_or_a_std_box() {
        let got = lib("use std::sync::Arc;\nuse other::Rc;\n\
             pub struct Frame { body: Vec<u8> }\n\
             pub struct Other { body: Vec<u8> }\n\
             pub enum E { A(Vec<u8>) }\n\
             pub struct Holder<'a> {\n\
                 own: Frame, by_ref: &'a mut Frame, arc: Arc<Frame>, boxed: Box<Frame>,\n\
                 path: std::rc::Rc<Other>, foreign: Rc<Frame>, locked: Mutex<Frame>,\n\
                 two: Box<Frame, A>, an_enum: E, unread: Box<missing::Frame>,\n\
             }\n");
        assert_eq!(
            got.views,
            [
                "Holder.arc: Frame",
                "Holder.boxed: Frame",
                "Holder.by_ref: Frame",
                "Holder.own: Frame",
                "Holder.path: Other",
            ]
        );
    }

    #[test]
    fn fails_what_hides_a_carrier_and_a_pub_byte_field_not_listed() {
        let lib_rs = "pub mod m;\npub enum Msg { Data(Vec<u8>), Quit }\n\
             pub struct Frame { pub body: Vec<u8>, pub(crate) inner: Vec<u8>, pub id: u32 }\n\
             pub struct Listed { pub raw: [u8; 4] }\n\
             pub type Raw = Vec<u8>;\npub type Held = Frame;\npub type Id = u32;\n\
             fn f() { type Local = [u8; 2]; }\n\
             impl Frame { fn g() { struct Hidden { pub b: Vec<u8> } } }\n";
        let m_rs = "use std::io::Read as R;\nuse crate::Frame as F;\nuse crate::Msg::Data;\n\
             use crate::Msg::*;\nuse crate::Msg::Quit;\nuse std::io::Read as _;\nuse u32 as Word;\n";
        let got = read(
            &[("crates/a/src/lib.rs", lib_rs), ("crates/a/src/m.rs", m_rs)],
            &[
                (
                    "crates/a/src/lib.rs::Listed::raw",
                    "the length of a fixed header",
                ),
                ("crates/a/src/lib.rs::Gone::raw", "x"),
            ],
        );
        assert_eq!(
            got.failures,
            [
                "crates/a/src/lib.rs::Frame::body: a pub byte field, which another crate can read \
                 where the decoder rule doesn't look: make it private and read it in a method of \
                 its type, or list it in PUBLIC_BYTE_FIELDS with why its bytes aren't from \
                 outside.",
                "crates/a/src/lib.rs::Held: names a byte type, which hides it from the decoder \
                 rule. Write the byte type in each signature instead.",
                "crates/a/src/lib.rs::Local: names a byte type, which hides it from the decoder \
                 rule. Write the byte type in each signature instead.",
                "crates/a/src/lib.rs::Raw: names a byte type, which hides it from the decoder \
                 rule. Write the byte type in each signature instead.",
                "crates/a/src/m.rs: `Frame as F` renames a byte type, which hides it from the \
                 decoder rule. Use the type's own name.",
                "crates/a/src/m.rs: `Read as R` renames a byte type, which hides it from the \
                 decoder rule. Use the type's own name.",
                "crates/a/src/m.rs: `use crate::Msg::*;` brings in a variant of Msg that carries \
                 bytes by its own name, which hides a match on it from the decoder rule. Name it \
                 as `Msg::Variant`.",
                "crates/a/src/m.rs: `use crate::Msg::Data;` brings in a variant of Msg that \
                 carries bytes by its own name, which hides a match on it from the decoder rule. \
                 Name it as `Msg::Variant`.",
                "standards/decoders.toml: crates/a/src/lib.rs::Gone::raw is listed, but no such \
                 pub byte field exists.",
            ]
        );
        let unexplained = read(
            &[(
                "crates/a/src/lib.rs",
                "pub struct Listed { pub raw: [u8; 4] }\n",
            )],
            &[("crates/a/src/lib.rs::Listed::raw", " ")],
        );
        assert_eq!(
            unexplained.failures,
            [
                "standards/decoders.toml: crates/a/src/lib.rs::Listed::raw is in \
                 PUBLIC_BYTE_FIELDS with no reason its bytes aren't from outside."
            ]
        );
    }
}
