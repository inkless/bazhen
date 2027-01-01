//! The migrations of the store and of each layer, the code outside the daemon's core that joins
//! it with migrations of its own, run after the core's. A database runs each migration it hasn't
//! recorded by name, so the names are the contract: a migration changed after it shipped forks the
//! schema of every database that ran it from new ones. So in each of `HOMES`, each shipped
//! migration, its SQL and the code it runs are held to what they were at the branch's merge base
//! with main, and the migrations file may hold nothing that could have Rust compile it other than
//! as this rule reads it. Their tests are held as append-only: each store migration past the store
//! golden, and each layer migration, adds its upgrade test there, and a shipped test never changes,
//! but for the body of one in `REOPENED`, until the migration that made it impossible ships.
//! A layer's file is narrower than the store's: it takes `Migration` from `bazhen_store`, defines
//! `MIGRATIONS` alone, and writes each entry out whole, with no code to run. No product code but
//! the store's and those files builds or renames a `Migration`, so a migration can't ship from a
//! crate `HOMES` doesn't list, or from a layer's other files.

use std::collections::BTreeSet;

use proc_macro2::{Delimiter, Spacing, TokenStream, TokenTree};
use quote::ToTokens as _;
use syn::ext::IdentExt as _;
use syn::visit::Visit;

use crate::finding::Finding;
use crate::history::{Change, changes};
use crate::product::Product;
use crate::rust_source::{Source, Sources, is, line};
use crate::tree::Tree;

/// A crate whose migrations this rule holds: `src/migrations.rs` lists them, each with its SQL in
/// `src/migrations/`, and `src/migrations/tests.rs` holds their tests.
#[derive(Debug, Clone, Copy)]
struct Home {
    /// The crate's directory.
    krate: &'static str,
    kind: Kind,
    /// Its shipped tests whose body may differ from main's.
    reopened: &'static [Reopened],
}

/// A shipped test a later migration made impossible as it was written, as one that opens a store
/// through every migration to look at what an early one left. Until that migration is on main the
/// branch may change the test's body, to open the store through the migration the test is about;
/// then main's test is the changed one, held token for token as any other, so an entry left here
/// lets nothing through.
#[derive(Debug, Clone, Copy)]
struct Reopened {
    test: &'static str,
    /// The migration that made it impossible.
    by: &'static str,
    /// What of the test that migration broke.
    why: &'static str,
}

/// Where a line of `REOPENED` is written.
const REOPENED_FILE: &str = "crates/bazhen-standards/src/migrations.rs";

/// The store's shipped tests whose body may differ from main's. A line here goes to the reviewer.
const REOPENED: &[Reopened] = &[
    Reopened {
        test: "keeps_who_confirmed_a_program_as_the_device_was_named_then",
        by: "2026-12-27-device-keys",
        why: "it writes a device's token_hash and secure, columns that migration drops",
    },
    Reopened {
        test: "keeps_where_each_device_paired_from_and_no_notice_of_a_pairing",
        by: "2026-12-27-device-keys",
        why: "it expects devices paired by a cookie not to be revoked, as that migration does",
    },
    Reopened {
        test: "revokes_the_browsers_paired_by_a_cookie_and_keeps_what_points_to_them",
        by: "2026-12-28-device-here-dropped",
        why: "it reads a device's here, a column that migration drops",
    },
    Reopened {
        test: "keeps_every_device_from_before_other_computers_with_no_apps_id",
        by: "2026-12-28-device-here-dropped",
        why: "it reads a device's here, a column that migration drops",
    },
    Reopened {
        test: "finds_the_latest_closed_items_by_an_index_not_by_reading_every_item",
        by: "2026-12-28-agent-remote",
        why: "it plans the query Needs you asks now, which reads the column that migration adds",
    },
    Reopened {
        test: "keeps_every_computer_the_human_connected_as_it_was_before_an_entry_kept_the_one_before",
        by: "2026-12-28-computer-links-by-id",
        why: "it reads the links config.toml named, which that migration drops",
    },
    Reopened {
        test: "switches_off_an_approver_left_on_from_before_and_forgets_its_script",
        by: "2026-12-29-programs-dropped",
        why: "it reads what was confirmed of programs, a table that migration drops",
    },
    Reopened {
        test: "forgets_what_was_confirmed_of_answers_toml_and_no_program",
        by: "2026-12-29-programs-dropped",
        why: "it reads what was confirmed of programs, a table that migration drops",
    },
    Reopened {
        test: "labels_each_agent_with_the_role_it_was_launched_in_unless_it_has_that_label",
        by: "2027-01-01-agent-preset-label",
        why: "it checks the role label before that migration changes its key to preset",
    },
    Reopened {
        test: "keeps_each_agents_role_as_its_label_and_its_prompt_once_the_core_drops_its_own",
        by: "2027-01-01-agent-preset-label",
        why: "it checks the role label before that migration changes its key to preset",
    },
];

/// Where a home's `Migration` is defined, and so what its migrations file may hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// The store, which defines `Migration` and `sql`, and lists the names the runner that
    /// numbered them knew.
    Store,
    /// A layer, which takes `Migration` from `bazhen_store` and writes each entry out whole, with
    /// no code to run, and has an upgrade test for each.
    Layer,
}

/// The store, whose migrations the core runs.
const STORE: Home = Home {
    krate: "crates/bazhen-store",
    kind: Kind::Store,
    reopened: REOPENED,
};

/// The work layer's shipped tests whose body may differ from main's. A line here goes to the
/// reviewer.
const WORK_REOPENED: &[Reopened] = &[Reopened {
    test: "lets_an_assignment_have_no_preset_and_keeps_every_row_key_and_index",
    by: "2026-12-27-notebook-opened",
    why: "it opens the store through every migration and holds the whole schema to what it was, \
          to which that migration adds a table",
}];

/// The work layer, whose migrations run after the store's.
const WORK: Home = Home {
    reopened: WORK_REOPENED,
    ..Home::layer("crates/bazhen-work")
};

/// Every home of migrations this rule holds: the store's, then each layer's. A layer joins with a
/// line here, which goes to the reviewer.
const HOMES: &[Home] = &[STORE, WORK];

impl Home {
    /// The layer whose crate is `krate`.
    const fn layer(krate: &'static str) -> Self {
        Self {
            krate,
            kind: Kind::Layer,
            reopened: &[],
        }
    }

    /// The file that lists the migrations.
    fn file(self) -> String {
        format!("{}/src/migrations.rs", self.krate)
    }

    /// The directory of the migrations' SQL files and their tests.
    fn dir(self) -> String {
        format!("{}/src/migrations", self.krate)
    }

    /// The migrations' tests, append-only.
    fn tests(self) -> String {
        format!("{}/src/migrations/tests.rs", self.krate)
    }

    /// Whose migrations the file lists, as a finding names them.
    const fn whose(self) -> &'static str {
        match self.kind {
            Kind::Store => "the store's",
            Kind::Layer => "this layer's",
        }
    }

    /// The lists the file defines: the store's migrations, and the names the runner that numbered
    /// them knew; a layer's migrations alone.
    const fn lists(self) -> &'static [&'static str] {
        match self.kind {
            Kind::Store => &["MIGRATIONS", "NUMBERED_MIGRATIONS"],
            Kind::Layer => &["MIGRATIONS"],
        }
    }

    /// The attributes the file may have, compacted, beside doc comments. `derive(Debug, Clone,
    /// Copy)` on the store's `Migration` derives only std's traits, so it can't compile code out or
    /// bring a name in. A layer defines no type, so it has none. `cfg(test)` is allowed only on
    /// `TEST_MODULE`.
    const fn attributes(self) -> &'static [&'static str] {
        match self.kind {
            Kind::Store => &["#[derive(Debug,Clone,Copy)]"],
            Kind::Layer => &[],
        }
    }

    /// The `use`s the file may have, compacted. The store's are a std collection and rusqlite's
    /// connection; a layer's, the store's `Migration`. Each is a type from outside the crate, so
    /// nothing in it can rebind it.
    const fn uses(self) -> &'static [&'static str] {
        match self.kind {
            Kind::Store => &[
                "use std::collections::BTreeMap;",
                "use rusqlite::Connection;",
            ],
            Kind::Layer => &["use bazhen_store::Migration;"],
        }
    }

    /// The macros the file may call: std's, which nothing can shadow without `macro_rules!`. A
    /// layer runs no code, so it formats nothing.
    const fn macros(self) -> &'static [&'static str] {
        match self.kind {
            Kind::Store => &["include_str", "format"],
            Kind::Layer => &["include_str"],
        }
    }

    /// The items every shipped migration runs, whatever its entry names: the store's `sql`. A
    /// layer's entry names all it runs.
    const fn held(self) -> &'static [&'static str] {
        match self.kind {
            Kind::Store => &["sql"],
            Kind::Layer => &[],
        }
    }
}

/// The one `mod` the file may have: its tests, in a file of their own.
const TEST_MODULE: &str = "#[cfg(test)]mod tests;";

/// The words that would let the file rebind a name a shipped migration uses.
const REBINDING: [&str; 6] = ["macro_rules", "macro", "mod", "impl", "trait", "extern"];

const KEYWORDS: [&str; 39] = [
    "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum", "extern",
    "false", "fn", "for", "if", "impl", "in", "let", "loop", "match", "mod", "move", "mut", "pub",
    "ref", "return", "self", "Self", "static", "struct", "super", "trait", "true", "type", "union",
    "unsafe", "use", "where", "while",
];

