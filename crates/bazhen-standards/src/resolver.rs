//! The modules of the workspace's product Rust and the type names written in them, resolved from
//! the module a name is written in as rustc would, as far as the source settles it. What it leaves
//! open is unresolved, never guessed, so a caller takes an unresolved name for any type of that
//! name.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt;

use proc_macro2::{LineColumn, Spacing, TokenStream, TokenTree};
use syn::ext::IdentExt as _;
use syn::visit::Visit;

use crate::rust_source::is_punct;

/// A type a module defines.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemKind {
    Struct,
    Enum,
    Union,
    Type,
    Trait,
}

/// The syn node an item is: a module's item, or an associated type of an impl, with the impl, or
/// of a trait.
#[derive(Clone, Copy)]
pub enum Node<'a> {
    Item(&'a syn::Item),
    ImplType(&'a syn::ImplItemType, &'a syn::ItemImpl),
    TraitType(&'a syn::TraitItemType),
}

// syn's own Debug comes only with a feature nothing else needs.
impl fmt::Debug for Node<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Item(_) => "Item",
            Self::ImplType(..) => "ImplType",
            Self::TraitType(_) => "TraitType",
        })
    }
}

/// A module of the table, by its place in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ModuleId(usize);

/// An item of the table, by its place in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ItemId(usize);

/// A type a module defines: a struct, enum, union, type alias or trait.
#[derive(Debug)]
pub struct Item<'a> {
    pub name: String,
    pub kind: ItemKind,
    pub module: ModuleId,
    pub file: String,
    /// Where its name is.
    pub at: LineColumn,
    pub node: Node<'a>,
}

/// A name a `use` or `extern crate` binds, or the path a glob takes every name from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UseBinding {
    /// The name bound: `*` for a glob, `_` for `as _`.
    pub name: String,
    /// The path it names; a first segment of `""` is a crate named from the root (`::x`).
    pub path: Vec<String>,
    /// `Frame as F`, as written, when the binding renames.
    pub renamed: Option<String>,
    /// Where its `use` or `extern` is.
    pub at: LineColumn,
}

/// A name a module binds, and whether the binding may not hold where the name is used: cfg'd,
/// or inside a block.
#[derive(Debug, Clone, Copy)]
struct Bound<T> {
    value: T,
    conditional: bool,
}

/// A module: a crate root, or one a module declares, inline or out of line.
#[derive(Debug)]
pub struct Module {
    pub id: String,
    pub file: String,
    pub krate: String,
    /// The crate root it is in; `None` for a file no root declares.
    pub root: Option<ModuleId>,
    pub parent: Option<ModuleId>,
    /// Where the files of the modules it declares out of line are.
    dir: String,
    /// How many bodies define it: cfg'd twins of an inline module are one module of two.
    spans: usize,
    /// Declared where its body can't be read (`#[path]`, a file that isn't there, a block): every
    /// name in it is unresolved.
    pub opaque: bool,
    children: BTreeMap<String, Vec<Bound<ModuleId>>>,
    items: BTreeMap<String, Vec<Bound<ItemId>>>,
    uses: BTreeMap<String, Vec<Bound<usize>>>,
    globs: Vec<Bound<usize>>,
    /// Every binding, globs and `as _` included, in the order they are written.
    pub bindings: Vec<UseBinding>,
}

impl Module {
    /// The `use`s that bind `name` in it, each the binding as written.
    pub fn uses_of(&self, name: &str) -> Vec<&UseBinding> {
        self.uses
            .get(name)
            .into_iter()
            .flatten()
            .filter_map(|b| self.bindings.get(b.value))
            .collect()
    }

    /// Whether a glob in it may bring in any name.
    pub fn has_globs(&self) -> bool {
        !self.globs.is_empty()
    }
}

/// What a path names: the items and modules it settles on, and the names it couldn't settle,
/// each the last name of a path whose resolution stopped short. Nothing at all is a path into a
/// crate outside the workspace.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Resolution {
    pub items: Vec<ItemId>,
    pub modules: Vec<ModuleId>,
    pub unresolved: BTreeSet<String>,
    /// Whether a path of it goes into a crate outside the workspace, which names no item here.
    pub external: bool,
}

impl Resolution {
    fn unresolved(name: &str) -> Self {
        Self {
            unresolved: BTreeSet::from([name.to_owned()]),
            ..Self::default()
        }
    }

    fn of(module: ModuleId) -> Self {
        Self {
            modules: vec![module],
            ..Self::default()
        }
    }

    fn merge(&mut self, from: &Self) {
        for item in &from.items {
            if !self.items.contains(item) {
                self.items.push(*item);
            }
        }
        for module in &from.modules {
            if !self.modules.contains(module) {
                self.modules.push(*module);
            }
        }
        self.unresolved.extend(from.unresolved.iter().cloned());
        self.external |= from.external;
    }

    /// Whether it names nothing, not even a name it couldn't settle.
    pub fn is_empty(&self) -> bool {
        self.items.is_empty() && self.modules.is_empty() && self.unresolved.is_empty()
    }

    /// Whether it settles on an item or leaves a name open: a path through it stops short.
    fn stops(&self) -> bool {
        !self.items.is_empty() || !self.unresolved.is_empty()
    }
}

/// A workspace crate: its directory, the names code calls it by, and the crates it depends on.
#[derive(Debug, Clone)]
pub struct CrateInfo {
    pub dir: String,
    pub idents: Vec<String>,
    pub deps: Vec<String>,
}

/// The code of a module in a file: the whole file for one read from it, an inline module's
/// braces for one inside it.
#[derive(Debug)]
struct Region {
    file: String,
    module: ModuleId,
    start: (usize, usize),
    end: (usize, usize),
    /// The region of the file's own module this one is inside.
    root: usize,
    depth: usize,
}

/// Crates no manifest lists that every crate can name.
const ALWAYS_EXTERNAL: [&str; 3] = ["std", "core", "alloc"];

/// A module's id, the name it is called by, whether it is a path's first, and whether a glob's.
type Key = (ModuleId, String, bool, bool);

