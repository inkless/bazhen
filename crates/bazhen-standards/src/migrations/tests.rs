use super::*;
use crate::tree::MemTree;

const MIGRATIONS_FILE: &str = "crates/bazhen-store/src/migrations.rs";
const MIGRATIONS_DIR: &str = "crates/bazhen-store/src/migrations";
const TESTS_FILE: &str = "crates/bazhen-store/src/migrations/tests.rs";
const MIGRATIONS_CRATE: &str = "crates/bazhen-store";

/// The store with no shipped test reopened, as the trees here have none of the store's own.
const STORE: Home = Home {
    reopened: &[],
    ..super::STORE
};

const A: &str = "2026-11-01-first";
const B: &str = "2026-11-02-second";
const C: &str = "2026-11-02-third";

/// One entry of `MIGRATIONS`, taking its SQL from its own file.
fn entry(name: &str) -> String {
    format!(
        "    sql(\n        \"{name}\",\n        include_str!(\"migrations/{name}.sql\"),\n    ),\n"
    )
}

/// An entry of `MIGRATIONS` that runs `run` after its SQL.
fn with_run(name: &str, run: &str) -> String {
    format!(
        "    Migration {{\n        run: Some({run}),\n        ..sql(\n            \"{name}\",\n            \
         include_str!(\"migrations/{name}.sql\"),\n        )\n    }},\n"
    )
}

/// The two lists: `NUMBERED_MIGRATIONS` naming `numbered`, and `MIGRATIONS` holding `entries`.
fn migrations_rs(entries: &str, numbered: &[&str]) -> String {
    let numbered = numbered
        .iter()
        .map(|n| format!("    \"{n}\",\n"))
        .collect::<Vec<_>>()
        .concat();
    format!(
        "pub const NUMBERED_MIGRATIONS: &[&str] = &[\n{numbered}];\n\n\
         /// A database runs each migration it hasn't recorded, in this order.\n\
         pub const MIGRATIONS: &[Migration] = &[\n{entries}];\n"
    )
}

/// `entry(name)` compacted, as an entry's text reads.
fn own(name: &str) -> String {
    format!("sql(\"{name}\",include_str!(\"migrations/{name}.sql\"))")
}

/// A migrations file laid out as the store's is, around `entries`, with `above` ahead of the lists
/// and `below` ahead of the test module.
fn whole_rs(entries: &str, above: &str, below: &str) -> String {
    format!(
        "use std::collections::BTreeMap;\n\nuse rusqlite::Connection;\n\n\
         #[derive(Debug, Clone, Copy)]\npub struct Migration {{\n    pub name: &'static str,\n}}\n\n\
         {above}{}\n\
         fn f() -> String {{\n    format!(\"{{}}\", include_str!(\"x\"))\n}}\n\n\
         {below}#[cfg(test)]\nmod tests;\n",
        migrations_rs(entries, &[A])
    )
}

const SQL_FN: &str = "const fn sql(name: &'static str, sql: &'static str) -> Migration {\n    \
                      Migration { name, sql, run: None }\n}\n";

/// A migrations file that breaks no rule: the store's, with `sql`, a run, and the lists.
fn store_rs(entries: &str, numbered: &[&str]) -> String {
    format!(
        "//! The store's migrations.\n\nuse std::collections::BTreeMap;\n\nuse rusqlite::Connection;\n\n\
         /// A migration.\n#[derive(Debug, Clone, Copy)]\npub struct Migration {{\n    \
         pub name: &'static str,\n    pub sql: &'static str,\n    \
         pub run: Option<fn(&Connection) -> rusqlite::Result<()>>,\n}}\n\n{SQL_FN}\n\
         fn name_every_agent(db: &Connection) -> rusqlite::Result<()> {{\n    \
         let names: BTreeMap<String, String> = BTreeMap::new();\n    \
         db.execute_batch(&format!(\"{{names:?}}\"))\n}}\n\n{}\n#[cfg(test)]\nmod tests;\n",
        migrations_rs(entries, numbered)
    )
}

const MANIFEST: &str = "[package]\nname = \"bazhen-store\"\n";

/// The store crate with migrations file `rs` and a SQL file for each of `names`.
fn store(rs: &str, names: &[&str]) -> MemTree {
    let mut tree: MemTree = [
        (MIGRATIONS_FILE.to_owned(), rs.to_owned()),
        (
            format!("{MIGRATIONS_CRATE}/Cargo.toml"),
            MANIFEST.to_owned(),
        ),
        (
            format!("{MIGRATIONS_CRATE}/src/lib.rs"),
            "pub mod migrations;\n".to_owned(),
        ),
    ]
    .into_iter()
    .collect();
    for name in names {
        tree.insert(&sql_path(name), format!("CREATE TABLE \"{name}\" (x);\n"));
    }
    tree
}

fn sql_path(name: &str) -> String {
    format!("{MIGRATIONS_DIR}/{name}.sql")
}

/// What the rule finds of the store from `base` to `now`.
fn found(now: &MemTree, base: &MemTree) -> Vec<Finding> {
    home_failures(STORE, now, &Sources::read(now), Ok(base))
}

fn printed(found: &[Finding]) -> Vec<String> {
    found.iter().map(ToString::to_string).collect()
}

/// What `found` has of `rule`, printed.
fn of(found: &[Finding], rule: &str) -> Vec<String> {
    found
        .iter()
        .filter(|f| f.rule == rule)
        .map(ToString::to_string)
        .collect()
}

fn parsed(text: &str) -> Source {
    Source::parse(text).unwrap()
}

fn file_of(text: &str) -> Vec<String> {
    printed(&file_failures(STORE, &parsed(text)))
}

fn lists_of(text: &str) -> Listed {
    read_lists(STORE, &parsed(text).file)
}

fn listed(name: Option<&str>, own: bool, text: &str) -> Entry {
    Entry {
        name: name.map(str::to_owned),
        own,
        text: text.to_owned(),
    }
}

/// A finding on the migrations file, printed.
fn at_file(message: &str) -> String {
    format!("{MIGRATIONS_FILE}: {message}")
}

/// What `file_failures` prints for refusing `what` for `why`.
fn has(what: &str, why: &str) -> String {
    at_file(&format!("has `{what}`; {why}."))
}

const REBINDS: &str = "it may have no macro_rules!, impl, trait or extern, and no mod but \
                       #[cfg(test)]mod tests;, as each could rebind a name a shipped migration uses";
const ATTRIBUTE: &str = "its only attributes may be #[derive(Debug,Clone,Copy)], doc comments and \
                         the one on #[cfg(test)]mod tests;, as another could compile out what this \
                         rule reads";
const USE: &str = "its only uses may be use std::collections::BTreeMap; use rusqlite::Connection; \
                   as another could bring in a name a shipped migration uses";
const MACRO: &str = "the only macros it may call are include_str!, format!";
const RAW: &str = "it may have no raw identifier, which could name an item for a keyword";
const ASCII: &str = "its names may be ASCII only, as rustc reads two spellings of one outside \
                     ASCII as one name, and this rule as two";
const SHIPPED_MESSAGE: &str = "A shipped migration has run on users' databases: add a new one.";

const CRATE_WHY: &str = "nothing in crates/bazhen-store/src/migrations.rs's crate may declare or \
                         bring in a macro or a crate, include a file or point a module at \
                         another, as each would have Rust compile the migrations other than as \
                         this rule reads them.";

// migrationListFailures

#[test]
fn refuses_a_name_listed_twice_a_name_not_dated_a_name_with_no_file_and_a_file_not_listed() {
    let names = |names: &[&str]| names.iter().map(|n| (*n).to_owned()).collect::<Vec<_>>();
    let files = |files: &[&str]| files.iter().map(|f| format!("{f}.sql")).collect::<Vec<_>>();
    assert_eq!(
        [
            printed(&list_failures(STORE, &names(&[A, A]), &files(&[A]))),
            printed(&list_failures(
                STORE,
                &names(&["second"]),
                &files(&["second"])
            )),
            printed(&list_failures(STORE, &names(&[A, B]), &files(&[A]))),
            printed(&list_failures(STORE, &names(&[A]), &files(&[A, B]))),
        ],
        [
            vec![at_file(&format!("lists {A} twice."))],
            vec![at_file(
                "second isn't named YYYY-MM-DD-slug, the day it was written."
            )],
            vec![at_file(&format!(
                "{B} is named for no file crates/bazhen-store/src/migrations/{B}.sql."
            ))],
            vec![format!(
                "crates/bazhen-store/src/migrations/{B}.sql: no migration in MIGRATIONS is named \
                 for it."
            )],
        ]
    );
    // From the corpus: names each once, for a file of that name, in any order of files.
    assert_eq!(
        list_failures(STORE, &names(&[A, B]), &files(&[B, A])),
        Vec::<Finding>::new()
    );
}

#[test]
fn reads_a_name_as_dated_only_where_it_is_yyyy_mm_dd_then_words() {
    for name in [A, "2026-11-01-a1-b2", "0000-00-00-x"] {
        assert!(dated(name), "{name}");
    }
    for name in [
        "2026-11-01",
        "2026-11-01-",
        "2026-11-01-a--b",
        "2026-11-01-First",
        "2026-11-01-a_b",
        "2026-1-01-a",
        "26-11-01-a",
        "2026/11/01-a",
        "2026-11-01-\u{e9}",
    ] {
        assert!(!dated(name), "{name}");
    }
}

// listedMigrations

#[test]
fn reads_each_entrys_name_and_text_in_the_lists_order_one_with_code_too_past_the_numbered_list() {
    let read = lists_of(&migrations_rs(
        &(entry(B) + &with_run(A, "name_every_agent") + &entry(C)),
        &[A],
    ));
    assert_eq!(
        (read.entries, read.numbered, printed(&read.unread)),
        (
            vec![
                listed(Some(B), true, &own(B)),
                listed(
                    Some(A),
                    true,
                    &format!("Migration{{run:Some(name_every_agent),..{}}}", own(A))
                ),
                listed(Some(C), true, &own(C)),
            ],
            vec![A.to_owned()],
            vec![],
        )
    );
}

#[test]
fn refuses_a_migrations_list_it_cant_read_rather_than_reads_none() {
    // TS read a file with no MIGRATIONS as an empty list; this rule says it can't read it.
    let read = lists_of(&format!(
        "pub const NUMBERED_MIGRATIONS: &[&str] = &[\"{A}\"];\n"
    ));
    let unread = at_file(
        "MIGRATIONS isn't a const set to a `&[...]` of migrations, so this rule can't read it.",
    );
    assert_eq!(
        (read.entries, read.numbered, printed(&read.unread)),
        (vec![], vec![A.to_owned()], vec![unread.clone()])
    );
    for list in [
        "pub static MIGRATIONS: &[Migration] = &[];",
        "pub const MIGRATIONS: [Migration; 0] = [];",
        "pub const MIGRATIONS: &[Migration] = LIST;",
        "pub const MIGRATIONS: &[Migration] = &LIST;",
    ] {
        let read = lists_of(&format!(
            "const NUMBERED_MIGRATIONS: &[&str] = &[];\n{list}\n"
        ));
        assert_eq!(
            printed(&read.unread),
            std::slice::from_ref(&unread),
            "{list}"
        );
    }
}