/// The calls held code may make with no item of the file's: the prelude's variants.
const HELD_FREE_CALLS: [&str; 3] = ["Ok", "Err", "Some"];

/// The paths held code may name, compacted: std's and rusqlite's, which nothing in the crate can
/// rebind. A path to anything else, `crate::`, `Self::`, `super::` or `<T as X>::` among them,
/// fails, since this rule can't follow it.
const HELD_PATHS: [&str; 3] = ["String::with_capacity", "BTreeMap::new", "rusqlite::Result"];

const SHIPPED: &str = "A shipped migration has run on users' databases: add a new one.";

/// The one attribute an item appended to a home's tests may have, compacted, beside doc comments.
const APPENDED_ATTRIBUTE: &str = "#[test]";

/// What an item appended to a home's tests may be: what its tests and the store's fixture write.
/// Anything else, an `impl`, a macro or a glob `use` among them, could change what a shipped test
/// resolves its unchanged names to.
const APPENDED: &str = "a fn, const, struct or use of named items, with no attribute but #[test] and no impl or trait \
     in it";

/// One token of a flattened stream: a group is its opening, its tokens and its closing. An
/// identifier is held as it names, raw or not; a literal as written.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Tok {
    Ident(String),
    Punct(char, Spacing),
    Lit(String),
    Open(Delimiter),
    Close(Delimiter),
}

/// `stream` flattened, with its doc comments left out: they are comments to rustc, and
/// `#[doc = "…"]` to the lexer.
fn flatten(stream: TokenStream) -> Vec<Tok> {
    let mut out = Vec::new();
    push_flat(stream, &mut out);
    out
}

fn push_flat(stream: TokenStream, out: &mut Vec<Tok>) {
    let tokens: Vec<TokenTree> = stream.into_iter().collect();
    let mut i = 0;
    while let Some(token) = tokens.get(i) {
        if let Some(width) = doc_attribute(&tokens, i) {
            i += width;
            continue;
        }
        match token {
            TokenTree::Group(group) => {
                out.push(Tok::Open(group.delimiter()));
                push_flat(group.stream(), out);
                out.push(Tok::Close(group.delimiter()));
            }
            TokenTree::Ident(ident) => out.push(Tok::Ident(ident.unraw().to_string())),
            TokenTree::Punct(punct) => out.push(Tok::Punct(punct.as_char(), punct.spacing())),
            TokenTree::Literal(literal) => out.push(Tok::Lit(literal.to_string())),
        }
        i += 1;
    }
}

/// How many tokens the doc attribute at `i` takes, if one starts there.
fn doc_attribute(tokens: &[TokenTree], i: usize) -> Option<usize> {
    let hash = matches!(tokens.get(i), Some(TokenTree::Punct(p)) if p.as_char() == '#');
    let bang =
        usize::from(matches!(tokens.get(i + 1), Some(TokenTree::Punct(p)) if p.as_char() == '!'));
    match tokens.get(i + 1 + bang) {
        Some(TokenTree::Group(group))
            if hash
                && group.delimiter() == Delimiter::Bracket
                && matches!(group.stream().into_iter().next(), Some(TokenTree::Ident(id)) if id == "doc") =>
        {
            Some(2 + bang)
        }
        _ => None,
    }
}

fn is_ident(tok: Option<&Tok>, word: &str) -> bool {
    matches!(tok, Some(Tok::Ident(id)) if id == word)
}

fn is_punct(tok: Option<&Tok>, c: char) -> bool {
    matches!(tok, Some(Tok::Punct(p, _)) if *p == c)
}

/// Whether a `::` starts at `i`.
fn is_path_sep(toks: &[Tok], i: usize) -> bool {
    matches!(toks.get(i), Some(Tok::Punct(':', Spacing::Joint))) && is_punct(toks.get(i + 1), ':')
}

/// Whether `::` ends just before `i`.
fn after_path_sep(toks: &[Tok], i: usize) -> bool {
    i >= 2 && is_path_sep(toks, i - 2)
}

/// Just past the token closing the group that opens at `open`.
fn closing(toks: &[Tok], open: usize) -> usize {
    let mut depth = 0usize;
    for (i, tok) in toks.iter().enumerate().skip(open) {
        match tok {
            Tok::Open(_) => depth += 1,
            Tok::Close(_) => {
                depth -= 1;
                if depth == 0 {
                    return i + 1;
                }
            }
            _ => {}
        }
    }
    toks.len()
}

/// `toks` as one string without whitespace or trailing commas, so two spellings rustfmt could turn
/// one into the other read alike. A space stays only between two words or literals.
fn compact(toks: &[Tok]) -> String {
    let mut out = String::new();
    let mut word = false;
    for (i, tok) in toks.iter().enumerate() {
        match tok {
            Tok::Ident(text) | Tok::Lit(text) => {
                if word {
                    out.push(' ');
                }
                out.push_str(text);
                word = true;
                continue;
            }
            Tok::Punct(',', _) if matches!(toks.get(i + 1), Some(Tok::Close(_))) => {}
            Tok::Punct(c, _) => out.push(*c),
            Tok::Open(delimiter) => out.push_str(match delimiter {
                Delimiter::Parenthesis => "(",
                Delimiter::Brace => "{",
                Delimiter::Bracket => "[",
                Delimiter::None => "",
            }),
            Tok::Close(delimiter) => out.push_str(match delimiter {
                Delimiter::Parenthesis => ")",
                Delimiter::Brace => "}",
                Delimiter::Bracket => "]",
                Delimiter::None => "",
            }),
        }
        word = false;
    }
    out
}

/// Each identifier of `stream`, in groups too, as written.
fn idents(stream: TokenStream, out: &mut Vec<proc_macro2::Ident>) {
    for token in stream {
        match token {
            TokenTree::Group(group) => idents(group.stream(), out),
            TokenTree::Ident(ident) => out.push(ident),
            TokenTree::Punct(_) | TokenTree::Literal(_) => {}
        }
    }
}

/// Each item `file` defines that has a name, where it is, by its name and with its tokens.
fn named_items(file: &syn::File) -> Vec<(String, TokenStream)> {
    #[derive(Default)]
    struct Items(Vec<(String, TokenStream)>);
    impl Items {
        fn add(&mut self, name: &syn::Ident, item: &impl quote::ToTokens) {
            self.0
                .push((name.unraw().to_string(), item.to_token_stream()));
        }
    }
    impl<'a> Visit<'a> for Items {
        fn visit_item(&mut self, item: &'a syn::Item) {
            match item {
                syn::Item::Fn(i) => self.add(&i.sig.ident, i),
                syn::Item::Const(i) => self.add(&i.ident, i),
                syn::Item::Static(i) => self.add(&i.ident, i),
                syn::Item::Struct(i) => self.add(&i.ident, i),
                syn::Item::Enum(i) => self.add(&i.ident, i),
                syn::Item::Union(i) => self.add(&i.ident, i),
                syn::Item::Type(i) => self.add(&i.ident, i),
                syn::Item::Trait(i) => self.add(&i.ident, i),
                syn::Item::TraitAlias(i) => self.add(&i.ident, i),
                _ => {}
            }
            syn::visit::visit_item(self, item);
        }
        fn visit_impl_item(&mut self, item: &'a syn::ImplItem) {
            match item {
                syn::ImplItem::Fn(i) => self.add(&i.sig.ident, i),
                syn::ImplItem::Const(i) => self.add(&i.ident, i),
                syn::ImplItem::Type(i) => self.add(&i.ident, i),
                _ => {}
            }
            syn::visit::visit_impl_item(self, item);
        }
        fn visit_trait_item(&mut self, item: &'a syn::TraitItem) {
            match item {
                syn::TraitItem::Fn(i) => self.add(&i.sig.ident, i),
                syn::TraitItem::Const(i) => self.add(&i.ident, i),
                syn::TraitItem::Type(i) => self.add(&i.ident, i),
                _ => {}
            }
            syn::visit::visit_trait_item(self, item);
        }
    }
    let mut items = Items::default();
    items.visit_file(file);
    items.0
}

/// The types `file` defines, wherever it defines them.
fn defined_types(file: &syn::File) -> BTreeSet<String> {
    #[derive(Default)]
    struct Types(BTreeSet<String>);
    impl<'a> Visit<'a> for Types {
        fn visit_item(&mut self, item: &'a syn::Item) {
            let name = match item {
                syn::Item::Struct(i) => Some(&i.ident),
                syn::Item::Enum(i) => Some(&i.ident),
                syn::Item::Union(i) => Some(&i.ident),
                syn::Item::Type(i) => Some(&i.ident),
                _ => None,
            };
            if let Some(name) = name {
                self.0.insert(name.unraw().to_string());
            }
            syn::visit::visit_item(self, item);
        }
    }
    let mut types = Types::default();
    types.visit_file(file);
    types.0
}

fn file_finding(home: Home, rule: &'static str, message: impl Into<String>) -> Finding {
    Finding::new(rule, home.file(), message)
}

fn test_module() -> Vec<Tok> {
    flatten(TEST_MODULE.parse().unwrap_or_default())
}

/// Where `TEST_MODULE` starts in `toks`.
fn test_modules(toks: &[Tok]) -> Vec<usize> {
    let module = test_module();
    (0..toks.len())
        .filter(|&i| toks.get(i..i + module.len()) == Some(&module[..]))
        .collect()
}

