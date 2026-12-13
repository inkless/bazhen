//! The daemon core never builds the work layer, and the AI workflow it still holds only leaves it
//! (docs/standards/rust.md § Crates). Each crate `CORE_CRATES` lists depends, by an edge of any
//! kind, only on workspace crates it lists too: a crate it doesn't list is outside the core, so a
//! new crate is. Each name a core crate's product code defines, a type, trait, variant, field,
//! const, static or module, that holds a `WORKFLOW_WORDS` word is in its crate's `WORKFLOW_NAMED`
//! entry, or its `WORKFLOW_FREE` one when it means no workflow; each list is held both ways.
//! Against the merge base, `WORKFLOW_WORDS` only gains entries, `CORE_CRATES` loses only a crate
//! that is gone, and `WORKFLOW_NAMED` and `WORKFLOW_TABLES` only lose entries, but for a rename
//! `WORKFLOW_RENAMED` names: one new name in place of one old. Functions, locals, macro-made items
//! and the text of strings aren't read: accepted gaps. bazhen-store's own test holds its schema to
//! `WORKFLOW_TABLES`, since only the store opens SQLite.

use std::collections::{BTreeMap, BTreeSet};

use syn::visit::{self, Visit};

use crate::finding::Finding;
use crate::harness_names::src_crate;
use crate::lists::{Crates, Reasons};
use crate::metadata::Metadata;
use crate::rust_source::{Sources, line};
use crate::test_code::product;
use crate::tree::Tree;

const LIST: &str = "standards/crates.toml";
const WHERE: &str = "standards/crates.toml (docs/standards/rust.md § Crates)";

pub fn failures(
    tree: &dyn Tree,
    sources: &Sources,
    test_only: &BTreeSet<String>,
    crates: &Crates,
    metadata: Option<&Metadata>,
    base: Result<&dyn Tree, &str>,
) -> Vec<Finding> {
    let mut out = list_failures(tree, crates);
    if let Some(meta) = metadata {
        out.extend(edge_failures(meta, &crates.core_crates));
    }
    out.extend(name_failures(sources, test_only, crates));
    out.extend(shrink_failures(tree, base, crates));
    out
}

/// The `CORE_CRATES` names with no crate in crates/, the `WORKFLOW_NAMED` and `WORKFLOW_FREE`
/// entries for a crate outside the core, and the `WORKFLOW_WORDS` a name couldn't hold.
fn list_failures(tree: &dyn Tree, crates: &Crates) -> Vec<Finding> {
    let mut out = Vec::new();
    for name in crates.core_crates.keys() {
        if !tree.paths().contains(&format!("crates/{name}/Cargo.toml")) {
            out.push(Finding::new(
                "layers.core-missing",
                LIST,
                format!("CORE_CRATES lists {name}, which has no crates/{name}/Cargo.toml."),
            ));
        }
    }
    let entries = (crates.workflow_named.keys().map(|c| ("WORKFLOW_NAMED", c)))
        .chain(crates.workflow_free.keys().map(|c| ("WORKFLOW_FREE", c)))
        .chain(
            crates
                .workflow_renamed
                .keys()
                .map(|c| ("WORKFLOW_RENAMED", c)),
        );
    for (table, name) in entries {
        if !crates.core_crates.contains_key(name) {
            out.push(Finding::new(
                "layers.entry-outside-core",
                LIST,
                format!("{table} has an entry for {name}, which CORE_CRATES doesn't list."),
            ));
        }
    }
    for word in crates.workflow_words.keys() {
        if word.is_empty() || *word != squashed(word) {
            out.push(Finding::new(
                "layers.word-shape",
                LIST,
                format!(
                    "WORKFLOW_WORDS lists `{word}`, which no name can hold: a word is lower case, \
                     with no `_`, as names are matched."
                ),
            ));
        }
    }
    out
}

/// Each edge from a core crate to a workspace crate outside the core: normal, build or dev, and
/// whether it is optional, for one target or renamed, since `cargo metadata` lists each of them
/// by the package's own name.
fn edge_failures(meta: &Metadata, core: &Reasons) -> Vec<Finding> {
    let members: BTreeSet<&str> = meta.packages.iter().map(|p| p.name.as_str()).collect();
    let mut out = Vec::new();
    for package in meta.packages.iter().filter(|p| core.contains_key(&p.name)) {
        let outside = package.dependencies.iter().filter(|d| {
            d.name != package.name
                && members.contains(d.name.as_str())
                && !core.contains_key(&d.name)
        });
        for dep in outside {
            let kind = dep.kind.as_deref().unwrap_or("normal");
            out.push(Finding::new(
                "layers.core-edge",
                meta.relative(&package.manifest_path),
                format!(
                    "{} depends on {} ({kind}), which CORE_CRATES doesn't list. The core never \
                     builds a crate outside it, the work layer's above all; if {} belongs to \
                     the core, list it in CORE_CRATES in {WHERE}, with why.",
                    package.name, dep.name, dep.name
                ),
            ));
        }
    }
    out
}

