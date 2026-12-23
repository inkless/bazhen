//! The branch's changes, as `git diff --name-status -z -M` gives them, and which of them the
//! revert check puts back as the base had them.

use std::collections::HashMap;

/// One changed path: `status` is git's letter, and `old_path` the base's path of a rename or copy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub status: char,
    pub path: String,
    pub old_path: Option<String>,
}

impl Change {
    /// The change's paths: HEAD's, then the base's when git renamed or copied it.
    pub fn paths(&self) -> impl Iterator<Item = &str> {
        std::iter::once(self.path.as_str()).chain(self.old_path.as_deref())
    }
}

/// The changes `git diff --name-status -z -M` printed. A rename or copy takes three fields
/// (status, old path, new path), any other change two.
#[must_use]
pub fn parse_name_status(out: &str) -> Vec<Change> {
    let mut fields = out.split('\0');
    let mut changes = Vec::new();
    while let Some(status) = fields.next().and_then(|field| field.chars().next()) {
        let mut next = || fields.next().unwrap_or_default().to_owned();
        if status == 'R' || status == 'C' {
            let old_path = next();
            changes.push(Change {
                status,
                path: next(),
                old_path: Some(old_path),
            });
        } else {
            changes.push(Change {
                status,
                path: next(),
                old_path: None,
            });
        }
    }
    changes
}

/// Whether `path` is a test file: `<name>.test.ts` or `<name>.test.tsx`, in any folder.
#[must_use]
pub fn is_test_file(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    [".test.ts", ".test.tsx"].iter().any(|suffix| {
        name.strip_suffix(suffix)
            .is_some_and(|stem| !stem.is_empty())
    })
}

/// The folders of the web client and its design system.
const WEB_FOLDERS: [&str; 2] = ["apps/web/", "packages/web-ui/"];

/// Whether the test file at `path` is a web test, by where it lives and not what it imports.
/// Falsify asks no `Control:` of one: reverting judges it, or it only has to pass at HEAD.
#[must_use]
pub fn is_web_test(path: &str) -> bool {
    WEB_FOLDERS.iter().any(|folder| path.starts_with(folder))
}

/// Whether falsify reads tests from `path`: plain TypeScript only. A rename git detects pairs
/// files by content whatever their extension, and JSX, MDX and the like, read as TypeScript,
/// could hide or fake a test call.
#[must_use]
pub fn reads_as_typescript(path: &str) -> bool {
    [".ts", ".mts", ".cts"]
        .iter()
        .any(|ext| path.ends_with(ext))
}

/// What a TypeScript or JavaScript file's name ends with.
const SCRIPT_EXTENSIONS: [&str; 8] = [".ts", ".tsx", ".mts", ".cts", ".js", ".jsx", ".mjs", ".cjs"];

/// Whether `path` is a TypeScript or JavaScript file, by its extension.
#[must_use]
pub fn is_script(path: &str) -> bool {
    SCRIPT_EXTENSIONS.iter().any(|ext| path.ends_with(ext))
}

/// Whether `path` is a test in any runner's spelling: `<name>.test.<ext>` or `<name>.spec.<ext>`,
/// for any TypeScript or JavaScript extension. Wider than [`is_test_file`], which names the files
/// falsify reads vitest's tests from: an e2e spec isn't one of those, but it is still a test.
#[must_use]
pub fn names_a_test(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    SCRIPT_EXTENSIONS.iter().any(|ext| {
        name.strip_suffix(ext)
            .and_then(|stem| {
                stem.strip_suffix(".test")
                    .or_else(|| stem.strip_suffix(".spec"))
            })
            .is_some_and(|stem| !stem.is_empty())
    })
}

/// Why falsify reads no tests from a file that isn't plain TypeScript.
pub const ONLY_TYPESCRIPT: &str = "falsify reads tests only from .ts, .mts and .cts files";

/// Whether a changed path is source the revert check puts back as the base had it: anything
/// under an app's or package's `src/`, TypeScript under `scripts/`, the standards lists under
/// `standards/` and the root Makefile, but never a test.
#[must_use]
pub fn is_revertible(path: &str) -> bool {
    let in_src = ["apps/", "packages/"].iter().any(|root| {
        path.strip_prefix(root)
            .and_then(|rest| rest.split_once('/'))
            .is_some_and(|(name, rest)| !name.is_empty() && rest.starts_with("src/"))
    });
    let script = path.strip_prefix("scripts/").is_some_and(|rest| {
        [".ts", ".tsx"]
            .iter()
            .any(|ext| rest.len() > ext.len() && rest.ends_with(ext))
    });
    let list = path
        .strip_prefix("standards/")
        .and_then(|rest| rest.strip_suffix(".toml"))
        .is_some_and(|name| !name.is_empty() && !name.contains('/'));
    (in_src || script || list || path == "Makefile") && !is_test_file(path)
}