/// Why Rust could read `home`'s file other than as this rule holds it, failing closed: a
/// `macro_rules!` could rebind `include_str!` or `format!`, a `mod` with a body or a `use` could
/// bring in another `sql` or rename one, an attribute such as `#[cfg(any())]` could compile out the
/// definition this rule reads, an `impl` or `trait` could give a value a method, and a second
/// `MIGRATIONS` could be the one that compiles. A raw identifier can name an item for a keyword,
/// which the rule reads as the keyword; and rustc reads two spellings of a name outside ASCII as
/// one, which the rule reads as two. So: no `macro_rules!`, `impl`, `trait` or `extern`; no `mod`
/// but `TEST_MODULE`; only the attributes, `use`s and macros allowed above; names in ASCII and not
/// raw; and one definition each of the lists. Each is read from the file's tokens, macro bodies
/// included. A layer's file defines `MIGRATIONS` alone, so no item of it can stand for what an
/// entry names, `None` among them.
fn file_failures(home: Home, source: &Source) -> Vec<Finding> {
    let mut toks = flatten(source.lexed.tokens.clone());
    let modules = test_modules(&toks);
    if let Some(&first) = modules.first() {
        toks.drain(first..first + test_module().len());
    }
    let mut refused = token_refusals(home, &toks);
    refused.extend(name_refusals(source.lexed.tokens.clone()));
    let mut out: Vec<Finding> = refused
        .into_iter()
        .map(|(what, why)| file_finding(home, "migrations.file", format!("has `{what}`; {why}.")))
        .collect();
    if modules.len() > 1 {
        out.push(file_finding(
            home,
            "migrations.file",
            format!(
                "has {TEST_MODULE} {} times; it may have it once.",
                modules.len()
            ),
        ));
    }
    let items = named_items(&source.file);
    for list in home.lists() {
        let count = items.iter().filter(|(name, _)| name == list).count();
        if count != 1 {
            out.push(file_finding(
                home,
                "migrations.file",
                format!(
                    "defines {list} {count} times; this rule reads it only where there is one."
                ),
            ));
        }
    }
    if home.kind == Kind::Layer {
        let others: BTreeSet<&str> = items
            .iter()
            .map(|(name, _)| name.as_str())
            .filter(|name| !home.lists().contains(name))
            .collect();
        out.extend(others.into_iter().map(|name| {
            file_finding(
                home,
                "migrations.file",
                format!(
                    "defines {name}; a layer's file defines MIGRATIONS alone, each entry written \
                     out whole, so nothing else can stand for what a migration runs."
                ),
            )
        }));
    }
    out
}

/// `toks` from `from` to `to`, or what of it there is.
fn slice(toks: &[Tok], from: usize, to: usize) -> &[Tok] {
    toks.get(from..to.min(toks.len())).unwrap_or_default()
}

/// What `file_failures` refuses in the file's tokens, its test module left out: each word, `use`,
/// macro and attribute it may not have, once each, and why.
fn token_refusals(home: Home, toks: &[Tok]) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    let mut refuse = |what: String, why: String| {
        if !out.iter().any(|(seen, _)| *seen == what) {
            out.push((what, why));
        }
    };
    for (i, tok) in toks.iter().enumerate() {
        match tok {
            Tok::Ident(word) if REBINDING.contains(&word.as_str()) => refuse(
                word.clone(),
                format!(
                    "it may have no macro_rules!, impl, trait or extern, and no mod but \
                     {TEST_MODULE}, as each could rebind a name a shipped migration uses"
                ),
            ),
            Tok::Ident(word) if word == "use" => {
                let end = slice(toks, i, toks.len())
                    .iter()
                    .position(|t| is_punct(Some(t), ';'))
                    .map_or(toks.len(), |at| i + at + 1);
                let statement = compact(slice(toks, i, end));
                if !home.uses().contains(&statement.as_str()) {
                    refuse(
                        statement,
                        format!(
                            "its only uses may be {} as another could bring in a name a shipped \
                             migration uses",
                            home.uses().join(" ")
                        ),
                    );
                }
            }
            Tok::Ident(name)
                if is_punct(toks.get(i + 1), '!')
                    && matches!(toks.get(i + 2), Some(Tok::Open(_)))
                    && !KEYWORDS.contains(&name.as_str())
                    && !home.macros().contains(&name.as_str()) =>
            {
                refuse(
                    format!("{name}!"),
                    format!(
                        "the only macros it may call are {}!",
                        home.macros().join("!, ")
                    ),
                );
            }
            Tok::Punct('#', _) => {
                let bang = usize::from(is_punct(toks.get(i + 1), '!'));
                let attribute =
                    if matches!(toks.get(i + 1 + bang), Some(Tok::Open(Delimiter::Bracket))) {
                        compact(slice(toks, i, closing(toks, i + 1 + bang)))
                    } else {
                        "#".to_owned()
                    };
                if !home.attributes().contains(&attribute.as_str()) {
                    let others: String =
                        home.attributes().iter().flat_map(|a| [*a, ", "]).collect();
                    refuse(
                        attribute,
                        format!(
                            "its only attributes may be {others}doc comments and the one on \
                             {TEST_MODULE}, as another could compile out what this rule reads"
                        ),
                    );
                }
            }
            _ => {}
        }
    }
    out
}

/// What `file_failures` refuses in the file's names: each raw one, and the characters outside
/// ASCII any has, and why.
fn name_refusals(tokens: TokenStream) -> Vec<(String, String)> {
    let mut names = Vec::new();
    idents(tokens, &mut names);
    let names: Vec<String> = names.iter().map(ToString::to_string).collect();
    let raw: BTreeSet<&String> = names.iter().filter(|name| name.starts_with("r#")).collect();
    let mut out: Vec<(String, String)> = raw
        .into_iter()
        .map(|name| {
            (
                name.clone(),
                "it may have no raw identifier, which could name an item for a keyword".to_owned(),
            )
        })
        .collect();
    let unread: String = names
        .iter()
        .flat_map(|name| name.chars())
        .filter(|c| !c.is_ascii())
        .collect::<BTreeSet<char>>()
        .into_iter()
        .collect();
    if !unread.is_empty() {
        out.push((
            unread,
            "its names may be ASCII only, as rustc reads two spellings of one outside ASCII as \
             one name, and this rule as two"
                .to_owned(),
        ));
    }
    out
}

/// An entry of `MIGRATIONS`: its name, whether it takes its SQL from its own file, and its text,
/// compacted.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Entry {
    name: Option<String>,
    own: bool,
    text: String,
}

/// What the file's lists hold, and why one couldn't be read. A layer has no numbered names.
#[derive(Debug, Default)]
struct Listed {
    entries: Vec<Entry>,
    numbered: Vec<String>,
    unread: Vec<Finding>,
}

impl Listed {
    fn names(&self) -> Vec<String> {
        self.entries.iter().filter_map(|e| e.name.clone()).collect()
    }
}

/// The items of the `&[...]` the first `const <name>` of `file` is set to.
fn list_items<'a>(
    file: &'a syn::File,
    name: &str,
) -> Option<&'a syn::punctuated::Punctuated<syn::Expr, syn::token::Comma>> {
    struct Find<'a, 'n>(&'n str, Option<&'a syn::Expr>);
    impl<'a> Visit<'a> for Find<'a, '_> {
        fn visit_item_const(&mut self, item: &'a syn::ItemConst) {
            if self.1.is_none() && is(&item.ident, self.0) {
                self.1 = Some(&item.expr);
            }
            syn::visit::visit_item_const(self, item);
        }
    }
    let mut find = Find(name, None);
    find.visit_file(file);
    match find.1? {
        syn::Expr::Reference(reference) => match &*reference.expr {
            syn::Expr::Array(array) => Some(&array.elems),
            _ => None,
        },
        _ => None,
    }
}

/// The string `expr` is, if it is a plain string literal.
fn string(expr: &syn::Expr) -> Option<String> {
    match expr {
        syn::Expr::Lit(syn::ExprLit {
            lit: syn::Lit::Str(s),
            attrs,
        }) if attrs.is_empty() => Some(s.value()),
        _ => None,
    }
}

/// Whether `expr` is a path of one segment, `word`.
fn is_path(expr: &syn::Expr, word: &str) -> bool {
    match expr {
        syn::Expr::Path(path) => {
            path.attrs.is_empty()
                && path.qself.is_none()
                && path.path.leading_colon.is_none()
                && path.path.segments.len() == 1
                && path.path.segments.first().is_some_and(|s| {
                    is(&s.ident, word) && matches!(s.arguments, syn::PathArguments::None)
                })
        }
        _ => false,
    }
}

/// The name of `sql("<name>", include_str!("migrations/<name>.sql"))`, if `expr` is that call.
fn own_sql(expr: &syn::Expr) -> Option<String> {
    let syn::Expr::Call(call) = expr else {
        return None;
    };
    if !call.attrs.is_empty() || !is_path(&call.func, "sql") || call.args.len() != 2 {
        return None;
    }
    let name = string(call.args.first()?)?;
    (included(call.args.last()?)? == format!("migrations/{name}.sql")).then_some(name)
}

