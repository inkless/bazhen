//! `Moved: <old target> › <old path> -> <new target> › <new path>`: a Rust test the base has, moved
//! to another crate or module with its source unchanged, isn't new. Each side is a test as falsify
//! prints one, or a module, which covers every new test below it whose path under the old module
//! names a base test. A moved test is still run at HEAD, and taken as moved only when it passes.

use std::collections::{BTreeMap, BTreeSet};

use proc_macro2::{LineColumn, TokenStream, TokenTree};
use syn::ext::IdentExt;
use syn::spanned::Spanned;
use syn::{Item, Meta, UseTree};

use crate::moved_targets::{Side, mentions_path};
use crate::nextest::RustTest;
use crate::test_code::starts_inside_literal;

const ARROW: &str = " -> ";
const IN_TARGET: &str = " › ";
const MOVED_FORM: &str = "Moved: <old target> › <old path> -> <new target> › <new path>";

/// A test or a module of a target: `<target> › <path>`, as falsify prints a Rust test.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    pub target: String,
    pub path: String,
}

/// A Rust test as falsify prints it: `<target> › <path>`.
#[must_use]
pub fn shown(test: &RustTest) -> String {
    format!("{}{IN_TARGET}{}", test.target, test.path)
}

impl Place {
    fn of(side: &str) -> Option<Self> {
        let (target, path) = side.trim().split_once(IN_TARGET)?;
        let ok = |s: &str| !s.is_empty() && !s.contains(char::is_whitespace);
        (ok(target) && ok(path)).then(|| Self {
            target: target.to_owned(),
            path: path.to_owned(),
        })
    }

    /// The rest of `test`'s path below this place: empty when it is the place, `::<rest>` when it
    /// is under it, `None` otherwise.
    fn below<'a>(&self, test: &'a RustTest) -> Option<&'a str> {
        if test.target != self.target {
            return None;
        }
        let rest = test.path.strip_prefix(&self.path)?;
        (rest.is_empty() || rest.starts_with("::")).then_some(rest)
    }
}

/// A `Moved:` line as written, and the places it names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MovedLine {
    pub line: String,
    pub from: Place,
    pub to: Place,
}

/// Each `Moved:` line of the branch's messages, once, in order, or why one can't be read.
///
/// # Errors
///
/// A line that isn't two places joined by ` -> `, said as falsify says it.
pub fn moved_lines(messages: &str) -> Result<Vec<MovedLine>, String> {
    let mut lines: Vec<MovedLine> = Vec::new();
    for written in messages.lines().filter_map(|l| l.strip_prefix("Moved: ")) {
        let written = written.trim_end();
        if lines.iter().any(|l| l.line == written) {
            continue;
        }
        let read = written
            .split_once(ARROW)
            .and_then(|(from, to)| Some((Place::of(from)?, Place::of(to)?)));
        let Some((from, to)) = read else {
            return Err(format!(
                "falsify: `Moved: {written}` isn't written as {MOVED_FORM}, each side a test or \
                 module as falsify prints a Rust test"
            ));
        };
        lines.push(MovedLine {
            line: written.to_owned(),
            from,
            to,
        });
    }
    Ok(lines)
}

/// A new test a `Moved:` line says is a base test.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Claim {
    pub line: String,
    pub from: RustTest,
    pub to: RustTest,
}

/// What the `Moved:` lines say of the branch's new tests, before their source is read.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Matched {
    /// Each new test a line says is one base test that HEAD no longer lists, each once.
    pub claims: Vec<Claim>,
    /// Each new test a line covers that isn't taken as moved, with the line and why.
    pub refused: Vec<(RustTest, String, String)>,
    /// Per line, how many new tests it covers that the default filter leaves out, which no run
    /// judges.
    pub left_out: BTreeMap<String, usize>,
}

fn counts(ids: &[String]) -> BTreeMap<&str, usize> {
    let mut n = BTreeMap::new();
    for id in ids {
        *n.entry(id.as_str()).or_default() += 1;
    }
    n
}