/// What an id no table holds is: an opaque module, in which every name is unresolved.
static VOID: Module = Module {
    id: String::new(),
    file: String::new(),
    krate: String::new(),
    root: None,
    parent: None,
    dir: String::new(),
    spans: 1,
    opaque: true,
    children: BTreeMap::new(),
    items: BTreeMap::new(),
    uses: BTreeMap::new(),
    globs: Vec::new(),
    bindings: Vec::new(),
};

/// A workspace's modules, built from each crate's roots (`lib.rs`, `main.rs`, `bin/*.rs`) through
/// the modules they declare, out of line or inline, with what each defines and binds. `files` is
/// each product file, test code left out; a file no root declares is a module of its own, whose
/// `crate::` and `super::` can't be followed.
pub struct ModuleTable<'a> {
    pub items: Vec<Item<'a>>,
    /// The associated types of every impl and trait body: no path written in a module names one,
    /// so they bind no name, and a path to one (`Self::Item`) leaves its name unresolved.
    pub assocs: Vec<Item<'a>>,
    modules: Vec<Module>,
    regions: Vec<Region>,
    libs: HashMap<String, ModuleId>,
    crates: HashMap<String, Vec<String>>,
    deps: HashMap<String, HashSet<String>>,
    files: &'a BTreeMap<String, syn::File>,
    memo: RefCell<HashMap<Key, Resolution>>,
    busy: RefCell<HashSet<Key>>,
}

// syn's own Debug comes only with a feature nothing else needs.
impl fmt::Debug for ModuleTable<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ModuleTable")
            .field("modules", &self.modules)
            .field("items", &self.items)
            .field("assocs", &self.assocs)
            .finish_non_exhaustive()
    }
}

impl<'a> ModuleTable<'a> {
    /// The modules of `files`, each crate of `crates` read from its roots.
    pub fn new(files: &'a BTreeMap<String, syn::File>, crates: &[CrateInfo]) -> Self {
        let mut table = Self {
            items: Vec::new(),
            assocs: Vec::new(),
            modules: Vec::new(),
            regions: Vec::new(),
            libs: HashMap::new(),
            crates: HashMap::new(),
            deps: HashMap::new(),
            files,
            memo: RefCell::new(HashMap::new()),
            busy: RefCell::new(HashSet::new()),
        };
        for krate in crates {
            for ident in &krate.idents {
                table
                    .crates
                    .entry(ident.clone())
                    .or_default()
                    .push(krate.dir.clone());
            }
            table
                .deps
                .insert(krate.dir.clone(), krate.deps.iter().cloned().collect());
        }
        let mut reached = HashSet::new();
        for krate in crates {
            let src = format!("{}/src/", krate.dir);
            for file in files.keys().filter(|f| is_root(f, &src)) {
                let root = table.module(file, file, &krate.dir, None, parent_dir(file));
                if let Some(module) = table.module_mut(root) {
                    module.root = Some(root);
                }
                if file.strip_prefix(&src) == Some("lib.rs") {
                    table.libs.insert(krate.dir.clone(), root);
                }
                table.visit_file(root, &mut reached);
            }
        }
        for file in files.keys() {
            if reached.contains(file) {
                continue;
            }
            let name = file.rsplit('/').next().unwrap_or_default();
            let dir = if matches!(name, "lib.rs" | "main.rs" | "mod.rs") {
                parent_dir(file).to_owned()
            } else {
                format!("{}/", file.strip_suffix(".rs").unwrap_or(file))
            };
            let krate = file
                .strip_prefix("crates/")
                .and_then(|rest| rest.split('/').next())
                .map_or_else(String::new, |c| format!("crates/{c}"));
            let module = table.module(file, file, &krate, None, &dir);
            table.visit_file(module, &mut reached);
        }
        table
    }

    /// The module `id` is.
    pub fn module_of(&self, id: ModuleId) -> &Module {
        self.modules.get(id.0).unwrap_or(&VOID)
    }

    fn module_mut(&mut self, id: ModuleId) -> Option<&mut Module> {
        self.modules.get_mut(id.0)
    }

    /// Every item of the table.
    pub fn item_ids(&self) -> impl Iterator<Item = ItemId> {
        (0..self.items.len()).map(ItemId)
    }

    /// Whether a `cfg`, or a block, may leave out the module `id` or one it is in.
    pub fn conditional(&self, id: ModuleId) -> bool {
        let Some(parent) = self.module_of(id).parent else {
            return false;
        };
        self.module_of(parent)
            .children
            .values()
            .flatten()
            .any(|b| b.value == id && b.conditional)
            || self.conditional(parent)
    }