/// Whether `path` can change the set of Rust tests, or what a Rust binary does: a crate's files,
/// or the workspace's manifest and lockfile.
#[must_use]
pub fn is_rust_input(path: &str) -> bool {
    path.starts_with("crates/") || path == "Cargo.toml" || path == "Cargo.lock"
}

/// A generator's committed outputs, by the sources it generates them from, each a path or a
/// folder ending in `/`.
struct Generated {
    sources: &'static [&'static str],
    outputs: &'static [&'static str],
}

/// When any of a generator's sources is reverted, the outputs the branch changed are reverted
/// with it, so a test that reads an output sees what the base generated.
const GENERATED: [Generated; 6] = [
    Generated {
        sources: &["scripts/lint-config.ts"],
        outputs: &[".oxlintrc.json"],
    },
    Generated {
        sources: &["scripts/protocol-schema.ts", "scripts/number-fixtures.ts"],
        outputs: &["packages/protocol/fixtures/numbers/"],
    },
    // `cargo xtask schema` publishes the schema, and writes the protocol id and the web's zod, from
    // the types of the Rust protocol and the holder's bodies, and both read bazhen-json. A crate is
    // reverted only for a test that runs a binary or reads the protocol's shadow, so only then are
    // these. The zod and the TypeScript id, under src/gen/,
    // are source the check reverts whenever it reverts TypeScript, so they are listed too: one
    // reverted alone would leave an id that no longer hashes the schema beside it.
    Generated {
        sources: &[
            "packages/protocol/src/gen/",
            "crates/bazhen-xtask/src/schema/",
            "crates/bazhen-protocol/",
            "crates/bazhen-holder-proto/",
            "crates/bazhen-json/",
        ],
        outputs: &[
            "packages/protocol/schema/",
            "packages/protocol/src/gen/",
            "crates/bazhen-protocol/src/id.rs",
        ],
    },
    // It writes the holder protocol's fixtures from bazhen-holder-proto, and the role files' from
    // bazhen-work-config's parser and Bazhen's built-in roles, with the same caveat.
    Generated {
        sources: &[
            "crates/bazhen-xtask/src/schema/",
            "crates/bazhen-holder-proto/",
            "crates/bazhen-work-config/",
            "crates/bazhen-protocol/",
            "crates/bazhen-json/",
        ],
        outputs: &[
            "packages/protocol/fixtures/holder/",
            "packages/protocol/fixtures/roles/",
        ],
    },
    // And the API's fixtures from bazhen-protocol's types and the examples its emit_api_fixtures
    // reads, under the crate's examples/api_inputs/, and the view applier's from its views module.
    Generated {
        sources: &[
            "crates/bazhen-xtask/src/schema/",
            "crates/bazhen-protocol/",
            "crates/bazhen-json/",
        ],
        outputs: &[
            "packages/protocol/fixtures/api/",
            "packages/protocol/fixtures/views/",
        ],
    },
    // And how many cells each character takes, from the holder's engine.
    Generated {
        sources: &[
            "crates/bazhen-xtask/src/schema/",
            "crates/bazhen-holder-engine/",
        ],
        outputs: &["packages/protocol/widths/"],
    },
];

/// What `cargo xtask schema` writes the protocol's shadow from, each a path or a folder ending in
/// `/`: its schema module; the crates the example it runs is built from, `bazhen-protocol` and the
/// workspace's crates it depends on, dev-dependencies included, which the census holds to cargo's;
/// and the published schema and API fixtures it plants the corpus in.
pub const SHADOW_INPUTS: [&str; 6] = [
    "crates/bazhen-xtask/src/schema/",
    "crates/bazhen-protocol/",
    "crates/bazhen-holder-proto/",
    "crates/bazhen-json/",
    "packages/protocol/schema/",
    "packages/protocol/fixtures/api/",
];

