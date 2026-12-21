//! Which reverted files a test is related to: those it imports or runs, as the reader reads its
//! source. A passing test related to none is a test of code the branch didn't change, and gets no
//! verdict.

use std::collections::{BTreeMap, BTreeSet};

use crate::Unreadable;
use crate::calls::{FileRefs, Import, Reader};
use crate::changes::{is_revertible, is_script};

/// The scripts that read the lists under `standards/`, of `paths` at HEAD as `read` gives them:
/// each script that opens one, and each that imports such a script directly, sorted.
///
/// # Errors
///
/// The reader failed.
pub fn standards_readers(
    paths: &[String],
    read: &dyn Fn(&str) -> Option<String>,
    reader: &dyn Reader,
) -> Result<Vec<String>, Unreadable> {
    let mut scripts: Vec<(&String, FileRefs)> = Vec::new();
    for path in paths
        .iter()
        .filter(|path| is_revertible(path) && path.starts_with("scripts/"))
    {
        scripts.push((path, reader.refs(path, &read(path).unwrap_or_default())?));
    }
    let loaders: Vec<&String> = scripts
        .iter()
        .filter(|(_, refs)| refs.opens_standards)
        .map(|(path, _)| *path)
        .collect();
    let mut readers: Vec<String> = loaders.iter().map(|l| (*l).clone()).collect();
    for (path, refs) in &scripts {
        let imports_loader = refs.imports.iter().any(|import| {
            matches!(import, Import::Relative(named) if named.iter().any(|n| loaders.contains(&n)))
        });
        if imports_loader && !readers.contains(path) {
            readers.push((*path).clone());
        }
    }
    readers.sort();
    Ok(readers)
}

/// Whether `path` is a list under `standards/`.
fn is_standards_list(path: &str) -> bool {
    path.strip_prefix("standards/")
        .and_then(|rest| rest.strip_suffix(".toml"))
        .is_some_and(|name| !name.is_empty() && !name.contains('/'))
}

/// The reverted paths a test file names, by `refs` ([`Reader::refs`] of its source), in the order
/// found: a relative import's (with `.ts`, `.tsx` or `/index.ts` tried when it has no extension),
/// or a workspace package's, which counts every reverted path under that package's folder. A
/// `new URL("<path>", import.meta.url)` naming a reverted file counts too, and so does any of
/// `ran_from`, what the binaries the test names were built from. A test that imports one of
/// `readers` ([`standards_readers`]) is related to every reverted list under `standards/`, and one
/// that names `"Makefile"` to a reverted root Makefile. `packages` maps package names to folders.
#[must_use]
pub fn related_reverts(
    refs: &FileRefs,
    reverted: &[String],
    packages: &BTreeMap<String, String>,
    ran_from: &[String],
    readers: &[String],
) -> Vec<String> {
    let mut related: Vec<String> = Vec::new();
    let mut add = |path: &String| {
        if !related.contains(path) {
            related.push(path.clone());
        }
    };
    for r in reverted.iter().filter(|r| ran_from.contains(r)) {
        add(r);
    }
    if refs.names_makefile && reverted.iter().any(|r| r == "Makefile") {
        add(&"Makefile".to_owned());
    }
    let lists: Vec<&String> = reverted.iter().filter(|r| is_standards_list(r)).collect();
    for url in refs.urls.iter().filter(|url| reverted.contains(url)) {
        add(url);
    }
    for import in &refs.imports {
        match import {
            Import::Relative(named) => {
                for r in reverted.iter().filter(|r| named.contains(r)) {
                    add(r);
                }
                if named.iter().any(|n| readers.contains(n)) {
                    for list in &lists {
                        add(list);
                    }
                }
            }
            Import::Bare { workspace, .. } => {
                let Some(dir) = workspace.as_ref().and_then(|w| packages.get(w)) else {
                    continue;
                };
                for r in reverted
                    .iter()
                    .filter(|r| r.starts_with(&format!("{dir}/")))
                {
                    add(r);
                }
            }
        }
    }
    related
}