    /// The item `id` is.
    pub fn item(&self, id: ItemId) -> Option<&Item<'a>> {
        self.items.get(id.0)
    }

    /// The modules the code at `at` in `file` is in: one for each crate root that reaches it.
    pub fn modules_at(&self, file: &str, at: LineColumn) -> Vec<ModuleId> {
        let at = (at.line, at.column);
        let mut out: BTreeMap<usize, &Region> = BTreeMap::new();
        for region in self
            .regions
            .iter()
            .filter(|r| r.file == file && r.start <= at && at < r.end)
        {
            let deeper = out.get(&region.root).is_none_or(|r| r.depth < region.depth);
            if deeper {
                out.insert(region.root, region);
            }
        }
        out.into_values().map(|r| r.module).collect()
    }

    /// Every module whose code is in `file`.
    pub fn modules_in(&self, file: &str) -> Vec<ModuleId> {
        self.modules
            .iter()
            .enumerate()
            .filter(|(_, m)| m.file == file)
            .map(|(i, _)| ModuleId(i))
            .collect()
    }

    /// What `path`, written in `module`, names. `glob` is set for a glob's own path, whose first
    /// name, when it names a crate, is that crate: a glob in the module bringing in a name a crate
    /// has too is ambiguous to rustc there, and reading the module's globs would loop back to it.
    pub fn resolve(&self, module: ModuleId, path: &[String], glob: bool) -> Resolution {
        let last = path.last().map_or("", String::as_str);
        let (first, rest) = path
            .split_first()
            .map_or(("", &[][..]), |(f, r)| (f.as_str(), r));
        let parent = self.module_of(module).parent;
        let root = self.module_of(module).root;
        let (at, tail) = match first {
            "" => (
                self.extern_crate(module, rest.first().map_or("", String::as_str)),
                rest.get(1..).unwrap_or_default(),
            ),
            "crate" => (
                root.map_or_else(|| Resolution::unresolved(last), Resolution::of),
                rest,
            ),
            "self" => (Resolution::of(module), rest),
            "super" => (
                parent.map_or_else(|| Resolution::unresolved(last), Resolution::of),
                rest,
            ),
            _ => (self.name(module, first, true, glob), rest),
        };
        if tail.is_empty() {
            return at;
        }
        let mut out = Resolution {
            external: at.external,
            ..Resolution::default()
        };
        if at.stops() {
            out.unresolved.insert(last.to_owned());
        }
        let mut modules = at.modules;
        for (i, segment) in tail.iter().enumerate() {
            if segment == "self" {
                continue;
            }
            if segment == "super" {
                if modules.iter().any(|m| self.module_of(*m).parent.is_none()) {
                    out.unresolved.insert(last.to_owned());
                }
                modules = modules
                    .iter()
                    .filter_map(|m| self.module_of(*m).parent)
                    .collect();
                continue;
            }
            let found: Vec<Resolution> = modules
                .iter()
                .map(|m| self.name(*m, segment, false, false))
                .collect();
            if i + 1 == tail.len() {
                for r in &found {
                    out.merge(r);
                }
                return out;
            }
            if found.iter().any(Resolution::stops) {
                out.unresolved.insert(last.to_owned());
            }
            let mut next: Vec<ModuleId> = Vec::new();
            for m in found.iter().flat_map(|r| &r.modules) {
                if !next.contains(m) {
                    next.push(*m);
                }
            }
            modules = next;
        }
        out.modules.extend(modules);
        out
    }

    fn module(
        &mut self,
        id: &str,
        file: &str,
        krate: &str,
        parent: Option<ModuleId>,
        dir: &str,
    ) -> ModuleId {
        let root = parent.and_then(|p| self.module_of(p).root);
        self.modules.push(Module {
            id: id.to_owned(),
            file: file.to_owned(),
            krate: krate.to_owned(),
            root,
            parent,
            dir: dir.to_owned(),
            spans: 1,
            opaque: false,
            children: BTreeMap::new(),
            items: BTreeMap::new(),
            uses: BTreeMap::new(),
            globs: Vec::new(),
            bindings: Vec::new(),
        });
        ModuleId(self.modules.len() - 1)
    }

    fn visit_file(&mut self, module: ModuleId, reached: &mut HashSet<String>) {
        let name = self.module_of(module).file.clone();
        reached.insert(name.clone());
        let files = self.files;
        let Some(file) = files.get(&name) else {
            return;
        };
        let region = self.regions.len();
        self.regions.push(Region {
            file: name,
            module,
            start: (0, 0),
            end: (usize::MAX, usize::MAX),
            root: region,
            depth: 0,
        });
        self.visit(module, region, &file.items, false, reached);
    }

    /// Reads `items`, in `module`'s body; `in_block` when they are inside a function's.
    fn visit<I>(
        &mut self,
        module: ModuleId,
        region: usize,
        items: I,
        in_block: bool,
        reached: &mut HashSet<String>,
    ) where
        I: IntoIterator<Item = &'a syn::Item>,
    {
        for item in items {
            self.visit_item(module, region, item, in_block, reached);
        }
    }

    fn visit_item(
        &mut self,
        module: ModuleId,
        region: usize,
        item: &'a syn::Item,
        in_block: bool,
        reached: &mut HashSet<String>,
    ) {
        let attrs = attrs_of(item);
        let conditional = in_block || attrs.iter().any(|a| names_attr(a, "cfg"));
        let kind = match item {
            syn::Item::Struct(s) => Some((&s.ident, ItemKind::Struct)),
            syn::Item::Enum(e) => Some((&e.ident, ItemKind::Enum)),
            syn::Item::Union(u) => Some((&u.ident, ItemKind::Union)),
            syn::Item::Type(t) => Some((&t.ident, ItemKind::Type)),
            syn::Item::Trait(t) => Some((&t.ident, ItemKind::Trait)),
            _ => None,
        };
        if let Some((ident, kind)) = kind {
            let id = ItemId(self.items.len());
            self.items.push(Item {
                name: ident.unraw().to_string(),
                kind,
                module,
                file: self.module_of(module).file.clone(),
                at: ident.span().start(),
                node: Node::Item(item),
            });
            if let Some(m) = self.module_mut(module) {
                m.items
                    .entry(ident.unraw().to_string())
                    .or_default()
                    .push(Bound {
                        value: id,
                        conditional,
                    });
            }
        }
        match item {
            syn::Item::Mod(m) => self.visit_mod(module, region, m, conditional, in_block, reached),
            syn::Item::Trait(t) => {
                for inner in &t.items {
                    match inner {
                        syn::TraitItem::Type(ty) => {
                            self.assoc(module, &ty.ident, Node::TraitType(ty));
                        }
                        syn::TraitItem::Fn(f) => {
                            if let Some(block) = &f.default {
                                self.visit_block(module, region, block, reached);
                            }
                        }
                        _ => {}
                    }
                }
            }
            syn::Item::Impl(i) => {
                for inner in &i.items {
                    match inner {
                        syn::ImplItem::Type(ty) => {
                            self.assoc(module, &ty.ident, Node::ImplType(ty, i));
                        }
                        syn::ImplItem::Fn(f) => self.visit_block(module, region, &f.block, reached),
                        _ => {}
                    }
                }
            }
            syn::Item::Fn(f) => self.visit_block(module, region, &f.block, reached),
            syn::Item::Use(u) => {
                let mut prefix = if u.leading_colon.is_some() {
                    vec![String::new()]
                } else {
                    Vec::new()
                };
                let mut found = Vec::new();
                use_tree(&u.tree, &mut prefix, &mut found);
                let at = u.use_token.span.start();
                for (name, path, renamed) in found {
                    self.bind(module, name, path, renamed, at, conditional);
                }
            }
            syn::Item::ExternCrate(e) => {
                let krate = e.ident.unraw().to_string();
                if krate != "self" {
                    let name = e
                        .rename
                        .as_ref()
                        .map_or_else(|| krate.clone(), |(_, r)| r.unraw().to_string());
                    let at = e.extern_token.span.start();
                    self.bind(
                        module,
                        name,
                        vec![String::new(), krate],
                        None,
                        at,
                        conditional,
                    );
                }
            }
            _ => {}
        }
    }

    fn visit_mod(
        &mut self,
        module: ModuleId,
        region: usize,
        m: &'a syn::ItemMod,
        conditional: bool,
        in_block: bool,
        reached: &mut HashSet<String>,
    ) {
        let name = m.ident.unraw().to_string();
        let dir = format!("{}{name}/", self.module_of(module).dir);
        let own = self.module_of(module).file.clone();
        if let Some((brace, content)) = &m.content {
            let child = self.child(module, &name, &own, &dir, conditional);
            let (start, end) = (brace.span.open().start(), brace.span.close().end());
            let inner = self.regions.len();
            let (root, depth) = self
                .regions
                .get(region)
                .map_or((region, 1), |r| (r.root, r.depth + 1));
            self.regions.push(Region {
                file: own,
                module: child,
                start: (start.line, start.column),
                end: (end.line, end.column),
                root,
                depth,
            });
            self.visit(child, inner, content, false, reached);
            return;
        }
        let moved = m.attrs.iter().any(|a| names_attr(a, "path"));
        let file = if in_block || moved {
            None
        } else {
            let base = &self.module_of(module).dir;
            [format!("{base}{name}.rs"), format!("{dir}mod.rs")]
                .into_iter()
                .find(|f| self.files.contains_key(f))
        };
        let declared = file.as_ref().is_some_and(|f| {
            self.module_of(module)
                .children
                .get(&name)
                .is_some_and(|c| c.iter().any(|c| self.module_of(c.value).file == *f))
        });
        match file {
            Some(file) if !reached.contains(&file) => {
                let child = self.child(module, &name, &file, &dir, conditional);
                self.visit_file(child, reached);
            }
            Some(file) if declared => {
                self.child(module, &name, &file, &dir, conditional);
            }
            // Unreadable, moved, or a file another declaration reached first (one each crate
            // root, lib.rs and main.rs, declares): opaque, which only ever adds what it may name.
            // An inline twin declared beside it becomes opaque with it.
            _ => {
                let child = self.child(module, &name, &own, &dir, conditional);
                if let Some(child) = self.module_mut(child) {
                    child.opaque = true;
                }
            }
        }
    }

    /// Reads the items `block` holds at any depth but inside another item, each of which may
    /// not hold where a name is used.
    fn visit_block(
        &mut self,
        module: ModuleId,
        region: usize,
        block: &'a syn::Block,
        reached: &mut HashSet<String>,
    ) {
        let mut nested = Nested::default();
        nested.visit_block(block);
        self.visit(module, region, nested.items, true, reached);
    }

    fn assoc(&mut self, module: ModuleId, ident: &syn::Ident, node: Node<'a>) {
        self.assocs.push(Item {
            name: ident.unraw().to_string(),
            kind: ItemKind::Type,
            module,
            file: self.module_of(module).file.clone(),
            at: ident.span().start(),
            node,
        });
    }

    fn bind(
        &mut self,
        module: ModuleId,
        name: String,
        path: Vec<String>,
        renamed: Option<String>,
        at: LineColumn,
        conditional: bool,
    ) {
        let Some(m) = self.module_mut(module) else {
            return;
        };
        let value = m.bindings.len();
        let bound = Bound { value, conditional };
        if name == "*" {
            m.globs.push(bound);
        } else if name != "_" {
            m.uses.entry(name.clone()).or_default().push(bound);
        }
        m.bindings.push(UseBinding {
            name,
            path,
            renamed,
            at,
        });
    }

    /// The module `parent` declares as `name`, its body in `file`. A second declaration of it is
    /// a cfg'd twin, one module of two bodies; a declaration that may not hold (cfg'd, or in a
    /// block) makes the module one that adds to what its name names and shadows nothing.
    fn child(
        &mut self,
        parent: ModuleId,
        name: &str,
        file: &str,
        dir: &str,
        conditional: bool,
    ) -> ModuleId {
        let twin = self
            .module_of(parent)
            .children
            .get(name)
            .and_then(|c| c.iter().position(|c| self.module_of(c.value).file == file));
        if let Some(i) = twin
            && let Some(bound) = self
                .module_mut(parent)
                .and_then(|p| p.children.get_mut(name))
                .and_then(|c| c.get_mut(i))
        {
            bound.conditional |= conditional;
            let twin = bound.value;
            if let Some(twin) = self.module_mut(twin) {
                twin.spans += 1;
            }
            return twin;
        }
        let id = format!("{}::{name}", self.module_of(parent).id);
        let krate = self.module_of(parent).krate.clone();
        let child = self.module(&id, file, &krate, Some(parent), dir);
        if let Some(parent) = self.module_mut(parent) {
            parent
                .children
                .entry(name.to_owned())
                .or_default()
                .push(Bound {
                    value: child,
                    conditional,
                });
        }
        child
    }

    /// A crate named at the root of a path: a workspace crate, one outside it, or unknown.
    fn extern_crate(&self, module: ModuleId, name: &str) -> Resolution {
        if let Some(dirs) = self.crates.get(name) {
            let libs: Vec<ModuleId> = dirs
                .iter()
                .filter_map(|d| self.libs.get(d).copied())
                .collect();
            return if libs.len() == dirs.len() {
                Resolution {
                    modules: libs,
                    ..Resolution::default()
                }
            } else {
                Resolution::unresolved(name)
            };
        }
        if self.is_crate(module, name) {
            Resolution {
                external: true,
                ..Resolution::default()
            }
        } else {
            Resolution::unresolved(name)
        }
    }

    fn is_crate(&self, module: ModuleId, name: &str) -> bool {
        self.crates.contains_key(name)
            || ALWAYS_EXTERNAL.contains(&name)
            || self
                .deps
                .get(&self.module_of(module).krate)
                .is_some_and(|d| d.contains(name))
    }

    /// What `name` names in `module`. Its own items, modules and `use`s shadow its globs, but
    /// only those sure to hold wherever the name is used: a cfg'd one, one inside a block, or one
    /// of a cfg'd twin may not, so it adds to what the name names and shadows nothing. `first` is
    /// a path's first name, which may also be a crate; `glob`, that the path is a glob's own.
    fn name(&self, module: ModuleId, name: &str, first: bool, glob: bool) -> Resolution {
        let key = (module, name.to_owned(), first, glob);
        if let Some(known) = self.memo.borrow().get(&key) {
            return known.clone();
        }
        let m = self.module_of(module);
        if m.opaque || self.busy.borrow().contains(&key) {
            return Resolution::unresolved(name);
        }
        self.busy.borrow_mut().insert(key.clone());
        let twin = m.spans > 1;
        let mut sure = Resolution::default();
        let mut maybe = Resolution::default();
        let mut shadows = false;
        for b in m.items.get(name).into_iter().flatten() {
            let to = if b.conditional || twin {
                &mut maybe
            } else {
                &mut sure
            };
            to.items.push(b.value);
            shadows |= !b.conditional && !twin;
        }
        for b in m.children.get(name).into_iter().flatten() {
            let to = if b.conditional || twin {
                &mut maybe
            } else {
                &mut sure
            };
            to.modules.push(b.value);
            shadows |= !b.conditional && !twin;
        }
        for b in m.uses.get(name).into_iter().flatten() {
            let Some(binding) = m.bindings.get(b.value) else {
                continue;
            };
            let found = self.follow_use(module, binding);
            let to = if b.conditional || twin {
                &mut maybe
            } else {
                &mut sure
            };
            to.merge(&found);
            shadows |= !b.conditional && !twin;
        }
        let out = if shadows {
            sure.merge(&maybe);
            sure
        } else if first && glob && self.is_crate(module, name) {
            let mut out = self.extern_crate(module, name);
            out.merge(&maybe);
            out
        } else {
            let mut globbed = Resolution::default();
            for g in m.globs.iter().filter_map(|g| m.bindings.get(g.value)) {
                let target = self.resolve(module, &g.path, true);
                if target.stops() {
                    globbed.unresolved.insert(name.to_owned());
                }
                for t in &target.modules {
                    globbed.merge(&self.name(*t, name, false, false));
                }
            }
            let found = !globbed.items.is_empty() || !globbed.modules.is_empty();
            if first && !found && self.is_crate(module, name) {
                // A glob shadows a crate's name, so one that may bring the name in keeps it
                // unresolved.
                let mut out = self.extern_crate(module, name);
                out.merge(&globbed);
                out.merge(&maybe);
                out
            } else {
                globbed.merge(&maybe);
                if globbed.is_empty() {
                    if first {
                        self.extern_crate(module, name)
                    } else {
                        Resolution::unresolved(name)
                    }
                } else {
                    globbed
                }
            }
        };
        self.busy.borrow_mut().remove(&key);
        self.memo.borrow_mut().insert(key, out.clone());
        out
    }

    /// What a `use` binding names, from the module it is written in.
    fn follow_use(&self, module: ModuleId, binding: &UseBinding) -> Resolution {
        match binding.path.as_slice() {
            [only] if *only == binding.name => self.extern_crate(module, only),
            path => self.resolve(module, path, false),
        }
    }
}