#[test]
fn refuses_a_numbered_list_but_a_slice_of_plain_strings() {
    let unread = at_file(
        "NUMBERED_MIGRATIONS isn't a const set to a `&[...]` of strings, so this rule can't read \
         it.",
    );
    for list in [
        "",
        "pub static NUMBERED_MIGRATIONS: &[&str] = &[];",
        "pub const NUMBERED_MIGRATIONS: [&str; 1] = [\"a\"];",
        "pub const NUMBERED_MIGRATIONS: &[&str] = &[NAME];",
        "pub const NUMBERED_MIGRATIONS: &[&str] = &[\"a\", concat!(\"b\")];",
        "pub const NUMBERED_MIGRATIONS: &[&[u8]] = &[b\"a\"];",
        "pub const NUMBERED_MIGRATIONS: &[&str] = &[#[cfg(any())] \"a\"];",
    ] {
        let read = lists_of(&format!(
            "{list}\npub const MIGRATIONS: &[Migration] = &[];\n"
        ));
        assert_eq!(
            (read.numbered, printed(&read.unread)),
            (vec![], vec![unread.clone()]),
            "{list}"
        );
    }
    // A raw string, or one with an escape, is the string rustc reads.
    let read = lists_of(
        "pub const NUMBERED_MIGRATIONS: &[&str] = &[r\"a\", \"\\x62\"];\n\
         pub const MIGRATIONS: &[Migration] = &[];\n",
    );
    assert_eq!(
        (read.numbered, read.unread),
        (vec!["a".to_owned(), "b".to_owned()], vec![])
    );
}

#[test]
fn reads_the_lists_rust_compiles_not_copies_of_them_in_a_string_ahead() {
    let decoy = format!(
        "const DECOY: &str = r#\"pub const NUMBERED_MIGRATIONS: &[&str] = &[\"{B}\"];\n\
         pub const MIGRATIONS: &[Migration] = &[{}];\"#;\n",
        entry(C)
    );
    let read = lists_of(&(decoy + &migrations_rs(&entry(A), &[A])));
    assert_eq!(
        (read.entries, read.numbered),
        (vec![listed(Some(A), true, &own(A))], vec![A.to_owned()])
    );
}

#[test]
fn reads_past_comments_in_the_list_whatever_they_hold_nested_ones_as_rust_does() {
    let commented = format!(
        "    // see [docs]: sql(\"{C}\", include_str!(\"migrations/{C}.sql\")),\n\
         \x20   /* ], sql(\"{C}\", include_str!(\"migrations/{C}.sql\")), */\n\
         \x20   /* /* */ sql(\"{C}\", include_str!(\"migrations/{C}.sql\")), */\n"
    );
    let read = lists_of(&migrations_rs(&(entry(A) + &commented + &entry(B)), &[]));
    assert_eq!(
        read.entries,
        [
            listed(Some(A), true, &own(A)),
            listed(Some(B), true, &own(B))
        ]
    );
}

#[test]
fn reads_strings_and_chars_holding_brackets_commas_and_comment_marks_as_strings() {
    let odd = format!("    sql(\"{A}\", \"x ], // /* '\"),\n    other(']', '{{', r#\"}}\"#),\n");
    // TS read no name in `other(...)`, as it took a raw string for no string; this rule reads the
    // raw string's value, as rustc does, and the entry fails either way.
    assert_eq!(
        lists_of(&migrations_rs(&odd, &[])).entries,
        [
            listed(Some(A), false, &format!("sql(\"{A}\",\"x ], // /* '\")")),
            listed(Some("}"), false, "other(']','{',r#\"}\"#)"),
        ]
    );
}

// rustListShapeFailures

#[test]
fn takes_plain_lists_with_comments() {
    let rs = store_rs(&format!("    // #[cfg]\n{}", entry(A)), &[A]);
    let tree = store(&rs, &[A]);
    assert_eq!(printed(&found(&tree, &tree)), Vec::<String>::new());
    assert_eq!(lists_of(&rs).entries, [listed(Some(A), true, &own(A))]);
}

#[test]
fn reads_a_comment_nested_in_another_in_either_list_as_rustc_does() {
    // TS refused a comment nested in another, as its text reader could misread one; syn reads
    // comments as rustc does, so a nested one is all comment and there is no rule for it.
    let entries = format!("    /* /* */ {} */\n{}", entry(B).trim(), entry(A));
    let rs = store_rs(&entries, &[A]).replace(
        &format!("    \"{A}\",\n"),
        &format!("    /* /* */ \"{B}\", */\n    \"{A}\",\n"),
    );
    let read = lists_of(&rs);
    assert_eq!(
        (read.entries, read.numbered),
        (vec![listed(Some(A), true, &own(A))], vec![A.to_owned()])
    );
    let tree = store(&rs, &[A]);
    assert_eq!(printed(&found(&tree, &tree)), Vec::<String>::new());
}

// migrationsFileFailures

#[test]
fn takes_the_files_own_uses_attributes_macros_doc_comments_and_out_of_line_tests() {
    assert_eq!(file_of(&whole_rs(&entry(A), "", "")), Vec::<String>::new());
    let documented = format!(
        "//! The migrations.\n/** A block. */\n{}",
        whole_rs(
            &entry(A),
            "/// \u{e9} [x] #[cfg(any())]\nconst S: &str = \"\u{e9}\";\n",
            ""
        )
    );
    assert_eq!(file_of(&documented), Vec::<String>::new());
}

#[test]
fn refuses_macro_rules_a_mod_with_a_body_impl_trait_and_extern_which_could_rebind_a_name() {
    assert_eq!(
        [
            "macro_rules! include_str { ($x:expr) => { \"\" }; }\n",
            "mod evil {\n    pub fn sql() {}\n}\n",
            "#[cfg(test)]\nmod tests;\n",
            "impl Migration {\n    fn x(&self) {}\n}\n",
            "trait X {}\n",
            "extern \"C\" {}\n",
        ]
        .map(|above| file_of(&whole_rs(&entry(A), above, ""))),
        [
            vec![has("macro_rules", REBINDS)],
            vec![has("mod", REBINDS)],
            vec![
                has("#[cfg(test)]", ATTRIBUTE),
                has("mod", REBINDS),
                at_file("has #[cfg(test)]mod tests; 2 times; it may have it once."),
            ],
            vec![has("impl", REBINDS)],
            vec![has("trait", REBINDS)],
            vec![has("extern", REBINDS)],
        ]
    );
}

#[test]
fn refuses_any_other_attribute_spaced_inner_or_in_a_list_and_a_raw_identifier() {
    let in_numbered = whole_rs(&entry(A), "", "").replace(
        &format!("    \"{A}\","),
        &format!("    # [ cfg(any()) ]\n    \"{A}\","),
    );
    // An inner attribute parses only at the file's head, where TS's input (one mid-file) doesn't
    // compile; mid-file, it is rust.unparsed (`leaves_a_file_that_does_not_parse_to_the_rust_family`).
    let inner = format!("#![allow(unused)]\n{}", whole_rs(&entry(A), "", ""));
    assert_eq!(
        [
            file_of(&whole_rs(
                &entry(A),
                "#[cfg(any())]\nconst fn sql() {}\n",
                ""
            )),
            file_of(&whole_rs(
                &format!("    # [cfg(any())]\n{}", entry(A)),
                "",
                ""
            )),
            file_of(&in_numbered),
            file_of(&inner),
            file_of(&whole_rs(&entry(A), "fn r#sql() {}\n", "")),
            file_of(&whole_rs(
                &entry(A),
                "// #[cfg(any())]\nconst S: &str = \"#[x]\";\n",
                ""
            )),
            file_of(&whole_rs(
                &entry(A),
                "#[derive(Debug, Clone, Copy, Default)]\nstruct D;\n",
                ""
            )),
        ],
        [
            vec![has("#[cfg(any())]", ATTRIBUTE)],
            vec![has("#[cfg(any())]", ATTRIBUTE)],
            vec![has("#[cfg(any())]", ATTRIBUTE)],
            vec![has("#![allow(unused)]", ATTRIBUTE)],
            vec![has("r#sql", RAW)],
            vec![],
            vec![has("#[derive(Debug,Clone,Copy,Default)]", ATTRIBUTE)],
        ]
    );
}

#[test]
fn refuses_a_use_but_the_files_own_an_alias_or_one_from_the_crate_among_them() {
    assert_eq!(
        [
            "use crate::evil::sql;\n",
            "use std::collections::BTreeMap as sql;\n",
            "use std::*;\n",
            "fn g() {\n    use super::sql;\n}\n",
        ]
        .map(|above| file_of(&whole_rs(&entry(A), above, ""))),
        [
            vec![has("use crate::evil::sql;", USE)],
            vec![has("use std::collections::BTreeMap as sql;", USE)],
            vec![has("use std::*;", USE)],
            vec![has("use super::sql;", USE)],
        ]
    );
}

#[test]
fn refuses_a_macro_but_include_str_and_format_spaced_or_not() {
    assert_eq!(
        [
            "fn g() {\n    include ! (\"x.rs\");\n}\n",
            "fn g() -> bool {\n    !(true) && x!{}\n}\n",
            "fn g() -> u8 {\n    std::include_str!(\"x\").len() as u8 + if !(true) { 0 } else { 1 }\n}\n",
        ]
        .map(|below| file_of(&whole_rs(&entry(A), "", below))),
        [vec![has("include!", MACRO)], vec![has("x!", MACRO)], vec![]]
    );
}

#[test]
fn reads_byte_and_c_literals_as_literals_so_a_quote_in_one_hides_nothing_after_it() {
    for literal in [
        "b'\"'",
        "b'\\''",
        "b'\\\\'",
        "b\"\\\"\"",
        "br\"\\\"",
        "br#\"\\\"#",
        "c\"\\\"\"",
        "cr\"\\\"",
        "cr#\"\\\"#",
    ] {
        let above = format!("const Q: &[u8] = &{literal};\nmacro_rules! m {{}}\n");
        assert_eq!(
            file_of(&whole_rs(&entry(A), &above, "")),
            [has("macro_rules", REBINDS)],
            "{literal}"
        );
    }
}

#[test]
fn refuses_a_raw_identifier_and_a_name_that_isnt_ascii_and_takes_a_literal_that_isnt() {
    assert_eq!(
        [
            "const r#SEP: &str = \"-\";\n",
            "fn \u{e9}() {}\nfn \u{e0}\u{e9}() {}\n",
            "// \u{e9}\nconst S: &str = \"\u{e9}\";\nconst T: char = '\u{e9}';\n",
        ]
        .map(|above| file_of(&whole_rs(&entry(A), above, ""))),
        [
            vec![has("r#SEP", RAW)],
            vec![has("\u{e0}\u{e9}", ASCII)],
            vec![],
        ]
    );
}

#[test]
fn refuses_either_list_defined_other_than_once_a_copy_in_a_fn_too() {
    assert_eq!(
        [
            file_of(&whole_rs(
                &entry(A),
                "",
                "pub const MIGRATIONS: &[Migration] = &[];\n"
            )),
            file_of(&whole_rs(
                &entry(A),
                "",
                "fn g() {\n    const MIGRATIONS: &[Migration] = &[];\n}\n"
            )),
            file_of(&whole_rs(
                &entry(A),
                "const D: &str = r#\"pub const MIGRATIONS: &[Migration] = &[];\"#;\n",
                ""
            )),
            file_of(&whole_rs(&entry(A), "", "").replace("NUMBERED_MIGRATIONS", "NUMBERED")),
        ],
        [
            vec![at_file(
                "defines MIGRATIONS 2 times; this rule reads it only where there is one."
            )],
            vec![at_file(
                "defines MIGRATIONS 2 times; this rule reads it only where there is one."
            )],
            vec![],
            vec![at_file(
                "defines NUMBERED_MIGRATIONS 0 times; this rule reads it only where there is one."
            )],
        ]
    );
}

