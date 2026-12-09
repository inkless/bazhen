//! The decoder rule: each function of the workspace's product Rust that takes bytes from outside
//! has a cargo-fuzz target that calls it, or a reason in `NOT_DECODERS` that it isn't a decoder;
//! and each entry in the lists names what is there.

use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet, HashSet};

use proc_macro2::{LineColumn, TokenStream};
use quote::ToTokens;

use crate::crate_names::Manifests;
use crate::decoder_fns::{
    Block, Flat, Func, Functions, bare_reads, binds_byte_variant, body_reads, in_macro, next_use,
    reaches_bytes, self_reads,
};
use crate::decoder_macros::Macros;
use crate::decoder_types::{
    Carrier, Carriers, Scope, Ty, bytes_in, bytes_in_with, from_std, item_failures, resolve_named,
};
use crate::finding::Finding;
use crate::lists::Decoders;
use crate::product::Product;
use crate::resolver::{
    ItemId, ItemKind, ModuleId, ModuleTable, Named, Node, UseBinding, type_paths,
};
use crate::rust_source::{Lexed, Sources};
use crate::tree::Tree;

const LIST: &str = "standards/decoders.toml";

/// The methods a trait may answer for a carrier, or a reference, an Arc, an Rc or a Box of one, by
/// an impl the scan can't read: one std writes for every type, a derive writes, or std writes for
/// the wrapper. A carrier's own method of one of these names may lose the call to it.
const TRAIT_METHODS: [&str; 29] = [
    "as_mut",
    "as_ref",
    "borrow",
    "borrow_mut",
    "clamp",
    "clone",
    "clone_from",
    "clone_into",
    "cmp",
    "deref",
    "deref_mut",
    "drop",
    "eq",
    "fmt",
    "ge",
    "gt",
    "hash",
    "hash_slice",
    "into",
    "le",
    "lt",
    "max",
    "min",
    "ne",
    "partial_cmp",
    "to_owned",
    "to_string",
    "try_into",
    "type_id",
];

/// The std traits with no method outside `TRAIT_METHODS`, so that an impl of one answers no other
/// name. An impl of any other trait from outside the workspace may answer any, and so may one of
/// Deref or `DerefMut`: a call the type's own methods don't answer goes on to its target's.
const STD_TRAITS: [&str; 19] = [
    "AsMut",
    "AsRef",
    "Borrow",
    "BorrowMut",
    "Clone",
    "Copy",
    "Debug",
    "Default",
    "Display",
    "Drop",
    "Eq",
    "From",
    "Hash",
    "Ord",
    "PartialEq",
    "PartialOrd",
    "Send",
    "Sync",
    "Unpin",
];

/// Types of std a `use` may bring in that aren't traits. Any other name from outside the workspace
/// a `use` brings in may be a trait, whose methods the scan can't read.
const STD_TYPES: [&str; 38] = [
    "Arc",
    "AtomicBool",
    "AtomicI64",
    "AtomicU32",
    "AtomicU64",
    "AtomicUsize",
    "BTreeMap",
    "BTreeSet",
    "BinaryHeap",
    "Cell",
    "Condvar",
    "Context",
    "Cow",
    "Duration",
    "HashMap",
    "HashSet",
    "Instant",
    "LazyLock",
    "Mutex",
    "MutexGuard",
    "OnceCell",
    "OnceLock",
    "Ordering",
    "OsStr",
    "OsString",
    "Path",
    "PathBuf",
    "PhantomData",
    "Pin",
    "PoisonError",
    "Poll",
    "Rc",
    "RefCell",
    "RwLock",
    "SystemTime",
    "VecDeque",
    "Waker",
    "Weak",
];

/// Words before a `!` that negate rather than call a macro (`if !(x)`).
const NEGATING: [&str; 13] = [
    "as", "break", "else", "if", "in", "let", "match", "move", "mut", "return", "where", "while",
    "yield",
];

/// The names an impl may answer; `None`: any.
type Names = Option<BTreeSet<String>>;

fn union_names(a: &Names, b: &Names) -> Names {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.union(b).cloned().collect()),
        _ => None,
    }
}