/// The items a function's body holds, at any depth but inside another item.
#[derive(Default)]
struct Nested<'a> {
    items: Vec<&'a syn::Item>,
}

impl<'a> Visit<'a> for Nested<'a> {
    fn visit_item(&mut self, item: &'a syn::Item) {
        self.items.push(item);
    }
}

/// Whether `file` is a root of the crate whose sources are `src`: `lib.rs`, `main.rs`,
/// `bin/<name>.rs` or `bin/<name>/main.rs`.
fn is_root(file: &str, src: &str) -> bool {
    let Some(rest) = file.strip_prefix(src) else {
        return false;
    };
    if rest == "lib.rs" || rest == "main.rs" {
        return true;
    }
    let Some(bin) = rest.strip_prefix("bin/") else {
        return false;
    };
    match bin.split_once('/') {
        None => std::path::Path::new(bin)
            .extension()
            .is_some_and(|e| e == "rs"),
        Some((_, main)) => main == "main.rs",
    }
}

fn parent_dir(file: &str) -> &str {
    file.rfind('/')
        .map_or("", |i| file.get(..=i).unwrap_or_default())
}

fn attrs_of(item: &syn::Item) -> &[syn::Attribute] {
    match item {
        syn::Item::Const(i) => &i.attrs,
        syn::Item::Enum(i) => &i.attrs,
        syn::Item::ExternCrate(i) => &i.attrs,
        syn::Item::Fn(i) => &i.attrs,
        syn::Item::ForeignMod(i) => &i.attrs,
        syn::Item::Impl(i) => &i.attrs,
        syn::Item::Macro(i) => &i.attrs,
        syn::Item::Mod(i) => &i.attrs,
        syn::Item::Static(i) => &i.attrs,
        syn::Item::Struct(i) => &i.attrs,
        syn::Item::Trait(i) => &i.attrs,
        syn::Item::TraitAlias(i) => &i.attrs,
        syn::Item::Type(i) => &i.attrs,
        syn::Item::Union(i) => &i.attrs,
        syn::Item::Use(i) => &i.attrs,
        _ => &[],
    }
}