/// The file `expr` includes, if it is `include_str!("<file>")` and nothing else.
fn included(expr: &syn::Expr) -> Option<String> {
    let syn::Expr::Macro(included) = expr else {
        return None;
    };
    let path = &included.mac.path;
    if !included.attrs.is_empty()
        || path.leading_colon.is_some()
        || path.segments.len() != 1
        || !path
            .segments
            .first()
            .is_some_and(|s| is(&s.ident, "include_str"))
    {
        return None;
    }
    let file = included
        .mac
        .parse_body_with(
            syn::punctuated::Punctuated::<syn::LitStr, syn::token::Comma>::parse_terminated,
        )
        .ok()?;
    let [file] = file.iter().collect::<Vec<_>>()[..] else {
        return None;
    };
    Some(file.value())
}

/// Whether `entry` takes its SQL from its own file: `sql(…)` as `own_sql` reads it, alone or as
/// the base of a `Migration` with `run: Some(<fn>)` and nothing else.
fn takes_own_sql(entry: &syn::Expr) -> bool {
    match entry {
        syn::Expr::Call(_) => own_sql(entry).is_some(),
        syn::Expr::Struct(built) => {
            let [field] = built.fields.iter().collect::<Vec<_>>()[..] else {
                return false;
            };
            let run = matches!(&field.member, syn::Member::Named(name) if is(name, "run"))
                && field.attrs.is_empty()
                && matches!(&field.expr, syn::Expr::Call(some)
                    if some.attrs.is_empty()
                        && is_path(&some.func, "Some")
                        && some.args.len() == 1
                        && some.args.first().is_some_and(|f| matches!(f, syn::Expr::Path(p) if p.path.get_ident().is_some() && p.qself.is_none() && p.attrs.is_empty())));
            built.attrs.is_empty()
                && built.qself.is_none()
                && built
                    .path
                    .get_ident()
                    .is_some_and(|name| is(name, "Migration"))
                && run
                && built
                    .rest
                    .as_deref()
                    .is_some_and(|rest| own_sql(rest).is_some())
        }
        _ => false,
    }
}

/// Whether `entry` is a layer's migration written out whole: `Migration { name: "<name>", sql:
/// include_str!("migrations/<name>.sql"), run: None }`, its fields in that order and nothing else.
fn written_out(entry: &syn::Expr) -> bool {
    let syn::Expr::Struct(built) = entry else {
        return false;
    };
    let [name, sql, run] = built.fields.iter().collect::<Vec<_>>()[..] else {
        return false;
    };
    let field = |field: &syn::FieldValue, word: &str| {
        field.attrs.is_empty()
            && field.colon_token.is_some()
            && matches!(&field.member, syn::Member::Named(member) if is(member, word))
    };
    built.attrs.is_empty()
        && built.qself.is_none()
        && built.dot2_token.is_none()
        && built
            .path
            .get_ident()
            .is_some_and(|path| is(path, "Migration"))
        && field(name, "name")
        && field(sql, "sql")
        && field(run, "run")
        && is_path(&run.expr, "None")
        && string(&name.expr).is_some_and(|name| {
            included(&sql.expr).is_some_and(|file| file == format!("migrations/{name}.sql"))
        })
}

/// An entry's name: the first string `sql(` takes in it, or failing that the first string it has
/// outside a macro.
fn entry_name(entry: &syn::Expr) -> Option<String> {
    #[derive(Default)]
    struct Names {
        sql: Option<String>,
        first: Option<String>,
    }
    impl<'a> Visit<'a> for Names {
        fn visit_expr_call(&mut self, call: &'a syn::ExprCall) {
            if self.sql.is_none() && is_path(&call.func, "sql") {
                self.sql = call.args.first().and_then(string);
            }
            syn::visit::visit_expr_call(self, call);
        }
        fn visit_lit_str(&mut self, lit: &'a syn::LitStr) {
            if self.first.is_none() {
                self.first = Some(lit.value());
            }
        }
    }
    let mut names = Names::default();
    names.visit_expr(entry);
    names.sql.or(names.first)
}

/// The entries of `MIGRATIONS` and the names of `NUMBERED_MIGRATIONS` in `home`'s `file`, as Rust
/// reads them. An entry takes its SQL from its own file in the one shape `home` writes it in.
fn read_lists(home: Home, file: &syn::File) -> Listed {
    let mut listed = Listed::default();
    match list_items(file, "MIGRATIONS") {
        Some(items) => {
            listed.entries = items
                .iter()
                .map(|entry| Entry {
                    name: entry_name(entry),
                    own: match home.kind {
                        Kind::Store => takes_own_sql(entry),
                        Kind::Layer => written_out(entry),
                    },
                    text: compact(&flatten(entry.to_token_stream())),
                })
                .collect();
        }
        None => listed.unread.push(file_finding(
            home,
            "migrations.unread-list",
            "MIGRATIONS isn't a const set to a `&[...]` of migrations, so this rule can't read it.",
        )),
    }
    if home.kind == Kind::Layer {
        return listed;
    }
    match list_items(file, "NUMBERED_MIGRATIONS")
        .and_then(|items| items.iter().map(string).collect::<Option<Vec<_>>>())
    {
        Some(names) => listed.numbered = names,
        None => listed.unread.push(file_finding(
            home,
            "migrations.unread-list",
            "NUMBERED_MIGRATIONS isn't a const set to a `&[...]` of strings, so this rule can't \
             read it.",
        )),
    }
    listed
}

/// Whether `name` is `YYYY-MM-DD-slug`: the date's digits, then words of lower-case letters and
/// digits, each after a `-`.
fn dated(name: &str) -> bool {
    let bytes = name.as_bytes();
    let digits = |range: std::ops::Range<usize>| {
        bytes
            .get(range)
            .is_some_and(|d| d.iter().all(u8::is_ascii_digit))
    };
    digits(0..4)
        && bytes.get(4) == Some(&b'-')
        && digits(5..7)
        && bytes.get(7) == Some(&b'-')
        && digits(8..10)
        && bytes.get(10) == Some(&b'-')
        && name.get(11..).is_some_and(|slug| {
            slug.split('-').all(|word| {
                !word.is_empty()
                    && word
                        .bytes()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
            })
        })
}

/// What is wrong with the migrations' names in `MIGRATIONS`, given the files in their directory.
fn list_failures(home: Home, names: &[String], files: &[String]) -> Vec<Finding> {
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    let dir = home.dir();
    for name in names {
        if !seen.insert(name.as_str()) {
            out.push(file_finding(
                home,
                "migrations.list",
                format!("lists {name} twice."),
            ));
        }
        if !dated(name) {
            out.push(file_finding(
                home,
                "migrations.list",
                format!("{name} isn't named YYYY-MM-DD-slug, the day it was written."),
            ));
        }
        if !files.contains(&format!("{name}.sql")) {
            out.push(file_finding(
                home,
                "migrations.list",
                format!("{name} is named for no file {dir}/{name}.sql."),
            ));
        }
    }
    for file in files {
        if !seen.contains(file.strip_suffix(".sql").unwrap_or(file)) {
            out.push(Finding::new(
                "migrations.list",
                format!("{dir}/{file}"),
                "no migration in MIGRATIONS is named for it.",
            ));
        }
    }
    out
}

/// Which entries of `MIGRATIONS` don't take their SQL from their own file, as one with its SQL
/// written inline, included from another migration's file or overridden would: the file would be
/// unchanged, the migration not.
fn source_failures(home: Home, entries: &[Entry]) -> Vec<Finding> {
    let shape = match home.kind {
        Kind::Store => {
            "sql(\"<name>\", include_str!(\"migrations/<name>.sql\")), alone or in a Migration \
             with run: Some(<fn>) and nothing else"
        }
        Kind::Layer => {
            "Migration { name: \"<name>\", sql: include_str!(\"migrations/<name>.sql\"), run: \
             None }, its fields in that order"
        }
    };
    entries
        .iter()
        .filter(|entry| !entry.own)
        .map(|entry| {
            file_finding(
                home,
                "migrations.source",
                format!(
                    "lists {} as {}; each is {shape}.",
                    entry.name.as_deref().unwrap_or("a migration with no name"),
                    entry.text
                ),
            )
        })
        .collect()
}

/// Whether `MIGRATIONS` starts with the numbered migrations, in their order.
fn numbered_failures(home: Home, names: &[String], numbered: &[String]) -> Vec<Finding> {
    if names.get(..numbered.len()) == Some(numbered) {
        return Vec::new();
    }
    vec![file_finding(
        home,
        "migrations.numbered",
        "MIGRATIONS doesn't start with NUMBERED_MIGRATIONS in order, so a database from the \
         runner that numbered them would record the wrong ones as run.",
    )]
}

