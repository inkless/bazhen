//! Fixtures nothing writes and nothing may change (docs/standards/testing.md): each is held to
//! what it was at the branch's merge base with main.

use syn::visit::Visit;

use crate::finding::Finding;
use crate::history::{Change, changes};
use crate::rust_source::{Sources, is};
use crate::tree::Tree;

const STORE_GOLDEN_WHY: &str = "It is the TypeScript daemon's recorded history, frozen when the \
     Rust daemon took over, and is never edited: test a new migration in Rust.";

const FROZEN_HOLDER_WHY: &str = "It is what that holder protocol version's peers really sent, \
     frozen when the next version shipped, and is never edited: change the current version's \
     fixtures instead.";

/// The holder protocol versions whose fixtures are frozen, as `FROZEN_HOLDER_FIXTURES` in
/// `HOLDER_FIXTURES_FILE` pins them by hash. The two lists must agree.
pub const FROZEN_HOLDER_VERSIONS: [&str; 9] = [
    "1.0", "1.1", "1.2", "1.3", "1.4", "1.5", "1.6", "1.7", "1.8",
];

const HOLDER_FIXTURES_FILE: &str = "crates/bazhen-xtask/src/schema/fixtures.rs";

/// A frozen file, or a folder ending in `/`, and why it is frozen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frozen {
    pub path: String,
    pub why: String,
}

/// Why a fixture the TypeScript daemon's code recorded is frozen: `script` wrote it from `of`, and
/// `reads` names the Rust tests that hold the Rust code to it.
fn recorded(path: &str, script: &str, of: &str, reads: &str) -> Frozen {
    Frozen {
        path: path.to_owned(),
        why: format!(
            "It is what {script} recorded of the TypeScript daemon's {of}, frozen when the Rust \
             daemon took over, and is never edited: {reads} hold the Rust code to it, so test a \
             change of behaviour in Rust."
        ),
    }
}

/// Fixtures nothing writes and nothing may change: the store's golden, what the TypeScript
/// daemon did to real databases; what the TypeScript daemon's code made of each case, as `make
/// schema` wrote it until the Rust daemon took over; and each frozen holder version's fixtures.
/// The Rust store's, core's, harness's and daemon's tests and the holder's fixture readers read
/// them.
pub fn frozen_fixtures() -> Vec<Frozen> {
    let golden = |path: &str| Frozen {
        path: path.to_owned(),
        why: STORE_GOLDEN_WHY.to_owned(),
    };
    let mut out = vec![
        golden("packages/protocol/fixtures/store/typescript.json"),
        golden("packages/protocol/fixtures/store/events.json"),
        recorded(
            "packages/protocol/fixtures/core/",
            "scripts/core-fixtures.ts",
            "machines, commands, mail labels and roles, in packages/core,",
            "crates/bazhen-core/tests/fixtures.rs's and crates/bazhen-work-config/tests/fixtures.rs's tests",
        ),
        recorded(
            "packages/protocol/fixtures/agents/",
            "scripts/agent-event-fixtures.ts",
            "store",
            "crates/bazhen-store/src/agent_events_fixture.rs's tests",
        ),
        recorded(
            "packages/protocol/fixtures/codex/",
            "scripts/codex-fixtures.ts",
            "Codex adapter",
            "crates/bazhen-harness/src/codex/tests.rs's and codex/session/tests.rs's tests",
        ),
        recorded(
            "packages/protocol/fixtures/details/",
            "scripts/detail-fixtures.ts",
            "failure details",
            "crates/bazhen-terminals/src/failure.rs's tests",
        ),
        recorded(
            "packages/protocol/fixtures/config/",
            "apps/daemon/src/config/fixture.ts",
            "config",
            "crates/bazhen-config/src/config/fixture.rs's tests",
        ),
    ];
    out.extend(FROZEN_HOLDER_VERSIONS.iter().map(|version| Frozen {
        path: format!("packages/protocol/fixtures/holder/{version}/"),
        why: FROZEN_HOLDER_WHY.to_owned(),
    }));
    out
}

/// Whether frozen `path`, a file or a folder ending in `/`, holds `file`.
fn holds(path: &str, file: &str) -> bool {
    if path.ends_with('/') {
        file.starts_with(path)
    } else {
        file == path
    }
}