/// Whether `attr` is `#[<name> …]`, or a `cfg_attr` that adds one: `cfg` an attribute that may
/// leave its item out, `path` one that may move a module's file.
fn names_attr(attr: &syn::Attribute, name: &str) -> bool {
    let path = attr.path();
    if path.is_ident(name) {
        return true;
    }
    let syn::Meta::List(list) = &attr.meta else {
        return false;
    };
    path.is_ident("cfg_attr") && names_in(list.tokens.clone(), name)
}

/// Whether `stream` names the attribute `name` past its first comma, where a `cfg_attr`'s
/// attributes are.
fn names_in(stream: TokenStream, name: &str) -> bool {
    let tokens: Vec<TokenTree> = stream.into_iter().collect();
    let Some(comma) = tokens.iter().position(|t| is_punct(Some(t), ',')) else {
        return false;
    };
    tokens
        .get(comma + 1..)
        .unwrap_or_default()
        .iter()
        .any(|t| matches!(t, TokenTree::Ident(i) if i == name))
}

/// The bindings of a `use` tree, each its name, the path it names and how it renames: `self` in
/// a group names the path before it, a glob binds `*`, and `x as _` binds `_`.
fn use_tree(
    tree: &syn::UseTree,
    prefix: &mut Vec<String>,
    out: &mut Vec<(String, Vec<String>, Option<String>)>,
) {
    match tree {
        syn::UseTree::Path(p) => {
            prefix.push(p.ident.unraw().to_string());
            use_tree(&p.tree, prefix, out);
            prefix.pop();
        }
        syn::UseTree::Name(n) => {
            let written = n.ident.unraw().to_string();
            if written == "self" {
                if let Some(last) = prefix.last().filter(|l| !l.is_empty()) {
                    out.push((last.clone(), prefix.clone(), None));
                }
            } else {
                let mut path = prefix.clone();
                path.push(written.clone());
                out.push((written, path, None));
            }
        }
        syn::UseTree::Rename(r) => {
            let written = r.ident.unraw().to_string();
            let alias = r.rename.unraw().to_string();
            let mut path = prefix.clone();
            if written != "self" {
                path.push(written.clone());
            }
            out.push((alias.clone(), path, Some(format!("{written} as {alias}"))));
        }
        syn::UseTree::Glob(_) => out.push(("*".to_owned(), prefix.clone(), None)),
        syn::UseTree::Group(g) => {
            for t in &g.items {
                use_tree(t, prefix, out);
            }
        }
    }
}