/// Why Rust could compile `home`'s file other than as this rule reads it, from elsewhere in
/// its crate: a `macro_rules!` declared ahead of `mod migrations;` (or brought in by
/// `#[macro_use]`) shadows std's `include_str!` or `format!` inside it, `include!` compiles a
/// file this rule doesn't read, and a `path` attribute, under `cfg_attr` too, points the module at
/// one. And why a method held code calls could be the crate's: another file may `impl` a type
/// the file defines (`types`), inherently or with a trait such as `Deref`. Every other type a held
/// value can have is std's or rusqlite's, which the crate can't add methods to.
fn crate_failures(home: Home, sources: &Sources, types: &BTreeSet<String>) -> Vec<Finding> {
    let mut out = Vec::new();
    let file = home.file();
    let src = format!("{}/src/", home.krate);
    for (path, source) in sources.parsed.range(src.clone()..) {
        if !path.starts_with(&src) {
            break;
        }
        let toks = flatten(source.lexed.tokens.clone());
        let mut found = Vec::new();
        let mut implemented = BTreeSet::new();
        for (i, tok) in toks.iter().enumerate() {
            match tok {
                Tok::Ident(word) if word == "macro_rules" || word == "macro_use" => {
                    found.push(word.clone());
                }
                Tok::Ident(word) if word == "include" && is_punct(toks.get(i + 1), '!') => {
                    found.push("include!".to_owned());
                }
                Tok::Ident(word) if word == "extern" && is_ident(toks.get(i + 1), "crate") => {
                    found.push("extern crate".to_owned());
                }
                Tok::Ident(word) if word == "impl" && *path != file => {
                    for named in slice(&toks, i + 1, toks.len()).iter().take_while(|t| {
                        !matches!(t, Tok::Open(Delimiter::Brace)) && !is_punct(Some(t), ';')
                    }) {
                        if let Tok::Ident(name) = named
                            && types.contains(name)
                        {
                            implemented.insert(name.clone());
                        }
                    }
                }
                Tok::Punct('#', _) => {
                    let bang = usize::from(is_punct(toks.get(i + 1), '!'));
                    if !matches!(toks.get(i + 1 + bang), Some(Tok::Open(Delimiter::Bracket))) {
                        continue;
                    }
                    let attribute = slice(&toks, i, closing(&toks, i + 1 + bang));
                    let sets_path = (0..attribute.len()).any(|k| {
                        is_ident(attribute.get(k), "path")
                            && !is_punct(k.checked_sub(1).and_then(|b| attribute.get(b)), '.')
                            && matches!(attribute.get(k + 1), Some(Tok::Punct('=', spacing))
                                if *spacing == Spacing::Alone || !is_punct(attribute.get(k + 2), '='))
                    });
                    if sets_path {
                        found.push(compact(attribute));
                    }
                }
                _ => {}
            }
        }
        out.extend(found.into_iter().map(|what| {
            Finding::new(
                "migrations.crate",
                path,
                format!(
                    "has `{what}`; nothing in {file}'s crate may declare or bring in a \
                     macro or a crate, include a file or point a module at another, as each would \
                     have Rust compile the migrations other than as this rule reads them."
                ),
            )
        }));
        out.extend(implemented.into_iter().map(|name| {
            Finding::new(
                "migrations.impl",
                path,
                format!(
                    "implements {name}, which {file} defines; a method held migration \
                     code calls could be one this rule doesn't hold, so nothing may."
                ),
            )
        }));
    }
    out
}

/// Why `home`'s crate's manifest could compile a library other than `src/lib.rs`, which this
/// rule reads the crate from: a `path` in `[lib]`, or in a `[[bin]]`, `[[test]]`, `[[bench]]` or
/// `[[example]]`. A manifest that isn't TOML fails.
fn manifest_failures(home: Home, tree: &dyn Tree) -> Vec<Finding> {
    let at = format!("{}/Cargo.toml", home.krate);
    let table = tree
        .read(&at)
        .ok()
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .and_then(|text| text.parse::<toml::Table>().ok());
    let Some(table) = table else {
        return vec![Finding::new(
            "migrations.manifest",
            at,
            "isn't TOML this rule can read, so it can't say where the library is.",
        )];
    };
    let has_path = |target: &toml::Value| target.as_table().is_some_and(|t| t.contains_key("path"));
    let mut targets: Vec<String> = Vec::new();
    if table.get("lib").is_some_and(has_path) {
        targets.push("[lib]".to_owned());
    }
    for kind in ["bin", "test", "bench", "example"] {
        let list = table.get(kind).and_then(toml::Value::as_array);
        for target in list.into_iter().flatten() {
            if has_path(target) {
                targets.push(format!("[[{kind}]]"));
            }
        }
    }
    targets
        .into_iter()
        .map(|name| {
            Finding::new(
                "migrations.manifest",
                &at,
                format!(
                    "{name} sets a path; the migration rule reads the crate as cargo finds it by \
                     default, under src/, so a target may set none."
                ),
            )
        })
        .collect()
}

/// The `.sql` files directly in `home`'s migrations directory in `tree`, by name.
fn sql_files(home: Home, tree: &dyn Tree) -> Vec<String> {
    let dir = format!("{}/", home.dir());
    tree.paths()
        .iter()
        .filter_map(|path| path.strip_prefix(&dir))
        .filter(|name| {
            !name.contains('/')
                && std::path::Path::new(name)
                    .extension()
                    .is_some_and(|e| e == "sql")
        })
        .map(str::to_owned)
        .collect()
}

/// The identifiers `toks` names on their own, not as a field, method or path's tail.
fn identifiers(toks: &[Tok]) -> Vec<String> {
    toks.iter()
        .enumerate()
        .filter_map(|(i, tok)| match tok {
            Tok::Ident(id)
                if !(i > 0 && is_punct(toks.get(i - 1), '.') || after_path_sep(toks, i)) =>
            {
                Some(id.clone())
            }
            _ => None,
        })
        .collect()
}

/// The names the strings each macro call in `toks` passes capture, as `{name}`, `{name:?}` or a
/// `name$` width or precision: names the code uses, though they're in a literal. Any macro's, since
/// `format!`, `assert!`, `write!`, `panic!` and the like each take a format string, and not only
/// first.
fn format_captures(toks: &[Tok]) -> Vec<String> {
    let mut out = Vec::new();
    for (i, tok) in toks.iter().enumerate() {
        if !matches!(tok, Tok::Ident(_))
            || !is_punct(toks.get(i + 1), '!')
            || !matches!(toks.get(i + 2), Some(Tok::Open(_)))
        {
            continue;
        }
        let mut depth = 0usize;
        for arg in toks.get(i + 3..closing(toks, i + 2)).unwrap_or_default() {
            match arg {
                Tok::Open(_) => depth += 1,
                Tok::Close(_) => depth = depth.saturating_sub(1),
                Tok::Lit(literal) if depth == 0 => captures_in(literal, &mut out),
                _ => {}
            }
        }
    }
    out
}

/// The names the string `literal`, read as a format string, captures, onto `out`.
fn captures_in(literal: &str, out: &mut Vec<String>) {
    let Ok(text) = syn::parse_str::<syn::LitStr>(literal) else {
        return;
    };
    let text = text.value().replace("{{", "").replace("}}", "");
    let chars: Vec<char> = text.chars().collect();
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let mut k = 0;
    while k < chars.len() {
        let c = chars.get(k).copied().unwrap_or_default();
        let starts = (c.is_ascii_alphabetic() || c == '_')
            && !k
                .checked_sub(1)
                .and_then(|b| chars.get(b))
                .is_some_and(|&b| word(b));
        if !starts {
            k += 1;
            continue;
        }
        let end = (k..chars.len())
            .find(|&e| !chars.get(e).is_some_and(|&e| word(e)))
            .unwrap_or(chars.len());
        let name: String = chars.get(k..end).unwrap_or_default().iter().collect();
        let mut before = k;
        while before > 0 && chars.get(before - 1).is_some_and(|c| c.is_whitespace()) {
            before -= 1;
        }
        let mut after = end;
        while chars.get(after).is_some_and(|c| c.is_whitespace()) {
            after += 1;
        }
        let braced = before > 0
            && chars.get(before - 1) == Some(&'{')
            && matches!(chars.get(after), Some(':' | '}'));
        if braced || chars.get(end) == Some(&'$') {
            out.push(name);
        }
        k = end;
    }
}

