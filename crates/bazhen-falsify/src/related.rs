//! Which reverted files a test is related to: those it imports or runs, read from its source as
//! `scripts/falsify.ts` reads it, with JavaScript's regexes. A passing test related to none is a
//! test of code the branch didn't change, and gets no verdict.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use regex_automata::meta::Regex;

use crate::changes::is_revertible;
use crate::text::{BadPattern, pattern};

/// JavaScript's `\s`.
pub(crate) const S: &str = r"[\t\n\x{b}\x{c}\r \x{a0}\x{1680}\x{2000}-\x{200a}\x{2028}\x{2029}\x{202f}\x{205f}\x{3000}\x{feff}]";

/// The patterns, each as `scripts/falsify.ts` writes it, with `\b` an ASCII word boundary and
/// `\s` JavaScript's.
struct Patterns {
    /// `import … from` / `export … from`, a type-only import's `type` in group 1, its specifier in 2.
    static_import: Regex,
    /// `import "…"` and `import("…")`, the specifier in group 1.
    bare_import: Regex,
    /// `new URL("<path>", import.meta.url)`, a script a test runs, its path in group 1.
    file_url: Regex,
    /// A script that opens a list under `standards/` by its URL.
    opens_standards: Regex,
    /// A string naming the root Makefile.
    names_makefile: Regex,
}