#[test]
fn leaves_a_file_that_does_not_parse_to_the_rust_family_and_refuses_one_not_there() {
    let mid_file = whole_rs(&entry(A), "#![allow(unused)]\n", "");
    let tree = store(&mid_file, &[A]);
    let sources = Sources::read(&tree);
    assert_eq!(
        sources
            .failures
            .iter()
            .map(|f| (f.rule, f.file.as_str()))
            .collect::<Vec<_>>(),
        [("rust.unparsed", MIGRATIONS_FILE)]
    );
    assert_eq!(
        home_failures(STORE, &tree, &sources, Err("no main")),
        Vec::<Finding>::new()
    );
    let mut gone = store(&mid_file, &[A]);
    gone.remove(MIGRATIONS_FILE);
    assert_eq!(
        printed(&home_failures(
            STORE,
            &gone,
            &Sources::read(&gone),
            Ok(&tree)
        )),
        [at_file(
            "isn't there to list the migrations; the store's migrations are listed there."
        )]
    );
}

// migrationCrateFailures

#[test]
fn reads_every_source_under_the_crates_src_and_its_manifest_lib_rs_among_them() {
    let mut tree = store(&store_rs(&entry(A), &[A]), &[A]);
    let shadow = "macro_rules! include_str {\n    ($x:expr) => { \"\" };\n}\nmod migrations;\n";
    tree.insert("crates/bazhen-store/src/lib.rs", shadow);
    tree.insert(
        "crates/bazhen-store/src/deep/er.rs",
        "include!(\"x.rs\");\n",
    );
    tree.insert("crates/bazhen-store/src/notes.md", "macro_rules!");
    tree.insert("crates/bazhen-store/build.rs", "macro_rules! m {}\n");
    tree.insert("crates/bazhen-stores/src/lib.rs", "macro_rules! m {}\n");
    tree.insert("crates/bazhen-store-x/src/lib.rs", "macro_rules! m {}\n");
    tree.insert(
        "crates/bazhen-store/Cargo.toml",
        "[package]\nname = \"bazhen-store\"\n\n[lib]\npath = \"src/other.rs\"\n",
    );
    let found = found(&tree, &tree);
    assert_eq!(
        [
            of(&found, "migrations.crate"),
            of(&found, "migrations.manifest")
        ],
        [
            vec![
                format!("crates/bazhen-store/src/deep/er.rs: has `include!`; {CRATE_WHY}"),
                format!("crates/bazhen-store/src/lib.rs: has `macro_rules`; {CRATE_WHY}"),
            ],
            vec![
                "crates/bazhen-store/Cargo.toml: [lib] sets a path; the migration rule reads the \
                 crate as cargo finds it by default, under src/, so a target may set none."
                    .to_owned()
            ],
        ]
    );
}

/// What `crate_failures` finds in the store crate's `src/` holding `files`, with `Migration` the
/// type the migrations file defines.
fn crate_of(files: &[(&str, &str)]) -> Vec<String> {
    let tree: MemTree = files
        .iter()
        .map(|(path, text)| (format!("{MIGRATIONS_CRATE}/src/{path}"), *text))
        .collect();
    let types = ["Migration".to_owned()].into();
    printed(&crate_failures(STORE, &Sources::read(&tree), &types))
}

fn crate_finding(what: &str) -> String {
    format!("crates/bazhen-store/src/lib.rs: has `{what}`; {CRATE_WHY}")
}

#[test]
fn refuses_a_macro_rules_anywhere_in_the_crate_as_one_ahead_of_mod_migrations_shadows_stds() {
    assert_eq!(
        [
            crate_of(&[(
                "lib.rs",
                "macro_rules! include_str {\n    ($x:expr) => { \"\" };\n}\nmod migrations;\n"
            )]),
            crate_of(&[(
                "lib.rs",
                "// macro_rules! x {}\nconst S: &str = \"macro_rules!\";\nmod migrations;\n"
            )]),
        ],
        [vec![crate_finding("macro_rules")], vec![]]
    );
}

#[test]
fn refuses_extern_crate_which_could_rename_a_crate_the_held_code_names() {
    assert_eq!(
        [
            crate_of(&[(
                "lib.rs",
                "extern crate evil as rusqlite;\nmod migrations;\n"
            )]),
            crate_of(&[(
                "lib.rs",
                "// extern crate x;\nextern \"C\" {}\nmod migrations;\n"
            )]),
        ],
        [vec![crate_finding("extern crate")], vec![]]
    );
}

#[test]
fn reads_a_char_after_a_number_as_a_char_so_a_quote_in_it_hides_nothing_after_it() {
    for number in ["1", "1u8", "0x1f"] {
        let lib = format!(
            "const _: &str = stringify!({number}'\"');\n\
             macro_rules! include_str {{\n    ($x:expr) => {{ \"\" }};\n}}\n"
        );
        assert_eq!(
            crate_of(&[("lib.rs", &lib)]),
            [crate_finding("macro_rules")],
            "{number}"
        );
    }
}

#[test]
fn refuses_include_which_compiles_a_file_this_rule_doesnt_read_and_takes_include_str() {
    assert_eq!(
        [
            crate_of(&[("lib.rs", "include ! (\"evil.rs\");\n")]),
            crate_of(&[(
                "lib.rs",
                "const S: &str = include_str!(\"x.sql\");\n// include!(\"x.rs\")\n"
            )]),
        ],
        [vec![crate_finding("include!")], vec![]]
    );
}

#[test]
fn refuses_macro_use_which_brings_another_crates_macros_into_every_module() {
    assert_eq!(
        [
            crate_of(&[("lib.rs", "#[macro_use]\nextern crate evil;\n")]),
            crate_of(&[("lib.rs", "#[macro_use]\nmod m;\n")]),
        ],
        [
            vec![crate_finding("macro_use"), crate_finding("extern crate")],
            vec![crate_finding("macro_use")],
        ]
    );
}

#[test]
fn refuses_a_path_attribute_spaced_or_in_cfg_attr_and_takes_a_path_that_isnt_one() {
    // TS printed the attribute with its literals blanked (`#[path=]`); this rule prints it as
    // written, compacted.
    assert_eq!(
        [
            "# [ path = \"evil.rs\" ]\nmod migrations;\n",
            "#[cfg_attr(all(), path = \"evil.rs\")]\nmod migrations;\n",
            "#![path = \"evil.rs\"]\n",
            "#[error(\"{}\", path.display())]\nstruct E {\n    path: PathBuf,\n}\n",
            "#[x(path == 1)]\nstruct E;\n",
        ]
        .map(|lib| crate_of(&[("lib.rs", lib)])),
        [
            vec![crate_finding("#[path=\"evil.rs\"]")],
            vec![crate_finding("#[cfg_attr(all(),path=\"evil.rs\")]")],
            vec![crate_finding("#![path=\"evil.rs\"]")],
            vec![],
            vec![],
        ]
    );
}

#[test]
fn refuses_another_file_implementing_a_type_the_file_defines_inherently_or_by_a_trait() {
    let implements = |path: &str| {
        format!(
            "crates/bazhen-store/src/{path}: implements Migration, which \
             crates/bazhen-store/src/migrations.rs defines; a method held migration code calls \
             could be one this rule doesn't hold, so nothing may."
        )
    };
    assert_eq!(
        crate_of(&[
            ("a.rs", "impl Other {}\n// impl Migration {}\n"),
            ("b.rs", "impl crate::Migration {\n    fn x(&self) {}\n}\n"),
            ("c.rs", "impl std::ops::Deref for Migration {}\n"),
            ("migrations.rs", "impl Migration {}\n"),
        ]),
        [implements("b.rs"), implements("c.rs")]
    );
    // Read through `failures`: the types are the ones the migrations file defines, wherever.
    let rs = store_rs(&entry(A), &[A]).replace(
        "fn name_every_agent",
        "fn helper() {\n    struct Inner;\n}\n\nfn name_every_agent",
    );
    let mut tree = store(&rs, &[A]);
    tree.insert(
        "crates/bazhen-store/src/x.rs",
        "impl Inner {}\nimpl Clone for Migration {}\n",
    );
    assert_eq!(
        of(&found(&tree, &tree), "migrations.impl"),
        [
            "crates/bazhen-store/src/x.rs: implements Inner, which \
             crates/bazhen-store/src/migrations.rs defines; a method held migration code calls \
             could be one this rule doesn't hold, so nothing may."
                .to_owned(),
            implements("x.rs"),
        ]
    );
}

// crateManifestFailures

fn manifest_of(manifest: Option<&str>) -> Vec<String> {
    let mut tree = MemTree::default();
    if let Some(manifest) = manifest {
        tree.insert("crates/bazhen-store/Cargo.toml", manifest);
    }
    printed(&manifest_failures(STORE, &tree))
}

#[test]
fn takes_a_manifest_that_sets_no_targets_path() {
    assert_eq!(
        manifest_of(Some(
            "[package]\nname = \"bazhen-store\"\n\n[lib]\ndoctest = false\n\n[[bin]]\nname = \"x\"\n"
        )),
        Vec::<String>::new()
    );
}

#[test]
fn refuses_a_path_in_lib_or_any_target_which_points_the_crate_past_src_lib_rs() {
    let sets = |target: &str| {
        format!(
            "crates/bazhen-store/Cargo.toml: {target} sets a path; the migration rule reads the \
             crate as cargo finds it by default, under src/, so a target may set none."
        )
    };
    assert_eq!(
        [
            manifest_of(Some("[lib]\npath = \"src/other.rs\"\n")),
            manifest_of(Some("lib = { path = \"x.rs\" }\n")),
            manifest_of(Some(
                "[[bin]]\nname = \"x\"\npath = \"x.rs\"\n\n[[test]]\nname = \"y\"\npath = \"y.rs\"\n"
            )),
            manifest_of(Some(
                "[[bench]]\nname = \"x\"\npath = \"x.rs\"\n\n[[example]]\nname = \"y\"\npath = \"y.rs\"\n"
            )),
        ],
        [
            vec![sets("[lib]")],
            vec![sets("[lib]")],
            vec![sets("[[bin]]"), sets("[[test]]")],
            vec![sets("[[bench]]"), sets("[[example]]")],
        ]
    );
}

#[test]
fn fails_rather_than_reads_nothing_on_a_manifest_that_isnt_toml_or_isnt_there() {
    let unread = "crates/bazhen-store/Cargo.toml: isn't TOML this rule can read, so it can't say \
                  where the library is.";
    assert_eq!(
        [
            manifest_of(Some("[lib\npath = 'x.rs'\n")),
            manifest_of(None)
        ],
        [vec![unread.to_owned()], vec![unread.to_owned()]]
    );
}

// migrationSourceFailures

fn sources_of_entries(entries: &str) -> Vec<String> {
    printed(&source_failures(
        STORE,
        &lists_of(&migrations_rs(entries, &[])).entries,
    ))
}

fn not_own(name: &str, text: &str) -> String {
    at_file(&format!(
        "lists {name} as {text}; each is sql(\"<name>\", include_str!(\"migrations/<name>.sql\")), \
         alone or in a Migration with run: Some(<fn>) and nothing else."
    ))
}