/// Why held `toks`, the item `name`, could run code this rule doesn't hold, failing closed. A free
/// call must be to an item `defined` in the file (and so held in turn), to a closure the item
/// binds with `let`, or to `HELD_FREE_CALLS`; a path must be one of `HELD_PATHS`; and `self` can't
/// appear, as the file has no `impl`. A method call on a value is std's or rusqlite's: the file
/// can't define a method (no `impl` or `trait`) or bring a trait in (only `home`'s uses).
fn held_call_failures(
    home: Home,
    name: &str,
    item: &[Tok],
    defined: &BTreeSet<String>,
) -> Vec<Finding> {
    // An attribute runs nothing: the file may have only `home`'s, whose words are no calls.
    let toks = &without_attributes(item);
    let mut why = Vec::new();
    let mut add = |reason: String| {
        if !why.contains(&reason) {
            why.push(reason);
        }
    };
    let bound = |callee: &str| {
        (0..toks.len()).any(|i| {
            is_ident(toks.get(i), "let")
                && (is_ident(toks.get(i + 1), callee)
                    || (is_ident(toks.get(i + 1), "mut") && is_ident(toks.get(i + 2), callee)))
        })
    };
    for (i, tok) in toks.iter().enumerate() {
        if let Tok::Ident(callee) = tok {
            let called = matches!(toks.get(i + 1), Some(Tok::Open(Delimiter::Parenthesis)))
                || (is_path_sep(toks, i + 1) && is_punct(toks.get(i + 3), '<'));
            let member = i > 0 && is_punct(toks.get(i - 1), '.') || after_path_sep(toks, i);
            if called
                && !member
                && !KEYWORDS.contains(&callee.as_str())
                && !defined.contains(callee)
                && !HELD_FREE_CALLS.contains(&callee.as_str())
                && !bound(callee)
            {
                add(format!("calls {callee}, which isn't defined in the file"));
            }
            if callee == "self" || callee == "Self" {
                add("names self".to_owned());
            }
            if callee == "include_str" && is_punct(toks.get(i + 1), '!') {
                let included = toks.iter().skip(i + 2).find_map(|tok| match tok {
                    Tok::Lit(lit) => Some(lit.as_str()),
                    _ => None,
                });
                if !included.is_some_and(|lit| lit.starts_with("\"migrations/")) {
                    add(format!(
                        "includes {}, which isn't a file under migrations/, where this rule \
                         holds each file to main",
                        included.unwrap_or("nothing it reads")
                    ));
                }
            }
        }
        if is_path_sep(toks, i) && !after_path_sep(toks, i) {
            if is_punct(toks.get(i + 2), '<') {
                continue;
            }
            let mut start = i;
            loop {
                if start >= 1 && matches!(toks.get(start - 1), Some(Tok::Ident(_))) {
                    start -= 1;
                } else if after_path_sep(toks, start) {
                    start -= 2;
                } else {
                    break;
                }
            }
            let mut end = i + 2;
            loop {
                if matches!(toks.get(end), Some(Tok::Ident(_))) {
                    end += 1;
                } else if is_path_sep(toks, end) && !is_punct(toks.get(end + 2), '<') {
                    end += 2;
                } else {
                    break;
                }
            }
            let path = compact(slice(toks, start, end)).replace(' ', "");
            if !HELD_PATHS.contains(&path.as_str()) {
                add(format!(
                    "names {path}, which isn't one of {}",
                    HELD_PATHS.join(", ")
                ));
            }
        }
    }
    let named: BTreeSet<String> = identifiers(toks).into_iter().collect();
    for capture in format_captures(toks) {
        if !defined.contains(&capture) && !named.contains(&capture) {
            add(format!(
                "captures {capture} in format!, which isn't defined in the file or bound in it"
            ));
        }
    }
    why.into_iter()
        .map(|why| {
            file_finding(
                home,
                "migrations.shipped-code",
                format!(
                    "{name}, which a shipped migration runs, {why}; this rule can't hold what it \
                     would run."
                ),
            )
        })
        .collect()
}

/// `toks` less each attribute in them.
fn without_attributes(toks: &[Tok]) -> Vec<Tok> {
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(tok) = toks.get(i) {
        let bang = usize::from(is_punct(toks.get(i + 1), '!'));
        if is_punct(Some(tok), '#')
            && matches!(toks.get(i + 1 + bang), Some(Tok::Open(Delimiter::Bracket)))
        {
            i = closing(toks, i + 1 + bang);
            continue;
        }
        out.push(tok.clone());
        i += 1;
    }
    out
}

/// The tokens of each item `items` defines by `name`.
fn sources_of(items: &[(String, TokenStream)], name: &str) -> Vec<Vec<Tok>> {
    items
        .iter()
        .filter(|(item, _)| item == name)
        .map(|(_, tokens)| flatten(tokens.clone()))
        .collect()
}

/// Which items a migration the base has uses that the branch changed: the items both lists name,
/// `home`'s held items and each `run` among them, and each item of the file those name in turn,
/// compared compacted. An item defined other than exactly once, at the base or here, fails, as does
/// held code that calls out of what this rule holds (`held_call_failures`).
fn shipped_code_failures(home: Home, base: &syn::File, now: &syn::File) -> Vec<Finding> {
    let before_items = named_items(base);
    let now_items = named_items(now);
    let mut defined: BTreeSet<String> = before_items
        .iter()
        .chain(&now_items)
        .map(|(name, _)| name.clone())
        .collect();
    for list in home.lists() {
        defined.remove(*list);
    }
    let mut held: Vec<String> = home.held().iter().map(|item| (*item).to_owned()).collect();
    let take = |into: &mut Vec<String>, toks: &[Tok]| {
        for id in identifiers(toks).into_iter().chain(format_captures(toks)) {
            if defined.contains(&id) && !into.contains(&id) {
                into.push(id);
            }
        }
    };
    for list in home.lists() {
        for toks in sources_of(&before_items, list) {
            take(&mut held, &toks);
        }
    }
    let mut i = 0;
    while let Some(item) = held.get(i).cloned() {
        if let Some(toks) = sources_of(&before_items, &item).first() {
            take(&mut held, toks);
        }
        i += 1;
    }
    let mut out = Vec::new();
    for item in &held {
        let before = sources_of(&before_items, item);
        let now = sources_of(&now_items, item);
        let ([before], [now]) = (&before[..], &now[..]) else {
            out.push(file_finding(
                home,
                "migrations.shipped-code",
                format!(
                    "defines {item} {} times, and main's {}, which a shipped migration uses; \
                     this rule holds it only where each has exactly one.",
                    now.len(),
                    before.len()
                ),
            ));
            continue;
        };
        if compact(before) != compact(now) {
            out.push(file_finding(
                home,
                "migrations.shipped-code",
                format!("changes {item} from main's, which a shipped migration uses. {SHIPPED}"),
            ));
        }
        out.extend(held_call_failures(home, item, now, &defined));
    }
    out
}

/// `home`'s tests in `tree`, parsed.
fn tests_in(home: Home, tree: &dyn Tree) -> Result<syn::File, String> {
    let bytes = tree
        .read(&home.tests())
        .map_err(|error| error.to_string())?;
    let text = String::from_utf8(bytes).map_err(|_| "it isn't UTF-8".to_owned())?;
    Source::parse(&text)
        .map(|source| source.file)
        .map_err(|(line, why)| format!("line {line}: {why}"))
}

/// The names `tree`, under the path segment `parent`, binds, and whether it has a glob, which
/// binds names this rule can't read. A `self` binds its parent's name.
fn use_names(tree: &syn::UseTree, parent: Option<&syn::Ident>, names: &mut Vec<String>) -> bool {
    match tree {
        syn::UseTree::Path(path) => use_names(&path.tree, Some(&path.ident), names),
        syn::UseTree::Name(name) => {
            let bound = parent
                .filter(|_| name.ident == "self")
                .unwrap_or(&name.ident);
            names.push(bound.unraw().to_string());
            false
        }
        syn::UseTree::Rename(rename) => {
            names.push(rename.rename.unraw().to_string());
            false
        }
        syn::UseTree::Glob(_) => true,
        syn::UseTree::Group(group) => group
            .items
            .iter()
            .fold(false, |glob, tree| use_names(tree, parent, names) | glob),
    }
}

/// Whether `item` has an `impl` or `trait` anywhere in it, a block's or a macro's body among them:
/// an inherent method beats a trait's of the same name, so one could change what a shipped test
/// calls, even from inside another `fn`.
fn implements(item: &syn::Item) -> bool {
    flatten(item.to_token_stream())
        .iter()
        .any(|tok| is_ident(Some(tok), "impl") || is_ident(Some(tok), "trait"))
}

/// The names `item` binds in the module, if it is one of `APPENDED`.
fn appended_names(item: &syn::Item) -> Option<Vec<String>> {
    if implements(item) {
        return None;
    }
    let (names, attrs) = match item {
        syn::Item::Fn(i) => (vec![i.sig.ident.unraw().to_string()], &i.attrs),
        syn::Item::Const(i) => (vec![i.ident.unraw().to_string()], &i.attrs),
        syn::Item::Struct(i) => (vec![i.ident.unraw().to_string()], &i.attrs),
        syn::Item::Use(i) => {
            let mut names = Vec::new();
            if use_names(&i.tree, None, &mut names) {
                return None;
            }
            (names, &i.attrs)
        }
        _ => return None,
    };
    attrs
        .iter()
        .all(|attr| {
            let attr = compact(&flatten(attr.to_token_stream()));
            attr.is_empty() || attr == APPENDED_ATTRIBUTE
        })
        .then_some(names)
}

/// All of a `fn` but its body, or `None` for another item.
fn test_head(item: &syn::Item) -> Option<TokenStream> {
    let syn::Item::Fn(test) = item else {
        return None;
    };
    let mut head = TokenStream::new();
    for attr in &test.attrs {
        attr.to_tokens(&mut head);
    }
    test.vis.to_tokens(&mut head);
    test.sig.to_tokens(&mut head);
    Some(head)
}

/// Whether `item` is a test `reopened` names. A helper isn't one, as every test that calls it
/// would change with it.
fn is_reopened(item: &syn::Item, reopened: &[&Reopened]) -> bool {
    let syn::Item::Fn(test) = item else {
        return false;
    };
    test.attrs
        .iter()
        .any(|attr| compact(&flatten(attr.to_token_stream())) == APPENDED_ATTRIBUTE)
        && reopened.iter().any(|r| is(&test.sig.ident, r.test))
}

/// Each line of `home`'s `reopened` that names no test main has, or a migration `names`, the
/// branch's list, hasn't.
fn reopened_failures(home: Home, base: &dyn Tree, names: &[String]) -> Vec<Finding> {
    if home.reopened.is_empty() {
        return Vec::new();
    }
    let shipped = tests_in(home, base).map_or_else(|_| Vec::new(), |file| file.items);
    let mut out = Vec::new();
    for line in home.reopened {
        let mut refuse = |why: &str| {
            out.push(Finding::new(
                "migrations.reopened",
                REOPENED_FILE,
                format!("reopens {}, as {}, but {why}.", line.test, line.why),
            ));
        };
        if !shipped.iter().any(|item| is_reopened(item, &[line])) {
            refuse("main has no such test");
        }
        if !names.iter().any(|name| name == line.by) {
            refuse(&format!("{} isn't listed", line.by));
        }
    }
    out
}

