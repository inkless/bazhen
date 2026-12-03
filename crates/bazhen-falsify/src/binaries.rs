//! The Rust binaries a TypeScript test runs: those its source, or what it leads to, names in the
//! repository's `target/`, read as `scripts/falsify.ts` reads them.

use std::collections::{BTreeMap, VecDeque};
use std::sync::LazyLock;

use regex_automata::meta::Regex;
use serde_json::Value;

use crate::related::{S, dirname, joined, named_paths, runtime_specifiers};
use crate::text::{BadPattern, pattern};

/// The patterns, each as `scripts/falsify.ts` writes it, with `\w` and `\b` ASCII, as
/// JavaScript's are, and `\s` JavaScript's.
struct Patterns {
    /// A string naming a binary in the repository's `target/`, its path in group 1.
    target_string: Regex,
    /// `new URL("<path>", import.meta.url)`, its path in group 1.
    file_url: Regex,
    /// A path in `target/` to a binary, `<profile>/<name>` in group 1.
    in_target: Regex,
    /// A source file named by its path from the repository's root, in group 1.
    root_source: Regex,
    /// A manifest's `name = "…"` line, the name in group 1.
    manifest_name: Regex,
}

impl Patterns {
    fn new() -> Result<Self, BadPattern> {
        let w = "[A-Za-z0-9_-]";
        let b = r"(?-u:\b)";
        Ok(Self {
            target_string: pattern(&format!(r#"["'`](target/{w}+/{w}+)["'`]"#))?,
            file_url: pattern(&format!(
                r#"{b}new{S}+URL\({S}*["']([^"':]+)["']{S}*,{S}*import\.meta\.url{S}*\)"#
            ))?,
            in_target: pattern(&format!(r"^target/({w}+/{w}+)$"))?,
            root_source: pattern(
                r#"["'`]((?:apps|packages|scripts|tests)/[A-Za-z0-9_./-]+\.[cm]?tsx?)["'`]"#,
            )?,
            manifest_name: pattern(&format!(r#"(?m)^name{S}*={S}*"([^"]+)""#))?,
        })
    }
}

static PATTERNS: LazyLock<Result<Patterns, BadPattern>> = LazyLock::new(Patterns::new);

fn patterns() -> Result<&'static Patterns, BadPattern> {
    PATTERNS.as_ref().map_err(Clone::clone)
}

/// Group 1 of each match of `regex` in `text`.
fn firsts<'a>(regex: &Regex, text: &'a str) -> Vec<&'a str> {
    regex
        .captures_iter(text)
        .filter_map(|caps| caps.get_group(1))
        .filter_map(|span| text.get(span.range()))
        .collect()
}

fn push_new(list: &mut Vec<String>, item: &str) {
    if !list.iter().any(|i| i == item) {
        list.push(item.to_owned());
    }
}

/// The binaries in the repository's `target/` the file at `path` names, as `<profile>/<name>`: a
/// string `target/<profile>/<name>`, or a `new URL` resolving there. An absolute path, as a
/// fixture's `/repo/target/release/bazhen-hook`, isn't the repository's.
///
/// # Errors
///
/// A pattern didn't build.
pub fn named_binaries(path: &str, source: &str) -> Result<Vec<String>, BadPattern> {
    let p = patterns()?;
    let mut named = Vec::new();
    for string in firsts(&p.target_string, source) {
        push_new(&mut named, string.strip_prefix("target/").unwrap_or(string));
    }
    for url in firsts(&p.file_url, source) {
        let resolved = joined(dirname(path), url);
        if let Some(binary) = firsts(&p.in_target, &resolved).first() {
            push_new(&mut named, binary);
        }
    }
    Ok(named)
}

/// The names a crate's manifest gives, its package's and its binaries': what a binary in
/// `target/` may be called. A path into `target/` with any other name, as a fixture's, names no
/// binary.
///
/// # Errors
///
/// A pattern didn't build.
pub fn manifest_names(manifest: &str) -> Result<Vec<String>, BadPattern> {
    Ok(firsts(&patterns()?.manifest_name, manifest)
        .into_iter()
        .map(str::to_owned)
        .collect())
}

/// The file each workspace package specifier names, from each package's `exports` map, as
/// `@bazhen/protocol/id` → `packages/protocol/src/id.ts`. `manifests` are the packages' folders
/// and their package.json text.
///
/// # Errors
///
/// A package.json that isn't JSON, by its folder.
pub fn workspace_exports(manifests: &[(&str, &str)]) -> Result<BTreeMap<String, String>, String> {
    let mut files = BTreeMap::new();
    for (dir, text) in manifests {
        let parsed: Value = serde_json::from_str(text)
            .map_err(|e| format!("{dir}/package.json isn't JSON: {e}"))?;
        let (Some(name), Some(exports)) = (
            parsed.get("name").and_then(Value::as_str),
            parsed.get("exports").and_then(Value::as_object),
        ) else {
            continue;
        };
        for (subpath, file) in exports {
            let Some(file) = file.as_str() else { continue };
            let rest = subpath.get(1..).unwrap_or_default();
            files.insert(format!("{name}{rest}"), joined(dir, file));
        }
    }
    Ok(files)
}

/// The binaries a test names directly, itself or in a file it imports, and every one it reaches.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Binaries {
    pub direct: Vec<String>,
    pub reached: Vec<String>,
}