/// `name` as words are matched against it: lower case, with no `_`.
fn squashed(name: &str) -> String {
    name.chars()
        .filter(|c| *c != '_')
        .flat_map(char::to_lowercase)
        .collect()
}

/// The first of `words` that `name` holds.
fn word_in<'a>(name: &str, words: &'a Reasons) -> Option<&'a str> {
    let name = squashed(name);
    words
        .keys()
        .find(|w| !w.is_empty() && name.contains(w.as_str()))
        .map(String::as_str)
}

/// Each name a file defines, at its line, in order: what `failures` reads.
#[derive(Debug, Default)]
struct Definitions {
    names: Vec<(String, usize)>,
}

impl Definitions {
    fn add(&mut self, ident: &syn::Ident) {
        self.names.push((ident.to_string(), line(ident.span())));
    }
}

impl<'ast> Visit<'ast> for Definitions {
    fn visit_item_struct(&mut self, i: &'ast syn::ItemStruct) {
        self.add(&i.ident);
        visit::visit_item_struct(self, i);
    }
    fn visit_item_enum(&mut self, i: &'ast syn::ItemEnum) {
        self.add(&i.ident);
        visit::visit_item_enum(self, i);
    }
    fn visit_item_union(&mut self, i: &'ast syn::ItemUnion) {
        self.add(&i.ident);
        visit::visit_item_union(self, i);
    }
    fn visit_item_trait(&mut self, i: &'ast syn::ItemTrait) {
        self.add(&i.ident);
        visit::visit_item_trait(self, i);
    }
    fn visit_item_type(&mut self, i: &'ast syn::ItemType) {
        self.add(&i.ident);
        visit::visit_item_type(self, i);
    }
    fn visit_item_const(&mut self, i: &'ast syn::ItemConst) {
        self.add(&i.ident);
        visit::visit_item_const(self, i);
    }
    fn visit_item_static(&mut self, i: &'ast syn::ItemStatic) {
        self.add(&i.ident);
        visit::visit_item_static(self, i);
    }
    fn visit_item_mod(&mut self, i: &'ast syn::ItemMod) {
        self.add(&i.ident);
        visit::visit_item_mod(self, i);
    }
    fn visit_variant(&mut self, i: &'ast syn::Variant) {
        self.add(&i.ident);
        visit::visit_variant(self, i);
    }
    fn visit_field(&mut self, i: &'ast syn::Field) {
        if let Some(ident) = &i.ident {
            self.add(ident);
        }
        visit::visit_field(self, i);
    }
    fn visit_trait_item_type(&mut self, i: &'ast syn::TraitItemType) {
        self.add(&i.ident);
        visit::visit_trait_item_type(self, i);
    }
    fn visit_trait_item_const(&mut self, i: &'ast syn::TraitItemConst) {
        self.add(&i.ident);
        visit::visit_trait_item_const(self, i);
    }
    fn visit_impl_item_type(&mut self, i: &'ast syn::ImplItemType) {
        self.add(&i.ident);
        visit::visit_impl_item_type(self, i);
    }
    fn visit_impl_item_const(&mut self, i: &'ast syn::ImplItemConst) {
        self.add(&i.ident);
        visit::visit_impl_item_const(self, i);
    }
}

/// Where a crate first defines a name: its file and line.
type Found = BTreeMap<String, (String, usize)>;

/// The names each core crate's product code defines that hold a word, each at its first place. A
/// file that doesn't parse, less its tests, is the decoder rule's finding.
fn defined(
    sources: &Sources,
    test_only: &BTreeSet<String>,
    crates: &Crates,
) -> BTreeMap<String, Found> {
    let mut out: BTreeMap<String, Found> = BTreeMap::new();
    for (path, source) in &sources.parsed {
        let Some(name) = src_crate(path) else {
            continue;
        };
        if test_only.contains(path) || !crates.core_crates.contains_key(name) {
            continue;
        }
        let Ok(file) = syn::parse2::<syn::File>(product(source.lexed.tokens.clone())) else {
            continue;
        };
        let mut definitions = Definitions::default();
        definitions.visit_file(&file);
        let found = out.entry(name.to_owned()).or_default();
        for (defined, at) in definitions.names {
            if word_in(&defined, &crates.workflow_words).is_some() {
                found.entry(defined).or_insert_with(|| (path.clone(), at));
            }
        }
    }
    out
}