/// The TypeScript and JavaScript files of `at_head` that `refs` imports by a relative path, in the
/// order found, wherever they live: what a control may break beside source, such as an app's
/// `vite.config.ts` its test imports. A package imported by name adds none.
#[must_use]
pub fn imported_scripts(refs: &FileRefs, at_head: &BTreeSet<String>) -> Vec<String> {
    let mut scripts: Vec<String> = Vec::new();
    for import in &refs.imports {
        let Import::Relative(named) = import else {
            continue;
        };
        for path in named {
            if is_script(path) && at_head.contains(path) && !scripts.contains(path) {
                scripts.push(path.clone());
            }
        }
    }
    scripts
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::new_tests::fake::Fake;

    fn paths(list: &[&str]) -> Vec<String> {
        list.iter().map(|p| (*p).to_owned()).collect()
    }

    fn relative(named: &[&str]) -> Import {
        Import::Relative(paths(named))
    }

    #[test]
    fn relates_a_test_to_what_it_names_that_was_reverted_and_no_other() {
        let packages = BTreeMap::from([(
            "@bazhen/protocol".to_owned(),
            "packages/protocol".to_owned(),
        )]);
        let refs = FileRefs {
            imports: vec![
                relative(&["a/util", "a/util.ts", "a/util.tsx", "a/util/index.ts"]),
                Import::Bare {
                    specifier: "@bazhen/protocol/x".to_owned(),
                    workspace: Some("@bazhen/protocol".to_owned()),
                },
                Import::Bare {
                    specifier: "vitest".to_owned(),
                    workspace: None,
                },
                relative(&["scripts/standards.ts"]),
            ],
            urls: paths(&["scripts/run.ts", "scripts/kept.ts"]),
            names_makefile: true,
            ..FileRefs::default()
        };
        let reverted = paths(&[
            "a/util/index.ts",
            "packages/protocol/src/x.ts",
            "packages/protocolx/y.ts",
            "scripts/run.ts",
            "standards/decoders.toml",
            "standards/sub/x.toml",
            "Makefile",
            "crates/a/src/lib.rs",
            "a/other.ts",
        ]);
        let related = |readers: &[&str], ran_from: &[&str]| {
            related_reverts(
                &refs,
                &reverted,
                &packages,
                &paths(ran_from),
                &paths(readers),
            )
        };
        assert_eq!(
            [
                related(
                    &["scripts/standards.ts"],
                    &["crates/a/src/lib.rs", "Cargo.lock"]
                ),
                related(&[], &[]),
                related_reverts(&FileRefs::default(), &reverted, &packages, &[], &[]),
            ],
            [
                paths(&[
                    "crates/a/src/lib.rs",
                    "Makefile",
                    "scripts/run.ts",
                    "a/util/index.ts",
                    "packages/protocol/src/x.ts",
                    "standards/decoders.toml",
                ]),
                paths(&[
                    "Makefile",
                    "scripts/run.ts",
                    "a/util/index.ts",
                    "packages/protocol/src/x.ts"
                ]),
                Vec::<String>::new(),
            ]
        );
    }

    #[test]
    fn admits_each_script_at_head_a_test_imports_by_a_relative_path_wherever_it_lives_and_no_other()
    {
        let refs = FileRefs {
            imports: vec![
                relative(&["site/vite.config.ts"]),
                relative(&["tools/build", "tools/build.ts", "tools/build.tsx"]),
                relative(&["site/data.json"]),
                relative(&["site/gone.mjs"]),
                relative(&["site/vite.config.ts"]),
                Import::Bare {
                    specifier: "@bazhen/a".to_owned(),
                    workspace: Some("@bazhen/a".to_owned()),
                },
            ],
            urls: paths(&["scripts/run.mjs"]),
            ..FileRefs::default()
        };
        let at_head: BTreeSet<String> = paths(&[
            "site/vite.config.ts",
            "tools/build",
            "tools/build.tsx",
            "site/data.json",
            "packages/a/vitest.config.ts",
            "scripts/run.mjs",
        ])
        .into_iter()
        .collect();
        assert_eq!(
            imported_scripts(&refs, &at_head),
            paths(&["site/vite.config.ts", "tools/build.tsx"])
        );
    }

    #[test]
    fn finds_each_script_that_opens_a_list_and_each_that_imports_one_but_no_test()
    -> Result<(), Unreadable> {
        let mut reader = Fake::default();
        let opens = FileRefs {
            opens_standards: true,
            ..FileRefs::default()
        };
        let imports = |named: &[&str]| FileRefs {
            imports: vec![relative(named)],
            ..FileRefs::default()
        };
        for (path, refs) in [
            ("scripts/standards.ts", opens.clone()),
            (
                "scripts/check-standards.ts",
                imports(&["scripts/standards.ts"]),
            ),
            (
                "scripts/falsify-signals.ts",
                imports(&["scripts/check-standards.ts"]),
            ),
            (
                "scripts/standards.test.ts",
                imports(&["scripts/standards.ts"]),
            ),
            ("packages/core/src/lists.ts", opens),
        ] {
            reader.refs.insert(path.to_owned(), refs);
        }
        let all: Vec<String> = reader.refs.keys().cloned().collect();
        assert_eq!(
            standards_readers(&all, &|_| None, &reader)?,
            ["scripts/check-standards.ts", "scripts/standards.ts"]
        );
        Ok(())
    }
}