#[test]
fn takes_entries_that_each_include_their_own_file_with_code_or_without() {
    assert_eq!(
        sources_of_entries(&(entry(A) + &with_run(B, "name_every_agent"))),
        Vec::<String>::new()
    );
    // rustc reads a raw string or an escape as the string it is, and so does this rule.
    assert_eq!(
        sources_of_entries(&format!(
            "    sql(r\"{A}\", include_str!(r#\"migrations/{A}.sql\"#),),\n    sql(\"\\x32{}\", \
             include_str!(\"migrations/{B}.sql\")),\n",
            B.get(1..).unwrap()
        )),
        Vec::<String>::new()
    );
}

#[test]
fn refuses_sql_from_another_migrations_file_sql_inline_a_file_with_no_name_and_sql_overridden() {
    assert_eq!(
        [
            format!("    sql(\"{A}\", include_str!(\"migrations/{B}.sql\")),\n"),
            format!("    sql(\"{A}\", \"CREATE TABLE a (x)\"),\n"),
            format!("    sql(NAME, include_str!(\"migrations/{B}.sql\")),\n"),
            format!(
                "    Migration {{ sql: PATCHED, ..sql(\"{A}\", include_str!(\"migrations/{A}.sql\")) }},\n"
            ),
        ]
        .map(|entries| sources_of_entries(&entries)),
        [
            vec![not_own(A, &format!("sql(\"{A}\",include_str!(\"migrations/{B}.sql\"))"))],
            vec![not_own(A, &format!("sql(\"{A}\",\"CREATE TABLE a (x)\")"))],
            vec![not_own(
                "a migration with no name",
                &format!("sql(NAME,include_str!(\"migrations/{B}.sql\"))")
            )],
            vec![not_own(A, &format!("Migration{{sql:PATCHED,..{}}}", own(A)))],
        ]
    );
}

#[test]
fn refuses_an_entry_of_any_other_shape_than_the_two() {
    let file = format!("include_str!(\"migrations/{A}.sql\")");
    for entry in [
        format!("crate::sql(\"{A}\", {file})"),
        format!("sql::<u8>(\"{A}\", {file})"),
        format!("sql(\"{A}\", {file}, 1)"),
        format!("sql(\"{A}\", std::include_str!(\"migrations/{A}.sql\"))"),
        format!("sql(\"{A}\", include_str!(\"migrations/{A}.sql\", \"x\"))"),
        format!("sql(\"{A}\", include_str!(concat!(\"migrations/{A}\", \".sql\")))"),
        format!("#[cfg(all())] sql(\"{A}\", {file})"),
        format!("Migration {{ run: Some(crate::f), ..sql(\"{A}\", {file}) }}"),
        format!("Migration {{ run: Some(f), name: \"x\", ..sql(\"{A}\", {file}) }}"),
        format!("Migration {{ run: None, ..sql(\"{A}\", {file}) }}"),
        format!("Migration {{ run: Some(f), ..sql(\"{A}\", \"x\") }}"),
        format!("crate::Migration {{ run: Some(f), ..sql(\"{A}\", {file}) }}"),
        "Migration { run: Some(f) }".to_owned(),
        format!("{{ sql(\"{A}\", {file}) }}"),
    ] {
        let read = lists_of(&migrations_rs(&format!("    {entry},\n"), &[]));
        assert!(
            read.entries.iter().all(|e| !e.own) && read.entries.len() == 1,
            "{entry}: {:?}",
            read.entries
        );
        assert_eq!(source_failures(STORE, &read.entries).len(), 1, "{entry}");
    }
}

// shippedEntryFailures

/// The migrations file with `entries`, and a tree of it with a file for each of A, B and C.
fn tree_with(entries: &str) -> MemTree {
    store(&store_rs(entries, &[A]), &[A, B, C])
}

fn entry_changes(base: &str, now: &str) -> Vec<String> {
    of(
        &found(&tree_with(now), &tree_with(base)),
        "migrations.shipped-entry",
    )
}

#[test]
fn takes_shipped_entries_unchanged_reflowed_or_commented_and_new_ones_after_them() {
    let base = entry(A) + &with_run(B, "name_every_agent");
    let reflowed = format!(
        "    sql(\"{A}\", include_str!(\"migrations/{A}.sql\")), // the first\n    \
         Migration {{ run: Some(name_every_agent), ..sql(\"{B}\", \
         include_str!(\"migrations/{B}.sql\")) }},\n{}",
        entry(C)
    );
    assert_eq!(entry_changes(&base, &reflowed), Vec::<String>::new());
    let (now, base) = (tree_with(&reflowed), store(&store_rs(&base, &[A]), &[A, B]));
    assert_eq!(printed(&found(&now, &base)), Vec::<String>::new());
}

#[test]
fn refuses_a_shipped_entry_whose_sql_is_overridden_by_name_or_inline_or_that_gains_a_run() {
    let base = entry(A) + &with_run(B, "name_every_agent");
    let patched = |sql: &str| {
        format!(
            "    Migration {{ sql: {sql}, ..sql(\"{A}\", include_str!(\"migrations/{A}.sql\")) }},\n"
        )
    };
    let changes = vec![at_file(&format!(
        "changes {A}'s entry in MIGRATIONS from main's. {SHIPPED_MESSAGE}"
    ))];
    assert_eq!(
        [
            entry_changes(
                &base,
                &(patched("PATCHED") + &with_run(B, "name_every_agent"))
            ),
            entry_changes(
                &base,
                &(patched("\"DROP TABLE a\"") + &with_run(B, "name_every_agent"))
            ),
            entry_changes(&entry(A), &with_run(A, "name_every_agent")),
        ],
        [changes.clone(), changes.clone(), changes]
    );
}

// shippedCodeFailures

/// The held code of the TS cases: `sql`, a run and the helper it calls, with `step` and `helper`
/// in their bodies.
fn code(step: &str, helper: &str) -> String {
    format!(
        "{SQL_FN}\nfn name_every_agent(db: &Connection) -> Result<()> {{\n    \
         let b = base_at_24(\"{step}\");\n    Ok(())\n}}\n\n\
         fn base_at_24(project: &str) -> String {{\n    \
         if project.is_empty() {{ \"{helper}\".to_owned() }} else {{ project.into() }}\n}}\n"
    )
}

fn shipped_base() -> String {
    code("p", "agent") + &migrations_rs(&(entry(A) + &with_run(B, "name_every_agent")), &[])
}

fn shipped(base: &str, now: &str) -> Vec<String> {
    printed(&shipped_code_failures(
        STORE,
        &parsed(base).file,
        &parsed(now).file,
    ))
}

fn code_changes(item: &str) -> String {
    at_file(&format!(
        "changes {item} from main's, which a shipped migration uses. {SHIPPED_MESSAGE}"
    ))
}

fn defines(item: &str, now: usize, before: usize) -> String {
    at_file(&format!(
        "defines {item} {now} times, and main's {before}, which a shipped migration uses; this \
         rule holds it only where each has exactly one."
    ))
}

/// What `held_call_failures` prints for the run refused for `why`.
fn runs(why: &str) -> String {
    at_file(&format!(
        "name_every_agent, which a shipped migration runs, {why}; this rule can't hold what it \
         would run."
    ))
}

#[test]
fn takes_the_code_shipped_migrations_run_unchanged_and_other_code_changed() {
    let base = shipped_base();
    let now = format!("{base}\nfn unrelated() {{}}\n").replace(
        "const fn sql(",
        "/// Reflowed, and documented.\nconst fn sql (",
    );
    assert_eq!(shipped(&base, &now), Vec::<String>::new());
}

#[test]
fn refuses_a_shipped_migrations_run_or_a_fn_it_calls_changed() {
    let base = shipped_base();
    assert_eq!(
        [
            shipped(
                &base,
                &base.replace("base_at_24(\"p\")", "base_at_24(\"q\")")
            ),
            shipped(
                &base,
                &base.replace("\"agent\".to_owned()", "\"agents\".to_owned()")
            ),
        ],
        [
            vec![code_changes("name_every_agent")],
            vec![code_changes("base_at_24")]
        ]
    );
}

#[test]
fn refuses_sql_changed_in_its_body_ahead_of_its_fn_or_in_its_attributes() {
    let base = shipped_base();
    // TS read an item from the start of its line, so missed an attribute on the line above.
    assert_eq!(
        [
            shipped(&base, &base.replace("run: None", "run: Some(fill)")),
            shipped(&base, &base.replace("const fn sql", "fn sql")),
            shipped(
                &base,
                &base.replace("const fn sql", "#[inline]\nconst fn sql")
            ),
        ],
        [
            vec![code_changes("sql")],
            vec![code_changes("sql")],
            vec![code_changes("sql")]
        ]
    );
}

#[test]
fn fails_rather_than_holds_nothing_for_a_fn_it_finds_at_neither_only_one_or_twice() {
    let base = shipped_base();
    let lists_only = migrations_rs(&entry(A), &[]);
    assert_eq!(
        [
            shipped(&lists_only, &lists_only),
            shipped(&base, &base.replace("fn base_at_24(", "fn base_at_25(")),
            shipped(
                &base,
                &format!("{base}\nmod tests {{\n    fn base_at_24() {{}}\n}}\n")
            ),
        ],
        [
            vec![defines("sql", 0, 0)],
            vec![defines("base_at_24", 0, 1)],
            vec![defines("base_at_24", 2, 1)],
        ]
    );
}

#[test]
fn refuses_an_item_shipped_code_names_defined_anew_a_type_it_uses_among_them() {
    let base = shipped_base();
    assert_eq!(
        [
            shipped(&base, &format!("type String = u8;\n{base}")),
            shipped(
                &base,
                &format!("#[cfg(any())]\nconst fn sql() {{}}\n{base}")
            ),
        ],
        [vec![defines("String", 1, 0)], vec![defines("sql", 2, 1)]]
    );
}

#[test]
fn holds_a_const_a_format_string_captures_and_refuses_a_capture_the_file_doesnt_define() {
    let captured = |name: &str, value: &str| {
        format!("const {name}: &str = \"{value}\";\n")
            + &shipped_base().replace(
                "    Ok(())",
                "    let s = format!(\"{b:?}{{x}}{SEP}{:>w$}\", 1, w = 2);\n    Ok(())",
            )
    };
    assert_eq!(
        [
            shipped(&captured("SEP", "-"), &captured("SEP", "_")),
            shipped(&captured("SEPS", "-"), &captured("SEPS", "-")),
        ],
        [
            vec![code_changes("SEP")],
            vec![runs(
                "captures SEP in format!, which isn't defined in the file or bound in it"
            )],
        ]
    );
}

#[test]
fn reads_the_names_a_macros_strings_capture_and_only_those() {
    let toks = flatten(
        "format!(\"{a} {b:?} {c:>w$.p$} {{d}} {0} {:e$} x$ {f}\", g)"
            .parse()
            .unwrap(),
    );
    assert_eq!(
        format_captures(&toks),
        ["a", "b", "c", "w", "p", "e", "x", "f"]
    );
    let macros = flatten(
        "println!(\"{a}\"); assert_eq!(x, (y), \"{b}\"); write!(f, \"{c}\")"
            .parse()
            .unwrap(),
    );
    assert_eq!(format_captures(&macros), ["a", "b", "c"]);
    let elsewhere = flatten("let s = \"{a}\"; format!(A, [\"{b}\"])".parse().unwrap());
    assert_eq!(format_captures(&elsewhere), Vec::<String>::new());
}

#[test]
fn reads_a_char_after_a_keyword_in_held_code_as_a_char_so_it_hides_no_call_after_it() {
    let held = code("p", "agent").replace(
        "    Ok(())",
        "    let c = loop {\n        break '\"';\n    };\n    one();\n    Ok(())",
    );
    let text = held + &migrations_rs(&(entry(A) + &with_run(B, "name_every_agent")), &[]);
    assert_eq!(
        shipped(&text, &text),
        [runs("calls one, which isn't defined in the file")]
    );
}