/// A name written in a type, and the path ending at it; `None` for one that can't be followed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Named {
    pub name: String,
    pub path: Option<Vec<String>>,
}

const KEYWORDS: [&str; 39] = [
    "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum", "extern",
    "false", "fn", "for", "if", "impl", "in", "let", "loop", "match", "mod", "move", "mut", "pub",
    "ref", "return", "self", "Self", "static", "struct", "super", "trait", "true", "type",
    "unsafe", "use", "where", "while", "_",
];

/// Each path in `stream` that ends at a name and isn't a keyword, a lifetime or a name `=` binds
/// or `:` bounds in generic arguments: `Vec<direct::Step>` has `Vec` and `direct::Step`,
/// `Future<Output = T>` has `Future` and `T`, and `Future<Output: Send>` has `Future` and `Send`. A raw name is its name (`r#Frame` is `Frame`) and never a keyword.
pub fn type_paths(stream: TokenStream) -> Vec<Named> {
    let mut out = Vec::new();
    paths_in(stream, false, &mut out);
    out
}

fn paths_in(stream: TokenStream, in_macro: bool, out: &mut Vec<Named>) {
    let tokens: Vec<TokenTree> = stream.into_iter().collect();
    for (i, token) in tokens.iter().enumerate() {
        let before = i.checked_sub(1).and_then(|b| tokens.get(b));
        match token {
            TokenTree::Group(g) => paths_in(g.stream(), in_macro || is_punct(before, '!'), out),
            TokenTree::Ident(ident) => {
                let raw = ident.to_string().starts_with("r#");
                let name = ident.unraw().to_string();
                if (!raw && KEYWORDS.contains(&name.as_str()))
                    || is_punct(before, '\'')
                    || path_sep(&tokens, i + 1)
                {
                    continue;
                }
                if (is_punct(before, '<') || is_punct(before, ','))
                    && binds(&tokens, i + 1)
                    && !in_macro
                    && in_generic_args(&tokens, i)
                {
                    continue;
                }
                out.push(Named {
                    path: path_before(&tokens, i),
                    name,
                });
            }
            _ => {}
        }
    }
}

/// Whether `tokens` has a `::` at `i`.
fn path_sep(tokens: &[TokenTree], i: usize) -> bool {
    matches!(tokens.get(i), Some(TokenTree::Punct(p)) if p.as_char() == ':' && p.spacing() == Spacing::Joint)
        && is_punct(tokens.get(i + 1), ':')
}

