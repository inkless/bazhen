//! The daemon core never builds the work layer, and the AI workflow it still holds only leaves it
//! (docs/standards/rust.md § Crates). Every workspace member is in `CORE_CRATES` or
//! `OUTSIDE_CORE`, and each crate `CORE_CRATES` lists depends, by an edge of any kind, only on
//! workspace crates it lists too. Each name a core crate's product code defines, a type, trait,
//! variant, field, const, static, module or `use`/`extern crate` rename, that holds a
//! `WORKFLOW_WORDS` word is in its crate's `WORKFLOW_NAMED` entry, or its item is in its
//! `WORKFLOW_FREE` one when it means no workflow; each list is held both ways, and a core file
//! that doesn't parse fails. Against the merge base, `WORKFLOW_WORDS` only gains entries,
//! `CORE_CRATES` loses only a crate that is gone, and `WORKFLOW_NAMED` and `WORKFLOW_TABLES` only
//! lose entries, but for a rename `WORKFLOW_RENAMED` names: one new name in place of one old,
//! and for a name that moves with its code from one core crate to another, which gives it up.
//! A rename whose new name main's list holds has landed. Its entry passes while `WORKFLOW_RENAMED`
//! is main's, so merging a rename never fails main or the branches after it, and `renames_landed`
//! names it to drop. A change that edits the table fails on each landed entry until it drops it.
//! `WORKFLOW_FREE` may grow, and `free_added` names what it gains. Functions, locals, macro-made
//! items and the text of strings aren't read: accepted gaps. bazhen-daemon-bin's
//! `workflow_schema` test holds the schema a database migrated for the core and the shipped layers
//! has, less what a layer owns, to `WORKFLOW_TABLES`.

use std::collections::{BTreeMap, BTreeSet};

use syn::visit::{self, Visit};

use crate::finding::Finding;
use crate::harness_names::src_crate;
use crate::lists::{Crates, Reasons, Renamed};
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
        out.extend(member_failures(meta, crates));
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