impl Patterns {
    fn new() -> Result<Self, BadPattern> {
        let b = r"(?-u:\b)";
        let compile = |source: String| pattern(&source);
        Ok(Self {
            static_import: compile(format!(
                r#"{b}(?:import|export){S}+(type{S}+)?[^;'"]*?{b}from{S}*["']([^"']+)["']"#
            ))?,
            bare_import: compile(format!(r#"{b}import{S}*\(?{S}*["']([^"']+)["']"#))?,
            file_url: compile(format!(
                r#"{b}new{S}+URL\({S}*["']([^"':]+)["']{S}*,{S}*import\.meta\.url{S}*\)"#
            ))?,
            opens_standards: compile(format!(r#"{b}new{S}+URL\({S}*[`"']\.\./standards/"#))?,
            names_makefile: compile(r#"["'`]Makefile["'`]"#.to_owned())?,
        })
    }
}

static PATTERNS: LazyLock<Result<Patterns, BadPattern>> = LazyLock::new(Patterns::new);

/// The patterns, or why one didn't build, which a test of this module rules out.
fn patterns() -> Result<&'static Patterns, BadPattern> {
    PATTERNS.as_ref().map_err(Clone::clone)
}

/// Group `group` of each match of `regex` in `source`, with whether group `unless` matched.
fn groups<'a>(regex: &Regex, source: &'a str, group: usize, unless: Option<usize>) -> Vec<&'a str> {
    regex
        .captures_iter(source)
        .filter(|caps| unless.is_none_or(|u| caps.get_group(u).is_none()))
        .filter_map(|caps| caps.get_group(group))
        .filter_map(|span| source.get(span.range()))
        .collect()
}

/// The specifiers a source imports at run time: `import … from`, `export … from` (not
/// `import type`), `import "…"` and `import("…")`. A type-only import can't change what a test
/// does at run time.
pub(crate) fn runtime_specifiers(source: &str) -> Result<Vec<&str>, BadPattern> {
    let p = patterns()?;
    let mut found = groups(&p.static_import, source, 2, Some(1));
    found.extend(groups(&p.bare_import, source, 1, None));
    Ok(found)
}

/// `a/b/../c` as `a/c`: node's `posix.join` of the parts, which drops `.` and empty segments and
/// keeps a trailing `/`.
pub(crate) fn joined(dir: &str, path: &str) -> String {
    let trailing = if path.is_empty() {
        dir.ends_with('/')
    } else {
        path.ends_with('/')
    };
    let mut parts: Vec<&str> = Vec::new();
    let mut ups = 0;
    for part in dir.split('/').chain(path.split('/')) {
        match part {
            "" | "." => {}
            ".." => {
                if parts.pop().is_none() {
                    ups += 1;
                }
            }
            part => parts.push(part),
        }
    }
    let mut all: Vec<&str> = std::iter::repeat_n("..", ups).collect();
    all.extend(parts);
    let joined = if all.is_empty() {
        ".".to_owned()
    } else {
        all.join("/")
    };
    if trailing {
        format!("{joined}/")
    } else {
        joined
    }
}

/// The folder of `path`, as node's `posix.dirname` gives it for a relative path.
pub(crate) fn dirname(path: &str) -> &str {
    path.rsplit_once('/').map_or(".", |(dir, _)| dir)
}

/// The paths a relative specifier in the file `from` may name.
pub(crate) fn named_paths(from: &str, specifier: &str) -> Vec<String> {
    let path = joined(dirname(from), specifier);
    let has_ext = path.rsplit_once('.').is_some_and(|(_, ext)| {
        matches!(
            ext,
            "js" | "jsx"
                | "ts"
                | "tsx"
                | "cjs"
                | "cjsx"
                | "cts"
                | "ctsx"
                | "mjs"
                | "mjsx"
                | "mts"
                | "mtsx"
        )
    });
    if has_ext {
        vec![path]
    } else {
        vec![
            path.clone(),
            format!("{path}.ts"),
            format!("{path}.tsx"),
            format!("{path}/index.ts"),
        ]
    }
}

/// The workspace package a bare specifier names, as `@bazhen/<name>`.
fn workspace_of(specifier: &str) -> Option<&str> {
    let rest = specifier.strip_prefix("@bazhen/")?;
    let name = rest.split('/').next().unwrap_or_default();
    (!name.is_empty()).then(|| specifier.get(..("@bazhen/".len() + name.len())))?
}

/// falsify's own TypeScript files: `harness` and everything it imports at run time, followed
/// through its relative imports, with each workspace package it imports as that package's folder,
/// sorted. `read` returns a file's text, or `None` when there is no such file.
///
/// # Errors
///
/// A pattern didn't build.
pub fn harness_files(
    harness: &str,
    read: &dyn Fn(&str) -> Option<String>,
    packages: &BTreeMap<String, String>,
) -> Result<Vec<String>, BadPattern> {
    let mut files: Vec<String> = Vec::new();
    let mut folders: Vec<String> = Vec::new();
    let mut queue = vec![harness.to_owned()];
    while !queue.is_empty() {
        let path = queue.remove(0);
        if files.contains(&path) {
            continue;
        }
        let Some(source) = read(&path) else {
            continue;
        };
        files.push(path.clone());
        for specifier in runtime_specifiers(&source)? {
            if specifier.starts_with('.') {
                if let Some(found) = named_paths(&path, specifier)
                    .into_iter()
                    .find(|c| read(c).is_some())
                {
                    queue.push(found);
                }
            } else if let Some(dir) = workspace_of(specifier).and_then(|w| packages.get(w)) {
                let folder = format!("{dir}/");
                if !folders.contains(&folder) {
                    folders.push(folder);
                }
            }
        }
    }
    files.extend(folders);
    files.sort();
    Ok(files)
}

/// The scripts that read the lists under `standards/`, of `paths` at HEAD as `read` gives them:
/// each script that opens one, and each that imports such a script directly, sorted.
///
/// # Errors
///
/// A pattern didn't build.
pub fn standards_readers(
    paths: &[String],
    read: &dyn Fn(&str) -> Option<String>,
) -> Result<Vec<String>, BadPattern> {
    let p = patterns()?;
    let scripts: Vec<&String> = paths
        .iter()
        .filter(|path| is_revertible(path) && path.starts_with("scripts/"))
        .collect();
    let loaders: Vec<&String> = scripts
        .iter()
        .copied()
        .filter(|path| {
            p.opens_standards
                .is_match(read(path).unwrap_or_default().as_str())
        })
        .collect();
    let mut readers: Vec<String> = loaders.iter().map(|l| (*l).clone()).collect();
    for path in &scripts {
        let source = read(path).unwrap_or_default();
        let imports_loader = runtime_specifiers(&source)?.into_iter().any(|s| {
            s.starts_with('.')
                && named_paths(path, s)
                    .iter()
                    .any(|named| loaders.contains(&named))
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

/// The reverted paths a test file imports directly, in the order found: a relative specifier
/// resolved against the test's folder (with `.ts`, `.tsx` or `/index.ts` tried when it has no
/// extension), or a workspace package, which counts every reverted path under that package's
/// folder. A `new URL("<path>", import.meta.url)` naming a reverted file counts too, and so does
/// any of `ran_from`, what the binaries the test names were built from. A test that imports one of
/// `readers` ([`standards_readers`]) is related to every reverted list under `standards/`, and one
/// that names `"Makefile"` to a reverted root Makefile. `packages` maps package names to folders.
///
/// # Errors
///
/// A pattern didn't build.
pub fn related_reverts(
    test_path: &str,
    test_source: &str,
    reverted: &[String],
    packages: &BTreeMap<String, String>,
    ran_from: &[String],
    readers: &[String],
) -> Result<Vec<String>, BadPattern> {
    let p = patterns()?;
    let mut related: Vec<String> = Vec::new();
    let mut add = |path: &String| {
        if !related.contains(path) {
            related.push(path.clone());
        }
    };
    for r in reverted.iter().filter(|r| ran_from.contains(r)) {
        add(r);
    }
    if reverted.iter().any(|r| r == "Makefile") && p.names_makefile.is_match(test_source) {
        add(&"Makefile".to_owned());
    }
    let lists: Vec<&String> = reverted.iter().filter(|r| is_standards_list(r)).collect();
    for url in groups(&p.file_url, test_source, 1, None) {
        let path = joined(dirname(test_path), url);
        if reverted.contains(&path) {
            add(&path);
        }
    }
    for specifier in runtime_specifiers(test_source)? {
        if specifier.starts_with('.') {
            let named = named_paths(test_path, specifier);
            for r in reverted.iter().filter(|r| named.contains(r)) {
                add(r);
            }
            if named.iter().any(|n| readers.contains(n)) {
                for list in &lists {
                    add(list);
                }
            }
        } else if let Some(dir) = workspace_of(specifier).and_then(|w| packages.get(w)) {
            for r in reverted
                .iter()
                .filter(|r| r.starts_with(&format!("{dir}/")))
            {
                add(r);
            }
        }
    }
    Ok(related)
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEST: &str = "packages/core/src/terminal.test.ts";

    fn packages() -> BTreeMap<String, String> {
        BTreeMap::from([
            (
                "@bazhen/protocol".to_owned(),
                "packages/protocol".to_owned(),
            ),
            ("@bazhen/core".to_owned(), "packages/core".to_owned()),
        ])
    }

    fn paths(list: &[&str]) -> Vec<String> {
        list.iter().map(|p| (*p).to_owned()).collect()
    }

    fn related(source: &str, reverted: &[&str]) -> Result<Vec<String>, BadPattern> {
        related_reverts(TEST, source, &paths(reverted), &packages(), &[], &[])
    }

    #[test]
    fn builds_every_pattern() {
        assert_eq!(patterns().err(), None);
    }

    #[test]
    fn joins_a_specifier_as_posix_join_does_keeping_a_trailing_slash() {
        // Each as node's posix.join gives it.
        assert_eq!(
            [
                joined("a", "./lib/"),
                joined("a", "../"),
                joined("a/b", ".."),
                joined("a", "b//"),
                joined("scripts", "./"),
                joined("a", "../../x"),
            ],
            ["a/lib/", "./", "a", "a/b/", "scripts/", "../x"]
        );
    }

    #[test]
    fn relates_a_test_to_the_reverted_files_it_imports_or_runs_and_no_other() {
        assert_eq!(
            [
                related(
                    r#"import { nextState } from "./terminal.ts";"#,
                    &["packages/core/src/terminal.ts"]
                ),
                related(
                    "import { nextState } from \"./terminal.ts\";\nimport { x } from \"../lib/y.ts\";",
                    &["packages/core/src/other.ts", "apps/daemon/src/y.ts"]
                ),
                related(
                    r#"import { schema } from "@bazhen/protocol";"#,
                    &["packages/protocol/src/x.ts"]
                ),
                related(
                    r#"import { schema } from "@bazhen/protocol/messages";"#,
                    &["packages/protocol/src/x.ts"]
                ),
                related(
                    r#"import { a } from "./util";"#,
                    &["packages/core/src/util.ts"]
                ),
                related(
                    r#"import { a } from "./lib";"#,
                    &["packages/core/src/lib/index.ts"]
                ),
                related(
                    "const m = await import(\"../../protocol/src/x.ts\");\nimport \"./setup.ts\";",
                    &["packages/protocol/src/x.ts", "packages/core/src/setup.ts"]
                ),
                related(
                    r#"import type { TerminalState } from "@bazhen/protocol";"#,
                    &["packages/protocol/src/index.ts"]
                ),
                related_reverts(
                    "scripts/falsify.medium.test.ts",
                    r#"const SCRIPT = fileURLToPath(new URL("falsify.ts", import.meta.url));"#,
                    &paths(&["scripts/falsify.ts"]),
                    &packages(),
                    &[],
                    &[]
                ),
            ],
            [
                Ok(paths(&["packages/core/src/terminal.ts"])),
                Ok(vec![]),
                Ok(paths(&["packages/protocol/src/x.ts"])),
                Ok(paths(&["packages/protocol/src/x.ts"])),
                Ok(paths(&["packages/core/src/util.ts"])),
                Ok(paths(&["packages/core/src/lib/index.ts"])),
                Ok(paths(&[
                    "packages/protocol/src/x.ts",
                    "packages/core/src/setup.ts"
                ])),
                Ok(vec![]),
                Ok(paths(&["scripts/falsify.ts"])),
            ]
        );
    }

    #[test]
    fn relates_a_test_to_binaries_inputs_lists_and_the_makefile_only_as_it_reaches_them() {
        let lists = paths(&[
            "standards/decoders.toml",
            "standards/signals.toml",
            "crates/a/src/lib.rs",
        ]);
        let readers = paths(&["scripts/check-standards.ts", "scripts/standards.ts"]);
        let of = |source: &str| {
            related_reverts(
                "scripts/check-standards.test.ts",
                source,
                &lists,
                &packages(),
                &[],
                &readers,
            )
        };
        let makefile = paths(&["Makefile", "scripts/x.ts"]);
        assert_eq!(
            [
                related_reverts(
                    "apps/daemon/src/mailbox/hook.medium.test.ts",
                    r#"import { hook } from "./hook-command.ts";"#,
                    &paths(&[
                        "crates/bazhen-hook/src/main.rs",
                        "crates/bazhen-holder/src/lib.rs"
                    ]),
                    &packages(),
                    &paths(&["crates/bazhen-hook/src/main.rs", "Cargo.lock"]),
                    &[]
                ),
                of(r#"import { rustFailures } from "./check-standards.ts";"#),
                of(r#"import { inSandbox } from "./falsify-signals.ts";"#),
                related_reverts(
                    TEST,
                    r#"const MAKEFILE = join(repo, "Makefile");"#,
                    &makefile,
                    &packages(),
                    &[],
                    &[]
                ),
                related_reverts(
                    TEST,
                    r#"const README = join(repo, "README.md");"#,
                    &makefile,
                    &packages(),
                    &[],
                    &[]
                ),
                related(
                    r#"const MAKEFILE = join(repo, "Makefile");"#,
                    &["scripts/x.ts"]
                ),
            ],
            [
                Ok(paths(&["crates/bazhen-hook/src/main.rs"])),
                Ok(paths(&[
                    "standards/decoders.toml",
                    "standards/signals.toml"
                ])),
                Ok(vec![]),
                Ok(paths(&["Makefile"])),
                Ok(vec![]),
                Ok(vec![]),
            ]
        );
    }

    #[test]
    fn finds_each_script_that_opens_a_list_and_each_that_imports_one_but_no_test()
    -> Result<(), BadPattern> {
        let tree = BTreeMap::from([
            (
                "scripts/standards.ts",
                "const path = new URL(`../standards/${file}`, import.meta.url);\nreadFileSync(path);",
            ),
            (
                "scripts/check-standards.ts",
                r#"import { STANDARDS_LISTS } from "./standards.ts";"#,
            ),
            (
                "scripts/signal-paths.ts",
                r#"import { STANDARDS_LISTS } from "./standards";"#,
            ),
            (
                "scripts/falsify-signals.ts",
                r#"import { inSignalSandbox } from "./signal-paths.ts";"#,
            ),
            (
                "scripts/standards.test.ts",
                r#"import { STANDARDS_LISTS } from "./standards.ts";"#,
            ),
            (
                "scripts/other.ts",
                r#"const config = new URL("../standards.json", import.meta.url);"#,
            ),
            (
                "packages/core/src/lists.ts",
                r#"const path = new URL("../standards/a.toml", import.meta.url);"#,
            ),
        ]);
        let read = |path: &str| tree.get(path).map(|s| (*s).to_owned());
        let all: Vec<String> = tree.keys().map(|p| (*p).to_owned()).collect();
        assert_eq!(
            standards_readers(&all, &read)?,
            [
                "scripts/check-standards.ts",
                "scripts/signal-paths.ts",
                "scripts/standards.ts"
            ]
        );
        Ok(())
    }

    #[test]
    fn follows_the_harness_s_runtime_imports_listing_a_package_as_a_folder()
    -> Result<(), BadPattern> {
        let tree = BTreeMap::from([
            (
                "scripts/falsify.ts",
                "import { a } from \"./a.ts\";\nimport { g } from \"@bazhen/host-guard\";\nimport \"node:fs\";\nimport type { T } from \"./t.ts\";",
            ),
            ("scripts/a.ts", r#"export { b } from "./lib/b";"#),
            ("scripts/lib/b.ts", "export const b = 1;"),
            ("scripts/t.ts", "export type T = 1;"),
            ("scripts/unrelated.ts", "export const u = 1;"),
        ]);
        let read = |path: &str| tree.get(path).map(|s| (*s).to_owned());
        let packages = BTreeMap::from([(
            "@bazhen/host-guard".to_owned(),
            "packages/host-guard".to_owned(),
        )]);
        assert_eq!(
            harness_files("scripts/falsify.ts", &read, &packages)?,
            [
                "packages/host-guard/",
                "scripts/a.ts",
                "scripts/falsify.ts",
                "scripts/lib/b.ts"
            ]
        );
        Ok(())
    }
}