/// Whether the tokens from `i` are an `=` that binds the name before them, or a `:` that bounds
/// it, past its own generic arguments (`Item<'a> = T`, `Output: Send`): not `==`, `=>` or `::`.
fn binds(tokens: &[TokenTree], mut i: usize) -> bool {
    if is_punct(tokens.get(i), '<') {
        let mut depth = 0usize;
        while let Some(token) = tokens.get(i) {
            if is_punct(Some(token), '<') {
                depth += 1;
            } else if is_punct(Some(token), '>') {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            i += 1;
        }
        i += 1;
    }
    matches!(tokens.get(i), Some(TokenTree::Punct(p)) if matches!(p.as_char(), '=' | ':') && p.spacing() == Spacing::Alone)
}

/// Whether a `<` before `i` in its group is still open there: the name is in generic arguments.
fn in_generic_args(tokens: &[TokenTree], i: usize) -> bool {
    let mut closed = 0usize;
    for j in (0..i).rev() {
        let token = tokens.get(j);
        if is_punct(token, '>') {
            let arrow = j
                .checked_sub(1)
                .is_some_and(|k| is_punct(tokens.get(k), '-'));
            if !arrow {
                closed += 1;
            }
        } else if is_punct(token, '<') {
            if closed == 0 {
                return true;
            }
            closed -= 1;
        }
    }
    false
}

/// The path ending at the name at `i` in `tokens`: the names before it joined by `::`, each raw
/// one by its name, with `""` first for a path from the root (`::x::Y`). `None` when a `>` comes
/// before a `::` (`<T as Trait>::Out`, `a::<T>::B`), which can't be followed.
pub fn path_before(tokens: &[TokenTree], i: usize) -> Option<Vec<String>> {
    let name = match tokens.get(i) {
        Some(TokenTree::Ident(ident)) => ident.unraw().to_string(),
        _ => return Some(Vec::new()),
    };
    let mut segments = vec![name];
    let mut at = i;
    loop {
        let Some(sep) = at.checked_sub(2).filter(|s| path_sep(tokens, *s)) else {
            return Some(segments);
        };
        match sep.checked_sub(1).and_then(|k| tokens.get(k)) {
            Some(TokenTree::Ident(ident)) => {
                segments.insert(0, ident.unraw().to_string());
                at = sep - 1;
            }
            Some(TokenTree::Punct(p)) if p.as_char() == '>' => return None,
            _ => {
                segments.insert(0, String::new());
                return Some(segments);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::str::FromStr as _;

    use super::*;
    use crate::rust_source::Source;

    const LIB: &str = "crates/a/src/lib.rs";

    fn files(list: &[(&str, &str)]) -> BTreeMap<String, syn::File> {
        list.iter()
            .map(|(path, text)| {
                let file = Source::parse(text).map(|s| s.file);
                (
                    (*path).to_owned(),
                    file.unwrap_or_else(|e| panic!("{path}: {e:?}")),
                )
            })
            .collect()
    }

    fn crates() -> Vec<CrateInfo> {
        vec![
            CrateInfo {
                dir: "crates/a".to_owned(),
                idents: vec!["a".to_owned()],
                deps: vec!["serde".to_owned()],
            },
            CrateInfo {
                dir: "crates/b".to_owned(),
                idents: vec!["b".to_owned()],
                deps: Vec::new(),
            },
        ]
    }

    fn module(table: &ModuleTable<'_>, id: &str) -> ModuleId {
        (0..table.modules.len())
            .map(ModuleId)
            .find(|m| table.module_of(*m).id == id)
            .unwrap_or_else(|| panic!("no module {id}"))
    }

    /// What `path`, written in the module `id`, names: its items as `module::Name`, and the names
    /// it leaves unresolved.
    fn resolve(table: &ModuleTable<'_>, id: &str, path: &str) -> (Vec<String>, Vec<String>) {
        let path: Vec<String> = path.split("::").map(str::to_owned).collect();
        let found = table.resolve(module(table, id), &path, false);
        let mut items: Vec<String> = found
            .items
            .iter()
            .filter_map(|i| table.item(*i))
            .map(|item| format!("{}::{}", table.module_of(item.module).id, item.name))
            .collect();
        items.sort();
        (items, found.unresolved.into_iter().collect())
    }

    fn named(items: &[&str]) -> (Vec<String>, Vec<String>) {
        (
            items.iter().map(|i| format!("{LIB}::{i}")).collect(),
            Vec::new(),
        )
    }

    fn open(names: &[&str]) -> (Vec<String>, Vec<String>) {
        (Vec::new(), names.iter().map(|n| (*n).to_owned()).collect())
    }

    #[test]
    fn binds_each_name_of_a_use_tree_through_groups_renames_and_self() {
        let files = files(&[(
            LIB,
            "use a::b::{c, d::{e as f, self}, g::*};\nuse ::q::Frame;\nuse crate::r#type::Kind;\n\
             use std::io::Read as _;\nuse q::{self as hq};\nextern crate serde as sd;\n\
             extern crate self as me;\n",
        )]);
        let table = ModuleTable::new(&files, &crates());
        let bound: Vec<(String, String, Option<String>)> = table
            .module_of(module(&table, LIB))
            .bindings
            .iter()
            .map(|b| (b.name.clone(), b.path.join("::"), b.renamed.clone()))
            .collect();
        let want =
            |n: &str, p: &str, r: Option<&str>| (n.to_owned(), p.to_owned(), r.map(str::to_owned));
        assert_eq!(
            bound,
            [
                want("c", "a::b::c", None),
                want("f", "a::b::d::e", Some("e as f")),
                want("d", "a::b::d", None),
                want("*", "a::b::g", None),
                want("Frame", "::q::Frame", None),
                want("Kind", "crate::type::Kind", None),
                want("_", "std::io::Read", Some("Read as _")),
                want("hq", "q", Some("self as hq")),
                want("sd", "::serde", None),
            ]
        );
    }

    #[test]
    fn names_each_path_a_type_writes_but_keywords_lifetimes_and_bound_names() {
        let stream = TokenStream::from_str(
            "Vec<direct::Step>, Future<Output = T>, &'a str, <T as Trait>::Out, r#Frame, r#type, \
             Item<'b> = U, m!(x = Y), ::root::R",
        )
        .unwrap_or_else(|e| panic!("{e}"));
        let found: Vec<(String, Option<String>)> = type_paths(stream)
            .into_iter()
            .map(|n| (n.name, n.path.map(|p| p.join("::"))))
            .collect();
        let want = |n: &str, p: Option<&str>| (n.to_owned(), p.map(str::to_owned));
        assert_eq!(
            found,
            [
                want("Vec", Some("Vec")),
                want("Step", Some("direct::Step")),
                want("Future", Some("Future")),
                want("T", Some("T")),
                want("str", Some("str")),
                want("T", Some("T")),
                want("Trait", Some("Trait")),
                want("Out", None),
                want("Frame", Some("Frame")),
                want("type", Some("type")),
                want("Item", Some("Item")),
                want("U", Some("U")),
                want("m", Some("m")),
                want("x", Some("x")),
                want("Y", Some("Y")),
                want("R", Some("::root::R")),
            ]
        );
    }

    #[test]
    fn reads_the_path_that_ends_at_a_name_back_to_where_it_starts() {
        let path = |text: &str, i: usize| {
            let tokens: Vec<TokenTree> = TokenStream::from_str(text)
                .unwrap_or_else(|e| panic!("{e}"))
                .into_iter()
                .collect();
            path_before(&tokens, i).map(|p| p.join("::"))
        };
        let some = |p: &str| Some(p.to_owned());
        assert_eq!(path("a::b::C", 6), some("a::b::C"));
        assert_eq!(path("r#mod::r#Type", 3), some("mod::Type"));
        assert_eq!(path("::x::Y", 5), some("::x::Y"));
        assert_eq!(path("&x::Y", 4), some("x::Y"), "punctuation ends a path");
        assert_eq!(path("&::x::Y", 6), some("::x::Y"));
        assert_eq!(path("x : Y", 2), some("Y"), "a lone colon is no separator");
        assert_eq!(path("<T as Trait>::Out", 7), None);
        assert_eq!(path("a::<T>::B", 8), None);
        assert_eq!(path("a::b", 1), some(""), "not a name");
        assert_eq!(path("a::b", 9), some(""), "past the end");
    }

    #[test]
    fn resolves_a_path_through_modules_files_uses_globs_and_crates() {
        let files = files(&[
            (
                LIB,
                "pub struct Top;\nmod inline { pub struct In; pub mod deep { pub struct Deep; } }\n\
                 mod file;\nmod dir;\nuse inline::deep::Deep as D;\nuse crate::file::*;\n",
            ),
            (
                "crates/a/src/file.rs",
                "pub struct F;\npub use super::inline::In;\n",
            ),
            (
                "crates/a/src/dir/mod.rs",
                "pub struct Dir;\nuse super::Top;\n",
            ),
            ("crates/b/src/lib.rs", "pub struct X;\n"),
        ]);
        let table = ModuleTable::new(&files, &crates());
        let dir = format!("{LIB}::dir");
        for (at, path, want) in [
            (LIB, "Top", named(&["Top"])),
            (LIB, "inline::In", named(&["inline::In"])),
            (LIB, "D", named(&["inline::deep::Deep"])),
            (LIB, "F", named(&["file::F"])),
            (LIB, "In", named(&["inline::In"])),
            (LIB, "dir::Dir", named(&["dir::Dir"])),
            (LIB, "self::inline::deep::super::In", named(&["inline::In"])),
            (&dir, "Top", named(&["Top"])),
            (&dir, "super::Top", named(&["Top"])),
            (&dir, "crate::Top", named(&["Top"])),
            (
                &dir,
                "b::X",
                (vec!["crates/b/src/lib.rs::X".to_owned()], Vec::new()),
            ),
            (
                &dir,
                "::b::X",
                (vec!["crates/b/src/lib.rs::X".to_owned()], Vec::new()),
            ),
            (&dir, "std::io::Read", open(&[])),
            (&dir, "serde::Value", open(&[])),
            (&dir, "Missing", open(&["Missing"])),
            (&dir, "nope::X", open(&["X"])),
            // A glob may bring in a name a crate has too, so the name stays open beside it.
            (
                LIB,
                "b::X",
                (
                    vec!["crates/b/src/lib.rs::X".to_owned()],
                    vec!["X".to_owned()],
                ),
            ),
            (
                LIB,
                "::b::X",
                (vec!["crates/b/src/lib.rs::X".to_owned()], Vec::new()),
            ),
        ] {
            assert_eq!(resolve(&table, at, path), want, "{path} in {at}");
        }
    }

    #[test]
    fn takes_a_binding_that_may_not_hold_as_one_that_adds_and_shadows_nothing() {
        let files = files(&[(
            LIB,
            "mod g { pub struct S; pub struct T; }\nuse g::*;\n#[cfg(unix)] pub struct S;\n\
             pub struct T;\n#[cfg(unix)] mod twin { pub struct W; }\n\
             #[cfg(not(unix))] mod twin { pub struct W; }\nfn f() { if true { struct Local; } }\n",
        )]);
        let table = ModuleTable::new(&files, &crates());
        assert_eq!(resolve(&table, LIB, "S"), named(&["S", "g::S"]));
        assert_eq!(resolve(&table, LIB, "T"), named(&["T"]));
        // What may not hold leaves the glob, which may bring the name in, open beside it.
        let maybe = |items: &[&str], name: &str| (named(items).0, vec![name.to_owned()]);
        assert_eq!(
            resolve(&table, LIB, "twin::W"),
            maybe(&["twin::W", "twin::W"], "W")
        );
        assert_eq!(resolve(&table, LIB, "Local"), maybe(&["Local"], "Local"));
        assert_eq!(table.modules_in(LIB).len(), 3, "the twins are one module");
    }

    #[test]
    fn leaves_unresolved_what_it_cannot_read() {
        let files = files(&[
            (
                LIB,
                "#[path = \"x.rs\"] mod moved;\nmod gone;\n\
                 mod p { pub use super::q::*; }\nmod q { pub use super::p::*; }\n\
                 pub trait Tr { type Out; }\nimpl Tr for () { type Out = u8; }\n",
            ),
            ("crates/a/src/x.rs", "pub struct A;\n"),
            ("crates/a/src/stray.rs", "use crate::X;\n"),
        ]);
        let table = ModuleTable::new(&files, &crates());
        assert_eq!(resolve(&table, LIB, "moved::A"), open(&["A"]));
        assert_eq!(resolve(&table, LIB, "gone::A"), open(&["A"]));
        assert_eq!(resolve(&table, LIB, "p::Z"), open(&["Z"]));
        assert_eq!(resolve(&table, LIB, "Out"), open(&["Out"]));
        let assocs: Vec<&str> = table.assocs.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(assocs, ["Out", "Out"]);
        assert_eq!(
            resolve(&table, "crates/a/src/stray.rs", "crate::X"),
            open(&["X"])
        );
        assert_eq!(
            resolve(&table, "crates/a/src/x.rs", "A"),
            (vec!["crates/a/src/x.rs::A".to_owned()], Vec::new())
        );
    }

    #[test]
    fn finds_the_module_code_is_in_by_where_it_is() {
        let files = files(&[(
            LIB,
            "pub struct A;\nmod m {\n    pub struct B;\n}\nstruct C;\n",
        )]);
        let table = ModuleTable::new(&files, &crates());
        let at = |line, column| {
            table
                .modules_at(LIB, LineColumn { line, column })
                .into_iter()
                .map(|m| table.module_of(m).id.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(at(1, 0), [LIB]);
        assert_eq!(at(3, 4), [format!("{LIB}::m")]);
        assert_eq!(at(5, 0), [LIB]);
    }
}