/// Whether `path` is one of `SHADOW_INPUTS`.
#[must_use]
pub fn is_shadow_input(path: &str) -> bool {
    within(path, &SHADOW_INPUTS)
}

fn within(path: &str, entries: &[&str]) -> bool {
    entries
        .iter()
        .any(|e| path == *e || (e.ends_with('/') && path.starts_with(e)))
}

/// The changes the revert check puts back as the base had them: the revertible source, and the
/// changed outputs of every generator whose source that includes. When `rust`, a judged test runs
/// a Rust binary, so the Rust workspace is put back too, and the binaries built from it are the
/// base's.
#[must_use]
pub fn reverts_of(changes: &[Change], rust: bool) -> Vec<Change> {
    let reverts = |path: &str| is_revertible(path) || (rust && is_rust_input(path));
    let source = |c: &Change| c.paths().any(reverts);
    let outputs: Vec<&str> = GENERATED
        .iter()
        .filter(|g| {
            changes
                .iter()
                .filter(|c| source(c))
                .flat_map(Change::paths)
                .any(|p| within(p, g.sources))
        })
        .flat_map(|g| g.outputs.iter().copied())
        .collect();
    changes
        .iter()
        .filter(|c| source(c) || c.paths().any(|p| within(p, &outputs)))
        .cloned()
        .collect()
}

/// The path a file has on the other side of the branch. Only a rename git reports gives it
/// another path.
#[derive(Debug, Default)]
pub struct Counterparts {
    to_head: HashMap<String, String>,
    to_base: HashMap<String, String>,
}

impl Counterparts {
    #[must_use]
    pub fn of(changes: &[Change]) -> Self {
        let mut found = Self::default();
        for c in changes.iter().filter(|c| c.status == 'R') {
            if let Some(old) = c.old_path.as_ref().filter(|old| !old.is_empty()) {
                found.to_head.insert(old.clone(), c.path.clone());
                found.to_base.insert(c.path.clone(), old.clone());
            }
        }
        found
    }

    /// The path at HEAD of a base path.
    #[must_use]
    pub fn at_head<'a>(&'a self, path: &'a str) -> &'a str {
        self.to_head.get(path).map_or(path, String::as_str)
    }

    /// The path at the base of a HEAD path.
    #[must_use]
    pub fn at_base<'a>(&'a self, path: &'a str) -> &'a str {
        self.to_base.get(path).map_or(path, String::as_str)
    }
}