#[test]
fn refuses_held_code_calling_what_it_cant_follow_self_a_path_an_fn_not_in_the_file() {
    let list = migrations_rs(&(entry(A) + &with_run(B, "name_every_agent")), &[]);
    let held = |call: &str| {
        code("p", "agent").replace("    Ok(())", &format!("    {call};\n    Ok(())")) + &list
    };
    let path = |path: &str| {
        runs(&format!(
            "names {path}, which isn't one of String::with_capacity, BTreeMap::new, rusqlite::Result"
        ))
    };
    let calls_one = runs("calls one, which isn't defined in the file");
    assert_eq!(
        [
            "self.x()",
            "crate::evil::one()",
            "Evil::one()",
            "<u8 as X>::one()",
            "one()",
            "one::<u8>()",
            "let f = |x: u8| x; f(1); \"a\".len(); String::with_capacity(2); Some(1)",
        ]
        .map(|call| shipped(&held(call), &held(call))),
        [
            vec![runs("names self")],
            vec![path("crate::evil::one")],
            vec![path("Evil::one")],
            vec![path("::one")],
            vec![calls_one.clone()],
            vec![calls_one],
            vec![],
        ]
    );
}

#[test]
fn holds_what_a_field_or_a_type_after_a_colon_names_as_it_holds_any_other_name() {
    // TS skipped any name after `:`, so a struct literal's field hid a const or a call.
    let held = |value: &str, call: &str| {
        format!("const QUERY: &str = \"{value}\";\n")
            + &shipped_base().replace(
                "    Ok(())",
                &format!(
                    "    let w = Wrap {{ s: QUERY, t: {call} }};\n    let n: u8 = 1;\n    Ok(())"
                ),
            )
    };
    assert_eq!(
        [
            shipped(&held("a", "1"), &held("DROP TABLE x", "1")),
            shipped(&held("a", "evil()"), &held("a", "evil()")),
        ],
        [
            vec![code_changes("QUERY")],
            vec![runs("calls evil, which isn't defined in the file")],
        ]
    );
}

#[test]
fn refuses_held_code_including_a_file_outside_migrations_which_nothing_holds() {
    let held = |path: &str| {
        shipped_base().replace(
            "    Ok(())",
            &format!("    let s = include_str!({path});\n    Ok(())"),
        )
    };
    assert_eq!(
        [
            shipped(&held("\"migrations/x.sql\""), &held("\"migrations/x.sql\"")),
            shipped(&held("\"other.sql\""), &held("\"other.sql\"")),
            shipped(
                &held("r\"migrations/x.sql\""),
                &held("r\"migrations/x.sql\"")
            ),
        ],
        [
            vec![],
            vec![runs(
                "includes \"other.sql\", which isn't a file under migrations/, where this rule \
                 holds each file to main"
            )],
            vec![runs(
                "includes r\"migrations/x.sql\", which isn't a file under migrations/, where \
                 this rule holds each file to main"
            )],
        ]
    );
}

// numberedHistoryFailures

#[test]
fn reads_the_bases_numbered_names_and_none_from_a_base_without_them() {
    assert_eq!(
        lists_of(&migrations_rs(&(entry(A) + &entry(B)), &[A, B])).numbered,
        [A, B]
    );
    // TS read no list as an empty one; this rule reads it as empty too, and says it couldn't.
    let none = lists_of(&format!(
        "pub const MIGRATIONS: &[Migration] = &[\n{}];\n",
        entry(A)
    ));
    assert_eq!(
        (none.numbered, printed(&none.unread)),
        (
            vec![],
            vec![at_file(
                "NUMBERED_MIGRATIONS isn't a const set to a `&[...]` of strings, so this rule \
                 can't read it."
            )]
        )
    );
}

fn numbered_history(base: &MemTree, numbered: &[&str]) -> Vec<String> {
    let now = store(&store_rs(&(entry(A) + &entry(B)), numbered), &[A, B]);
    of(&found(&now, base), "migrations.numbered-history")
}

#[test]
fn takes_the_same_names_or_a_base_from_before_named_migrations_and_refuses_any_change() {
    let base = store(&store_rs(&(entry(A) + &entry(B)), &[A, B]), &[A, B]);
    let before_named = store(&store_rs("", &[]), &[]);
    assert_eq!(
        [
            numbered_history(&base, &[A, B]),
            numbered_history(&before_named, &[A, B]),
            numbered_history(&base, &[B, A]),
            numbered_history(&base, &[A]),
        ],
        [
            vec![],
            vec![],
            vec![at_file(
                "NUMBERED_MIGRATIONS changed from main's; databases the numbering runner left \
                 are converted by it, so it never changes."
            )],
            vec![at_file(
                "NUMBERED_MIGRATIONS changed from main's; databases the numbering runner left \
                 are converted by it, so it never changes."
            )],
        ]
    );
}

#[test]
fn refuses_a_base_list_read_empty_when_the_base_has_migration_files_even_if_this_one_is_too() {
    let read_none = at_file(
        "read no NUMBERED_MIGRATIONS from main's list, which has migration files; this rule \
         can't hold the numbered names to an unreadable list.",
    );
    let empty = store(&store_rs(&(entry(A) + &entry(B)), &[]), &[A, B]);
    let unread = store(
        &store_rs(&(entry(A) + &entry(B)), &[]).replace("&[\n];", "&[NAME];"),
        &[A, B],
    );
    assert_eq!(
        [
            numbered_history(&empty, &[A, B]),
            numbered_history(&empty, &[]),
            numbered_history(&unread, &[]),
        ],
        [
            vec![read_none.clone()],
            vec![read_none.clone()],
            vec![read_none]
        ]
    );
}

#[test]
fn reads_past_comments_in_the_bases_list_whatever_they_hold() {
    let text = format!(
        "pub const NUMBERED_MIGRATIONS: &[&str] = &[\n    \"{A}\",\n    // [\"{C}\"] once\n    \
         /* \"{C}\", */\n    \"{B}\",\n];\n"
    );
    assert_eq!(lists_of(&text).numbered, [A, B]);
}

// What a branch changed of main's migrations directory

fn history_of(now: &MemTree, base: &MemTree) -> Vec<String> {
    of(&found(now, base), "migrations.history")
}

#[test]
fn reads_each_change_by_its_path_a_rename_as_its_old_path_removed_and_the_new_one_added() {
    // A rename is the old path removed and the new one added, which the list then refuses.
    let base = store(&store_rs(&(entry(A) + &entry(B)), &[A]), &[A, B]);
    let mut now = store(
        &store_rs(&(entry(A) + &entry(B) + &entry(C)), &[A]),
        &[A, C],
    );
    now.insert(&sql_path(A), "CREATE TABLE edited (x);\n");
    now.insert(
        &format!("{MIGRATIONS_DIR}/x.sql"),
        base.read(&sql_path(B)).unwrap(),
    );
    assert_eq!(
        history_of(&now, &base),
        [
            format!(
                "{}: edited after it was on main. {SHIPPED_MESSAGE}",
                sql_path(A)
            ),
            format!(
                "{}: removed after it was on main. {SHIPPED_MESSAGE}",
                sql_path(B)
            ),
        ]
    );
}

// The migrations' tests, append-only

const SHIPPED_TESTS: &str = "use super::*;

