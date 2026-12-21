//! The Rust binaries a TypeScript test runs: those its source, or what it leads to, names in the
//! repository's `target/`, as the reader reads each file.

use std::collections::{BTreeMap, VecDeque};

use serde_json::Value;

use crate::Unreadable;
use crate::calls::{Import, Reader};

/// The folder `cargo xtask schema` writes the protocol's schema and corpus into, which a test
/// reads by URL.
pub const SHADOW: &str = "target/protocol-shadow/";
/// The shadow's folder by its name alone, as a Rust source that reads the shadow names it, whether
/// as `SHADOW`, without its slash, or as a folder it joins to `target`.
pub const SHADOW_NAME: &str = "protocol-shadow";
/// The step that writes the protocol's shadow, as `make test-medium` runs it before vitest. Its
/// `--check` writes no tracked file, so the tree being judged stays as falsify made it.
pub const SHADOW_STEP: [&str; 2] = ["make", "rust-schema-check"];

fn push_new(list: &mut Vec<String>, item: &str) {
    if !list.iter().any(|i| i == item) {
        list.push(item.to_owned());
    }
}

/// The binaries a test names directly, itself or in a file it imports, and every one it reaches;
/// and whether it reads the protocol's shadow.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Binaries {
    pub direct: Vec<String>,
    pub reached: Vec<String>,
    pub reads_shadow: bool,
}

/// The binaries the test at `test_path` names `direct`ly, itself or in a file it imports, and
/// every one it `reaches`: named by anything its imports, or the source files named by their path
/// from the repository's root (`apps/daemon/src/main.ts`, which a test spawns), lead to, followed
/// to their end; and whether any of them names a file under `SHADOW` by its URL. An import is
/// relative, the first path it may name that `read` finds, or a workspace package's, as `exports`
/// maps it to a file (`export_of`). `read` returns a file's text, or `None` where there is none.
///
/// # Errors
///
/// The reader failed.
pub fn binaries_of(
    test_path: &str,
    read: &dyn Fn(&str) -> Option<String>,
    exports: &BTreeMap<String, String>,
    reader: &dyn Reader,
) -> Result<Binaries, Unreadable> {
    let mut found = Binaries::default();
    let mut seen = vec![test_path.to_owned()];
    // Each file with whether its binaries are the test's own: the test's, or one it imports's.
    let mut queue = VecDeque::from([(test_path.to_owned(), true)]);
    let mut visit = |path: Option<String>, own: bool, queue: &mut VecDeque<(String, bool)>| {
        if let Some(path) = path
            && !seen.contains(&path)
        {
            seen.push(path.clone());
            queue.push_back((path, own));
        }
    };
    while let Some((path, own)) = queue.pop_front() {
        let Some(source) = read(&path) else { continue };
        let refs = reader.refs(&path, &source)?;
        found.reads_shadow |= refs.urls.iter().any(|url| url.starts_with(SHADOW));
        for binary in &refs.binaries {
            push_new(&mut found.reached, binary);
            if own {
                push_new(&mut found.direct, binary);
            }
        }
        for import in refs.imports {
            let imported = match import {
                Import::Relative(named) => named.into_iter().find(|c| read(c).is_some()),
                Import::Bare { specifier, .. } => export_of(exports, &specifier),
            };
            visit(imported, own && path == test_path, &mut queue);
        }
        for named in refs.root_sources {
            visit(Some(named), false, &mut queue);
        }
    }
    Ok(found)
}

/// The file `exports` maps a package specifier to: the key that is the specifier, or else the key
/// with one `*` that matches it, the longest before its `*` winning, as Node picks a subpath
/// pattern, its `*` put into the file's (`@bazhen/web-ui/*` → `packages/web-ui/src/*`).
#[must_use]
pub fn export_of(exports: &BTreeMap<String, String>, specifier: &str) -> Option<String> {
    if let Some(file) = exports.get(specifier) {
        return Some(file.clone());
    }
    exports
        .iter()
        .filter_map(|(key, file)| {
            let (before, after) = key.split_once('*')?;
            let matched = specifier
                .strip_prefix(before)?
                .strip_suffix(after)
                .filter(|m| !m.is_empty())?;
            Some((before.len(), file.replacen('*', matched, 1)))
        })
        .max_by_key(|(len, _)| *len)
        .map(|(_, file)| file)
}

/// The folders under `target/` a test runs a binary from, each with the cargo profile that fills
/// it.
pub const PROFILES: [(&str, &str); 3] = [
    ("debug", "dev"),
    ("release", "release"),
    ("release-holder", "release-holder"),
];