/// The binaries the test at `test_path` names `direct`ly, itself or in a file it imports, and
/// every one it `reaches`: named by anything its imports, or the source files named by their path
/// from the repository's root (`apps/daemon/src/main.ts`, which a test spawns), lead to, followed
/// to their end. An import is relative, or a workspace package's, as `exports` maps it to a file.
/// `read` returns a file's text, or `None` where there is none.
///
/// # Errors
///
/// A pattern didn't build.
pub fn binaries_of(
    test_path: &str,
    read: &dyn Fn(&str) -> Option<String>,
    exports: &BTreeMap<String, String>,
) -> Result<Binaries, BadPattern> {
    let p = patterns()?;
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
        for binary in named_binaries(&path, &source)? {
            push_new(&mut found.reached, &binary);
            if own {
                push_new(&mut found.direct, &binary);
            }
        }
        for specifier in runtime_specifiers(&source)? {
            let imported = if specifier.starts_with('.') {
                named_paths(&path, specifier)
                    .into_iter()
                    .find(|c| read(c).is_some())
            } else {
                exports.get(specifier).cloned()
            };
            visit(imported, own && path == test_path, &mut queue);
        }
        for named in firsts(&p.root_source, &source) {
            visit(Some(named.to_owned()), false, &mut queue);
        }
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn builds_every_pattern() {
        assert_eq!(patterns().err(), None);
    }

    #[test]
    fn reads_a_path_joined_to_the_repository_and_a_url_resolving_into_its_target()
    -> Result<(), BadPattern> {
        let named = |path: &str, lines: &[&str]| named_binaries(path, &lines.join("\n"));
        assert_eq!(
            [
                named(
                    "apps/daemon/src/terminals/x.ts",
                    &[
                        r#"const CLI = join(repo, "target/release/bazhen");"#,
                        "const H = new URL('../../../../target/release-holder/bazhen-holder', import.meta.url);",
                        "const R = `target/debug/bazhen-holder-replay`;",
                        r#"const again = "target/release/bazhen";"#,
                    ],
                )?,
                named(
                    "tests/cli/x.test.ts",
                    &[
                        r#"hookClient: { path: "/repo/target/release/bazhen-hook" },"#,
                        r#"new URL("../target/release/bazhen", import.meta.url);"#,
                        r#"const built = "target/falsify/release/bazhen";"#,
                    ],
                )?,
            ],
            [
                strings(&[
                    "release/bazhen",
                    "debug/bazhen-holder-replay",
                    "release-holder/bazhen-holder"
                ]),
                vec![],
            ]
        );
        Ok(())
    }

    #[test]
    fn gives_a_manifest_s_package_and_binary_names_and_no_dependency_s() -> Result<(), BadPattern> {
        let manifest = [
            "[package]",
            r#"name = "bazhen-holder-engine""#,
            "[dependencies]",
            r#"vt = { package = "alacritty", version = "1" }"#,
            "[[bin]]",
            r#"name = "bazhen-holder-replay""#,
            r#"path = "src/bin/replay.rs""#,
        ]
        .join("\n");
        assert_eq!(
            manifest_names(&manifest)?,
            strings(&["bazhen-holder-engine", "bazhen-holder-replay"])
        );
        Ok(())
    }

    #[test]
    fn maps_each_package_specifier_its_exports_name_to_the_file_and_refuses_a_manifest_that_isn_t_json()
     {
        let protocol = r#"{"name":"@bazhen/protocol","exports":{".":"./src/index.ts","./id":"./src/id.ts","./x":{"import":"./x.ts"}}}"#;
        let found = workspace_exports(&[
            ("packages/protocol", protocol),
            ("apps/web", r#"{"name":"@bazhen/web"}"#),
        ]);
        assert_eq!(
            [found, workspace_exports(&[("apps/bad", "{")]).map(|_| BTreeMap::new())]
                .map(|f| f.map(|m| m.into_iter().collect::<Vec<_>>())),
            [
                Ok(vec![
                    (
                        "@bazhen/protocol".to_owned(),
                        "packages/protocol/src/index.ts".to_owned()
                    ),
                    (
                        "@bazhen/protocol/id".to_owned(),
                        "packages/protocol/src/id.ts".to_owned()
                    ),
                ]),
                Err("apps/bad/package.json isn't JSON: EOF while parsing an object at line 1 column 1".to_owned()),
            ]
        );
    }

    #[test]
    fn follows_imports_exports_and_root_paths_naming_directly_only_the_test_s_and_its_imports_own()
    -> Result<(), BadPattern> {
        let files: BTreeMap<&str, &str> = [
            (
                "tests/x/a.test.ts",
                "import { h } from \"./helper.ts\";\nconst B = \"target/debug/b\";",
            ),
            (
                "tests/x/helper.ts",
                "import \"../support/deep\";\nconst C = \"target/release/c\";",
            ),
            (
                "tests/support/deep.ts",
                "import \"./deeper.ts\";\nimport \"@bazhen/core\";",
            ),
            (
                "tests/support/deeper.ts",
                "import \"../x/helper.ts\";\nconst D = \"target/release/d\";",
            ),
            (
                "tests/x/spawns.test.ts",
                "const main = join(repo, \"apps/d/src/main.ts\");",
            ),
            ("apps/d/src/main.ts", "import \"./h.ts\";"),
            (
                "apps/d/src/h.ts",
                "const H = new URL(\"../../../target/release-holder/h\", import.meta.url);",
            ),
            (
                "tests/x/package.test.ts",
                "import { h } from \"@bazhen/d/h\";",
            ),
        ]
        .into();
        let read = |path: &str| files.get(path).map(|s| (*s).to_owned());
        let exports: BTreeMap<String, String> =
            [("@bazhen/d/h".to_owned(), "apps/d/src/h.ts".to_owned())].into();
        let of = |test: &str| binaries_of(test, &read, &exports);
        let both = |direct: &[&str], reached: &[&str]| Binaries {
            direct: strings(direct),
            reached: strings(reached),
        };
        assert_eq!(
            [
                of("tests/x/a.test.ts")?,
                of("tests/x/package.test.ts")?,
                of("tests/x/spawns.test.ts")?,
            ],
            [
                both(
                    &["debug/b", "release/c"],
                    &["debug/b", "release/c", "release/d"]
                ),
                both(&["release-holder/h"], &["release-holder/h"]),
                both(&[], &["release-holder/h"]),
            ]
        );
        Ok(())
    }
}