/// Which of `added`, the branch's new tests the runs judge, the `lines` say are a base test, given
/// the new tests the default filter leaves out, `left_out`, and the tests the base and HEAD list.
/// A line covers a left-out test as it covers any other, but only counts it.
///
/// # Errors
///
/// A line that covers no new test, or none whose old name the base lists, said as falsify says it.
pub fn matched(
    lines: &[MovedLine],
    (added, left_out): (&[RustTest], &[RustTest]),
    (at_base, at_head): (&[String], &[String]),
) -> Result<Matched, String> {
    let (base, head) = (counts(at_base), counts(at_head));
    let mut found = Matched::default();
    let mut pairs: Vec<Claim> = Vec::new();
    for MovedLine { line, from, to } in lines {
        let covered: Vec<(&RustTest, RustTest, bool)> = added
            .iter()
            .map(|t| (t, false))
            .chain(left_out.iter().map(|t| (t, true)))
            .filter_map(|(t, out)| {
                let rest = to.below(t)?;
                let old = RustTest {
                    target: from.target.clone(),
                    path: format!("{}{rest}", from.path),
                };
                Some((t, old, out))
            })
            .collect();
        if covered.is_empty() {
            return Err(format!(
                "falsify: `Moved: {line}` names no test the branch adds: {}{IN_TARGET}{} is no \
                 new test, nor a module of one",
                to.target, to.path
            ));
        }
        let listed: Vec<_> = covered
            .into_iter()
            .filter(|(_, old, _)| base.contains_key(old.key().as_str()))
            .collect();
        if listed.is_empty() {
            return Err(format!(
                "falsify: `Moved: {line}` names no test of the base's: {}{IN_TARGET}{} holds \
                 none of the tests it would move",
                from.target, from.path
            ));
        }
        for (t, old, out) in listed {
            if out {
                *found.left_out.entry(line.clone()).or_default() += 1;
                continue;
            }
            let key = old.key();
            if head.get(key.as_str()) >= base.get(key.as_str()) {
                found.refused.push((
                    t.clone(),
                    line.clone(),
                    format!(
                        "HEAD still has {}, so it was copied, not moved",
                        shown(&old)
                    ),
                ));
            } else {
                pairs.push(Claim {
                    line: line.clone(),
                    from: old,
                    to: t.clone(),
                });
            }
        }
    }
    let mut olds_of: BTreeMap<&RustTest, BTreeSet<&RustTest>> = BTreeMap::new();
    let mut news_of: BTreeMap<&RustTest, BTreeSet<&RustTest>> = BTreeMap::new();
    for c in &pairs {
        olds_of.entry(&c.to).or_default().insert(&c.from);
        news_of.entry(&c.from).or_default().insert(&c.to);
    }
    let mut taken: BTreeSet<&RustTest> = BTreeSet::new();
    for c in &pairs {
        if olds_of.get(&c.to).map_or(0, BTreeSet::len) > 1 {
            found.refused.push((
                c.to.clone(),
                c.line.clone(),
                "the Moved: lines name more than one base test it was".to_owned(),
            ));
        } else if news_of.get(&c.from).map_or(0, BTreeSet::len) > 1 {
            found.refused.push((
                c.to.clone(),
                c.line.clone(),
                format!(
                    "{} is named the old test of more than one test",
                    shown(&c.from)
                ),
            ));
        } else if taken.insert(&c.to) {
            found.claims.push(c.clone());
        }
    }
    Ok(found)
}

/// What the source checks read of either side: a file's text, `None` when the side has no such
/// file, and the folders of the workspace's crates.
pub struct Tree<'a> {
    pub text: &'a dyn Fn(Side, &str) -> Option<String>,
    pub crates: &'a dyn Fn(Side) -> Vec<String>,
}

impl std::fmt::Debug for Tree<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Tree").finish_non_exhaustive()
    }
}

/// Why `claim`'s test isn't its base test moved with its source unchanged, or `None` when it is:
/// its `fn` item, from its first attribute to its closing brace, is found once at each side by
/// its module path, and the two texts are the same byte for byte once the item's own indentation
/// is taken from the start of each of its lines that starts in code.
#[must_use]
pub fn source_refusal(claim: &Claim, tree: &Tree<'_>) -> Option<String> {
    let before = match item_text(tree, Side::Base, &claim.from) {
        Ok(text) => text,
        Err(why) => return Some(format!("at the base, {why}")),
    };
    let after = match item_text(tree, Side::Head, &claim.to) {
        Ok(text) => text,
        Err(why) => return Some(format!("at HEAD, {why}")),
    };
    (before != after).then(|| {
        format!(
            "its source isn't the base's {} byte for byte, apart from its indentation",
            shown(&claim.from)
        )
    })
}

/// The crate folder at `side` whose manifest names `package`, and its manifest.
fn crate_of(tree: &Tree<'_>, side: Side, package: &str) -> Option<(String, toml::Table)> {
    (tree.crates)(side).into_iter().find_map(|dir| {
        let manifest: toml::Table = (tree.text)(side, &format!("{dir}/Cargo.toml"))?
            .parse()
            .ok()?;
        let name = manifest.get("package")?.get("name")?.as_str()?;
        (name == package).then_some((dir, manifest))
    })
}

fn path_of(table: &toml::Value) -> Option<&str> {
    table.get("path").and_then(toml::Value::as_str)
}

/// The files a target's tests may be rooted at: a package's library and binaries, or an
/// integration test target's one file.
fn roots(tree: &Tree<'_>, side: Side, target: &str) -> Result<Vec<String>, String> {
    let (package, bin) = match target.split_once("::") {
        Some((package, bin)) => (package, Some(bin)),
        None => (target, None),
    };
    let (dir, manifest) = crate_of(tree, side, package)
        .ok_or_else(|| format!("no crate's manifest names the package {package}"))?;
    let Some(bin) = bin else {
        let lib = manifest
            .get("lib")
            .and_then(path_of)
            .unwrap_or("src/lib.rs");
        let mut roots = vec![format!("{dir}/{lib}"), format!("{dir}/src/main.rs")];
        let bins = manifest.get("bin").and_then(toml::Value::as_array);
        roots.extend(
            bins.into_iter()
                .flatten()
                .filter_map(path_of)
                .map(|p| format!("{dir}/{p}")),
        );
        roots.dedup();
        return Ok(roots);
    };
    let package_table = manifest.get("package");
    if manifest.contains_key("test") || package_table.is_some_and(|p| p.get("autotests").is_some())
    {
        return Err(format!(
            "{dir}/Cargo.toml declares its test targets, which falsify doesn't follow"
        ));
    }
    Ok(vec![
        format!("{dir}/tests/{bin}.rs"),
        format!("{dir}/tests/{bin}/main.rs"),
    ])
}