fn name_failures(sources: &Sources, test_only: &BTreeSet<String>, crates: &Crates) -> Vec<Finding> {
    let found = defined(sources, test_only, crates);
    let none = Found::new();
    let mut out = Vec::new();
    for crate_name in crates.core_crates.keys() {
        let found = found.get(crate_name).unwrap_or(&none);
        let named: BTreeSet<&str> = crates
            .workflow_named
            .get(crate_name)
            .map_or_else(BTreeSet::new, |e| {
                e.names.iter().map(String::as_str).collect()
            });
        let free: BTreeSet<&str> = crates
            .workflow_free
            .get(crate_name)
            .map_or_else(BTreeSet::new, |e| e.keys().map(String::as_str).collect());
        for (name, (file, at)) in found {
            if named.contains(name.as_str()) || free.contains(name.as_str()) {
                continue;
            }
            let word = word_in(name, &crates.workflow_words).unwrap_or_default();
            out.push(
                Finding::new(
                    "layers.workflow-unlisted",
                    file.as_str(),
                    format!(
                        "defines {name}, which holds the workflow word `{word}`. The core knows no \
                         AI workflow: that goes in the work layer. A name the core still holds is \
                         in its crate's WORKFLOW_NAMED entry, which only shrinks; one that means \
                         no workflow goes in WORKFLOW_FREE, with why, in {WHERE}."
                    ),
                )
                .at_line(*at),
            );
        }
        for (table, names) in [("WORKFLOW_NAMED", &named), ("WORKFLOW_FREE", &free)] {
            for name in names.iter().filter(|n| !found.contains_key(**n)) {
                out.push(Finding::new(
                    "layers.listed-not-defined",
                    LIST,
                    format!(
                        "{table} lists {name} for {crate_name}, whose product code no longer \
                         defines it, or whose name holds no WORKFLOW_WORDS word. Drop it."
                    ),
                ));
            }
        }
        for name in named.intersection(&free) {
            out.push(Finding::new(
                "layers.listed-twice",
                LIST,
                format!(
                    "{name} is in both WORKFLOW_NAMED and WORKFLOW_FREE for {crate_name}; it is \
                     one or the other."
                ),
            ));
        }
    }
    out
}