/// The test files a test can have moved out of, or been renamed in, by their paths at the base:
/// those the branch changed, deleted or renamed. Not one whose path on either side isn't plain
/// TypeScript: falsify can't read its tests, so JSX could hide the one a trailer says is gone.
#[must_use]
pub fn leavable_test_files(changes: &[Change]) -> Vec<String> {
    changes
        .iter()
        .filter(|c| c.status != 'A')
        .filter_map(|c| {
            let old = c
                .old_path
                .as_deref()
                .filter(|old| !old.is_empty())
                .unwrap_or(&c.path);
            [old, c.path.as_str()]
                .iter()
                .all(|p| is_test_file(p) && reads_as_typescript(p))
                .then(|| old.to_owned())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn change(status: char, path: &str, old_path: Option<&str>) -> Change {
        Change {
            status,
            path: path.to_owned(),
            old_path: old_path.map(str::to_owned),
        }
    }

    #[test]
    fn reads_renames_and_copies_as_three_fields_and_every_other_change_as_two() {
        let out = "M\0a.ts\0R087\0old.ts\0new.ts\0C100\0src.ts\0copy.ts\0D\0gone.ts\0";
        assert_eq!(
            parse_name_status(out),
            [
                change('M', "a.ts", None),
                change('R', "new.ts", Some("old.ts")),
                change('C', "copy.ts", Some("src.ts")),
                change('D', "gone.ts", None),
            ]
        );
        assert_eq!(parse_name_status(""), []);
    }

    #[test]
    fn names_a_test_in_vitest_s_or_an_e2e_spelling_of_any_script_but_nothing_else() {
        let named = [
            "packages/a/src/x.test.ts",
            "scripts/x.test.mjs",
            "a/x.test.cjs",
            "suite/x.spec.ts",
            "suite/x.holder.spec.tsx",
            "a/.test.ts",
            "a/x.test.json",
            "a/contest.ts",
            "a/x.spec",
            "suite/x.spec.ts-snapshots/a.png",
        ]
        .map(names_a_test);
        assert_eq!(
            named,
            [
                true, true, true, true, true, false, false, false, false, false
            ]
        );
    }

    #[test]
    fn takes_a_test_for_a_web_one_by_its_folder_whatever_it_imports() {
        let web = [
            "apps/web/src/shell/Shell.test.ts",
            "packages/web-ui/src/token-sheet.test.ts",
        ];
        let others = [
            "apps/webx/src/a.test.ts",
            "packages/web-ui-x/src/a.test.ts",
            "packages/protocol/src/holder.test.ts",
            "scripts/web-build.medium.test.ts",
            "tests/support/probe-queries.test.ts",
            "tests/e2e/support/state-route.test.ts",
            "tests/e2e/keys.spec.ts",
            "x/apps/web/src/a.test.ts",
        ];
        assert_eq!(web.map(is_web_test), [true; 2]);
        assert_eq!(others.map(is_web_test), [false; 8]);
    }

    #[test]
    fn reverts_source_scripts_lists_and_the_makefile_but_never_a_test() {
        let revertible = [
            "packages/core/src/a.ts",
            "apps/web/src/b/c.tsx",
            "scripts/falsify.ts",
            "scripts/sub/x.tsx",
            "standards/signals.toml",
            "Makefile",
        ];
        let kept = [
            "packages/core/src/a.test.ts",
            "packages/core/test/a.ts",
            "packages/core/a.ts",
            "scripts/x.test.ts",
            "scripts/run.sh",
            "scripts/.ts",
            "standards/corpus/a.toml",
            "standards/.toml",
            "crates/x/src/lib.rs",
            "docs/Makefile",
            "Makefile.old",
        ];
        assert_eq!(
            (
                revertible.iter().all(|p| is_revertible(p)),
                kept.iter().filter(|p| is_revertible(p)).collect::<Vec<_>>(),
            ),
            (true, Vec::<&&str>::new())
        );
    }

    #[test]
    fn reverts_a_generator_s_changed_outputs_with_it_and_rust_only_for_a_binary() {
        let changes = [
            change('M', "scripts/lint-config.ts", None),
            change('M', ".oxlintrc.json", None),
            change('M', "crates/bazhen-protocol/src/lib.rs", None),
            change('M', "packages/protocol/fixtures/api/a.json", None),
            change('M', "README.md", None),
            change('R', "crates/x/src/b.rs", Some("crates/x/src/a.rs")),
        ];
        let paths = |rust| -> Vec<String> {
            reverts_of(&changes, rust)
                .into_iter()
                .map(|c| c.path)
                .collect()
        };
        assert_eq!(
            (paths(false), paths(true)),
            (
                vec![
                    "scripts/lint-config.ts".to_owned(),
                    ".oxlintrc.json".to_owned()
                ],
                vec![
                    "scripts/lint-config.ts".to_owned(),
                    ".oxlintrc.json".to_owned(),
                    "crates/bazhen-protocol/src/lib.rs".to_owned(),
                    "packages/protocol/fixtures/api/a.json".to_owned(),
                    "crates/x/src/b.rs".to_owned(),
                ]
            )
        );
    }

    #[test]
    fn gives_a_renamed_file_its_other_path_and_any_other_its_own() {
        let found = Counterparts::of(&[
            change('R', "b.test.ts", Some("a.test.ts")),
            change('C', "d.test.ts", Some("c.test.ts")),
        ]);
        assert_eq!(
            [
                found.at_head("a.test.ts"),
                found.at_base("b.test.ts"),
                found.at_head("c.test.ts"),
                found.at_base("d.test.ts"),
                found.at_head("b.test.ts"),
            ],
            [
                "b.test.ts",
                "a.test.ts",
                "c.test.ts",
                "d.test.ts",
                "b.test.ts"
            ]
        );
    }

    #[test]
    fn leaves_room_for_moves_only_out_of_changed_plain_typescript_test_files() {
        let changes = [
            change('M', "a.test.ts", None),
            change('D', "b.test.ts", None),
            change('R', "d.test.ts", Some("c.test.ts")),
            change('A', "e.test.ts", None),
            change('M', "f.test.tsx", None),
            change('R', "h.test.ts", Some("g.test.tsx")),
            change('M', "x.ts", None),
        ];
        assert_eq!(
            leavable_test_files(&changes),
            ["a.test.ts", "b.test.ts", "c.test.ts"]
        );
    }
}