/// What the source of a target says of a test's `fn` item.
enum Found {
    /// The item's text.
    Item(String),
    /// It isn't written out where its path says, but something there may make it: what.
    MayBeMade(String),
    Nowhere,
}

/// Whether a side's source has a test.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Written {
    Here,
    Nowhere,
    /// The source alone can't tell, and why.
    CantTell(String),
}

/// Whether `test` is written out in its target's source at `side`. Where a macro may make it, or
/// its modules can't be followed, that can't be told: only a test no source could make is nowhere.
#[must_use]
pub fn written(tree: &Tree<'_>, side: Side, test: &RustTest) -> Written {
    let founds = match founds(tree, side, test) {
        Ok(founds) => founds,
        Err(why) => return Written::CantTell(why),
    };
    let mut made = None;
    for (_, found) in founds {
        match found {
            Found::Item(_) => return Written::Here,
            Found::MayBeMade(why) => made = Some(why),
            Found::Nowhere => {}
        }
    }
    made.map_or(Written::Nowhere, Written::CantTell)
}

/// Whether the `fn` `test` names at `side` has a test attribute, as `#[test]` or `#[tokio::test]`.
#[must_use]
pub fn is_test(tree: &Tree<'_>, side: Side, test: &RustTest) -> bool {
    item_text(tree, side, test).is_ok_and(|text| {
        syn::parse_str::<syn::ItemFn>(&text).is_ok_and(|item| {
            item.attrs.iter().any(|a| {
                a.path()
                    .segments
                    .last()
                    .is_some_and(|last| last.ident == "test")
            })
        })
    })
}

/// What each root of `test`'s target says of it at `side`.
fn founds(tree: &Tree<'_>, side: Side, test: &RustTest) -> Result<Vec<(String, Found)>, String> {
    let segments: Vec<&str> = test.path.split("::").collect();
    let mut out = Vec::new();
    for root in roots(tree, side, &test.target)? {
        let Some(source) = (tree.text)(side, &root) else {
            continue;
        };
        let dir = root.rsplit_once('/').map_or("", |(d, _)| d).to_owned();
        let found = in_file(tree, side, (&root, &source), &dir, &segments)?;
        out.push((root, found));
    }
    Ok(out)
}

/// The text of `test`'s `fn` item at `side`, or why it can't be read.
fn item_text(tree: &Tree<'_>, side: Side, test: &RustTest) -> Result<String, String> {
    let items: Vec<String> = founds(tree, side, test)?
        .into_iter()
        .filter_map(|(_, found)| match found {
            Found::Item(item) => Some(item),
            Found::MayBeMade(_) | Found::Nowhere => None,
        })
        .collect();
    match items.as_slice() {
        [item] => Ok(item.clone()),
        [] => Err(format!(
            "no fn item {} is written out in {}'s source; falsify doesn't read a test a macro \
             makes",
            test.path, test.target
        )),
        _ => Err(format!(
            "{} is found under more than one of {}'s roots",
            test.path, test.target
        )),
    }
}

/// What `items`, the items of a module of `file`, may make a test named `name` with, when none of
/// them is it: a macro run there, or a `fn` of that name an attribute turns into a module of cases.
fn may_make(file: &str, items: &[Item], name: &str) -> Found {
    if items
        .iter()
        .any(|i| matches!(i, Item::Fn(f) if f.sig.ident == name))
    {
        return Found::MayBeMade(format!(
            "an attribute of {file}'s fn {name} may make its cases"
        ));
    }
    if items
        .iter()
        .any(|i| matches!(i, Item::Macro(m) if m.ident.is_none()))
    {
        return Found::MayBeMade(format!("a macro {file} runs may make it"));
    }
    Found::Nowhere
}

/// The text of the `fn` item `segments` names, in the file `file`, whose modules declared out of
/// line live in `dir`.
fn in_file(
    tree: &Tree<'_>,
    side: Side,
    (file, source): (&str, &str),
    dir: &str,
    segments: &[&str],
) -> Result<Found, String> {
    let parsed = syn::parse_file(source).map_err(|e| format!("{file} doesn't parse: {e}"))?;
    in_items(tree, side, (file, source), &parsed.items, dir, segments)
}

/// [`in_module`], refused at HEAD when the test is found below a module whose items may stand in
/// for an assertion of the standard library's: a moved test that passes there may assert nothing.
fn in_items(
    tree: &Tree<'_>,
    side: Side,
    (file, source): (&str, &str),
    items: &[Item],
    dir: &str,
    segments: &[&str],
) -> Result<Found, String> {
    let found = in_module(tree, side, (file, source), items, dir, segments)?;
    if matches!(found, Found::Item(_))
        && side == Side::Head
        && let Some(what) = shadowing(items)
    {
        return Err(format!(
            "{file} {what}, which may stand in for a check of the test's"
        ));
    }
    Ok(found)
}