/// An inherent method of a viewed carrier: its key, and whether it may hand bytes on.
#[derive(Debug, Clone)]
struct Method {
    key: String,
    exposes: bool,
}

/// What a use of a field with a view is checked against: the same for every file.
#[derive(Debug, Default)]
struct Through {
    /// Whether views are read: not on the first pass, which finds the decoders without them.
    active: bool,
    /// The decoders the last pass found, by key (`file::Type::fn`).
    takers: BTreeSet<String>,
    /// Each type's inherent methods for every instance of it, by name.
    methods: BTreeMap<ItemId, BTreeMap<String, Vec<Method>>>,
    /// The names an impl of a trait for a type naming the item may answer.
    traits: BTreeMap<ItemId, Names>,
    /// The names an impl of a trait for every type may answer.
    blanket: Names,
    /// The types an attribute the scan can't read is on, which may answer any name or rewrite a
    /// field.
    opaque: BTreeSet<ItemId>,
}

fn tokens(node: &impl ToTokens) -> TokenStream {
    node.to_token_stream()
}

/// The items `named`, written at `at` in `file`, may be: those it resolves to, and every item of
/// a name it leaves open.
fn resolved_in(table: &ModuleTable<'_>, file: &str, named: &Named, at: LineColumn) -> Vec<ItemId> {
    table
        .modules_at(file, at)
        .into_iter()
        .flat_map(|m| {
            let r = resolve_named(table, m, named);
            let open = table.item_ids().filter(|i| {
                table
                    .item(*i)
                    .is_some_and(|it| r.unresolved.contains(&it.name))
            });
            r.items.iter().copied().chain(open).collect::<Vec<_>>()
        })
        .collect()
}

/// The type a type alias names.
fn alias_target(table: &ModuleTable<'_>, id: ItemId) -> Option<TokenStream> {
    match table.item(id)?.node {
        Node::Item(syn::Item::Type(t)) => Some(tokens(&t.ty)),
        _ => None,
    }
}

/// The items a name may be, and through a type alias, the items the type it names may be.
fn aliased(
    table: &ModuleTable<'_>,
    file: &str,
    named: &Named,
    at: LineColumn,
    seen: &BTreeSet<ItemId>,
) -> Vec<ItemId> {
    let mut out = Vec::new();
    for id in resolved_in(table, file, named, at) {
        out.push(id);
        let (Some(target), Some(item)) = (alias_target(table, id), table.item(id)) else {
            continue;
        };
        if seen.contains(&id) {
            continue;
        }
        let mut next = seen.clone();
        next.insert(id);
        for n in type_paths(target) {
            out.extend(aliased(table, &item.file, &n, item.at, &next));
        }
    }
    out
}

/// Whether a method's signature `sig`, at `at` in `file`, may hand bytes to its caller or take
/// them: it names a byte type, a carrier, a type alias that does, `u8`, `Self`, an `impl` or
/// `dyn` type, a qualified path (`<T as Trait>::Out`), a `where` clause, or a type parameter of
/// its own (`generic`).
fn exposes(
    scope: &Scope<'_, '_>,
    sig: &TokenStream,
    generic: bool,
    at: LineColumn,
    seen: &BTreeSet<ItemId>,
) -> bool {
    let flat = Flat::new(sig.clone());
    let words = ["u8", "Self", "dyn", "impl", "as", "where"];
    generic
        || bytes_in(sig.clone())
        || (0..flat.len()).any(|i| words.iter().any(|w| flat.word(i, w)))
        || scope.names(sig.clone(), at)
        || type_paths(sig.clone()).iter().any(|n| {
            resolved_in(scope.table, scope.file, n, at)
                .into_iter()
                .any(|id| alias_exposes(scope, id, seen))
        })
}

/// Whether a type alias exposes what the type it names does, read where the alias is written.
fn alias_exposes(scope: &Scope<'_, '_>, id: ItemId, seen: &BTreeSet<ItemId>) -> bool {
    let Some(item) = scope.table.item(id).filter(|i| i.kind == ItemKind::Type) else {
        return false;
    };
    let Some(target) = alias_target(scope.table, id) else {
        return true;
    };
    if seen.contains(&id) {
        return true;
    }
    let mut next = seen.clone();
    next.insert(id);
    let there = Scope {
        file: &item.file,
        ..*scope
    };
    exposes(&there, &target, false, item.at, &next)
}