/// Each workspace member `CORE_CRATES` and `OUTSIDE_CORE` don't place, or both place, and each
/// `OUTSIDE_CORE` entry that names no member. Every crate is a decision: a crate renamed, or one
/// added, is listed again where review sees it.
fn member_failures(meta: &Metadata, crates: &Crates) -> Vec<Finding> {
    let members: BTreeSet<&str> = meta.packages.iter().map(|p| p.name.as_str()).collect();
    let mut out = Vec::new();
    for package in &meta.packages {
        let name = &package.name;
        let core = crates.core_crates.contains_key(name);
        let outside = crates.outside_core.contains_key(name);
        let problem = match (core, outside) {
            (false, false) => "which neither CORE_CRATES nor OUTSIDE_CORE lists: place it in one",
            (true, true) => "which both CORE_CRATES and OUTSIDE_CORE list: it is in one",
            _ => continue,
        };
        out.push(Finding::new(
            "layers.member-unplaced",
            meta.relative(&package.manifest_path),
            format!("{name} is a workspace member, {problem}, with why, in {WHERE}."),
        ));
    }
    for name in crates
        .outside_core
        .keys()
        .filter(|n| !members.contains(n.as_str()))
    {
        out.push(Finding::new(
            "layers.outside-missing",
            LIST,
            format!("OUTSIDE_CORE lists {name}, which is no workspace member. Drop it."),
        ));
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

/// A name a file defines: the name, its item's key (`mod::Type`, `Type.field`, `Enum::Variant`,
/// `Type::CONST`, inline modules included, the file's own module path not), and its line.
#[derive(Debug)]
struct Defined {
    name: String,
    key: String,
    at: usize,
}

/// Each name a file defines, in order, and the items it is inside: what `failures` reads.
#[derive(Debug, Default)]
struct Definitions {
    names: Vec<Defined>,
    inside: Vec<(String, &'static str)>,
}

impl Definitions {
    fn add(&mut self, ident: &syn::Ident) {
        let name = ident.to_string();
        let mut key = String::new();
        for (owner, sep) in &self.inside {
            key.push_str(owner);
            key.push_str(sep);
        }
        key.push_str(&name);
        self.names.push(Defined {
            name,
            key,
            at: line(ident.span()),
        });
    }

    /// Runs `visit` inside `owner`, whose names it defines are keyed `owner<sep>name`.
    fn within(&mut self, owner: String, sep: &'static str, visit: impl FnOnce(&mut Self)) {
        self.inside.push((owner, sep));
        visit(self);
        self.inside.pop();
    }
}

/// The name an impl's own type goes by: its path's last segment.
fn self_name(ty: &syn::Type) -> String {
    match ty {
        syn::Type::Path(p) => p
            .path
            .segments
            .last()
            .map_or_else(|| "_".to_owned(), |s| s.ident.to_string()),
        _ => "_".to_owned(),
    }
}

impl<'ast> Visit<'ast> for Definitions {
    fn visit_item_struct(&mut self, i: &'ast syn::ItemStruct) {
        self.add(&i.ident);
        self.within(i.ident.to_string(), ".", |v| visit::visit_item_struct(v, i));
    }
    fn visit_item_enum(&mut self, i: &'ast syn::ItemEnum) {
        self.add(&i.ident);
        self.within(i.ident.to_string(), "::", |v| visit::visit_item_enum(v, i));
    }
    fn visit_item_union(&mut self, i: &'ast syn::ItemUnion) {
        self.add(&i.ident);
        self.within(i.ident.to_string(), ".", |v| visit::visit_item_union(v, i));
    }
    fn visit_item_trait(&mut self, i: &'ast syn::ItemTrait) {
        self.add(&i.ident);
        self.within(i.ident.to_string(), "::", |v| visit::visit_item_trait(v, i));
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
        self.within(i.ident.to_string(), "::", |v| visit::visit_item_mod(v, i));
    }
    fn visit_variant(&mut self, i: &'ast syn::Variant) {
        self.add(&i.ident);
        self.within(i.ident.to_string(), ".", |v| visit::visit_variant(v, i));
    }
    fn visit_item_impl(&mut self, i: &'ast syn::ItemImpl) {
        self.within(self_name(&i.self_ty), "::", |v| {
            visit::visit_item_impl(v, i);
        });
    }
    fn visit_use_rename(&mut self, i: &'ast syn::UseRename) {
        self.add(&i.rename);
        visit::visit_use_rename(self, i);
    }
    fn visit_item_extern_crate(&mut self, i: &'ast syn::ItemExternCrate) {
        if let Some((_, rename)) = &i.rename {
            self.add(rename);
        }
        visit::visit_item_extern_crate(self, i);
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

/// Each name a core crate's product code defines that holds a word: the name, its key, its file
/// and line.
type Found = Vec<(Defined, String)>;

/// The names each core crate's product code defines that hold a word, and each core file that
/// doesn't parse less its tests: it fails closed, since its names can't be read.
fn defined(
    sources: &Sources,
    test_only: &BTreeSet<String>,
    crates: &Crates,
) -> (BTreeMap<String, Found>, Vec<Finding>) {
    let mut out: BTreeMap<String, Found> = BTreeMap::new();
    let mut unparsed = Vec::new();
    for (path, source) in &sources.parsed {
        let Some(name) = src_crate(path) else {
            continue;
        };
        if test_only.contains(path) || !crates.core_crates.contains_key(name) {
            continue;
        }
        let Ok(file) = syn::parse2::<syn::File>(product(source.lexed.tokens.clone())) else {
            unparsed.push(Finding::new(
                "layers.unparsed",
                path.as_str(),
                "doesn't parse once its tests are taken out, so the workflow names it defines \
                 can't be read. The core's code is read whole or the check fails.",
            ));
            continue;
        };
        let mut definitions = Definitions::default();
        definitions.visit_file(&file);
        let found = out.entry(name.to_owned()).or_default();
        for defined in definitions.names {
            if word_in(&defined.name, &crates.workflow_words).is_some() {
                found.push((defined, path.clone()));
            }
        }
    }
    (out, unparsed)
}

/// Each defined name that holds a word and that neither its crate's `WORKFLOW_NAMED` names nor
/// its `WORKFLOW_FREE` keys take, at its first place, and each entry of either that takes none.
fn name_failures(sources: &Sources, test_only: &BTreeSet<String>, crates: &Crates) -> Vec<Finding> {
    let (found, mut out) = defined(sources, test_only, crates);
    let none = Found::new();
    let empty = Reasons::new();
    for crate_name in crates.core_crates.keys() {
        let found = found.get(crate_name).unwrap_or(&none);
        let named: BTreeSet<&str> = crates
            .workflow_named
            .get(crate_name)
            .map_or_else(BTreeSet::new, |e| {
                e.names.iter().map(String::as_str).collect()
            });
        let free = crates.workflow_free.get(crate_name).unwrap_or(&empty);
        let mut named_used = BTreeSet::new();
        let mut free_used = BTreeSet::new();
        let mut reported = BTreeSet::new();
        for (defined, file) in found {
            if free.contains_key(&defined.key) {
                free_used.insert(defined.key.as_str());
            } else if named.contains(defined.name.as_str()) {
                named_used.insert(defined.name.as_str());
            } else if reported.insert(defined.key.as_str()) {
                out.push(unlisted(defined, file, &crates.workflow_words));
            }
        }
        for name in named.iter().filter(|n| !named_used.contains(**n)) {
            out.push(not_defined("WORKFLOW_NAMED", name, crate_name));
        }
        for key in free.keys().filter(|k| !free_used.contains(k.as_str())) {
            out.push(not_defined("WORKFLOW_FREE", key, crate_name));
        }
    }
    out
}

fn unlisted(defined: &Defined, file: &str, words: &Reasons) -> Finding {
    let (name, key) = (&defined.name, &defined.key);
    let word = word_in(name, words).unwrap_or_default();
    Finding::new(
        "layers.workflow-unlisted",
        file,
        format!(
            "defines {key}, which holds the workflow word `{word}`. The core knows no AI \
             workflow: that goes in the work layer. A name the core still holds is in its \
             crate's WORKFLOW_NAMED entry, as {name}, which only shrinks; an item that means no \
             workflow goes in WORKFLOW_FREE, as {key}, with why, in {WHERE}."
        ),
    )
    .at_line(defined.at)
}

fn not_defined(table: &str, name: &str, crate_name: &str) -> Finding {
    Finding::new(
        "layers.listed-not-defined",
        LIST,
        format!(
            "{table} lists {name} for {crate_name}, whose product code no longer defines it, or \
             not as one that holds a WORKFLOW_WORDS word{}. Drop it.",
            if table == "WORKFLOW_FREE" {
                ", or not under that key"
            } else {
                ", or only as an item WORKFLOW_FREE takes"
            }
        ),
    )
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
    let Some(lists) = base_lists(base) else {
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
        out.extend(named_grew(&was, &new_to_core(&lists, crates), crates));
        out.extend(rename_failures(&was, &renamed_at(&lists), crates));
    }
    if let Some(was) = entries(&lists, "WORKFLOW_TABLES", "columns") {
        out.extend(tables_grew(&was, crates));
    }
    out
}

/// The lists main holds at `base`, where it holds them.
fn base_lists(base: &dyn Tree) -> Option<toml::Table> {
    base.read(LIST)
        .ok()
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .and_then(|text| text.parse().ok())
}

type Renames = BTreeMap<String, BTreeMap<String, Renamed>>;

/// Main's `WORKFLOW_RENAMED`: empty where it has none, or one these lists can't read.
fn renamed_at(lists: &toml::Table) -> Renames {
    lists
        .get("WORKFLOW_RENAMED")
        .cloned()
        .and_then(|table| table.try_into().ok())
        .unwrap_or_default()
}

/// Each `WORKFLOW_RENAMED` entry whose new name main's list, at `base`, holds, as `crate new`,
/// while the table is main's: the renames that have landed, which pass until a change drops
/// them. None once the table differs from main's, since `check` then fails each.
#[must_use]
pub fn renames_landed(base: &dyn Tree, crates: &Crates) -> Vec<String> {
    let Some(lists) = base_lists(base) else {
        return Vec::new();
    };
    let Some(was) = entries(&lists, "WORKFLOW_NAMED", "names") else {
        return Vec::new();
    };
    if renamed_at(&lists) != crates.workflow_renamed {
        return Vec::new();
    }
    let mut out = Vec::new();
    for (crate_name, renames) in &crates.workflow_renamed {
        let landed = renames
            .keys()
            .filter(|new| was.get(crate_name).is_some_and(|old| old.contains(*new)));
        out.extend(landed.map(|new| format!("{crate_name} {new}")));
    }
    out
}

/// The name a `WORKFLOW_FREE` key ends in: `Type.field` is `field`.
fn bare(key: &str) -> &str {
    key.rsplit(['.', ':']).next().unwrap_or(key)
}

/// Each `WORKFLOW_FREE` key main's list, at `base`, doesn't hold, as `crate key`. The table may
/// grow, since a name that only looks like workflow must stay possible, but each it gains is
/// named in the check's output for review.
#[must_use]
pub fn free_added(base: &dyn Tree, crates: &Crates) -> Vec<String> {
    let was = base_lists(base)
        .and_then(|lists| {
            lists
                .get("WORKFLOW_FREE")
                .and_then(toml::Value::as_table)
                .cloned()
        })
        .unwrap_or_default();
    let mut out = Vec::new();
    for (crate_name, keys) in &crates.workflow_free {
        let old = was.get(crate_name).and_then(toml::Value::as_table);
        for key in keys
            .keys()
            .filter(|k| !old.is_some_and(|o| o.contains_key(*k)))
        {
            out.push(format!("{crate_name} {key}"));
        }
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

/// The core's crates that main's lists, `lists`, place nowhere: new in this change. None where main
/// has no `CORE_CRATES` to tell by.
fn new_to_core<'a>(lists: &toml::Table, crates: &'a Crates) -> BTreeSet<&'a str> {
    let placed = |table: &str| lists.get(table).and_then(toml::Value::as_table);
    let Some(core) = placed("CORE_CRATES") else {
        return BTreeSet::new();
    };
    let outside = placed("OUTSIDE_CORE");
    let core_now = crates.core_crates.keys().map(String::as_str);
    core_now
        .filter(|name| !core.contains_key(*name))
        .filter(|name| !outside.is_some_and(|outside| outside.contains_key(*name)))
        .collect()
}

/// Whether main's list, `was`, held `name` for a crate of the core that takes the new crate `split`,
/// as its `taken_by` names it. `split` may then keep the name: a crate cut in two can leave fields of
/// one name on both sides, and the core holds no more of it than it did. It goes by the lists alone,
/// so it also passes a crate that was renamed, several new ones at once, and a taker that is new to
/// the core: those are left to whoever reviews the line the list gains.
fn cut_with(
    name: &str,
    split: &str,
    was: &BTreeMap<String, BTreeSet<String>>,
    crates: &Crates,
) -> bool {
    let taken_by = crates
        .crate_deps
        .get(split)
        .and_then(|entry| entry.taken_by.as_ref());
    taken_by.into_iter().flatten().any(|from| {
        crates.core_crates.contains_key(from) && was.get(from).is_some_and(|old| old.contains(name))
    })
}

/// Whether each crate that newly holds `name` has it from another, which main's list, `was`, held
/// it for and this one doesn't: a move within the core, one gain for one loss, so the core holds
/// no more of it than it did. A crate cut in two that leaves the name on both sides is `cut_with`'s
/// to judge, not a move. What a crate outside the core loses pays for none, and a name a
/// rename took the place of is spent there.
fn moved(name: &str, was: &BTreeMap<String, BTreeSet<String>>, crates: &Crates) -> bool {
    let held = |crate_name: &str| {
        let named = crates.workflow_named.get(crate_name);
        let free = crates.workflow_free.get(crate_name);
        named.is_some_and(|e| e.names.iter().any(|n| n == name))
            || free.is_some_and(|f| f.keys().any(|k| bare(k) == name))
    };
    let renamed = |crate_name: &str| {
        let renames = crates.workflow_renamed.get(crate_name);
        renames.is_some_and(|r| r.values().any(|rename| rename.was == name))
    };
    let had = |crate_name: &str| was.get(crate_name).is_some_and(|old| old.contains(name));
    let gained = crates
        .workflow_named
        .iter()
        .filter(|(crate_name, entry)| entry.names.iter().any(|n| n == name) && !had(crate_name))
        .count();
    let given_up = was
        .keys()
        .filter(|crate_name| crates.core_crates.contains_key(*crate_name))
        .filter(|crate_name| had(crate_name) && !held(crate_name) && !renamed(crate_name))
        .count();
    gained <= given_up
}

/// Each name `WORKFLOW_NAMED` holds for a crate that main's list, `was`, doesn't, unless it
/// `moved` there from another crate of the core, the crate is one of the `new` and was
/// `cut_with` it from another, or a `WORKFLOW_RENAMED` entry puts it in place of
/// a name main's held there and this one doesn't.
fn named_grew(
    was: &BTreeMap<String, BTreeSet<String>>,
    new: &BTreeSet<&str>,
    crates: &Crates,
) -> Vec<Finding> {
    let empty = BTreeSet::new();
    let mut out = Vec::new();
    for (crate_name, entry) in &crates.workflow_named {
        let old = was.get(crate_name).unwrap_or(&empty);
        let free = crates.workflow_free.get(crate_name);
        let held_now = |name: &str| {
            entry.names.iter().any(|n| n == name)
                || free.is_some_and(|f| f.keys().any(|k| bare(k) == name))
        };
        for name in entry.names.iter().filter(|n| !old.contains(*n)) {
            let rename = crates
                .workflow_renamed
                .get(crate_name)
                .and_then(|r| r.get(name));
            let Some(rename) = rename else {
                let cut =
                    new.contains(crate_name.as_str()) && cut_with(name, crate_name, was, crates);
                if !cut && !moved(name, was, crates) {
                    out.push(grew("WORKFLOW_NAMED", &format!("{name} to {crate_name}")));
                }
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

/// The `WORKFLOW_RENAMED` entries that aren't one new name, in `WORKFLOW_NAMED`, for each old
/// name, and, where the table differs from main's, `renamed`, those whose new name main's list,
/// `was`, holds already. A landed entry main carries fails only then: the change that next
/// edits the table drops it, and one that doesn't is never failed for it. An entry whose new
/// name `WORKFLOW_NAMED` no longer holds fails whether it landed or not, so the change that drops
/// the name drops the entry too, and doesn't leave it to fail main once merged.
fn rename_failures(
    was: &BTreeMap<String, BTreeSet<String>>,
    renamed: &Renames,
    crates: &Crates,
) -> Vec<Finding> {
    let empty = BTreeSet::new();
    let edited = *renamed != crates.workflow_renamed;
    let mut out = Vec::new();
    for (crate_name, renames) in &crates.workflow_renamed {
        let old = was.get(crate_name).unwrap_or(&empty);
        let named = crates.workflow_named.get(crate_name);
        let carried = renamed.get(crate_name);
        let mut by_old: BTreeMap<&str, &str> = BTreeMap::new();
        for (new, rename) in renames {
            let problem = if !named.is_some_and(|e| e.names.contains(new)) {
                Some("which WORKFLOW_NAMED doesn't hold: drop the entry")
            } else if !old.contains(new) || !edited {
                None
            } else if carried.is_some_and(|c| c.contains_key(new)) {
                Some("which main's list holds already: the rename has landed, so drop the entry")
            } else {
                Some("which main's list holds already, so it renames nothing: drop the entry")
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