/// Whether the branch's tests of `home`'s migrations keep main's: main's inner attributes, and
/// main's items as its first, in order, each compared compacted, so a reflow or a comment passes.
/// Of a test in `reopened` the body may differ, with no `impl` or `trait` in it, and nothing else
/// of it. An item after them is one of `APPENDED`, binding no name main's items use, or those tests' new bodies, as one could change
/// what a shipped test resolves that name to.
fn shipped_test_failures(
    home: Home,
    base: &dyn Tree,
    now: &dyn Tree,
    reopened: &[&Reopened],
) -> Vec<Finding> {
    let tests = home.tests();
    let finding = |message: String| Finding::new("migrations.shipped-test", &tests, message);
    let before = match tests_in(home, base) {
        Ok(file) => file,
        Err(why) => {
            return vec![Finding::new(
                "migrations.base",
                &tests,
                format!(
                    "can't read it at the merge base with main, so this rule can't hold main's \
                     tests to it: {why}"
                ),
            )];
        }
    };
    let now = match tests_in(home, now) {
        Ok(file) => file,
        Err(why) => return vec![finding(format!("can't be read as Rust: {why}"))],
    };
    let compacted = |tokens: TokenStream| compact(&flatten(tokens));
    let mut out = Vec::new();
    let inner = |file: &syn::File| {
        file.attrs
            .iter()
            .map(|attr| compacted(attr.to_token_stream()))
            .collect::<String>()
    };
    if inner(&before) != inner(&now) {
        out.push(finding(
            "changes main's inner attributes, which apply to every shipped test.".to_owned(),
        ));
    }
    let shipped = before.items.len();
    let changed = before.items.iter().zip(&now.items).position(|(b, n)| {
        compacted(b.to_token_stream()) != compacted(n.to_token_stream())
            && !(is_reopened(b, reopened)
                && !implements(n)
                && test_head(b).map(compacted) == test_head(n).map(compacted))
    });
    if let Some(at) = changed.or((now.items.len() < shipped).then_some(now.items.len())) {
        let what = match before.items.get(at) {
            Some(syn::Item::Fn(test)) => test.sig.ident.to_string(),
            _ => format!("item {}", at + 1),
        };
        out.push(finding(format!(
            "changes, moves or removes {what} from main's. A shipped test holds what a \
             migration did to users' databases: append a new test after main's."
        )));
        return out;
    }
    let used: BTreeSet<String> = before
        .items
        .iter()
        .chain(now.items.iter().take(shipped))
        .flat_map(|item| {
            let toks = flatten(item.to_token_stream());
            let mut names = identifiers(&toks);
            names.extend(format_captures(&toks));
            names
        })
        .collect();
    for (at, item) in now.items.iter().enumerate().skip(shipped) {
        let Some(names) = appended_names(item) else {
            out.push(finding(format!(
                "appends item {}, which isn't {APPENDED}; ask the reviewer to grow what this \
                 rule allows.",
                at + 1
            )));
            continue;
        };
        for name in names.iter().filter(|name| used.contains(*name)) {
            out.push(finding(format!(
                "appends {name}, a name main's tests use, which it could rebind; name it otherwise."
            )));
        }
    }
    out
}

/// Whether `file` has `TEST_MODULE`.
fn tested(file: &syn::File) -> bool {
    !test_modules(&flatten(file.to_token_stream())).is_empty()
}

/// Whether the branch's file of `home` dropped the `TEST_MODULE` main's has, which would leave
/// every shipped test uncompiled with its tests unchanged.
fn dropped_test_module(home: Home, base: &syn::File, now: &syn::File) -> Vec<Finding> {
    if tested(base) && !tested(now) {
        vec![file_finding(
            home,
            "migrations.shipped-test",
            format!(
                "no longer has {TEST_MODULE}, which compiles main's tests of the migrations; keep \
                 it."
            ),
        )]
    } else {
        Vec::new()
    }
}

/// Whether `base` has nothing of `home`'s migrations, neither its file nor anything in its
/// directory: a layer new on the branch, which has shipped nothing. The store always has.
fn shipped_nothing(home: Home, base: &dyn Tree) -> bool {
    let (file, dir) = (home.file(), format!("{}/", home.dir()));
    home.kind == Kind::Layer
        && !base
            .paths()
            .iter()
            .any(|path| *path == file || path.starts_with(&dir))
}

/// Whether the branch changed `NUMBERED_MIGRATIONS` from the base's, `base_listed`, read from a
/// base with `shipped` migration files.
fn numbered_history_failures(
    home: Home,
    base_listed: &Listed,
    listed: &Listed,
    shipped: usize,
) -> Vec<Finding> {
    if base_listed.numbered.is_empty() {
        if shipped > 0 {
            return vec![file_finding(
                home,
                "migrations.numbered-history",
                "read no NUMBERED_MIGRATIONS from main's list, which has migration files; this \
                 rule can't hold the numbered names to an unreadable list.",
            )];
        }
    } else if base_listed.numbered != listed.numbered {
        return vec![file_finding(
            home,
            "migrations.numbered-history",
            "NUMBERED_MIGRATIONS changed from main's; databases the numbering runner left are \
             converted by it, so it never changes.",
        )];
    }
    Vec::new()
}

/// Each file main has in `home`'s migrations directory that the branch edited or removed, its tests
/// as `shipped_test_failures` holds them, with `before` the migrations main lists.
fn file_history_failures(
    home: Home,
    base: &dyn Tree,
    now: &dyn Tree,
    before: &[String],
) -> Vec<Finding> {
    let mut out = Vec::new();
    let reopened: Vec<&Reopened> = home
        .reopened
        .iter()
        .filter(|line| !before.iter().any(|name| name == line.by))
        .collect();
    let (dir, tests) = (format!("{}/", home.dir()), home.tests());
    for (path, change) in changes(base, now, |path| path.starts_with(&dir)) {
        let what = match change {
            Change::Added => continue,
            Change::Edited if path == tests => {
                out.extend(shipped_test_failures(home, base, now, &reopened));
                continue;
            }
            Change::Removed => "removed",
            Change::Edited => "edited",
        };
        out.push(Finding::new(
            "migrations.history",
            path,
            format!("{what} after it was on main. {SHIPPED}"),
        ));
    }
    out
}

/// Whether the branch changed what main shipped of `home`, held against `base`, the tree at the
/// merge base: a migration's file, its place in `MIGRATIONS`, its entry, the code it runs, or the
/// store's `NUMBERED_MIGRATIONS`. Any file in its migrations directory the base has is held byte
/// for byte, but its tests, which `shipped_test_failures` holds. A base whose list can't be read
/// whole fails, rather than holds nothing; a layer the base hasn't any of has shipped nothing.
fn history_failures(
    home: Home,
    base: &dyn Tree,
    now: &dyn Tree,
    file: &syn::File,
    listed: &Listed,
) -> Vec<Finding> {
    if shipped_nothing(home, base) {
        return Vec::new();
    }
    let text = base
        .read(&home.file())
        .map_err(|error| error.to_string())
        .and_then(|bytes| String::from_utf8(bytes).map_err(|_| "it isn't UTF-8".to_owned()))
        .and_then(|text| Source::parse(&text).map_err(|(line, why)| format!("line {line}: {why}")));
    let base_source = match text {
        Ok(source) => source,
        Err(why) => {
            return vec![file_finding(
                home,
                "migrations.base",
                format!(
                    "can't read it at the merge base with main, so this rule can't hold main's \
                     migrations to it: {why}"
                ),
            )];
        }
    };
    let mut out = dropped_test_module(home, &base_source.file, file);
    let base_listed = read_lists(home, &base_source.file);
    let before = base_listed.names();
    let shipped = sql_files(home, base).len();
    if before.len() != shipped {
        out.push(file_finding(
            home,
            "migrations.base",
            format!(
                "read {} migrations from main's list, which has {shipped} files; this rule \
                 can't hold main's migrations to an unreadable list.",
                before.len()
            ),
        ));
    }
    if home.kind == Kind::Store {
        out.extend(numbered_history_failures(
            home,
            &base_listed,
            listed,
            shipped,
        ));
    }
    out.extend(reopened_failures(home, base, &listed.names()));
    out.extend(file_history_failures(home, base, now, &before));
    let names = listed.names();
    let gone: Vec<&str> = before
        .iter()
        .filter(|name| !names.contains(name))
        .map(String::as_str)
        .collect();
    if !gone.is_empty() {
        out.push(file_finding(
            home,
            "migrations.history",
            format!("no longer lists {}.", gone.join(", ")),
        ));
    } else if names.get(..before.len()) != Some(&before[..]) {
        out.push(file_finding(
            home,
            "migrations.history",
            "changes the order of the migrations that were on main; add new ones after them.",
        ));
    }
    for entry in &base_listed.entries {
        let Some(name) = &entry.name else {
            continue;
        };
        let here = listed
            .entries
            .iter()
            .find(|e| e.name.as_ref() == Some(name));
        if here.is_some_and(|here| here.text != entry.text) {
            out.push(file_finding(
                home,
                "migrations.shipped-entry",
                format!("changes {name}'s entry in MIGRATIONS from main's. {SHIPPED}"),
            ));
        }
    }
    out.extend(shipped_code_failures(home, &base_source.file, file));
    out
}