/// The cargo profile that fills the folder a binary `<folder>/<name>` sits in, if falsify builds
/// it.
#[must_use]
pub fn profile_of(binary: &str) -> Option<&'static str> {
    let folder = binary.split_once('/').map_or(binary, |(folder, _)| folder);
    PROFILES
        .iter()
        .find(|(f, _)| *f == folder)
        .map(|(_, profile)| *profile)
}

/// The files under `root` a cargo dep-info file (`<binary>.d`) lists as its binary's inputs,
/// relative to `root`. Its first rule names them, separated by spaces, a space in a path escaped.
#[must_use]
pub fn dep_info_sources(text: &str, root: &str) -> Vec<String> {
    let rule = text.split('\n').next().unwrap_or_default();
    let mut paths = Vec::new();
    let mut path = String::new();
    let mut chars = rule.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            path.push(chars.next().unwrap_or('\\'));
        } else if c.is_whitespace() {
            if !path.is_empty() {
                paths.push(std::mem::take(&mut path));
            }
        } else {
            path.push(c);
        }
    }
    if !path.is_empty() {
        paths.push(path);
    }
    let prefix = format!("{root}/");
    paths
        .iter()
        .skip(1)
        .filter_map(|p| p.strip_prefix(&prefix).map(str::to_owned))
        .collect()
}

/// What a binary built from `sources` was built from: those files and the manifest of each crate
/// they sit in, which cargo's dep-info doesn't list. The workspace's manifest and lockfile aren't
/// counted: they pin every crate's dependencies, so a change to them alone can't be told from one
/// for another crate, and a CLI test that passes on it needs a control rather than failing.
#[must_use]
pub fn binary_inputs(sources: &[String]) -> Vec<String> {
    let mut crates: Vec<String> = Vec::new();
    for source in sources {
        let crate_dir = source
            .strip_prefix("crates/")
            .and_then(|rest| rest.split_once('/'))
            .filter(|(name, _)| !name.is_empty())
            .map(|(name, _)| format!("crates/{name}/"));
        if let Some(dir) = crate_dir {
            push_new(&mut crates, &dir);
        }
    }
    sources
        .iter()
        .cloned()
        .chain(crates.iter().map(|c| format!("{c}Cargo.toml")))
        .collect()
}

/// The lines of a cargo build's stderr that state an error, as `error[E0425]: …`.
#[must_use]
pub fn cargo_errors(said: &str) -> Vec<&str> {
    said.split('\n')
        .filter(|line| {
            let Some(rest) = line.strip_prefix("error") else {
                return false;
            };
            let rest = match rest.strip_prefix('[') {
                Some(code) => match code.split_once(']') {
                    Some((code, after))
                        if !code.is_empty()
                            && code.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') =>
                    {
                        after
                    }
                    _ => return false,
                },
                None => rest,
            };
            rest.starts_with(':')
        })
        .collect()
}