/// Each trait of the workspace by name, with the methods it declares; `None` when a macro in it
/// may declare more.
fn declared_traits(table: &ModuleTable<'_>) -> BTreeMap<String, Names> {
    let mut out: BTreeMap<String, Names> = BTreeMap::new();
    for id in table.item_ids() {
        let Some(item) = table.item(id) else { continue };
        let Node::Item(syn::Item::Trait(t)) = item.node else {
            continue;
        };
        let flat = Flat::new(tokens(t));
        let macro_call = (0..flat.len()).any(|i| {
            flat.ident(i).is_some()
                && !NEGATING.iter().any(|w| flat.word(i, w))
                && flat.punct(i + 1, '!')
                && flat.open(i + 2).is_some()
        });
        let fns: Names = (!macro_call).then(|| {
            (0..flat.len())
                .filter(|i| flat.word(*i, "fn"))
                .filter_map(|i| flat.ident(i + 1))
                .collect()
        });
        let merged = match out.get(&item.name) {
            Some(had) => union_names(had, &fns),
            None => fns,
        };
        out.insert(item.name.clone(), merged);
    }
    out
}

/// Whether an inherent impl's methods are a type's under every build and for every one of its
/// instances: no `cfg` may leave the impl or its module out, each type argument of its type is one
/// of the impl's own parameters (`impl Runtime<Fast>` is not every `Runtime`'s), and none of those
/// carries a bound (`impl<O: Output> Holder<O>` is only the `Holder`s whose `O` meets it), which
/// the scan can't tell of a field's type.
fn every_instance(table: &ModuleTable<'_>, file: &str, block: &Block) -> bool {
    !block.cfg
        && !table
            .modules_at(file, block.at)
            .into_iter()
            .any(|m| table.conditional(m))
        && !block.bounded
        && block.args_are_params
}

/// The workspace's methods and trait impls a use of a field with a view is checked against.
fn through_of(
    table: &ModuleTable<'_>,
    carriers: &Carriers,
    functions: &BTreeMap<&str, Functions>,
    macros: &Macros,
) -> Through {
    let mut through = Through {
        opaque: macros.opaque.clone(),
        blanket: macros.unread.is_empty().then(BTreeSet::new),
        ..Through::default()
    };
    let declared = declared_traits(table);
    for (file, fns) in functions {
        let scope = Scope {
            table,
            carriers,
            file,
        };
        for (b, block) in fns.blocks.iter().enumerate() {
            let own: Vec<&Func> = fns
                .funcs
                .iter()
                .filter(|f| f.block == Some(b) && !f.nested)
                .collect();
            let Some(trait_name) = &block.trait_name else {
                if !every_instance(table, file, block) {
                    continue;
                }
                for item in resolved_in(table, file, &block.named, block.at) {
                    let by_name = through.methods.entry(item).or_default();
                    for f in own.iter().filter(|f| !f.cfg) {
                        by_name.entry(f.name.clone()).or_default().push(Method {
                            key: format!("{file}::{}::{}", block.type_name, f.name),
                            exposes: exposes(&scope, &f.sig, f.generic, f.at, &BTreeSet::new()),
                        });
                    }
                }
                continue;
            };
            let names: Names = Some(own.iter().map(|f| f.name.clone()).collect());
            let answered = match declared.get(trait_name) {
                Some(d) => union_names(d, &names),
                None if STD_TRAITS.contains(&trait_name.as_str()) => names,
                None => None,
            };
            if block
                .blanket
                .as_ref()
                .is_some_and(|p| block.params.contains(p))
            {
                through.blanket = union_names(&through.blanket, &answered);
                continue;
            }
            for n in type_paths(block.self_ty.clone()) {
                for item in aliased(table, file, &n, block.at, &BTreeSet::new()) {
                    let next = match through.traits.get(&item) {
                        Some(had) => union_names(had, &answered),
                        None => answered.clone(),
                    };
                    through.traits.insert(item, next);
                }
            }
        }
    }
    through
}