#[test]
fn first() {
    for (project, base) in [(\"a\", \"a\")] {
        assert_eq!(base_at_24(project), base);
    }
}

#[test]
fn second() {
    assert_eq!(format!(\"{LIMIT}\"), \"24\");
    assert!(true, \"{WIDTH}\");
}
";

/// What the rule finds of `TESTS_FILE` from `base` to `now`, either missing where `None`.
fn tests_change(base: Option<&str>, now: Option<&str>) -> Vec<String> {
    let tree = |tests: Option<&str>| {
        let mut tree = store(&store_rs(&entry(A), &[A]), &[A]);
        if let Some(tests) = tests {
            tree.insert(TESTS_FILE, tests);
        }
        tree
    };
    found(&tree(now), &tree(base))
        .iter()
        .filter(|f| f.file == TESTS_FILE && f.rule != "migrations.crate")
        .map(ToString::to_string)
        .collect()
}

/// What the rule finds of `SHIPPED_TESTS` with `added` after them.
fn appending(added: &str) -> Vec<String> {
    tests_change(
        Some(SHIPPED_TESTS),
        Some(&format!("{SHIPPED_TESTS}\n{added}")),
    )
}

fn at_tests(message: &str) -> String {
    format!("{TESTS_FILE}: {message}")
}

fn changed_test(what: &str) -> String {
    at_tests(&format!(
        "changes, moves or removes {what} from main's. A shipped test holds what a migration did \
         to users' databases: append a new test after main's."
    ))
}

fn refused_item(at: usize) -> String {
    at_tests(&format!(
        "appends item {at}, which isn't a fn, const, struct or use of named items, with no \
         attribute but #[test] and no impl or trait in it; ask the reviewer to grow what this rule \
         allows."
    ))
}

fn rebinding(name: &str) -> String {
    at_tests(&format!(
        "appends {name}, a name main's tests use, which it could rebind; name it otherwise."
    ))
}

#[test]
fn takes_tests_appended_after_mains_and_mains_reflowed_or_commented() {
    let reflowed = SHIPPED_TESTS
        .replace("#[test]\nfn first", "/// The base.\n#[test]\nfn first")
        .replace("\"24\");", "\"24\",); // a limit");
    assert_eq!(
        [
            tests_change(Some(SHIPPED_TESTS), Some(SHIPPED_TESTS)),
            tests_change(None, Some(SHIPPED_TESTS)),
            tests_change(Some(SHIPPED_TESTS), Some(&reflowed)),
            appending(
                "use std::collections::{BTreeMap, btree_map::Entry as Slot};\n\n\
                 const NAME: &str = \"x\";\n\n\
                 struct Up;\n\n\
                 /// A helper.\n\
                 fn helper() -> BTreeMap<u8, Up> {\n    BTreeMap::new()\n}\n\n\
                 #[test]\n\
                 fn upgrades() -> Result<(), String> {\n    \
                     crate::fixture::upgrades_through(\"x\");\n    Ok(())\n}\n"
            ),
        ],
        [(); 4].map(|()| Vec::<String>::new())
    );
}

#[test]
fn refuses_a_test_on_main_edited_removed_moved_or_with_an_item_ahead_of_it() {
    let second = SHIPPED_TESTS.find("#[test]\nfn second").unwrap();
    let (head, tail) = SHIPPED_TESTS.split_at(second);
    let first = head.find("#[test]").unwrap();
    let (uses, first_test) = head.split_at(first);
    assert_eq!(
        [
            tests_change(
                Some(SHIPPED_TESTS),
                Some(&SHIPPED_TESTS.replace("\"24\"", "\"25\""))
            ),
            tests_change(Some(SHIPPED_TESTS), Some(head)),
            tests_change(
                Some(SHIPPED_TESTS),
                Some(&format!("{uses}{tail}\n{first_test}"))
            ),
            tests_change(
                Some(SHIPPED_TESTS),
                Some(&format!("{uses}fn early() {{}}\n\n{first_test}{tail}"))
            ),
            tests_change(
                Some(SHIPPED_TESTS),
                Some(&SHIPPED_TESTS.replace("use super::*;", "use super::base_at_24;"))
            ),
        ],
        [
            vec![changed_test("second")],
            vec![changed_test("second")],
            vec![changed_test("first")],
            vec![changed_test("first")],
            vec![changed_test("item 1")],
        ]
    );
}

/// What the rule finds of `SHIPPED_TESTS` made `now` on a branch that adds `B`, or, `after` it is
/// on main, on one that adds nothing, where `reopened` may differ.
fn reopening(reopened: &'static [Reopened], after: bool, now: &str) -> Vec<String> {
    reopening_from(SHIPPED_TESTS, reopened, after, now)
}

/// The same, where main's tests are `main`.
fn reopening_from(
    main: &str,
    reopened: &'static [Reopened],
    after: bool,
    now: &str,
) -> Vec<String> {
    let tree = |names: &[&str], tests: &str| {
        let entries: String = names.iter().map(|name| entry(name)).collect();
        let mut tree = store(&store_rs(&entries, &[A]), names);
        tree.insert(TESTS_FILE, tests);
        tree
    };
    let base = tree(if after { &[A, B] } else { &[A] }, main);
    let now = tree(&[A, B], now);
    let home = Home { reopened, ..STORE };
    let found = home_failures(home, &now, &Sources::read(&now), Ok(&base));
    [
        of(&found, "migrations.shipped-test"),
        of(&found, "migrations.reopened"),
    ]
    .concat()
}

/// `second`, which `B` made impossible.
const SECOND: &[Reopened] = &[Reopened {
    test: "second",
    by: B,
    why: "it reads a limit",
}];

#[test]
fn takes_another_body_for_a_reopened_test_until_its_migration_is_on_main() {
    let edited = SHIPPED_TESTS.replace("\"24\"", "\"25\"");
    assert_eq!(
        [
            reopening(SECOND, false, &edited),
            reopening(SECOND, false, SHIPPED_TESTS),
            reopening(SECOND, true, SHIPPED_TESTS),
            reopening(SECOND, true, &edited),
            reopening(&[], false, &edited),
        ],
        [
            vec![],
            vec![],
            vec![],
            vec![changed_test("second")],
            vec![changed_test("second")],
        ]
    );
}

#[test]
fn holds_all_but_the_body_of_a_reopened_test_and_every_other_test_whole() {
    let second = SHIPPED_TESTS.find("#[test]\nfn second").unwrap();
    let (head, tail) = SHIPPED_TESTS.split_at(second);
    let ignored = tail.replace("#[test]", "#[test]\n#[ignore]");
    let renamed = tail.replace("second", "other");
    let returning = tail.replace("second()", "second() -> ()");
    let (uses, first) = head.split_at(head.find("#[test]").unwrap());
    let edited = tail.replace("LIMIT", "OTHER");
    assert_eq!(
        [
            reopening(SECOND, false, &format!("{head}{ignored}")),
            reopening(SECOND, false, &format!("{head}{renamed}")),
            reopening(SECOND, false, &format!("{head}{returning}")),
            reopening(SECOND, false, head),
            reopening(SECOND, false, &format!("{uses}{tail}\n{first}")),
            reopening(SECOND, false, &SHIPPED_TESTS.replace("\"a\"", "\"b\"")),
            reopening(
                SECOND,
                false,
                &format!("{head}{edited}\nconst OTHER: u8 = 24;\n")
            ),
        ],
        [
            vec![changed_test("second")],
            vec![changed_test("second")],
            vec![changed_test("second")],
            vec![changed_test("second")],
            vec![changed_test("first")],
            vec![changed_test("first")],
            vec![rebinding("OTHER")],
        ]
    );
}

#[test]
fn refuses_an_impl_or_a_trait_in_a_reopened_tests_new_body_which_reaches_every_other_test() {
    let with = |item: &str| {
        let body = format!("fn second() {{\n    {item}");
        reopening(
            SECOND,
            false,
            &SHIPPED_TESTS.replace("fn second() {", &body),
        )
    };
    assert_eq!(
        [
            with("impl Migration { fn clone(&self) -> u8 { 1 } }"),
            with("trait Copied { fn copied(&self) {} }"),
            with("made! { impl Migration {} }"),
            with("struct Up;"),
        ],
        [
            vec![changed_test("second")],
            vec![changed_test("second")],
            vec![changed_test("second")],
            vec![],
        ]
    );
}

#[test]
fn refuses_to_reopen_a_helper_which_every_test_that_calls_it_would_change_with() {
    let helper = SHIPPED_TESTS.replace("#[test]\nfn second", "fn second");
    let edited = helper.replace("\"24\"", "\"25\"");
    assert_eq!(
        reopening_from(&helper, SECOND, false, &edited),
        [
            changed_test("second"),
            format!(
                "{REOPENED_FILE}: reopens second, as it reads a limit, but main has no such test."
            ),
        ]
    );
}

#[test]
fn refuses_to_reopen_a_test_main_hasnt_or_for_a_migration_not_listed() {
    const NEITHER: &[Reopened] = &[
        Reopened {
            test: "third",
            by: B,
            why: "it reads a limit",
        },
        Reopened {
            test: "second",
            by: C,
            why: "it reads a limit",
        },
    ];
    let edited = SHIPPED_TESTS.replace("\"a\"", "\"b\"");
    let line = |test: &str, why: &str| {
        format!("{REOPENED_FILE}: reopens {test}, as it reads a limit, but {why}.")
    };
    assert_eq!(
        reopening(NEITHER, false, &edited),
        [
            changed_test("first"),
            line("third", "main has no such test"),
            line("second", &format!("{C} isn't listed")),
        ]
    );
}

#[test]
fn refuses_the_tests_removed_or_an_inner_attribute_over_them() {
    assert_eq!(
        [
            tests_change(Some(SHIPPED_TESTS), None),
            tests_change(
                Some(SHIPPED_TESTS),
                Some(&format!("#![cfg(any())]\n{SHIPPED_TESTS}"))
            ),
            tests_change(
                Some(SHIPPED_TESTS),
                Some(&format!("//! The migrations' tests.\n{SHIPPED_TESTS}"))
            ),
        ],
        [
            vec![at_tests(&format!(
                "removed after it was on main. {SHIPPED_MESSAGE}"
            ))],
            vec![at_tests(
                "changes main's inner attributes, which apply to every shipped test."
            )],
            vec![],
        ]
    );
}

#[test]
fn refuses_an_appended_item_but_a_fn_const_struct_or_named_use_with_only_test_and_no_impl_or_trait()
{
    assert_eq!(
        [
            appending("struct Up;\n\nimpl Up {\n    fn up() {}\n}\n"),
            appending("macro_rules! up {\n    () => {};\n}\n"),
            appending("mod up {}\n"),
            appending("static UP: u8 = 1;\n"),
            appending("use std::collections::*;\n"),
            appending("use std::collections::{BTreeMap, btree_map::*};\n"),
            appending("#[test]\n#[ignore]\nfn up() {}\n"),
            appending("#[cfg(test)]\nfn up() {}\n"),
            appending(
                "const _: () = {\n    impl crate::Store {\n        fn len(&self) -> usize {\n            \
                 0\n        }\n    }\n};\n"
            ),
            appending("fn up() {\n    trait Len {\n        fn len(&self) -> usize;\n    }\n}\n"),
        ],
        [
            vec![refused_item(5)],
            vec![refused_item(4)],
            vec![refused_item(4)],
            vec![refused_item(4)],
            vec![refused_item(4)],
            vec![refused_item(4)],
            vec![refused_item(4)],
            vec![refused_item(4)],
            vec![refused_item(4)],
            vec![refused_item(4)],
        ]
    );
}

#[test]
fn refuses_an_appended_item_binding_a_name_mains_tests_use_a_macros_capture_or_self_among_them() {
    assert_eq!(
        [
            appending("fn base_at_24(_: &str) -> &str {\n    \"\"\n}\n"),
            appending("const base: &str = \"a\";\n"),
            appending("use std::convert::identity as project;\n"),
            appending("use std::{collections::BTreeMap, u8::MAX as LIMIT};\n"),
            appending("struct r#first;\n"),
            appending("use super::base_at_24::{self};\n"),
            appending("const WIDTH: usize = 1;\n"),
        ],
        [
            vec![rebinding("base_at_24")],
            vec![rebinding("base")],
            vec![rebinding("project")],
            vec![rebinding("LIMIT")],
            vec![rebinding("first")],
            vec![rebinding("base_at_24")],
            vec![rebinding("WIDTH")],
        ]
    );
}

#[test]
fn refuses_the_test_module_dropped_from_the_migrations_file_where_main_has_it() {
    let with = store_rs(&entry(A), &[A]);
    let without = with.replace("#[cfg(test)]\nmod tests;\n", "");
    let change = |base: &str, now: &str| {
        of(
            &found(&store(now, &[A]), &store(base, &[A])),
            "migrations.shipped-test",
        )
    };
    assert_eq!(
        [
            change(&with, &without),
            change(&with, &with),
            change(&without, &without),
        ],
        [
            vec![at_file(
                "no longer has #[cfg(test)]mod tests;, which compiles main's tests of the \
                 migrations; keep it."
            )],
            vec![],
            vec![],
        ]
    );
}

#[test]
fn fails_rather_than_holds_nothing_on_tests_it_cant_read() {
    assert_eq!(
        [
            tests_change(Some("fn () {}\n"), Some(SHIPPED_TESTS)),
            tests_change(Some(SHIPPED_TESTS), Some("fn () {}\n")),
        ],
        [
            vec![at_tests(
                "can't read it at the merge base with main, so this rule can't hold main's tests \
                 to it: line 1: expected identifier"
            )],
            vec![at_tests(
                "can't be read as Rust: line 1: expected identifier"
            )],
        ]
    );
}

#[test]
fn takes_migrations_added_after_the_ones_on_main() {
    let base = store(&store_rs(&(entry(A) + &entry(B)), &[A]), &[A, B]);
    let now = store(
        &store_rs(
            &(entry(A) + &entry(B) + &with_run(C, "name_every_agent")),
            &[A],
        ),
        &[A, B, C],
    );
    assert_eq!(printed(&found(&now, &base)), Vec::<String>::new());
}

#[test]
fn fails_rather_than_checks_nothing_without_a_merge_base() {
    let tree = store(&store_rs(&entry(A), &[A]), &[A]);
    assert_eq!(
        [
            printed(&home_failures(
                STORE,
                &tree,
                &Sources::read(&tree),
                Ok(&tree)
            )),
            printed(&home_failures(
                STORE,
                &tree,
                &Sources::read(&tree),
                Err("fatal: Not a valid object name origin/main")
            )),
        ],
        [
            vec![],
            vec![format!(
                "{MIGRATIONS_DIR}: no merge base with main to check shipped migrations against \
                 (a shallow clone needs fetch-depth: 0): fatal: Not a valid object name origin/main"
            )],
        ]
    );
}

#[test]
fn fails_rather_than_checks_nothing_when_the_base_has_no_list_to_read() {
    let now = store(&store_rs(&entry(A), &[A]), &[A]);
    let cant = |why: &str| {
        vec![at_file(&format!(
            "can't read it at the merge base with main, so this rule can't hold main's \
             migrations to it: {why}"
        ))]
    };
    let mut gone = store(&store_rs(&entry(A), &[A]), &[A]);
    gone.remove(MIGRATIONS_FILE);
    let mut binary = store("", &[A]);
    binary.insert(MIGRATIONS_FILE, [0xff_u8, 0xfe]);
    let unparsed = store("const X: u8 = ;\n", &[A]);
    assert_eq!(
        [
            of(&found(&now, &gone), "migrations.base"),
            of(&found(&now, &binary), "migrations.base"),
            of(&found(&now, &unparsed), "migrations.base"),
        ],
        [
            cant("not in the tree"),
            cant("it isn't UTF-8"),
            cant("line 1: expected an expression"),
        ]
    );
    // Nothing else of main's is held to a base it can't read.
    assert_eq!(printed(&found(&now, &gone)), cant("not in the tree"));
}

#[test]
fn refuses_a_base_list_read_short_of_the_bases_files() {
    let now = store(&store_rs(&(entry(A) + &entry(B)), &[A]), &[A, B]);
    let short = store(&store_rs(&entry(A), &[A]), &[A, B]);
    let unnamed = store(
        &store_rs(
            &(entry(A) + &format!("    sql(NAME, include_str!(\"migrations/{B}.sql\")),\n")),
            &[A],
        ),
        &[A, B],
    );
    let read = |n: usize| {
        vec![at_file(&format!(
            "read {n} migrations from main's list, which has 2 files; this rule can't hold \
             main's migrations to an unreadable list."
        ))]
    };
    assert_eq!(
        [
            of(&found(&now, &now), "migrations.base"),
            of(&found(&now, &short), "migrations.base"),
            of(&found(&now, &unnamed), "migrations.base"),
        ],
        [vec![], read(1), read(1)]
    );
}

// numberedFailures

#[test]
fn refuses_numbered_migrations_swapped_or_one_missing_and_takes_them_first_in_order() {
    let names = |names: &[&str]| names.iter().map(|n| (*n).to_owned()).collect::<Vec<_>>();
    let wrong = vec![at_file(
        "MIGRATIONS doesn't start with NUMBERED_MIGRATIONS in order, so a database from the \
         runner that numbered them would record the wrong ones as run.",
    )];
    assert_eq!(
        [
            printed(&numbered_failures(
                STORE,
                &names(&[B, A, C]),
                &names(&[A, B])
            )),
            printed(&numbered_failures(STORE, &names(&[A]), &names(&[A, B]))),
            printed(&numbered_failures(
                STORE,
                &names(&[A, B, C]),
                &names(&[A, B])
            )),
            printed(&numbered_failures(STORE, &names(&[A, B]), &names(&[]))),
        ],
        [wrong.clone(), wrong, vec![], vec![]]
    );
}

// migrationHistoryFailures

#[test]
fn refuses_a_list_that_drops_reorders_or_puts_a_new_one_before_migrations_on_main() {
    let base = store(&store_rs(&(entry(A) + &entry(B)), &[]), &[A, B]);
    let now = |entries: &str| store(&store_rs(entries, &[]), &[A, B, C]);
    let order =
        at_file("changes the order of the migrations that were on main; add new ones after them.");
    assert_eq!(
        [
            history_of(&now(&entry(A)), &base),
            history_of(&now(&(entry(B) + &entry(A))), &base),
            history_of(&now(&(entry(A) + &entry(C) + &entry(B))), &base),
        ],
        [
            vec![at_file(&format!("no longer lists {B}."))],
            vec![order.clone()],
            vec![order],
        ]
    );
}

#[test]
fn is_one_of_the_rules_check_runs() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut tree = joined(store(&store_rs(&entry(A), &[A]), &[A]), &tested_layer(&[B]));
    for list in ["signals", "decoders", "crates", "tests", "content"] {
        let path = format!("standards/{list}.toml");
        tree.insert(&path, std::fs::read(root.join(&path)).unwrap());
    }
    let found = crate::check(&tree, Err("no metadata"), Err("no main"));
    assert_eq!(
        of(&found, "migrations.base"),
        [MIGRATIONS_DIR, "crates/bazhen-work/src/migrations"].map(|dir| format!(
            "{dir}: no merge base with main to check shipped migrations against (a shallow clone \
             needs fetch-depth: 0): no main"
        ))
    );
}

// A layer's migrations

/// The work layer, the first of `HOMES` past the store.
const WORK: Home = Home::layer("crates/bazhen-work");

const WORK_FILE: &str = "crates/bazhen-work/src/migrations.rs";
const WORK_TESTS: &str = "crates/bazhen-work/src/migrations/tests.rs";

/// One entry of a layer's `MIGRATIONS`, written out whole.
fn written(name: &str) -> String {
    format!(
        "    Migration {{\n        name: \"{name}\",\n        \
         sql: include_str!(\"migrations/{name}.sql\"),\n        run: None,\n    }},\n"
    )
}

/// A layer's migrations file listing `entries`, with `above` ahead of the list.
fn layer_rs(entries: &str, above: &str) -> String {
    format!(
        "//! The layer's migrations.\n\nuse bazhen_store::Migration;\n\n{above}\
         /// A database runs each migration it hasn't recorded, in this order.\n\
         pub(crate) const MIGRATIONS: &[Migration] = &[\n{entries}];\n\n#[cfg(test)]\nmod tests;\n"
    )
}

/// A layer's upgrade test through `name`.
fn upgrade_test(name: &str) -> String {
    format!(
        "/// Upgrades through it.\n#[test]\nfn upgrades_through_{}() {{\n    \
         upgrades_through(\"{name}\");\n}}\n",
        name.replace('-', "_")
    )
}

/// The work layer's crate with migrations file `rs`, a SQL file for each of `names`, and `tests`
/// as its tests where there are any.
fn layer(rs: &str, names: &[&str], tests: Option<&str>) -> MemTree {
    let mut tree: MemTree = [
        (WORK_FILE.to_owned(), rs.to_owned()),
        (
            "crates/bazhen-work/Cargo.toml".to_owned(),
            "[package]\nname = \"bazhen-work\"\n".to_owned(),
        ),
        (
            "crates/bazhen-work/src/lib.rs".to_owned(),
            "mod migrations;\n".to_owned(),
        ),
    ]
    .into_iter()
    .collect();
    for name in names {
        tree.insert(
            &format!("crates/bazhen-work/src/migrations/{name}.sql"),
            format!("CREATE TABLE \"{name}\" (x);\n"),
        );
    }
    if let Some(tests) = tests {
        tree.insert(WORK_TESTS, tests);
    }
    tree
}

/// The work layer with `names` listed, each with its file and its upgrade test.
fn tested_layer(names: &[&str]) -> MemTree {
    let entries: String = names.iter().map(|name| written(name)).collect();
    let tests: String = names.iter().map(|name| upgrade_test(name)).collect();
    layer(&layer_rs(&entries, ""), names, Some(&tests))
}

/// What the rule finds of the work layer from `base` to `now`, printed.
fn in_layer(now: &MemTree, base: &MemTree) -> Vec<String> {
    printed(&home_failures(WORK, now, &Sources::read(now), Ok(base)))
}

/// A finding on the work layer's migrations file, printed.
fn at_work(message: &str) -> String {
    format!("{WORK_FILE}: {message}")
}

/// A finding on the work layer's tests, printed.
fn at_work_tests(message: &str) -> String {
    format!("{WORK_TESTS}: {message}")
}

/// `tree` with each file of `layer` put in it.
fn joined(mut tree: MemTree, layer: &MemTree) -> MemTree {
    for path in layer.paths() {
        tree.insert(path, layer.read(path).unwrap());
    }
    tree
}

#[test]
fn holds_the_store_then_each_layer_and_refuses_a_layer_s_file_not_there() {
    let both = || joined(store(&store_rs(&entry(A), &[A]), &[A]), &tested_layer(&[B]));
    let mut no_layer = both();
    no_layer.remove(WORK_FILE);
    // The tests the store reopens are none of these trees'.
    let found = |now: &MemTree, base: Result<&MemTree, &str>| {
        let base = base.map(|tree| tree as &dyn Tree);
        let mut found = failures(now, &Sources::read(now), base);
        found.retain(|finding| finding.rule != "migrations.reopened");
        printed(&found)
    };
    let no_main = |dir: &str| {
        format!(
            "{dir}: no merge base with main to check shipped migrations against (a shallow clone \
             needs fetch-depth: 0): no main"
        )
    };
    assert_eq!(
        [
            found(&both(), Ok(&both())),
            found(&both(), Err("no main")),
            found(&no_layer, Ok(&both())),
        ],
        [
            vec![],
            vec![
                no_main(MIGRATIONS_DIR),
                no_main("crates/bazhen-work/src/migrations")
            ],
            vec![at_work(
                "isn't there to list the migrations; this layer's migrations are listed there."
            )],
        ]
    );
    assert_eq!(
        HOMES
            .iter()
            .map(|home| [home.file(), home.dir(), home.tests()])
            .collect::<Vec<_>>(),
        [
            [MIGRATIONS_FILE, MIGRATIONS_DIR, TESTS_FILE].map(str::to_owned),
            [WORK_FILE, "crates/bazhen-work/src/migrations", WORK_TESTS].map(str::to_owned),
        ]
    );
}

#[test]
fn takes_a_layer_s_migrations_written_out_whole_each_with_its_upgrade_test() {
    let empty = layer(
        &layer_rs("", "").replace("\n#[cfg(test)]\nmod tests;\n", ""),
        &[],
        None,
    );
    let new = tested_layer(&[A, B]);
    let returning = layer(
        &layer_rs(&written(A), ""),
        &[A],
        Some(&format!(
            "use super::*;\n\n#[test]\nfn upgrades() -> Result<(), String> {{\n    \
             let up = crate::fixture::upgrades_through(\"{A}\");\n    drop(up);\n    Ok(())\n}}\n"
        )),
    );
    let main = MemTree::default();
    assert_eq!(
        [
            in_layer(&empty, &main),
            in_layer(&empty, &empty),
            in_layer(&new, &main),
            in_layer(&new, &tested_layer(&[A])),
            in_layer(&returning, &main),
        ],
        [(); 5].map(|()| Vec::<String>::new())
    );
}

#[test]
fn holds_a_layer_s_shipped_migration_to_main_s() {
    let base = tested_layer(&[A, B]);
    let mut edited = tested_layer(&[A, B]);
    edited.insert(
        "crates/bazhen-work/src/migrations/2026-11-01-first.sql",
        "DROP TABLE x;\n",
    );
    let mut retested = tested_layer(&[A, B]);
    retested.insert(WORK_TESTS, upgrade_test(B) + &upgrade_test(A));
    let listing = |names: &[&str]| {
        let entries: String = names.iter().map(|name| written(name)).collect();
        layer(
            &layer_rs(&entries, ""),
            names,
            Some(&(upgrade_test(A) + &upgrade_test(B))),
        )
    };
    assert_eq!(
        [
            in_layer(&edited, &base),
            in_layer(&listing(&[B, A]), &base),
            in_layer(&listing(&[A]), &base),
            in_layer(&retested, &base),
        ],
        [
            vec![format!(
                "crates/bazhen-work/src/migrations/2026-11-01-first.sql: edited after it was on \
                 main. {SHIPPED_MESSAGE}"
            )],
            vec![at_work(
                "changes the order of the migrations that were on main; add new ones after them."
            )],
            vec![
                format!(
                    "crates/bazhen-work/src/migrations/{B}.sql: removed after it was on main. \
                     {SHIPPED_MESSAGE}"
                ),
                at_work(&format!("no longer lists {B}.")),
            ],
            vec![at_work_tests(&format!(
                "changes, moves or removes upgrades_through_{} from main's. A shipped test holds \
                 what a migration did to users' databases: append a new test after main's.",
                A.replace('-', "_")
            ))],
        ]
    );
}

#[test]
fn takes_a_layer_main_has_none_of_as_shipping_nothing_and_fails_on_one_it_cant_read() {
    let now = tested_layer(&[A]);
    let mut files_only = tested_layer(&[A]);
    files_only.remove(WORK_FILE);
    let mut unparsed = tested_layer(&[A]);
    unparsed.insert(WORK_FILE, "const X: u8 = ;\n");
    let cant = |why: &str| {
        vec![at_work(&format!(
            "can't read it at the merge base with main, so this rule can't hold main's \
             migrations to it: {why}"
        ))]
    };
    assert_eq!(
        [
            in_layer(&now, &store(&store_rs(&entry(A), &[A]), &[A])),
            in_layer(&now, &files_only),
            in_layer(&now, &unparsed),
        ],
        [
            vec![],
            cant("not in the tree"),
            cant("line 1: expected an expression")
        ]
    );
}

#[test]
fn reads_a_layer_entry_only_written_out_whole_with_no_code_to_run() {
    let file = format!("include_str!(\"migrations/{A}.sql\")");
    let whole = format!("Migration {{ name: \"{A}\", sql: {file}, run: None }}");
    assert_eq!(
        read_lists(
            WORK,
            &parsed(&layer_rs(&format!("    {whole},\n"), "")).file
        )
        .entries,
        [listed(
            Some(A),
            true,
            &compact(&flatten(whole.parse().unwrap()))
        )]
    );
    for entry in [
        format!("sql(\"{A}\", {file})"),
        format!("Migration {{ run: Some(f), ..sql(\"{A}\", {file}) }}"),
        format!("Migration {{ name: \"{A}\", sql: {file}, run: Some(f) }}"),
        format!("Migration {{ name: \"{A}\", sql: {file}, run: NONE }}"),
        format!("Migration {{ run: None, name: \"{A}\", sql: {file} }}"),
        format!("Migration {{ name: \"{A}\", sql: {file} }}"),
        format!("Migration {{ name: \"{A}\", sql: {file}, run: None, ..BASE }}"),
        format!("Migration {{ name: \"{A}\", sql: \"CREATE TABLE a (x)\", run: None }}"),
        format!(
            "Migration {{ name: \"{A}\", sql: include_str!(\"migrations/{B}.sql\"), run: None }}"
        ),
        format!(
            "Migration {{ name: \"{A}\", sql: std::include_str!(\"migrations/{A}.sql\"), run: None }}"
        ),
        format!("Migration {{ name: NAME, sql: {file}, run: None }}"),
        format!("crate::Migration {{ name: \"{A}\", sql: {file}, run: None }}"),
        format!("Migration {{ #[cfg(any())] name: \"{A}\", sql: {file}, run: None }}"),
    ] {
        let read = read_lists(
            WORK,
            &parsed(&layer_rs(&format!("    {entry},\n"), "")).file,
        );
        assert!(
            read.entries.len() == 1 && read.entries.iter().all(|e| !e.own),
            "{entry}: {:?}",
            read.entries
        );
    }
    let sql = format!("sql(\"{A}\",{file})");
    assert_eq!(
        printed(&source_failures(
            WORK,
            &read_lists(
                WORK,
                &parsed(&layer_rs(&format!("    sql(\"{A}\", {file}),\n"), "")).file
            )
            .entries
        )),
        [at_work(&format!(
            "lists {A} as {sql}; each is Migration {{ name: \"<name>\", sql: \
             include_str!(\"migrations/<name>.sql\"), run: None }}, its fields in that order."
        ))]
    );
}

#[test]
fn refuses_in_a_layer_s_file_what_only_the_store_s_may_have_and_any_item_but_its_list() {
    let file_of_layer =
        |above: &str| printed(&file_failures(WORK, &parsed(&layer_rs(&written(A), above))));
    let only_list = |name: &str| {
        at_work(&format!(
            "defines {name}; a layer's file defines MIGRATIONS alone, each entry written out \
             whole, so nothing else can stand for what a migration runs."
        ))
    };
    let has_at_work = |what: &str, why: &str| at_work(&format!("has `{what}`; {why}."));
    let use_why = "its only uses may be use bazhen_store::Migration; as another could bring in a \
                   name a shipped migration uses";
    assert_eq!(
        [
            file_of_layer(""),
            file_of_layer("use rusqlite::Connection;\n"),
            file_of_layer("#[derive(Debug, Clone, Copy)]\nstruct M;\n"),
            file_of_layer(
                "const S: &str = \"x\";\nconst fn f() -> String {\n    format!(\"{S}\")\n}\n"
            ),
            file_of_layer("const None: Option<u8> = Some(1);\n"),
            file_of_layer("pub const NUMBERED_MIGRATIONS: &[&str] = &[];\n"),
        ],
        [
            vec![],
            vec![has_at_work("use rusqlite::Connection;", use_why)],
            vec![
                has_at_work(
                    "#[derive(Debug,Clone,Copy)]",
                    "its only attributes may be doc comments and the one on #[cfg(test)]mod \
                     tests;, as another could compile out what this rule reads"
                ),
                only_list("M"),
            ],
            vec![
                has_at_work("format!", "the only macros it may call are include_str!"),
                only_list("S"),
                only_list("f"),
            ],
            vec![only_list("None")],
            vec![only_list("NUMBERED_MIGRATIONS")],
        ]
    );
    let mut tree = tested_layer(&[A]);
    tree.insert(
        "crates/bazhen-work/src/lib.rs",
        "macro_rules! m {}\nmod migrations;\n",
    );
    assert_eq!(
        in_layer(&tree, &MemTree::default()),
        [format!(
            "crates/bazhen-work/src/lib.rs: has `macro_rules`; nothing in {WORK_FILE}'s crate may \
             declare or bring in a macro or a crate, include a file or point a module at another, \
             as each would have Rust compile the migrations other than as this rule reads them."
        )]
    );
}

#[test]
fn refuses_a_layer_migration_with_no_upgrade_test_of_its_own_through_it() {
    let untested = |name: &str| {
        at_work_tests(&format!(
            "has no upgrade test through {name}: a fn with #[test] alone, taking nothing, with a \
             statement of its own body calling upgrades_through(\"{name}\"). Each of a layer's \
             migrations has one."
        ))
    };
    let main = MemTree::default();
    let with_tests = |tests: &str| layer(&layer_rs(&written(A), ""), &[A], Some(tests));
    let seeming = |body: &str| with_tests(&format!("#[test]\nfn up() {{\n    {body}\n}}\n"));
    let mut no_module = tested_layer(&[A]);
    no_module.insert(
        WORK_FILE,
        layer_rs(&written(A), "").replace("#[cfg(test)]\nmod tests;\n", ""),
    );
    assert_eq!(
        [
            in_layer(
                &layer(
                    &layer_rs(&(written(A) + &written(B)), ""),
                    &[A, B],
                    Some(&upgrade_test(A))
                ),
                &main
            ),
            in_layer(&layer(&layer_rs(&written(A), ""), &[A], None), &main),
            in_layer(&no_module, &main),
            in_layer(
                &with_tests(&format!("#![cfg(any())]\n{}", upgrade_test(A))),
                &main
            ),
            in_layer(
                &with_tests(&upgrade_test(A).replace("#[test]", "#[test]\n#[ignore]")),
                &main
            ),
            in_layer(
                &with_tests(&upgrade_test(A).replace("() {", "(x: u8) {")),
                &main
            ),
            in_layer(
                &seeming(&format!("if true {{ upgrades_through(\"{A}\"); }}")),
                &main
            ),
            in_layer(
                &seeming(&format!("let _later = || upgrades_through(\"{A}\");")),
                &main
            ),
            in_layer(
                &seeming(&format!("let _ = \"upgrades_through(\\\"{A}\\\")\";")),
                &main
            ),
            in_layer(&seeming(&format!("upgrades_through(\"{B}\");")), &main),
            in_layer(&seeming(&format!("upgrade(\"{A}\");")), &main),
            in_layer(&seeming(&format!("upgrades_through(\"{A}\", 1);")), &main),
        ],
        [
            vec![untested(B)],
            vec![at_work_tests(
                "can't be read as Rust, and each of this layer's migrations has its upgrade test \
                 here: not in the tree"
            )],
            vec![at_work(
                "lists migrations, and has no #[cfg(test)]mod tests; to compile their upgrade \
                 tests; add it."
            )],
            vec![at_work_tests(
                "has an inner attribute, which could compile out every upgrade test."
            )],
            vec![untested(A)],
            vec![untested(A)],
            vec![untested(A)],
            vec![untested(A)],
            vec![untested(A)],
            vec![untested(A)],
            vec![untested(A)],
            vec![untested(A)],
        ]
    );
}

/// Where `unhomed` finds a `Migration` built or renamed among `files`, as `path:line`.
fn unhomed_in(files: &[(&str, &str)]) -> Vec<String> {
    let tree: MemTree = files.iter().copied().collect();
    let sources = Sources::read(&tree);
    let test_only = crate::test_code::test_only_files(&sources);
    unhomed(&Product::read(&sources, &test_only))
        .iter()
        .map(|f| format!("{}:{}", f.file, f.line.unwrap_or(0)))
        .collect()
}

#[test]
fn refuses_a_migration_built_or_renamed_outside_the_store_and_each_home_s_migrations_file() {
    let literal = "const M: &[Migration] = &[Migration { name: \"x\", sql: \"\", run: None }];\n";
    assert_eq!(
        unhomed_in(&[
            (
                "crates/bazhen-work/src/lib.rs",
                "pub const fn layer() -> Layer {\n    Layer {\n        migrations: &[\
                 bazhen_store::Migration { name: \"x\", sql: \"\", run: None }],\n        \
                 ..Layer::named(\"work\")\n    }\n}\n",
            ),
            ("crates/bazhen-other/src/migrations.rs", literal),
            (
                "crates/bazhen-other/src/renamed.rs",
                "use bazhen_store::{Migration as M};\ntype N = bazhen_store::Migration;\n",
            ),
            ("crates/bazhen-work/src/migrations.rs", literal),
            ("crates/bazhen-store/src/other.rs", literal),
            (
                "crates/bazhen-daemon/src/layer.rs",
                "pub struct Layer {\n    pub migrations: &'static [Migration],\n}\n\
                 fn f(m: Migration) -> bazhen_store::Migration { m }\n\
                 impl From<u8> for Migration {}\n\
                 #[cfg(test)]\nmod tests {\n    const M: Migration = Migration { name: \"x\", \
                 sql: \"\", run: None };\n}\n",
            ),
        ]),
        [
            "crates/bazhen-other/src/migrations.rs:1",
            "crates/bazhen-other/src/renamed.rs:1",
            "crates/bazhen-other/src/renamed.rs:2",
            "crates/bazhen-work/src/lib.rs:3",
        ]
    );
}

#[test]
fn holds_the_work_layer_s_migrations_among_every_home_s() {
    let base = tested_layer(&[A]);
    let mut edited = tested_layer(&[A]);
    edited.insert(
        "crates/bazhen-work/src/migrations/2026-11-01-first.sql",
        "DROP TABLE x;\n",
    );
    let found: Vec<String> = printed(&failures(&edited, &Sources::read(&edited), Ok(&base)))
        .into_iter()
        .filter(|finding| finding.starts_with("crates/bazhen-work/"))
        .collect();
    assert_eq!(
        found,
        [format!(
            "crates/bazhen-work/src/migrations/2026-11-01-first.sql: edited after it was on \
             main. {SHIPPED_MESSAGE}"
        )]
    );
}