/// Every frozen fixture `now` changed from `base`, the branch's merge base with main, or why
/// there is no base to hold them to. Any change under a frozen folder fails, a file added there
/// included, and so does any change to a frozen file. A frozen path the base lacks fails, rather
/// than holds nothing.
pub fn fixture_failures(
    frozen: &[Frozen],
    base: Result<&dyn Tree, &str>,
    now: &dyn Tree,
) -> Vec<Finding> {
    let base = match base {
        Ok(base) => base,
        Err(why) => {
            return vec![Finding::new(
                "frozen-fixtures.no-base",
                "packages/protocol/fixtures/",
                format!(
                    "no merge base with main to hold the frozen fixtures to (a shallow clone \
                     needs fetch-depth: 0): {why}"
                ),
            )];
        }
    };
    let lacking: Vec<&Frozen> = frozen
        .iter()
        .filter(|entry| !base.paths().iter().any(|file| holds(&entry.path, file)))
        .collect();
    let mut out: Vec<Finding> = lacking
        .iter()
        .map(|entry| {
            Finding::new(
                "frozen-fixtures.missing",
                &entry.path,
                "not at the merge base with main, so this check can't hold it there.",
            )
        })
        .collect();
    let changed = changes(base, now, |file| {
        frozen.iter().any(|entry| holds(&entry.path, file))
    });
    for (file, change) in changed {
        let Some(entry) = frozen.iter().find(|entry| holds(&entry.path, &file)) else {
            continue;
        };
        if lacking.contains(&entry) {
            continue;
        }
        let what = match change {
            Change::Added => format!("added under {}", entry.path),
            Change::Removed => "removed".to_owned(),
            Change::Edited => "edited".to_owned(),
        };
        out.push(Finding::new(
            "frozen-fixtures.changed",
            &file,
            format!("{what} after it was on main. {}", entry.why),
        ));
    }
    out
}