/// Whether a `use` in `file`, or in a module of the workspace a glob of its brings in, may bring a
/// trait from outside the workspace into scope: by a glob, as `_`, or by a name that isn't one of
/// `STD_TYPES`. Its methods, which the scan can't read, may answer a call on a field. A name a
/// module of the workspace holds that isn't an item (a const, a function) is no trait; one it
/// brings in by a `use` of its own is that `use`'s.
fn foreign_traits(table: &ModuleTable<'_>, file: &str) -> bool {
    let mut seen = HashSet::new();
    table.modules_in(file).into_iter().any(|m| {
        table
            .module_of(m)
            .bindings
            .iter()
            .any(|b| foreign_use(table, m, b, &mut seen))
    })
}

fn foreign_use(
    table: &ModuleTable<'_>,
    module: ModuleId,
    b: &UseBinding,
    seen: &mut HashSet<*const UseBinding>,
) -> bool {
    if !seen.insert(std::ptr::from_ref(b)) {
        return false;
    }
    let glob = b.name == "*";
    let r = table.resolve(module, &b.path, glob);
    if !r.items.is_empty() || !r.modules.is_empty() {
        return glob
            && r.modules.iter().any(|m| {
                table
                    .module_of(*m)
                    .bindings
                    .iter()
                    .any(|g| foreign_use(table, *m, g, seen))
            });
    }
    let last = b.path.last().map_or("", String::as_str);
    let holders = match b.path.split_last() {
        Some((_, before)) if !before.is_empty() => table.resolve(module, before, false).modules,
        _ => Vec::new(),
    };
    if !glob && !holders.is_empty() {
        return holders.iter().any(|m| {
            table
                .module_of(*m)
                .uses_of(last)
                .into_iter()
                .any(|u| foreign_use(table, *m, u, seen))
        });
    }
    glob || b.renamed.as_ref().is_some_and(|r| r.ends_with(" as _"))
        || (last.starts_with(|c: char| c.is_ascii_uppercase())
            && !(from_std(&b.path) && STD_TYPES.contains(&last)))
}

/// Which uses of a field with a view may reach its bytes, in one file.
struct Reach<'s, 't> {
    scope: Scope<'s, 't>,
    through: &'s Through,
    foreign: OnceCell<bool>,
}

impl Reach<'_, '_> {
    /// Whether the use of a field whose `self` is at `from` in `body`, its name ending at `to`, may
    /// reach the bytes of a field whose type is one of `items`: unless what follows is a field
    /// none of them holds bytes in, or a call each of them answers by a method of its own that
    /// neither takes bytes nor hands them on, with no trait able to answer it instead.
    fn reaches(&self, items: &[ItemId], body: &Flat, from: usize, to: usize) -> bool {
        let through = self.through;
        if !through.active
            || (0..body.len()).any(|i| body.word(i, "use"))
            || in_macro(body, from)
            || items.iter().any(|i| through.opaque.contains(i))
            || *self
                .foreign
                .get_or_init(|| foreign_traits(self.scope.table, self.scope.file))
        {
            return true;
        }
        let Some((name, called)) = next_use(body, to) else {
            return true;
        };
        let carriers = self.scope.carriers;
        if !called {
            let held = |i: &ItemId| match carriers.fields.get(&Ty::Item(*i)) {
                Some(Some(fields)) => fields.contains(&name),
                _ => true,
            };
            return !items
                .iter()
                .all(|i| carriers.named.get(i).is_some_and(|n| n.contains(&name)) && !held(i));
        }
        if TRAIT_METHODS.contains(&name.as_str())
            || through.blanket.as_ref().is_none_or(|b| b.contains(&name))
        {
            return true;
        }
        !items.iter().all(|i| {
            if let Some(answers) = through.traits.get(i)
                && answers.as_ref().is_none_or(|a| a.contains(&name))
            {
                return false;
            }
            let own = through.methods.get(i).and_then(|m| m.get(&name));
            own.is_some_and(|own| {
                !own.is_empty()
                    && own
                        .iter()
                        .all(|m| !m.exposes && !through.takers.contains(&m.key))
            })
        })
    }
}