/// Each list's entries, by crate or table, as `table.<key>.<field>` holds them in `lists`.
fn entries(
    lists: &toml::Table,
    table: &str,
    field: &str,
) -> Option<BTreeMap<String, BTreeSet<String>>> {
    let table = lists.get(table)?.as_table()?;
    Some(
        table
            .iter()
            .map(|(key, entry)| {
                let names = entry
                    .get(field)
                    .and_then(toml::Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(toml::Value::as_str)
                    .map(str::to_owned)
                    .collect();
                (key.clone(), names)
            })
            .collect(),
    )
}

/// What `WORKFLOW_NAMED` and `WORKFLOW_TABLES` hold that main's didn't, but for a rename
/// `WORKFLOW_RENAMED` allows, and the `WORKFLOW_WORDS` and still-present `CORE_CRATES` main's held
/// that are gone. A list main
/// doesn't have yet holds nothing to.
fn shrink_failures(
    tree: &dyn Tree,
    base: Result<&dyn Tree, &str>,
    crates: &Crates,
) -> Vec<Finding> {
    let base = match base {
        Ok(base) => base,
        Err(why) => {
            return vec![Finding::new(
                "layers.no-base",
                LIST,
                format!(
                    "no merge base with main to hold the workflow lists to, so this check can't \
                     tell they only shrink: {why}"
                ),
            )];
        }
    };
    let Some(lists) = base
        .read(LIST)
        .ok()
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .and_then(|text| text.parse::<toml::Table>().ok())
    else {
        return Vec::new();
    };
    let mut out = Vec::new();
    if let Some(words) = lists.get("WORKFLOW_WORDS").and_then(toml::Value::as_table) {
        for word in words
            .keys()
            .filter(|w| !crates.workflow_words.contains_key(*w))
        {
            out.push(Finding::new(
                "layers.word-dropped",
                LIST,
                format!(
                    "WORKFLOW_WORDS no longer lists `{word}`, which main's does: the words only \
                     grow, or the names that hold one would leave the lists unread."
                ),
            ));
        }
    }
    if let Some(core) = lists.get("CORE_CRATES").and_then(toml::Value::as_table) {
        let dropped = core.keys().filter(|c| {
            !crates.core_crates.contains_key(*c)
                && tree.paths().contains(&format!("crates/{c}/Cargo.toml"))
        });
        for name in dropped {
            out.push(Finding::new(
                "layers.core-dropped",
                LIST,
                format!(
                    "CORE_CRATES no longer lists {name}, which main's does and which is still a \
                     crate: a crate leaves the core only by leaving the workspace, or a crate \
                     nothing in the core depends on would escape every rule here."
                ),
            ));
        }
    }
    if let Some(was) = entries(&lists, "WORKFLOW_NAMED", "names") {
        out.extend(named_grew(&was, crates));
        out.extend(rename_failures(&was, crates));
    }
    if let Some(was) = entries(&lists, "WORKFLOW_TABLES", "columns") {
        out.extend(tables_grew(&was, crates));
    }
    out
}

fn grew(table: &str, what: &str) -> Finding {
    Finding::new(
        "layers.list-grew",
        LIST,
        format!(
            "{table} adds {what}, which main's list doesn't hold. The list only shrinks: the core \
             takes on no AI workflow, so this belongs in the work layer."
        ),
    )
}

/// Each name `WORKFLOW_NAMED` holds for a crate that main's list, `was`, doesn't, unless a
/// `WORKFLOW_RENAMED` entry puts it in place of a name main's held there and this one doesn't.
fn named_grew(was: &BTreeMap<String, BTreeSet<String>>, crates: &Crates) -> Vec<Finding> {
    let empty = BTreeSet::new();
    let mut out = Vec::new();
    for (crate_name, entry) in &crates.workflow_named {
        let old = was.get(crate_name).unwrap_or(&empty);
        let free = crates.workflow_free.get(crate_name);
        let held_now = |name: &str| {
            entry.names.iter().any(|n| n == name) || free.is_some_and(|f| f.contains_key(name))
        };
        for name in entry.names.iter().filter(|n| !old.contains(*n)) {
            let rename = crates
                .workflow_renamed
                .get(crate_name)
                .and_then(|r| r.get(name));
            let Some(rename) = rename else {
                out.push(grew("WORKFLOW_NAMED", &format!("{name} to {crate_name}")));
                continue;
            };
            let refused = if !old.contains(&rename.was) {
                "which main's list doesn't hold there"
            } else if held_now(&rename.was) {
                "which the lists still hold: a new name takes an old one's place"
            } else {
                continue;
            };
            out.push(Finding::new(
                "layers.rename-refused",
                LIST,
                format!(
                    "WORKFLOW_RENAMED renames {} to {name} in {crate_name}, {refused}.",
                    rename.was
                ),
            ));
        }
    }
    out
}

/// The `WORKFLOW_RENAMED` entries that aren't one new name, in `WORKFLOW_NAMED` and not yet in
/// main's list, `was`, for each old name.
fn rename_failures(was: &BTreeMap<String, BTreeSet<String>>, crates: &Crates) -> Vec<Finding> {
    let empty = BTreeSet::new();
    let mut out = Vec::new();
    for (crate_name, renames) in &crates.workflow_renamed {
        let old = was.get(crate_name).unwrap_or(&empty);
        let named = crates.workflow_named.get(crate_name);
        let mut by_old: BTreeMap<&str, &str> = BTreeMap::new();
        for (new, rename) in renames {
            let problem = if old.contains(new) {
                Some("which main's list holds already: the rename has landed, so drop the entry")
            } else if !named.is_some_and(|e| e.names.contains(new)) {
                Some("which WORKFLOW_NAMED doesn't hold: drop the entry")
            } else {
                None
            };
            if let Some(problem) = problem {
                out.push(Finding::new(
                    "layers.rename-stale",
                    LIST,
                    format!("WORKFLOW_RENAMED renames to {new} in {crate_name}, {problem}."),
                ));
            }
            if let Some(first) = by_old.insert(rename.was.as_str(), new.as_str()) {
                out.push(Finding::new(
                    "layers.rename-split",
                    LIST,
                    format!(
                        "WORKFLOW_RENAMED renames {} to both {first} and {new} in {crate_name}: \
                         a rename is one new name for one old one.",
                        rename.was
                    ),
                ));
            }
        }
    }
    out
}

/// What `WORKFLOW_TABLES` holds that main's list, `was`, doesn't: a table, or a column of one.
fn tables_grew(was: &BTreeMap<String, BTreeSet<String>>, crates: &Crates) -> Vec<Finding> {
    let empty = BTreeSet::new();
    let mut out = Vec::new();
    for (table, entry) in &crates.workflow_tables {
        let old = was.get(table);
        if old.is_none() {
            out.push(grew("WORKFLOW_TABLES", &format!("table {table}")));
        }
        let old = old.unwrap_or(&empty);
        for column in entry.columns.iter().filter(|c| !old.contains(*c)) {
            out.push(grew("WORKFLOW_TABLES", &format!("{table}.{column}")));
        }
    }
    out
}

#[cfg(test)]
mod tests;
