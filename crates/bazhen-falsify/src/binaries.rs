//! The Rust binaries a TypeScript test runs: those its source, or what it leads to, names in the
//! repository's `target/`.

use std::collections::{BTreeMap, VecDeque};
use std::sync::LazyLock;

use regex_automata::meta::Regex;
use serde_json::Value;

use crate::related::{S, dirname, joined, named_paths, runtime_specifiers};
use crate::text::{BadPattern, pattern};

/// The patterns, read as JavaScript reads them: `\w` and `\b` ASCII, as JavaScript's are, and
/// `\s` JavaScript's.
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

/// The binaries in the repository's `target/` the file at `path` names in its code, read as its
/// `tokens`, comments aside: as [`named_binaries`], but for a string naming one only as a token of
/// its own, and a `new URL` only as the tokens `new URL("<path>", import.meta.url)`.
///
/// # Errors
///
/// A pattern didn't build.
pub fn named_in_code(path: &str, tokens: &[String]) -> Result<Vec<String>, BadPattern> {
    let p = patterns()?;
    let mut named = Vec::new();
    for token in tokens {
        for string in firsts(&p.target_string, token) {
            push_new(&mut named, string.strip_prefix("target/").unwrap_or(string));
        }
    }
    let is = |at: usize, want: &[&str]| {
        tokens
            .get(at..at + want.len())
            .is_some_and(|got| got.iter().eq(want))
    };
    let url_after = [",", "import", ".", "meta", ".", "url", ")"];
    for (at, token) in tokens.iter().enumerate() {
        let url = token
            .strip_prefix(['"', '\''])
            .and_then(|t| t.strip_suffix(['"', '\'']))
            .filter(|url| !url.is_empty() && !url.contains(['"', '\'', ':']));
        if let Some(url) = url
            && at >= 3
            && is(at - 3, &["new", "URL", "("])
            && is(at + 1, &url_after)
        {
            let resolved = joined(dirname(path), url);
            if let Some(binary) = firsts(&p.in_target, &resolved).first() {
                push_new(&mut named, binary);
            }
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

/// The files `source`, the text of the file at `path`, imports at runtime that `read` finds: a
/// relative import, or a workspace package's, as `exports` maps it to a file.
fn imports_of(
    path: &str,
    source: &str,
    read: &dyn Fn(&str) -> Option<String>,
    exports: &BTreeMap<String, String>,
) -> Result<Vec<String>, BadPattern> {
    Ok(runtime_specifiers(source)?
        .into_iter()
        .filter_map(|specifier| {
            if specifier.starts_with('.') {
                named_paths(path, specifier)
                    .into_iter()
                    .find(|c| read(c).is_some())
            } else {
                exports.get(specifier).cloned()
            }
        })
        .collect())
}

/// The files whose binaries the test at `test_path` names directly: itself, and each file it
/// imports, as [`binaries_of`] follows an import.
///
/// # Errors
///
/// A pattern didn't build.
pub fn own_files(
    test_path: &str,
    read: &dyn Fn(&str) -> Option<String>,
    exports: &BTreeMap<String, String>,
) -> Result<Vec<String>, BadPattern> {
    let mut own = vec![test_path.to_owned()];
    if let Some(source) = read(test_path) {
        for imported in imports_of(test_path, &source, read, exports)? {
            push_new(&mut own, &imported);
        }
    }
    Ok(own)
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
        for imported in imports_of(&path, &source, read, exports)? {
            visit(Some(imported), own && path == test_path, &mut queue);
        }
        for named in firsts(&p.root_source, &source) {
            visit(Some(named.to_owned()), false, &mut queue);
        }
    }
    Ok(found)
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
    fn names_a_binary_by_a_string_token_or_the_tokens_of_a_new_url_call() -> Result<(), BadPattern>
    {
        let tokens = |text: &str| -> Vec<String> { text.split(' ').map(str::to_owned).collect() };
        let url = r#"new URL ( "../../target/release/h" , import . meta . url ) ;"#;
        assert_eq!(
            [
                named_in_code("tests/x/a.ts", &tokens(r#"const C = "target/release/c" ;"#))?,
                named_in_code("tests/x/a.ts", &tokens(url))?,
                named_in_code(
                    "tests/x/a.ts",
                    &tokens(r#"new URL ( "../../target/release/h" , base ) ;"#)
                )?,
                named_in_code("tests/x/a.ts", &tokens("const c = 1 ;"))?,
            ],
            [
                strings(&["release/c"]),
                strings(&["release/h"]),
                vec![],
                vec![],
            ]
        );
        Ok(())
    }

    #[test]
    fn takes_a_test_and_each_file_it_imports_for_its_own_and_none_they_import()
    -> Result<(), BadPattern> {
        let files: BTreeMap<&str, &str> = [
            (
                "tests/x/a.test.ts",
                "import \"./helper.ts\";\nimport \"@bazhen/d/h\";\nimport \"./gone.ts\";",
            ),
            ("tests/x/helper.ts", "import \"./deep.ts\";"),
            ("tests/x/deep.ts", ""),
            ("apps/d/src/h.ts", ""),
        ]
        .into();
        let read = |path: &str| files.get(path).map(|s| (*s).to_owned());
        let exports: BTreeMap<String, String> =
            [("@bazhen/d/h".to_owned(), "apps/d/src/h.ts".to_owned())].into();
        assert_eq!(
            own_files("tests/x/a.test.ts", &read, &exports)?,
            strings(&["tests/x/a.test.ts", "tests/x/helper.ts", "apps/d/src/h.ts"])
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