/// Whether `takes` names a carrier at `at`. A path from one of the function's or its impl's type
/// parameters (`F::Output`) can only name an associated type: it names a carrier only if an
/// associated type of its last name is one, never a struct of that name; and a parameter itself
/// is none.
fn names_carrier(scope: &Scope<'_, '_>, f: &Func, block: Option<&Block>, at: LineColumn) -> bool {
    let param =
        |name: &str| f.params.contains(name) || block.is_some_and(|b| b.params.contains(name));
    let assoc_carrier = |name: &str| {
        scope.carriers.fields.keys().any(|t| {
            matches!(t, Ty::Assoc(i)
                if scope.table.assocs.get(*i).is_some_and(|a| a.name == name))
        })
    };
    type_paths(f.takes.clone()).iter().any(|n| {
        let path = n.path.as_deref().unwrap_or_default();
        match path.first() {
            Some(first) if param(first) => path.len() > 1 && assoc_carrier(&n.name),
            None if param(&n.name) => false,
            _ => scope.carrier(n, at).is_some(),
        }
    })
}

/// The functions in one file that take bytes: by a parameter or bound of a byte type or of a
/// carrier, as a method of a carrier, through `self`, by a read in the body, or by a pattern
/// binding a byte field of a variant. A method is keyed with its type (`Reader::next_frame`).
fn takers(fns: &Functions, reach: &Reach<'_, '_>) -> BTreeSet<String> {
    let scope = &reach.scope;
    let carrier_of: Vec<Option<Carrier>> = fns
        .blocks
        .iter()
        .map(|b| {
            if b.byte_bound {
                Some(Carrier::default())
            } else {
                scope.carrier(&b.named, b.at)
            }
        })
        .collect();
    let held = |f: &Func| f.block.and_then(|b| carrier_of.get(b).cloned().flatten());
    let via_self = via_self(fns, reach, &held);
    let own: BTreeSet<String> = fns
        .funcs
        .iter()
        .filter(|f| f.block.is_none() && !f.nested)
        .map(|f| f.name.clone())
        .collect();
    let leaving = |decoders: &BTreeSet<String>| -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        for (n, f) in fns.funcs.iter().enumerate() {
            let block = fns.block(f);
            let reached = |by_type: bool, method: &str| {
                fns.funcs.iter().any(|g| {
                    f.block.is_some()
                        && g.block == f.block
                        && !g.nested
                        && !decoders.contains(&fns.key(g))
                        && g.name == method
                        && (by_type || (f.receiver.is_some() && g.receiver == f.receiver))
                })
            };
            let skip: BTreeSet<usize> = self_reads(&f.body)
                .into_iter()
                .filter(|(_, by_type, name)| reached(*by_type, name))
                .map(|(at, _, _)| at)
                .collect();
            let own_block = block.map(|b| (&b.named, b.at));
            // A type parameter of the function's shadows a workspace type of its name.
            let shadowed = |n: &crate::resolver::Named| f.params.contains(&n.name);
            let takes = bytes_in_with(f.takes.clone(), &|n| scope.ours(n, f.at) && !shadowed(n))
                || names_carrier(scope, f, block, f.at)
                || (held(f).is_some() && f.selves.ty)
                || via_self.contains(&n)
                || body_reads(&f.body, &skip)
                || bare_reads(&f.body, &skip, &own)
                || binds_byte_variant(&f.body, scope, own_block);
            if takes {
                out.insert(fns.key(f));
            }
        }
        out
    };
    let mut found = leaving(&BTreeSet::new());
    loop {
        let next = leaving(&found);
        if next.len() == found.len() {
            return next;
        }
        found = next;
    }
}