/// What upgrades a database through a layer's migration in its upgrade test: the layer's own
/// helper, as the store's tests call the store's.
const UPGRADE: &str = "upgrades_through";

/// Whether `item` is an upgrade test through the migration `name`: a fn with `#[test]` its one
/// attribute (doc comments aside), taking nothing, with a statement of its own body, or the value
/// of one of its `let`s, that calls `upgrades_through("<name>")`, by any path, and does nothing
/// else. Outside any block, closure or macro, the call runs whenever the test does.
fn upgrades_through(item: &syn::Item, name: &str) -> bool {
    let syn::Item::Fn(test) = item else {
        return false;
    };
    let attributes: Vec<String> = test
        .attrs
        .iter()
        .map(|attr| compact(&flatten(attr.to_token_stream())))
        .filter(|attr| !attr.is_empty())
        .collect();
    let upgrades = |expr: &syn::Expr| {
        let syn::Expr::Call(call) = expr else {
            return false;
        };
        let callee = match &*call.func {
            syn::Expr::Path(path) if path.attrs.is_empty() && path.qself.is_none() => {
                path.path.segments.last()
            }
            _ => None,
        };
        call.attrs.is_empty()
            && callee.is_some_and(|last| {
                is(&last.ident, UPGRADE) && matches!(last.arguments, syn::PathArguments::None)
            })
            && call.args.len() == 1
            && call.args.first().and_then(string).as_deref() == Some(name)
    };
    attributes == [APPENDED_ATTRIBUTE]
        && test.sig.inputs.is_empty()
        && test.block.stmts.iter().any(|statement| match statement {
            syn::Stmt::Expr(expr, _) => upgrades(expr),
            syn::Stmt::Local(local) => local.init.as_ref().is_some_and(|init| {
                local.attrs.is_empty() && init.diverge.is_none() && upgrades(&init.expr)
            }),
            syn::Stmt::Item(_) | syn::Stmt::Macro(_) => false,
        })
}

/// Why a layer's migrations, `names`, aren't each tested: a layer with migrations has
/// `TEST_MODULE`, and its tests, with no inner attribute but doc comments, have an upgrade test
/// through each (`upgrades_through`). A layer with none needs neither, and the store's tests past
/// its golden are held by its own fixture.
fn upgrade_test_failures(
    home: Home,
    tree: &dyn Tree,
    file: &syn::File,
    names: &[String],
) -> Vec<Finding> {
    if home.kind != Kind::Layer || names.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    if !tested(file) {
        out.push(file_finding(
            home,
            "migrations.upgrade-test",
            format!(
                "lists migrations, and has no {TEST_MODULE} to compile their upgrade tests; add \
                 it."
            ),
        ));
    }
    let at = home.tests();
    let finding = |message: String| Finding::new("migrations.upgrade-test", &at, message);
    let tests = match tests_in(home, tree) {
        Ok(tests) => tests,
        Err(why) => {
            out.push(finding(format!(
                "can't be read as Rust, and each of this layer's migrations has its upgrade test \
                 here: {why}"
            )));
            return out;
        }
    };
    if tests
        .attrs
        .iter()
        .any(|attr| !compact(&flatten(attr.to_token_stream())).is_empty())
    {
        out.push(finding(
            "has an inner attribute, which could compile out every upgrade test.".to_owned(),
        ));
    }
    for name in names {
        if !tests.items.iter().any(|item| upgrades_through(item, name)) {
            out.push(finding(format!(
                "has no upgrade test through {name}: a fn with #[test] alone, taking nothing, with \
                 a statement of its own body calling {UPGRADE}(\"{name}\"). Each of a layer's \
                 migrations has one."
            )));
        }
    }
    out
}

/// What a `Migration` built outside the store and `HOMES`' files is told.
const UNHOMED: &str = "builds or renames a Migration outside the store's code and the \
                       migrations.rs of each of HOMES, where no rule holds it once it ships: \
                       list it in its layer's src/migrations.rs, and the layer's crate in HOMES.";

/// Each `Migration` that `product`'s code builds, `Migration { … }`, or renames, `Migration as`
/// or a `type` alias, outside the store's crate and the migrations file of each of `HOMES`: such
/// a migration ships, and no rule holds it to what it shipped as. The store's constructor is its
/// own, so a literal or a rename is the usual way a crate builds one. Test code isn't read: a
/// migration a test builds runs on that test's database alone, never on a user's. Two forms get
/// past it: `Self { … }` inside an `impl … for Migration`, and a copy of a shipped migration whose
/// public fields are then reassigned. `crates/bazhen-daemon-bin/shipped.jsonl`, the golden of
/// every shipped layer migration's name and SQL that the binary's tests hold its layers to, holds
/// those.
pub fn unhomed(product: &Product) -> Vec<Finding> {
    let mut out = Vec::new();
    for (path, tokens) in &product.tokens {
        if path.starts_with(&format!("{}/", STORE.krate)) || HOMES.iter().any(|h| h.file() == *path)
        {
            continue;
        }
        let mut lines = Vec::new();
        built(tokens.clone(), &mut lines);
        out.extend(
            lines
                .into_iter()
                .map(|at| Finding::new("migrations.unhomed", path, UNHOMED).at_line(at)),
        );
    }
    out
}

/// Whether the path ending at `tokens[at]` is written where a type is, not a value: after `->`,
/// or after a keyword that declares or implements one.
fn names_a_type(tokens: &[TokenTree], at: usize) -> bool {
    let sep = |k: usize| {
        crate::rust_source::is_punct(tokens.get(k), ':')
            && crate::rust_source::is_punct(tokens.get(k + 1), ':')
    };
    let mut start = at;
    while start >= 2 && sep(start - 2) {
        start -= 2;
        if matches!(tokens.get(start.wrapping_sub(1)), Some(TokenTree::Ident(_))) {
            start -= 1;
        }
    }
    match start.checked_sub(1).and_then(|k| tokens.get(k)) {
        Some(TokenTree::Punct(p)) => p.as_char() == '>',
        Some(TokenTree::Ident(word)) => ["impl", "for", "struct", "enum", "union", "trait"]
            .iter()
            .any(|keyword| is(word, keyword)),
        _ => false,
    }
}

/// The line of each `Migration` in `stream` that a `{ … }` follows, or `as`, or that ends a
/// `type` alias, at any depth.
fn built(stream: TokenStream, lines: &mut Vec<usize>) {
    let tokens: Vec<TokenTree> = stream.into_iter().collect();
    for (i, token) in tokens.iter().enumerate() {
        match token {
            TokenTree::Group(group) => built(group.stream(), lines),
            TokenTree::Ident(ident) if is(ident, "Migration") => {
                let next = tokens.get(i + 1);
                let literal = matches!(next, Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Brace)
                    && !names_a_type(&tokens, i);
                let renamed = matches!(next, Some(TokenTree::Ident(word)) if is(word, "as"));
                let aliased = crate::rust_source::is_punct(next, ';')
                    && tokens
                        .get(..i)
                        .unwrap_or_default()
                        .iter()
                        .rev()
                        .take_while(|t| !crate::rust_source::is_punct(Some(t), ';'))
                        .any(|t| matches!(t, TokenTree::Ident(word) if is(word, "type")));
                if literal || renamed || aliased {
                    lines.push(line(ident.span()));
                }
            }
            _ => {}
        }
    }
}

/// Every way the branch's migrations break the contract, in each of `HOMES`, with `base` the tree
/// at the branch's merge base with main, or why there is none.
pub fn failures(tree: &dyn Tree, sources: &Sources, base: Result<&dyn Tree, &str>) -> Vec<Finding> {
    HOMES
        .iter()
        .flat_map(|&home| home_failures(home, tree, sources, base))
        .collect()
}

/// Every way the branch's migrations in `home` break the contract, as `failures`.
fn home_failures(
    home: Home,
    tree: &dyn Tree,
    sources: &Sources,
    base: Result<&dyn Tree, &str>,
) -> Vec<Finding> {
    let file = home.file();
    let Some(source) = sources.parsed.get(&file) else {
        // One there that doesn't parse is the rust family's finding.
        return if sources.holds(&file, tree) {
            Vec::new()
        } else {
            vec![file_finding(
                home,
                "migrations.base",
                format!(
                    "isn't there to list the migrations; {} migrations are listed there.",
                    home.whose()
                ),
            )]
        };
    };
    let listed = read_lists(home, &source.file);
    let names = listed.names();
    let mut out = file_failures(home, source);
    out.extend(listed.unread.iter().cloned());
    out.extend(list_failures(home, &names, &sql_files(home, tree)));
    out.extend(source_failures(home, &listed.entries));
    out.extend(numbered_failures(home, &names, &listed.numbered));
    out.extend(crate_failures(home, sources, &defined_types(&source.file)));
    out.extend(manifest_failures(home, tree));
    out.extend(upgrade_test_failures(home, tree, &source.file, &names));
    match base {
        Ok(base) => out.extend(history_failures(home, base, tree, &source.file, &listed)),
        Err(why) => out.push(Finding::new(
            "migrations.base",
            home.dir(),
            format!(
                "no merge base with main to check shipped migrations against (a shallow clone \
                 needs fetch-depth: 0): {why}"
            ),
        )),
    }
    out
}

#[cfg(test)]
mod tests;