/// The standard library's macros a test checks with, by the start of their names and by their
/// names: a stand-in for one may let a test pass that checks nothing.
const CHECK_PREFIXES: [&str; 2] = ["assert", "debug_assert"];
const CHECKS: [&str; 4] = ["panic", "unreachable", "todo", "unimplemented"];

fn names_a_check(name: &str) -> bool {
    CHECK_PREFIXES.iter().any(|p| name.starts_with(p)) || CHECKS.contains(&name)
}

/// What one of `items` brings into scope that may stand in for a check: a `macro_rules!` or a
/// `use` binding a check's name, raw or not, or the macros `#[macro_use]` takes from a crate or a
/// module, under `cfg_attr` too. A glob import isn't read: a stand-in it brought would be
/// ambiguous with the prelude's, which doesn't compile.
fn shadowing(items: &[Item]) -> Option<String> {
    items.iter().find_map(|item| match item {
        Item::Macro(m) if m.mac.path.is_ident("macro_rules") => m
            .ident
            .as_ref()
            .map(|i| i.unraw().to_string())
            .filter(|n| names_a_check(n))
            .map(|n| format!("defines the macro {n}")),
        Item::Use(u) => use_names(&u.tree)
            .into_iter()
            .find(|n| names_a_check(n))
            .map(|n| format!("imports {n}")),
        Item::ExternCrate(e) if takes_macros(&e.attrs) => {
            Some(format!("takes the macros of {} with #[macro_use]", e.ident))
        }
        Item::Mod(m) if takes_macros(&m.attrs) => Some(format!(
            "takes the macros of its module {} with #[macro_use]",
            m.ident
        )),
        _ => None,
    })
}

/// Whether one of `attributes` is `macro_use`, or a `cfg_attr` naming it anywhere in it.
fn takes_macros(attributes: &[syn::Attribute]) -> bool {
    attributes.iter().any(|a| match &a.meta {
        Meta::List(m) if m.path.is_ident("cfg_attr") => mentions_macro_use(m.tokens.clone()),
        meta => meta
            .path()
            .get_ident()
            .is_some_and(|i| i.unraw() == "macro_use"),
    })
}

fn mentions_macro_use(tokens: TokenStream) -> bool {
    tokens.into_iter().any(|token| match token {
        TokenTree::Ident(word) => word.unraw() == "macro_use",
        TokenTree::Group(group) => mentions_macro_use(group.stream()),
        TokenTree::Punct(_) | TokenTree::Literal(_) => false,
    })
}

/// The names a `use` binds where it is, unraw'd, a rename's new name included, globs left out.
fn use_names(tree: &UseTree) -> Vec<String> {
    match tree {
        UseTree::Path(p) => use_names(&p.tree),
        UseTree::Name(n) => vec![n.ident.unraw().to_string()],
        UseTree::Rename(r) => vec![r.rename.unraw().to_string()],
        UseTree::Glob(_) => Vec::new(),
        UseTree::Group(g) => g.items.iter().flat_map(use_names).collect(),
    }
}

fn in_module(
    tree: &Tree<'_>,
    side: Side,
    (file, source): (&str, &str),
    items: &[Item],
    dir: &str,
    segments: &[&str],
) -> Result<Found, String> {
    let [name, rest @ ..] = segments else {
        return Ok(Found::Nowhere);
    };
    if rest.is_empty() {
        let fns: Vec<&syn::ItemFn> = items
            .iter()
            .filter_map(|i| match i {
                Item::Fn(f) if f.sig.ident == name => Some(f),
                _ => None,
            })
            .collect();
        return match fns.as_slice() {
            [] => Ok(may_make(file, items, name)),
            [one] => {
                let span = one.span();
                spanned_text(source, span.start(), span.end())
                    .map(Found::Item)
                    .ok_or_else(|| format!("{file} can't be cut at {name}'s span"))
            }
            many => Err(format!("{file} has {} fns {name}", many.len())),
        };
    }
    let mods: Vec<&syn::ItemMod> = items
        .iter()
        .filter_map(|i| match i {
            Item::Mod(m) if m.ident == name => Some(m),
            _ => None,
        })
        .collect();
    let [module] = mods.as_slice() else {
        return if mods.is_empty() {
            Ok(may_make(file, items, name))
        } else {
            Err(format!("{file} has {} modules {name}", mods.len()))
        };
    };
    if module.attrs.iter().any(names_path) {
        return Err(format!(
            "{file}'s module {name} has a path attribute, which falsify doesn't follow"
        ));
    }
    let below = format!("{dir}/{name}");
    if let Some((_, inner)) = &module.content {
        return in_items(tree, side, (file, source), inner, &below, rest);
    }
    let candidates = [format!("{dir}/{name}.rs"), format!("{dir}/{name}/mod.rs")];
    let read: Vec<(&String, String)> = candidates
        .iter()
        .filter_map(|p| Some((p, (tree.text)(side, p)?)))
        .collect();
    match read.as_slice() {
        [(path, text)] => in_file(tree, side, (path, text), &below, rest),
        [] => Ok(Found::Nowhere),
        _ => Err(format!(
            "both {} and {} exist",
            candidates[0], candidates[1]
        )),
    }
}