/// The methods of a carrier that reach its bytes through `self`: a field holding them, the whole
/// `self`, or a method of its own that does. Repeated until nothing is added.
fn via_self(
    fns: &Functions,
    reach: &Reach<'_, '_>,
    held: &dyn Fn(&Func) -> Option<Carrier>,
) -> BTreeSet<usize> {
    let mut via: BTreeSet<usize> = BTreeSet::new();
    loop {
        let mut grew = false;
        for (n, f) in fns.funcs.iter().enumerate() {
            if via.contains(&n) || !f.selves.value {
                continue;
            }
            let Some(carrier) = held(f) else { continue };
            let type_name = fns.block(f).map_or("", |b| b.type_name.as_str());
            let mut calls = |name: &str| {
                let mut called = fns.funcs.iter().enumerate().filter(|(_, g)| {
                    g.name == name && fns.block(g).is_some_and(|b| b.type_name == type_name)
                });
                let mut any = false;
                let reached = called.any(|(g, _)| {
                    any = true;
                    via.contains(&g)
                });
                reached || !any
            };
            let mut field = |name: &str, from: usize, to: usize| {
                carrier
                    .views
                    .get(name)
                    .is_none_or(|items| reach.reaches(items, &f.body, from, to))
            };
            if reaches_bytes(&f.body, &carrier.fields, &mut calls, &mut field) {
                via.insert(n);
                grew = true;
            }
        }
        if !grew {
            return via;
        }
    }
}

/// Each product file's decoders, by key (`file::Type::fn`): found with no view read, then with
/// views read against the last pass's decoders until a pass finds no fewer. A cycle of calls
/// between types so stays a decoder.
fn decoders_of(
    table: &ModuleTable<'_>,
    carriers: &Carriers,
    functions: &BTreeMap<&str, Functions>,
    through: &mut Through,
) -> BTreeMap<String, BTreeSet<String>> {
    let pass = |through: &Through| -> BTreeMap<String, BTreeSet<String>> {
        functions
            .iter()
            .map(|(file, fns)| {
                let reach = Reach {
                    scope: Scope {
                        table,
                        carriers,
                        file,
                    },
                    through,
                    foreign: OnceCell::new(),
                };
                (
                    (*file).to_owned(),
                    takers(fns, &reach)
                        .into_iter()
                        .map(|k| format!("{file}::{k}"))
                        .collect(),
                )
            })
            .collect()
    };
    let keys = |t: &BTreeMap<String, BTreeSet<String>>| -> BTreeSet<String> {
        t.values().flatten().cloned().collect()
    };
    let mut found = pass(through);
    through.active = true;
    let mut known = keys(&found);
    loop {
        through.takers.clone_from(&known);
        found = pass(through);
        let next = keys(&found);
        if next.len() == known.len() {
            return found;
        }
        known = next;
    }
}

/// The decoder rule over the workspace's product Rust, whole: what keeps a file or a manifest from
/// being read, what a macro pin or a type hides, and the decoders and lists.
pub fn rule(
    tree: &dyn Tree,
    sources: &Sources,
    test_only: &BTreeSet<String>,
    lists: &Decoders,
) -> Vec<Finding> {
    let product = Product::read(sources, test_only);
    let manifests = Manifests::read(tree);
    let table = ModuleTable::new(&product.files, &manifests.crates(&product.crates));
    let macros = Macros::read(tree, &table, &product, &lists.foreign_macros, &manifests);
    let carriers = Carriers::of(&table);
    let mut out = product.failures.clone();
    out.extend(manifests.failures.iter().cloned());
    out.extend(macros.failures.iter().cloned());
    out.extend(item_failures(
        &table,
        &carriers,
        &product,
        &lists.public_byte_fields,
    ));
    out.extend(failures(tree, &table, &carriers, &product, &macros, lists));
    out
}