/// The versions `FROZEN_HOLDER_FIXTURES` pins in `file`: the first string of each pair of the
/// `&[...]` it is set to, or none where there is no such list, or one of another shape.
fn pinned_versions(file: &syn::File) -> Option<Vec<String>> {
    struct Find<'a>(Vec<&'a syn::Expr>);
    impl<'a> Visit<'a> for Find<'a> {
        fn visit_item_const(&mut self, item: &'a syn::ItemConst) {
            if is(&item.ident, "FROZEN_HOLDER_FIXTURES") {
                self.0.push(&item.expr);
            }
            syn::visit::visit_item_const(self, item);
        }
    }
    let mut find = Find(Vec::new());
    find.visit_file(file);
    let [expr] = find.0[..] else {
        return None;
    };
    let syn::Expr::Reference(reference) = expr else {
        return None;
    };
    let syn::Expr::Array(array) = &*reference.expr else {
        return None;
    };
    array
        .elems
        .iter()
        .map(|elem| match elem {
            syn::Expr::Tuple(tuple) => match tuple.elems.first() {
                Some(syn::Expr::Lit(syn::ExprLit {
                    lit: syn::Lit::Str(version),
                    ..
                })) => Some(version.value()),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

/// Whether `FROZEN_HOLDER_FIXTURES` in `HOLDER_FIXTURES_FILE` pins the versions
/// `FROZEN_HOLDER_VERSIONS` holds, so freezing a version in one can't skip the other.
pub fn holder_version_failures(sources: &Sources, tree: &dyn Tree) -> Vec<Finding> {
    let Some(source) = sources.parsed.get(HOLDER_FIXTURES_FILE) else {
        // One there that doesn't parse is the rust family's finding.
        return if sources.holds(HOLDER_FIXTURES_FILE, tree) {
            Vec::new()
        } else {
            vec![no_list()]
        };
    };
    let Some(pinned) = pinned_versions(&source.file) else {
        return vec![no_list()];
    };
    if pinned.iter().eq(FROZEN_HOLDER_VERSIONS.iter()) {
        return Vec::new();
    }
    let pinned = if pinned.is_empty() {
        "nothing".to_owned()
    } else {
        pinned.join(", ")
    };
    vec![Finding::new(
        "frozen-holder-versions.differ",
        HOLDER_FIXTURES_FILE,
        format!(
            "FROZEN_HOLDER_FIXTURES pins {pinned}, while FROZEN_HOLDER_VERSIONS in \
             crates/bazhen-standards/src/frozen.rs holds {}. Freeze a version in both.",
            FROZEN_HOLDER_VERSIONS.join(", ")
        ),
    )]
}

fn no_list() -> Finding {
    Finding::new(
        "frozen-holder-versions.no-list",
        HOLDER_FIXTURES_FILE,
        "no FROZEN_HOLDER_FIXTURES list, a `&[(\"<version>\", \"<hash>\"), ...]` defined once, \
         to hold the frozen fixtures to.",
    )
}

/// Every frozen fixture changed from main's, and the holder versions the two lists freeze.
pub fn failures(sources: &Sources, base: Result<&dyn Tree, &str>, now: &dyn Tree) -> Vec<Finding> {
    let mut out = holder_version_failures(sources, now);
    out.extend(fixture_failures(&frozen_fixtures(), base, now));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::MemTree;

    /// A base holding a file under each frozen path, and the tree it is now.
    fn shipped() -> MemTree {
        frozen_fixtures()
            .iter()
            .map(|entry| {
                let file = if entry.path.ends_with('/') {
                    format!("{}a.json", entry.path)
                } else {
                    entry.path.clone()
                };
                (file, "{}")
            })
            .collect()
    }

    fn found(base: &MemTree, now: &MemTree) -> Vec<String> {
        fixture_failures(&frozen_fixtures(), Ok(base), now)
            .iter()
            .map(ToString::to_string)
            .collect()
    }

    #[test]
    fn takes_the_frozen_fixtures_as_they_were_on_main() {
        let base = shipped();
        let mut now = shipped();
        now.insert("packages/protocol/fixtures/holder/1.9/a.json", "new");
        now.insert("packages/protocol/fixtures/store/other.json", "new");
        assert_eq!(found(&base, &now), Vec::<String>::new());
    }

    #[test]
    fn refuses_a_file_under_a_frozen_folder_changed_added_or_removed() {
        let base = shipped();
        let mut now = shipped();
        now.insert("packages/protocol/fixtures/holder/1.4/a.json", "changed");
        now.insert("packages/protocol/fixtures/holder/1.0/b.json", "{}");
        now.remove("packages/protocol/fixtures/codex/a.json");
        now.insert("packages/protocol/fixtures/store/events.json", "changed");
        assert_eq!(
            found(&base, &now),
            [
                format!(
                    "packages/protocol/fixtures/codex/a.json: removed after it was on main. {}",
                    frozen_fixtures()[4].why
                ),
                format!(
                    "packages/protocol/fixtures/holder/1.0/b.json: added under \
                     packages/protocol/fixtures/holder/1.0/ after it was on main. {FROZEN_HOLDER_WHY}"
                ),
                format!(
                    "packages/protocol/fixtures/holder/1.4/a.json: edited after it was on main. {FROZEN_HOLDER_WHY}"
                ),
                format!(
                    "packages/protocol/fixtures/store/events.json: edited after it was on main. {STORE_GOLDEN_WHY}"
                ),
            ]
        );
    }

    #[test]
    fn fails_rather_than_holds_nothing_for_a_path_the_base_lacks_or_no_base() {
        let mut base = shipped();
        base.remove("packages/protocol/fixtures/details/a.json");
        let mut now = shipped();
        now.insert("packages/protocol/fixtures/details/b.json", "{}");
        assert_eq!(
            found(&base, &now),
            [
                "packages/protocol/fixtures/details/: not at the merge base with main, so this \
              check can't hold it there."
            ]
        );
        let none = fixture_failures(&frozen_fixtures(), Err("no main"), &now);
        assert_eq!(none.len(), 1);
        assert!(
            none[0].message.ends_with("fetch-depth: 0): no main"),
            "{none:?}"
        );
    }

    fn versions(rust: &str) -> Vec<String> {
        let tree: MemTree = [(HOLDER_FIXTURES_FILE, rust)].into_iter().collect();
        holder_version_failures(&Sources::read(&tree), &tree)
            .iter()
            .map(|f| f.message.clone())
            .collect()
    }

    #[test]
    fn takes_the_versions_frozen_holder_versions_holds() {
        let rust = "pub(crate) const FROZEN_HOLDER_FIXTURES: &[(&str, &str)] = &[\
                    (\"1.0\", \"a\"), (\"1.1\", \"b\"), (\"1.2\", \"c\"), (\"1.3\", \"d\"), \
                    (\"1.4\", \"e\"), (\"1.5\", \"f\"), (\"1.6\", \"g\"), (\"1.7\", \"h\"), \
                    (\"1.8\", \"i\"),];";
        assert_eq!(versions(rust), Vec::<String>::new());
    }

    #[test]
    fn refuses_a_version_frozen_in_one_list_and_not_the_other_or_no_list() {
        let short = "const FROZEN_HOLDER_FIXTURES: &[(&str, &str)] = &[(\"1.0\", \"a\")];";
        assert_eq!(
            versions(short),
            [
                "FROZEN_HOLDER_FIXTURES pins 1.0, while FROZEN_HOLDER_VERSIONS in \
              crates/bazhen-standards/src/frozen.rs holds 1.0, 1.1, 1.2, 1.3, 1.4, 1.5, 1.6, \
              1.7, 1.8. Freeze a version in both."
            ]
        );
        let empty = "const FROZEN_HOLDER_FIXTURES: &[(&str, &str)] = &[];";
        assert!(versions(empty)[0].starts_with("FROZEN_HOLDER_FIXTURES pins nothing,"));
        for no_list in [
            "const OTHER: &[(&str, &str)] = &[];",
            "const FROZEN_HOLDER_FIXTURES: &[(&str, &str)] = &[(V, \"a\")];",
            "const FROZEN_HOLDER_FIXTURES: &[(&str, &str)] = &[]; \
             mod m { const FROZEN_HOLDER_FIXTURES: &[(&str, &str)] = &[]; }",
        ] {
            assert_eq!(versions(no_list).len(), 1, "{no_list}");
            assert!(versions(no_list)[0].starts_with("no FROZEN_HOLDER_FIXTURES list"));
        }
        let gone = MemTree::default();
        assert_eq!(
            holder_version_failures(&Sources::read(&gone), &gone)[0].rule,
            "frozen-holder-versions.no-list"
        );
    }

    const GOLDEN: &str = "It is the TypeScript daemon's recorded history, frozen when the Rust \
                          daemon took over, and is never edited: test a new migration in Rust.";

    const HOLDER: &str = "It is what that holder protocol version's peers really sent, frozen \
                          when the next version shipped, and is never edited: change the current \
                          version's fixtures instead.";

    /// Why a folder of what `script` recorded of `of` is frozen, `reads` holding the Rust to it.
    fn recorded_why(script: &str, of: &str, reads: &str) -> String {
        format!(
            "It is what {script} recorded of the TypeScript daemon's {of}, frozen when the Rust \
             daemon took over, and is never edited: {reads} hold the Rust code to it, so test a \
             change of behaviour in Rust."
        )
    }

    #[test]
    fn holds_the_stores_golden_what_the_typescript_daemons_code_recorded_and_every_frozen_holder_version()
     {
        assert_eq!(
            frozen_fixtures()
                .iter()
                .map(|f| f.path.as_str())
                .collect::<Vec<_>>(),
            [
                "packages/protocol/fixtures/store/typescript.json",
                "packages/protocol/fixtures/store/events.json",
                "packages/protocol/fixtures/core/",
                "packages/protocol/fixtures/agents/",
                "packages/protocol/fixtures/codex/",
                "packages/protocol/fixtures/details/",
                "packages/protocol/fixtures/config/",
                "packages/protocol/fixtures/holder/1.0/",
                "packages/protocol/fixtures/holder/1.1/",
                "packages/protocol/fixtures/holder/1.2/",
                "packages/protocol/fixtures/holder/1.3/",
                "packages/protocol/fixtures/holder/1.4/",
                "packages/protocol/fixtures/holder/1.5/",
                "packages/protocol/fixtures/holder/1.6/",
                "packages/protocol/fixtures/holder/1.7/",
                "packages/protocol/fixtures/holder/1.8/",
            ]
        );
    }

    #[test]
    fn refuses_a_frozen_file_edited_or_removed_and_takes_any_other_path() {
        // TS read git's renames; this rule compares the trees, so a rename is the frozen file
        // removed, and the file it became added wherever it went.
        let mut base = shipped();
        for other in [
            "packages/protocol/fixtures/api/x.json",
            "packages/protocol/fixtures/store/other.json",
            "packages/protocol/fixtures/holder/1.9/a.json",
        ] {
            base.insert(other, "{}");
        }
        let mut now = shipped();
        now.insert(
            "packages/protocol/fixtures/store/typescript.json",
            "changed",
        );
        now.remove("packages/protocol/fixtures/store/events.json");
        now.insert("packages/protocol/fixtures/store/events-old.json", "{}");
        now.insert("packages/protocol/fixtures/api/x.json", "changed");
        now.insert("packages/protocol/fixtures/holder/1.4/a.json", "changed");
        now.insert("packages/protocol/fixtures/holder/1.9/a.json", "changed");
        assert_eq!(
            found(&base, &now),
            [
                format!(
                    "packages/protocol/fixtures/holder/1.4/a.json: edited after it was on main. \
                     {HOLDER}"
                ),
                format!(
                    "packages/protocol/fixtures/store/events.json: removed after it was on main. \
                     {GOLDEN}"
                ),
                format!(
                    "packages/protocol/fixtures/store/typescript.json: edited after it was on \
                     main. {GOLDEN}"
                ),
            ]
        );
    }

    #[test]
    fn refuses_a_change_under_what_the_typescript_daemons_code_recorded_naming_what_wrote_it_and_what_reads_it()
     {
        let base = shipped();
        let mut now = shipped();
        now.insert("packages/protocol/fixtures/core/a.json", "changed");
        now.insert("packages/protocol/fixtures/agents/new.json", "{}");
        now.remove("packages/protocol/fixtures/codex/a.json");
        now.remove("packages/protocol/fixtures/details/a.json");
        now.insert("packages/protocol/fixtures/details/b.json", "{}");
        now.insert("packages/protocol/fixtures/config/a.json", "changed");
        now.insert("packages/protocol/fixtures/numbers/cases.json", "{}");
        let agents = recorded_why(
            "scripts/agent-event-fixtures.ts",
            "store",
            "crates/bazhen-store/src/agent_events_fixture.rs's tests",
        );
        let codex = recorded_why(
            "scripts/codex-fixtures.ts",
            "Codex adapter",
            "crates/bazhen-harness/src/codex/tests.rs's and codex/session/tests.rs's tests",
        );
        let config = recorded_why(
            "apps/daemon/src/config/fixture.ts",
            "config",
            "crates/bazhen-config/src/config/fixture.rs's tests",
        );
        let core = recorded_why(
            "scripts/core-fixtures.ts",
            "machines, commands, mail labels and roles, in packages/core,",
            "crates/bazhen-core/tests/fixtures.rs's and crates/bazhen-work-config/tests/fixtures.rs's tests",
        );
        let details = recorded_why(
            "scripts/detail-fixtures.ts",
            "failure details",
            "crates/bazhen-terminals/src/failure.rs's tests",
        );
        let at = "packages/protocol/fixtures";
        assert_eq!(
            found(&base, &now),
            [
                format!(
                    "{at}/agents/new.json: added under {at}/agents/ after it was on main. {agents}"
                ),
                format!("{at}/codex/a.json: removed after it was on main. {codex}"),
                format!("{at}/config/a.json: edited after it was on main. {config}"),
                format!("{at}/core/a.json: edited after it was on main. {core}"),
                format!("{at}/details/a.json: removed after it was on main. {details}"),
                format!(
                    "{at}/details/b.json: added under {at}/details/ after it was on main. \
                     {details}"
                ),
            ]
        );
    }

    #[test]
    fn fails_rather_than_holds_nothing_when_the_base_lacks_a_frozen_file_or_version() {
        let mut base = shipped();
        for gone in [
            "packages/protocol/fixtures/store/events.json",
            "packages/protocol/fixtures/holder/1.2/a.json",
            "packages/protocol/fixtures/holder/1.4/a.json",
        ] {
            base.remove(gone);
        }
        let mut now = shipped();
        now.insert("packages/protocol/fixtures/holder/1.4/b.json", "{}");
        let missing = |path: &str| {
            format!("{path}: not at the merge base with main, so this check can't hold it there.")
        };
        assert_eq!(
            found(&base, &now),
            [
                missing("packages/protocol/fixtures/store/events.json"),
                missing("packages/protocol/fixtures/holder/1.2/"),
                missing("packages/protocol/fixtures/holder/1.4/"),
            ]
        );
        assert_eq!(
            fixture_failures(&frozen_fixtures(), Err("no main"), &now)
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>(),
            [
                "packages/protocol/fixtures/: no merge base with main to hold the frozen fixtures \
              to (a shallow clone needs fetch-depth: 0): no main"
            ]
        );
    }

    #[test]
    fn refuses_a_version_pinned_beyond_or_short_of_frozen_holder_versions_however_laid_out() {
        let pinned = |versions: &[&str]| {
            let pairs = versions
                .iter()
                .map(|v| format!("    (\n        \"{v}\",\n        \"00ff\",\n    ),\n"))
                .collect::<Vec<_>>()
                .concat();
            format!("pub(crate) const FROZEN_HOLDER_FIXTURES: &[(&str, &str)] = &[\n{pairs}];\n")
        };
        let differ = |pins: &str| {
            format!(
                "FROZEN_HOLDER_FIXTURES pins {pins}, while FROZEN_HOLDER_VERSIONS in \
                 crates/bazhen-standards/src/frozen.rs holds 1.0, 1.1, 1.2, 1.3, 1.4, 1.5, 1.6, \
                 1.7, 1.8. Freeze a version in both."
            )
        };
        assert_eq!(
            [
                versions(&pinned(&[
                    "1.0", "1.1", "1.2", "1.3", "1.4", "1.5", "1.6", "1.7", "1.8"
                ])),
                versions(&pinned(&[
                    "1.0", "1.1", "1.2", "1.3", "1.4", "1.5", "1.6", "1.7", "1.8", "1.9"
                ])),
                versions(&pinned(&["1.0", "1.1", "1.2"])),
                versions(&pinned(&[
                    "1.1", "1.0", "1.2", "1.3", "1.4", "1.5", "1.6", "1.7", "1.8"
                ])),
                versions("const OTHER: u8 = 0;"),
            ],
            [
                vec![],
                vec![differ("1.0, 1.1, 1.2, 1.3, 1.4, 1.5, 1.6, 1.7, 1.8, 1.9")],
                vec![differ("1.0, 1.1, 1.2")],
                vec![differ("1.1, 1.0, 1.2, 1.3, 1.4, 1.5, 1.6, 1.7, 1.8")],
                vec![
                    "no FROZEN_HOLDER_FIXTURES list, a `&[(\"<version>\", \"<hash>\"), ...]` \
                     defined once, to hold the frozen fixtures to."
                        .to_owned()
                ],
            ]
        );
    }

    #[test]
    fn is_one_of_the_rules_check_runs() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut tree = MemTree::default();
        for list in ["signals", "decoders", "crates", "tests", "content"] {
            let path = format!("standards/{list}.toml");
            tree.insert(&path, std::fs::read(root.join(&path)).unwrap());
        }
        let found = crate::check(&tree, Err("no metadata"), Err("no main"));
        assert_eq!(
            found
                .iter()
                .filter(|f| f.rule.starts_with("frozen-"))
                .map(ToString::to_string)
                .collect::<Vec<_>>(),
            [
                "crates/bazhen-xtask/src/schema/fixtures.rs: no FROZEN_HOLDER_FIXTURES list, a \
                 `&[(\"<version>\", \"<hash>\"), ...]` defined once, to hold the frozen fixtures \
                 to.",
                "packages/protocol/fixtures/: no merge base with main to hold the frozen fixtures \
                 to (a shallow clone needs fetch-depth: 0): no main",
            ]
        );
    }
}