/// Whether an attribute is `path`, or a `cfg_attr` naming `path` anywhere in it.
fn names_path(attribute: &syn::Attribute) -> bool {
    match &attribute.meta {
        Meta::NameValue(m) => m.path.is_ident("path"),
        Meta::List(m) => m.path.is_ident("cfg_attr") && mentions_path(m.tokens.clone()),
        Meta::Path(p) => p.is_ident("path"),
    }
}

/// The text of `source` from `start` to `end`, with the indentation of `start`'s line taken from
/// each later line that starts in code and holds it.
fn spanned_text(source: &str, start: LineColumn, end: LineColumn) -> Option<String> {
    let lines: Vec<&str> = source.split('\n').collect();
    let at = |line: &str, column: usize| {
        line.char_indices()
            .nth(column)
            .map_or(Some(line.len()), |(i, _)| Some(i))
    };
    let first = *lines.get(start.line.checked_sub(1)?)?;
    let from = at(first, start.column)?;
    let lead = first.get(..from)?;
    let indent = if lead.chars().all(|c| c == ' ' || c == '\t') {
        lead
    } else {
        ""
    };
    let raw: Vec<&str> = lines.get(start.line - 1..end.line)?.to_vec();
    let last = raw.len() - 1;
    let mut cut: Vec<&str> = Vec::with_capacity(raw.len());
    for (i, line) in raw.iter().enumerate() {
        let line = if i == last {
            line.get(..at(line, end.column)?)?
        } else {
            line
        };
        cut.push(if i == 0 { line.get(from..)? } else { line });
    }
    let text = cut.join("\n");
    let inside = starts_inside_literal(&text);
    Some(
        text.split('\n')
            .enumerate()
            .map(|(i, line)| {
                if i > 0 && !inside.get(i).copied().unwrap_or(true) {
                    line.strip_prefix(indent).unwrap_or(line)
                } else {
                    line
                }
            })
            .collect::<Vec<_>>()
            .join("\n"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(target: &str, path: &str) -> RustTest {
        RustTest {
            target: target.to_owned(),
            path: path.to_owned(),
        }
    }

    fn ids(tests: &[&str]) -> Vec<String> {
        tests.iter().map(|s| (*s).to_owned()).collect()
    }

    fn claim(from: RustTest, to: RustTest) -> Claim {
        Claim {
            line: String::new(),
            from,
            to,
        }
    }

    /// Two sides of a branch, each its files and their text.
    struct Sides {
        base: BTreeMap<String, String>,
        head: BTreeMap<String, String>,
    }

    impl Sides {
        fn new(base: &[(&str, &str)], head: &[(&str, &str)]) -> Self {
            let side = |files: &[(&str, &str)]| {
                files
                    .iter()
                    .map(|(p, t)| ((*p).to_owned(), (*t).to_owned()))
                    .collect()
            };
            Self {
                base: side(base),
                head: side(head),
            }
        }

        fn side(&self, side: Side) -> &BTreeMap<String, String> {
            if side == Side::Base {
                &self.base
            } else {
                &self.head
            }
        }

        fn refusal(&self, from: RustTest, to: RustTest) -> Option<String> {
            let text = |side, path: &str| self.side(side).get(path).cloned();
            let crates = |side| {
                self.side(side)
                    .keys()
                    .filter_map(|p| p.strip_suffix("/Cargo.toml"))
                    .map(str::to_owned)
                    .collect()
            };
            source_refusal(
                &claim(from, to),
                &Tree {
                    text: &text,
                    crates: &crates,
                },
            )
        }
    }

    const STORE: (&str, &str) = ("crates/store/Cargo.toml", "[package]\nname = \"store\"\n");
    const WORK: (&str, &str) = ("crates/work/Cargo.toml", "[package]\nname = \"work\"\n");

    const STORE_LIB: &str = "pub mod rows;\n";
    const ROWS: &str = "pub fn read() -> u8 {\n    1\n}\n\n#[cfg(test)]\nmod tests {\n    use super::*;\n\n    /// Reads one.\n    #[test]\n    fn reads_back() {\n        let s = \"a\n  b\";\n        assert_eq!(read(), 1);\n    }\n}\n";

    #[test]
    fn says_a_test_is_written_nowhere_only_when_no_macro_there_could_make_it() {
        let lib = "mod rows;\n#[rstest]\n#[case(1)]\nfn cases(#[case] n: u8) {}\nmacro_rules! m {\n    () => {};\n}\n";
        let made = "proptest::proptest! {\n    #[test]\n    fn any(x in 0..1u8) {}\n}\n";
        let rows = format!("{ROWS}\nmod properties {{\n{made}}}\n");
        let files = BTreeMap::from([
            ("crates/store/Cargo.toml", STORE.1),
            ("crates/store/src/lib.rs", lib),
            ("crates/store/src/rows.rs", rows.as_str()),
        ]);
        let tree = Tree {
            text: &|_, path| files.get(path).map(|s| (*s).to_owned()),
            crates: &|_| vec!["crates/store".to_owned()],
        };
        let cant_tell = |why: &str| Written::CantTell(why.to_owned());
        let runs_macro = "a macro crates/store/src/rows.rs runs may make it";
        for (path, expected) in [
            ("rows::tests::reads_back", Written::Here),
            ("rows::tests::reads_twice", Written::Nowhere),
            ("rows::gone::reads_back", Written::Nowhere),
            ("absent", Written::Nowhere),
            ("rows::properties::any", cant_tell(runs_macro)),
            (
                "cases::case_1",
                cant_tell("an attribute of crates/store/src/lib.rs's fn cases may make its cases"),
            ),
        ] {
            assert_eq!(
                written(&tree, Side::Head, &t("store", path)),
                expected,
                "{path}"
            );
        }
    }

    #[test]
    fn reads_each_moved_line_once_and_refuses_one_that_isn_t_two_places() {
        let messages = "x\n\nMoved: a › m::tests -> b › n::tests  \nMoved: a › m::tests -> b › n::tests\nMoved: a › m::t::x -> b::rail › t::x\n";
        assert_eq!(
            moved_lines(messages).map(|ls| ls.into_iter().map(|l| l.line).collect::<Vec<_>>()),
            Ok(ids(&[
                "a › m::tests -> b › n::tests",
                "a › m::t::x -> b::rail › t::x"
            ]))
        );
        for bad in [
            "Moved: a › m::x b › n::x",
            "Moved: a m::x -> b n::x",
            "Moved: m::x -> b › n::x",
            "Moved: a › m::x -> b › ",
        ] {
            assert!(
                moved_lines(bad).is_err_and(|e| e.contains(MOVED_FORM)),
                "{bad} was read"
            );
        }
    }

    #[test]
    fn takes_a_test_or_each_new_test_under_a_module_and_refuses_a_copy_or_a_test_claimed_twice() {
        let lines = moved_lines(
            "Moved: store › rows::tests -> work › rows::tests\n\
             Moved: store › kept::tests::a -> work › kept::tests::a\n\
             Moved: store › twin::x -> work › one::x\n\
             Moved: store › twin::x -> work › two::x\n",
        )
        .unwrap_or_default();
        let added = [
            t("work", "rows::tests::reads_back"),
            t("work", "rows::tests::writes"),
            t("work", "rows::tests_more::other"),
            t("work", "kept::tests::a"),
            t("work", "one::x"),
            t("work", "two::x"),
        ];
        let at_base = ids(&[
            "store rows::tests::reads_back",
            "store rows::tests::writes",
            "store rows::tests_more::other",
            "store kept::tests::a",
            "store twin::x",
        ]);
        let at_head = ids(&["store kept::tests::a"]);
        let found = matched(&lines, (&added, &[]), (&at_base, &at_head));
        assert_eq!(
            found.map(|m| (
                m.claims
                    .iter()
                    .map(|c| (c.from.key(), c.to.key()))
                    .collect::<Vec<_>>(),
                m.refused
                    .iter()
                    .map(|(t, _, why)| (t.key(), why.clone()))
                    .collect::<Vec<_>>()
            )),
            Ok((
                vec![
                    (
                        "store rows::tests::reads_back".to_owned(),
                        "work rows::tests::reads_back".to_owned()
                    ),
                    (
                        "store rows::tests::writes".to_owned(),
                        "work rows::tests::writes".to_owned()
                    ),
                ],
                vec![
                    (
                        "work kept::tests::a".to_owned(),
                        "HEAD still has store › kept::tests::a, so it was copied, not moved"
                            .to_owned()
                    ),
                    (
                        "work one::x".to_owned(),
                        "store › twin::x is named the old test of more than one test".to_owned()
                    ),
                    (
                        "work two::x".to_owned(),
                        "store › twin::x is named the old test of more than one test".to_owned()
                    ),
                ]
            ))
        );
    }

    #[test]
    fn fails_a_line_that_names_no_new_test_or_no_test_of_the_base_s() {
        let added = [t("work", "rows::tests::reads_back")];
        let at_base = ids(&["store rows::tests::reads_back"]);
        let run = |line: &str| {
            matched(
                &moved_lines(line).unwrap_or_default(),
                (&added, &[]),
                (&at_base, &[]),
            )
            .map(|m| m.claims.len())
        };
        assert_eq!(
            [
                run("Moved: store › rows::tests -> work › rows::tests"),
                run("Moved: store › rows::tests -> work › rows::test"),
                run("Moved: store › rows::tests -> other › rows::tests"),
                run("Moved: store › gone::tests -> work › rows::tests"),
            ],
            [
                Ok(1),
                Err("falsify: `Moved: store › rows::tests -> work › rows::test` names no test the \
                     branch adds: work › rows::test is no new test, nor a module of one"
                    .to_owned()),
                Err("falsify: `Moved: store › rows::tests -> other › rows::tests` names no test the \
                     branch adds: other › rows::tests is no new test, nor a module of one"
                    .to_owned()),
                Err("falsify: `Moved: store › gone::tests -> work › rows::tests` names no test of \
                     the base's: store › gone::tests holds none of the tests it would move"
                    .to_owned()),
            ]
        );
    }

    #[test]
    fn takes_a_test_moved_unchanged_to_another_crate_file_and_depth() {
        let base = [
            STORE,
            ("crates/store/src/lib.rs", STORE_LIB),
            ("crates/store/src/rows.rs", ROWS),
        ];
        let tests_at_top = "use store::rows::read;\n\n/// Reads one.\n#[test]\nfn reads_back() {\n    let s = \"a\n  b\";\n    assert_eq!(read(), 1);\n}\n";
        let heads = [
            vec![
                WORK,
                ("crates/work/src/lib.rs", "mod moved;\n"),
                ("crates/work/src/moved/mod.rs", ROWS),
            ],
            vec![
                WORK,
                ("crates/work/tests/rail/main.rs", "mod moved;\n"),
                ("crates/work/tests/rail/moved.rs", tests_at_top),
            ],
        ];
        let tos = [
            t("work", "moved::tests::reads_back"),
            t("work::rail", "moved::reads_back"),
        ];
        for (head, to) in heads.iter().zip(tos) {
            let sides = Sides::new(&base, head);
            assert_eq!(
                sides.refusal(t("store", "rows::tests::reads_back"), to.clone()),
                None,
                "{to:?}"
            );
        }
    }

    #[test]
    fn refuses_a_moved_test_whose_source_changed_anywhere_but_its_own_indentation() {
        let base = [
            STORE,
            ("crates/store/src/lib.rs", STORE_LIB),
            ("crates/store/src/rows.rs", ROWS),
        ];
        let changed = |from: &str, to: &str| ROWS.replacen(from, to, 1);
        let refuse = |rows: &str| {
            Sides::new(
                &base,
                &[
                    WORK,
                    ("crates/work/src/lib.rs", STORE_LIB),
                    ("crates/work/src/rows.rs", rows),
                ],
            )
            .refusal(
                t("store", "rows::tests::reads_back"),
                t("work", "rows::tests::reads_back"),
            )
        };
        let why = Some(
            "its source isn't the base's store › rows::tests::reads_back byte for byte, apart from \
             its indentation"
                .to_owned(),
        );
        assert_eq!(refuse(ROWS), None);
        for rows in [
            changed("read(), 1", "read(), 2"),
            changed("read(), 1", "read(),  1"),
            changed("Reads one.", "Reads 1."),
            changed("\n  b\"", "\n b\""),
            changed("    #[test]\n", "    #[test]\n    #[ignore]\n"),
            changed("assert_eq!(read(), 1);\n", "assert_eq!(read(), 1);\r\n"),
        ] {
            assert_eq!(refuse(&rows), why, "{rows}");
        }
    }

    #[test]
    fn refuses_a_moved_test_it_can_t_find_written_out_once() {
        let base = [
            STORE,
            ("crates/store/src/lib.rs", STORE_LIB),
            ("crates/store/src/rows.rs", ROWS),
        ];
        let from = || t("store", "rows::tests::reads_back");
        let refuse = |lib: &str, files: &[(&str, &str)]| {
            let mut head = vec![WORK, ("crates/work/src/lib.rs", lib)];
            head.extend_from_slice(files);
            Sides::new(&base, &head).refusal(from(), t("work", "rows::tests::reads_back"))
        };
        let in_macro = "mod tests {\n    proptest::proptest! {\n        #[test]\n        fn reads_back(x in 0..1u8) {}\n    }\n}\n";
        assert_eq!(
            [
                refuse("#[path = \"other.rs\"]\nmod rows;\n", &[("crates/work/src/other.rs", ROWS)]),
                refuse("#[cfg_attr(unix, path = \"other.rs\")]\nmod rows;\n", &[("crates/work/src/rows.rs", ROWS)]),
                refuse("mod rows;\n", &[("crates/work/src/rows.rs", in_macro)]),
                refuse("mod rows;\n", &[("crates/work/src/rows.rs", "fn (")]),
                refuse("mod rows;\n", &[("crates/work/src/rows.rs", ROWS), ("crates/work/src/rows/mod.rs", ROWS)]),
                refuse("mod rows;\n", &[("crates/work/src/rows.rs", ROWS), ("crates/work/src/main.rs", "mod rows;\n")]),
                Sides::new(&[STORE], &base).refusal(from(), from()),
            ]
            .map(Option::unwrap_or_default),
            [
                "at HEAD, crates/work/src/lib.rs's module rows has a path attribute, which falsify doesn't follow".to_owned(),
                "at HEAD, crates/work/src/lib.rs's module rows has a path attribute, which falsify doesn't follow".to_owned(),
                "at HEAD, no fn item rows::tests::reads_back is written out in work's source; falsify doesn't read a test a macro makes".to_owned(),
                "at HEAD, crates/work/src/rows.rs doesn't parse: cannot parse string into token stream".to_owned(),
                "at HEAD, both crates/work/src/rows.rs and crates/work/src/rows/mod.rs exist".to_owned(),
                "at HEAD, rows::tests::reads_back is found under more than one of work's roots".to_owned(),
                "at the base, no fn item rows::tests::reads_back is written out in store's source; falsify doesn't read a test a macro makes".to_owned(),
            ]
        );
    }

    #[test]
    fn counts_a_covered_test_the_default_filter_leaves_out_without_taking_it() {
        let lines =
            moved_lines("Moved: store › rows::tests -> work › rows::tests\n").unwrap_or_default();
        let at_base = ids(&["store rows::tests::fast", "store rows::tests::slow"]);
        let (fast, slow) = (
            t("work", "rows::tests::fast"),
            t("work", "rows::tests::slow"),
        );
        let run = |added: &[RustTest]| {
            matched(
                &lines,
                (added, std::slice::from_ref(&slow)),
                (&at_base, &[]),
            )
            .map(|m| {
                (
                    m.claims.iter().map(|c| c.to.key()).collect::<Vec<_>>(),
                    m.left_out.into_iter().collect::<Vec<_>>(),
                )
            })
        };
        let line = "store › rows::tests -> work › rows::tests".to_owned();
        assert_eq!(
            [run(std::slice::from_ref(&fast)), run(&[])],
            [
                Ok((vec![fast.key()], vec![(line.clone(), 1)])),
                Ok((Vec::new(), vec![(line, 1)])),
            ]
        );
    }

    const LIB: &str = "lib.rs";
    const IN_ROWS: &str = "rows.rs";
    const MACRO_USE_OTHER: &str = "takes the macros of other with #[macro_use]";
    const MACRO_USE_CHECKS: &str = "takes the macros of its module checks with #[macro_use]";

    /// A library, a line put in `rows`' test module (none when empty), and the file the refusal
    /// names and what it says that file brings in, if it is refused.
    type StandIn = (
        &'static str,
        &'static str,
        Option<(&'static str, &'static str)>,
    );

    const STAND_INS: [StandIn; 16] = [
        (STORE_LIB, "", None),
        (STORE_LIB, "use other::assert_eq as check;", None),
        (STORE_LIB, "use other::{panicky, todos};", None),
        (
            STORE_LIB,
            "use other::check as assert_eq;",
            Some((IN_ROWS, "imports assert_eq")),
        ),
        (
            STORE_LIB,
            "use other::check as r#assert_eq;",
            Some((IN_ROWS, "imports assert_eq")),
        ),
        (
            STORE_LIB,
            "macro_rules! assert_eq { ($($t:tt)*) => {}; }",
            Some((IN_ROWS, "defines the macro assert_eq")),
        ),
        (
            STORE_LIB,
            "macro_rules! r#assert_eq { ($($t:tt)*) => {}; }",
            Some((IN_ROWS, "defines the macro assert_eq")),
        ),
        (
            STORE_LIB,
            "macro_rules! panic { ($($t:tt)*) => {}; }",
            Some((IN_ROWS, "defines the macro panic")),
        ),
        (
            STORE_LIB,
            "use other::debug_assert_ne;",
            Some((IN_ROWS, "imports debug_assert_ne")),
        ),
        (
            STORE_LIB,
            "use other::{unreachable, todo};",
            Some((IN_ROWS, "imports unreachable")),
        ),
        (
            STORE_LIB,
            "use other::nothing as unimplemented;",
            Some((IN_ROWS, "imports unimplemented")),
        ),
        (
            "use other::{x, y::assert_ne};\npub mod rows;\n",
            "",
            Some((LIB, "imports assert_ne")),
        ),
        (
            "#[macro_use]\nextern crate other;\npub mod rows;\n",
            "",
            Some((LIB, MACRO_USE_OTHER)),
        ),
        (
            "#[cfg_attr(unix, macro_use)]\nextern crate other;\npub mod rows;\n",
            "",
            Some((LIB, MACRO_USE_OTHER)),
        ),
        (
            "#[macro_use]\nmod checks;\npub mod rows;\n",
            "",
            Some((LIB, MACRO_USE_CHECKS)),
        ),
        (
            "#[cfg_attr(all(), macro_use)]\nmod checks;\npub mod rows;\n",
            "",
            Some((LIB, MACRO_USE_CHECKS)),
        ),
    ];

    #[test]
    fn refuses_a_test_moved_below_a_module_that_may_stand_in_for_a_check() {
        let base = [
            STORE,
            ("crates/store/src/lib.rs", STORE_LIB),
            ("crates/store/src/rows.rs", ROWS),
        ];
        let refuse = |lib: &str, rows: &str| {
            Sides::new(
                &base,
                &[
                    WORK,
                    ("crates/work/src/lib.rs", lib),
                    ("crates/work/src/rows.rs", rows),
                    (
                        "crates/work/src/main.rs",
                        "macro_rules! assert_eq {\n    ($($t:tt)*) => {};\n}\n",
                    ),
                ],
            )
            .refusal(
                t("store", "rows::tests::reads_back"),
                t("work", "rows::tests::reads_back"),
            )
        };
        let (got, want): (Vec<_>, Vec<_>) = STAND_INS
            .iter()
            .map(|(lib, line, why)| {
                let rows = if line.is_empty() {
                    ROWS.to_owned()
                } else {
                    ROWS.replacen(
                        "    use super::*;\n",
                        &format!("    use super::*;\n    {line}\n"),
                        1,
                    )
                };
                let want = why.map(|(file, what)| {
                    format!(
                        "at HEAD, crates/work/src/{file} {what}, which may stand in for a check \
                         of the test's"
                    )
                });
                (refuse(lib, &rows), want)
            })
            .unzip();
        assert_eq!(got, want);
    }
}