/// Why a function that takes bytes has no fuzz target and no reason it needs none, or why an entry
/// of `FUZZED_DECODERS` or `NOT_DECODERS` is stale or its target missing.
pub fn failures(
    tree: &dyn Tree,
    table: &ModuleTable<'_>,
    carriers: &Carriers,
    product: &Product,
    macros: &Macros,
    lists: &Decoders,
) -> Vec<Finding> {
    let functions: BTreeMap<&str, Functions> = product
        .files
        .iter()
        .map(|(file, parsed)| (file.as_str(), Functions::of(parsed)))
        .collect();
    let mut through = through_of(table, carriers, &functions, macros);
    let found: BTreeSet<String> = decoders_of(table, carriers, &functions, &mut through)
        .into_values()
        .flatten()
        .collect();
    let defined: BTreeSet<String> = functions
        .iter()
        .flat_map(|(file, fns)| {
            fns.funcs
                .iter()
                .map(move |f| format!("{file}::{}", fns.key(f)))
        })
        .collect();
    let mut out = Vec::new();
    for key in &found {
        if !lists.fuzzed_decoders.contains_key(key) && !lists.not_decoders.contains_key(key) {
            out.push(Finding::new(
                "decoders.unlisted",
                key,
                "takes bytes from outside, so it is a decoder: add a cargo-fuzz target that calls \
                 it and list it in FUZZED_DECODERS, or list it in NOT_DECODERS with why it isn't \
                 one (standards/decoders.toml, docs/standards/rust.md § Tests).",
            ));
        }
    }
    for key in lists
        .fuzzed_decoders
        .keys()
        .filter(|k| !defined.contains(*k))
    {
        out.push(Finding::new(
            "decoders.fuzzed-listed-missing",
            LIST,
            format!("{key} is listed, but no such function exists."),
        ));
    }
    for (key, reason) in &lists.not_decoders {
        if !found.contains(key) {
            out.push(Finding::new(
                "decoders.not-decoder-listed-missing",
                LIST,
                format!("{key} is listed, but no such function takes bytes."),
            ));
        } else if reason.trim().is_empty() {
            out.push(Finding::new(
                "decoders.not-decoder-unexplained",
                LIST,
                format!("{key} is in NOT_DECODERS with no reason it isn't one."),
            ));
        }
    }
    for (key, target) in &lists.fuzzed_decoders {
        out.extend(fuzz_target_failure(tree, &functions, key, target));
    }
    out
}

/// Why the fuzz target `FUZZED_DECODERS` names for `key` doesn't drive it: it isn't there, or it
/// calls no function of that name. A method is called by its type's path, or by a `.` on a value
/// the target names its type, or a trait the type implements as a `dyn` or `impl` type, for.
fn fuzz_target_failure(
    tree: &dyn Tree,
    functions: &BTreeMap<&str, Functions>,
    key: &str,
    target: &str,
) -> Option<Finding> {
    let (source, path) = key.split_once(".rs::")?;
    let source = format!("{source}.rs");
    let krate = source.split('/').take(2).collect::<Vec<_>>().join("/");
    let file = format!("{krate}/fuzz/fuzz_targets/{target}.rs");
    if !tree.paths().contains(&file) {
        return Some(Finding::new(
            "decoders.missing-fuzz-target",
            key,
            format!("its fuzz target {file} doesn't exist."),
        ));
    }
    let code = tree
        .read(&file)
        .ok()
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .and_then(|text| Lexed::lex(&text).ok())
        .map_or_else(Flat::default, |lexed| Flat::new(lexed.tokens));
    let mut parts = path.split("::");
    let (owner, name) = match (parts.next(), parts.next()) {
        (Some(owner), Some(name)) => (Some(owner), name),
        (Some(name), None) => (None, name),
        _ => return None,
    };
    let called_at = |i: usize| code.ident(i).as_deref() == Some(name) && code.call_after(i + 1);
    let calls = match owner {
        None => (0..code.len()).any(called_at),
        Some(owner) => {
            let traits = implemented(functions.get(source.as_str()), owner);
            let named = (0..code.len()).any(|i| {
                code.ident(i).as_deref() == Some(owner)
                    || ((code.word(i, "dyn") || code.word(i, "impl"))
                        && code.ident(i + 1).is_some_and(|t| traits.contains(&t)))
            });
            (0..code.len()).any(|i| {
                called_at(i)
                    && ((i >= 3
                        && code.punct(i - 1, ':')
                        && code.punct(i - 2, ':')
                        && code.ident(i - 3).as_deref() == Some(owner))
                        || (named && i >= 1 && code.punct(i - 1, '.')))
            })
        }
    };
    (!calls).then(|| {
        Finding::new(
            "decoders.target-misses-decoder",
            &file,
            format!("doesn't call {path}, the decoder FUZZED_DECODERS says it drives."),
        )
    })
}