/// Each binary `cargo metadata` lists in the workspace, mapped to its package.
///
/// # Errors
///
/// Anything that isn't such a listing, so one that went wrong is never read as a workspace
/// without binaries.
pub fn workspace_bins(metadata: &Value) -> Result<BTreeMap<String, String>, String> {
    let packages = metadata
        .get("packages")
        .and_then(Value::as_array)
        .ok_or("not a cargo metadata listing: no packages")?;
    let mut bins = BTreeMap::new();
    for package in packages {
        let (Some(name), Some(targets)) = (
            package.get("name").and_then(Value::as_str),
            package.get("targets").and_then(Value::as_array),
        ) else {
            return Err("not a cargo metadata listing: a package without a name or targets".into());
        };
        for target in targets {
            let is_bin = target
                .get("kind")
                .and_then(Value::as_array)
                .is_some_and(|kinds| kinds.iter().any(|k| k == "bin"));
            if let Some(bin) = target.get("name").and_then(Value::as_str)
                && is_bin
            {
                bins.insert(bin.to_owned(), name.to_owned());
            }
        }
    }
    Ok(bins)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::calls::FileRefs;
    use crate::new_tests::fake::Fake;

    fn strings(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn follows_imports_exports_and_root_paths_naming_directly_only_the_test_s_and_its_imports_own()
    -> Result<(), Unreadable> {
        let mut reader = Fake::default();
        let relative = |named: &[&str]| Import::Relative(strings(named));
        let refs = |imports: Vec<Import>, binaries: &[&str], root_sources: &[&str]| FileRefs {
            imports,
            binaries: strings(binaries),
            root_sources: strings(root_sources),
            ..FileRefs::default()
        };
        let bare = |specifier: &str| Import::Bare {
            specifier: specifier.to_owned(),
            workspace: None,
        };
        for (path, found) in [
            (
                "tests/x/a.test.ts",
                refs(vec![relative(&["tests/x/helper.ts"])], &["debug/b"], &[]),
            ),
            (
                "tests/x/helper.ts",
                refs(
                    vec![relative(&["tests/support/deep", "tests/support/deep.ts"])],
                    &["release/c"],
                    &[],
                ),
            ),
            (
                "tests/support/deep.ts",
                refs(
                    vec![relative(&["tests/support/deeper.ts"]), bare("@bazhen/core")],
                    &[],
                    &[],
                ),
            ),
            (
                "tests/support/deeper.ts",
                refs(vec![relative(&["tests/x/helper.ts"])], &["release/d"], &[]),
            ),
            (
                "tests/x/spawns.test.ts",
                refs(vec![], &[], &["apps/d/src/main.ts"]),
            ),
            (
                "apps/d/src/main.ts",
                refs(vec![relative(&["apps/d/src/h.ts"])], &[], &[]),
            ),
            ("apps/d/src/h.ts", refs(vec![], &["release-holder/h"], &[])),
            (
                "tests/x/package.test.ts",
                refs(vec![bare("@bazhen/d/h")], &[], &[]),
            ),
            (
                "tests/x/pattern.test.ts",
                refs(vec![bare("@bazhen/k/w.ts")], &[], &[]),
            ),
            ("apps/k/src/w.ts", refs(vec![], &["release/w"], &[])),
        ] {
            reader.refs.insert(path.to_owned(), found);
        }
        let read = |path: &str| reader.refs.contains_key(path).then(String::new);
        let exports: BTreeMap<String, String> = [
            ("@bazhen/d/h".to_owned(), "apps/d/src/h.ts".to_owned()),
            ("@bazhen/k/*".to_owned(), "apps/k/src/*".to_owned()),
        ]
        .into();
        let of = |test: &str| binaries_of(test, &read, &exports, &reader);
        let both = |direct: &[&str], reached: &[&str]| Binaries {
            direct: strings(direct),
            reached: strings(reached),
            reads_shadow: false,
        };
        assert_eq!(
            [
                of("tests/x/a.test.ts")?,
                of("tests/x/package.test.ts")?,
                of("tests/x/pattern.test.ts")?,
                of("tests/x/spawns.test.ts")?,
            ],
            [
                both(
                    &["debug/b", "release/c"],
                    &["debug/b", "release/c", "release/d"]
                ),
                both(&["release-holder/h"], &["release-holder/h"]),
                both(&["release/w"], &["release/w"]),
                both(&[], &["release-holder/h"]),
            ]
        );
        Ok(())
    }

    #[test]
    fn maps_a_specifier_by_its_own_key_or_else_by_the_longest_pattern_that_matches_it() {
        let exports: BTreeMap<String, String> = [
            ("@a/ui/*", "packages/ui/src/*"),
            ("@a/ui/deep/*", "packages/ui/deep/*"),
            ("@a/ui/x.ts", "packages/ui/own.ts"),
            ("@a/css/*.css", "packages/css/styles/*.css"),
            ("@a/p", "packages/p/src/index.ts"),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect();
        let of = |specifier: &str| export_of(&exports, specifier);
        assert_eq!(
            [
                of("@a/ui/Button.tsx"),
                of("@a/ui/deep/y.ts"),
                of("@a/ui/x.ts"),
                of("@a/css/base.css"),
                of("@a/p"),
            ],
            [
                Some("packages/ui/src/Button.tsx".to_owned()),
                Some("packages/ui/deep/y.ts".to_owned()),
                Some("packages/ui/own.ts".to_owned()),
                Some("packages/css/styles/base.css".to_owned()),
                Some("packages/p/src/index.ts".to_owned()),
            ]
        );
        // Controls: nothing for the pattern's `*` to stand for, a suffix the pattern lacks, and a
        // package no key names.
        assert_eq!(
            [of("@a/ui/"), of("@a/css/base.ts"), of("@a/q/x.ts")],
            [None, None, None]
        );
    }

    #[test]
    fn reads_the_shadow_when_anything_it_reaches_names_a_file_there_by_url()
    -> Result<(), Unreadable> {
        let mut reader = Fake::default();
        let urls = |imports: &[&str], urls: &[&str], binaries: &[&str]| FileRefs {
            imports: imports
                .iter()
                .map(|i| Import::Relative(strings(&[i])))
                .collect(),
            urls: strings(urls),
            binaries: strings(binaries),
            ..FileRefs::default()
        };
        for (path, found) in [
            ("p/src/reads.test.ts", urls(&["p/src/corpus.ts"], &[], &[])),
            (
                "p/src/corpus.ts",
                urls(&[], &["target/protocol-shadow/corpus.json"], &[]),
            ),
            (
                "p/src/runs.test.ts",
                urls(&[], &["target/release/bazhen"], &["release/bazhen"]),
            ),
            (
                "p/src/other.test.ts",
                urls(
                    &[],
                    &["target/protocol-shadowy/x.json", "p/fixture.json"],
                    &[],
                ),
            ),
        ] {
            reader.refs.insert(path.to_owned(), found);
        }
        let read = |path: &str| reader.refs.contains_key(path).then(String::new);
        let reads = |test: &str| {
            binaries_of(test, &read, &BTreeMap::new(), &reader).map(|b| b.reads_shadow)
        };
        assert_eq!(
            [
                reads("p/src/reads.test.ts")?,
                reads("p/src/runs.test.ts")?,
                reads("p/src/other.test.ts")?,
            ],
            [true, false, false]
        );
        Ok(())
    }

    #[test]
    fn names_the_profile_that_fills_each_folder_falsify_builds_and_no_other() {
        assert_eq!(
            [
                "debug/a",
                "release/a",
                "release-holder/a",
                "falsify/a",
                "release"
            ]
            .map(profile_of),
            [
                Some("dev"),
                Some("release"),
                Some("release-holder"),
                None,
                Some("release")
            ]
        );
    }

    #[test]
    fn lists_the_files_under_the_tree_a_binary_was_built_from_relative_to_it() {
        let text = "/t/release/bazhen: /wt/crates/bazhen/src/main.rs /wt/crates/a\\ b/src/lib.rs \
                    /home/u/.cargo/registry/src/x/lib.rs /wtx/crates/y.rs\n\n\
                    /wt/crates/bazhen/src/main.rs:\n";
        assert_eq!(
            dep_info_sources(text, "/wt"),
            strings(&["crates/bazhen/src/main.rs", "crates/a b/src/lib.rs"])
        );
    }

    #[test]
    fn adds_the_manifest_of_each_crate_built_from_and_not_the_workspace_s_or_its_lockfile() {
        assert_eq!(
            binary_inputs(&strings(&[
                "crates/bazhen/src/main.rs",
                "crates/bazhen/src/args.rs",
                "crates/p/src/id.rs",
                "Cargo.lock",
            ])),
            strings(&[
                "crates/bazhen/src/main.rs",
                "crates/bazhen/src/args.rs",
                "crates/p/src/id.rs",
                "Cargo.lock",
                "crates/bazhen/Cargo.toml",
                "crates/p/Cargo.toml",
            ])
        );
    }

    #[test]
    fn picks_cargo_s_error_lines_out_of_what_a_build_said() {
        let said = [
            "   Compiling bazhen v0.1.0",
            "error[E0425]: cannot find value `x` in this scope",
            " --> crates/bazhen/src/main.rs:3:5",
            "warning: unused import",
            "error: could not compile `bazhen` (bin \"bazhen\") due to 1 previous error",
            "error[]: not a code",
            "errors: not an error line",
        ]
        .join("\n");
        assert_eq!(
            cargo_errors(&said),
            [
                "error[E0425]: cannot find value `x` in this scope",
                "error: could not compile `bazhen` (bin \"bazhen\") due to 1 previous error",
            ]
        );
    }

    #[test]
    fn maps_each_binary_target_to_its_package_and_no_library() {
        let metadata = serde_json::json!({ "packages": [
            { "name": "bazhen-holder-engine", "targets": [
                { "name": "bazhen_holder_engine", "kind": ["lib"] },
                { "name": "bazhen-holder-replay", "kind": ["bin"] },
            ] },
            { "name": "bazhen", "targets": [{ "name": "bazhen", "kind": ["bin"] }] },
        ] });
        assert_eq!(
            workspace_bins(&metadata),
            Ok(BTreeMap::from([
                ("bazhen".to_owned(), "bazhen".to_owned()),
                (
                    "bazhen-holder-replay".to_owned(),
                    "bazhen-holder-engine".to_owned()
                ),
            ]))
        );
    }

    #[test]
    fn refuses_what_isn_t_a_listing_rather_than_read_it_as_no_binaries() {
        let no_packages = serde_json::json!({ "error": "no manifest" });
        let nameless = serde_json::json!({ "packages": [{ "targets": [] }] });
        assert_eq!(
            [workspace_bins(&no_packages), workspace_bins(&nameless)],
            [
                Err("not a cargo metadata listing: no packages".to_owned()),
                Err("not a cargo metadata listing: a package without a name or targets".to_owned()),
            ]
        );
    }
}