/// The last names of the traits `source` implements for the type `owner`.
fn implemented(fns: Option<&Functions>, owner: &str) -> BTreeSet<String> {
    fns.map_or_default(|fns| {
        fns.blocks
            .iter()
            .filter(|b| b.type_name == owner)
            .filter_map(|b| b.trait_name.clone())
            .collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lists::ForeignMacro;
    use crate::test_code::test_only_files;
    use crate::tree::MemTree;

    fn strings(table: Option<&toml::Value>) -> BTreeMap<String, String> {
        table
            .and_then(toml::Value::as_table)
            .into_iter()
            .flatten()
            .map(|(k, v)| (k.clone(), v.as_str().unwrap_or_default().to_owned()))
            .collect()
    }

    /// Each finding of the decoder rule on `files`, and of a file it can't lex or parse, as its
    /// rule and the finding as printed.
    fn found(files: &BTreeMap<String, String>, lists: &Decoders) -> Vec<String> {
        let tree: MemTree = files.iter().collect();
        let sources = Sources::read(&tree);
        let mut out: Vec<String> = sources
            .failures
            .iter()
            .chain(&rule(&tree, &sources, &test_only_files(&sources), lists))
            .map(|f| format!("{} {f}", f.rule))
            .collect();
        out.sort();
        out
    }

    /// A case of `decoders_cases.toml`.
    struct Case {
        name: String,
        /// The base's files, less those it drops, with its own over them.
        files: BTreeMap<String, String>,
        lists: Decoders,
        /// The findings it expects, as `found` gives them.
        want: Vec<String>,
    }

    fn cases() -> Vec<Case> {
        let all: toml::Table = include_str!("decoders_cases.toml")
            .parse()
            .unwrap_or_default();
        let base = strings(all.get("base").and_then(|b| b.get("files")));
        all.get("case")
            .and_then(toml::Value::as_array)
            .into_iter()
            .flatten()
            .map(|case| {
                let field = |k: &str| {
                    case.get(k)
                        .and_then(toml::Value::as_str)
                        .unwrap_or_default()
                };
                let mut files = base.clone();
                for dropped in case
                    .get("drop")
                    .and_then(toml::Value::as_array)
                    .into_iter()
                    .flatten()
                {
                    files.remove(dropped.as_str().unwrap_or_default());
                }
                files.extend(strings(case.get("files")));
                let args = case.get("args");
                let list = |k: &str| strings(args.and_then(|a| a.get(k)));
                let foreign: BTreeMap<String, ForeignMacro> = args
                    .and_then(|a| a.get("foreignMacros"))
                    .cloned()
                    .and_then(|v| v.try_into().ok())
                    .unwrap_or_default();
                let lists = Decoders {
                    foreign_macros: foreign,
                    fuzzed_decoders: list("fuzzed"),
                    not_decoders: list("notDecoders"),
                    public_byte_fields: list("publicByteFields"),
                };
                let mut want: Vec<String> = case
                    .get("finding")
                    .and_then(toml::Value::as_array)
                    .into_iter()
                    .flatten()
                    .map(|f| {
                        let get =
                            |k: &str| f.get(k).and_then(toml::Value::as_str).unwrap_or_default();
                        format!("{} {}", get("rule"), get("text"))
                    })
                    .collect();
                want.sort();
                Case {
                    name: field("name").to_owned(),
                    files,
                    lists,
                    want,
                }
            })
            .collect()
    }

    #[test]
    fn finds_each_case_s_decoders_and_hidden_bytes_as_written() {
        let cases = cases();
        assert_eq!(cases.len(), 211);
        let mut wrong = Vec::new();
        for Case {
            name,
            files,
            lists,
            want,
        } in &cases
        {
            let got = found(files, lists);
            if &got != want {
                wrong.push(format!("{name}\n  want {want:#?}\n  got {got:#?}"));
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }
}
