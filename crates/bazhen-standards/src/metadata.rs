//! What Cargo itself says the workspace builds, from `cargo metadata`: every crate in crates/ a
//! member; every target of a kind the gates build, at Cargo's default place, run by the tests and
//! needing no feature; no build script or proc macro; every file at a default place a target; no
//! lib, bin or example name two crates share; and every dependency an exact version, or a path to a
//! crate of ours. Read from Cargo, so no spelling of a manifest can say one thing to the checks and
//! another to Cargo.

use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;

use crate::finding::Finding;
use crate::tree::Tree;

/// The parts of `cargo metadata --no-deps --format-version 1` the checks read.
#[derive(Debug, Deserialize)]
pub struct Metadata {
    pub workspace_root: String,
    pub packages: Vec<Package>,
    /// The features each package is built with, which the report without dependencies lacks.
    #[serde(skip)]
    pub features: Features,
}

/// The features `cargo metadata`'s resolve builds each package with, all of them unified, by
/// package id.
#[derive(Debug, Default)]
pub enum Features {
    /// Not asked for, as in the checks' own tests.
    #[default]
    NotRead,
    Unreadable(String),
    Resolved(BTreeMap<String, BTreeSet<String>>),
}

impl Features {
    /// The resolve of a `cargo metadata --format-version 1` report with dependencies.
    #[must_use]
    pub fn parse(report: &[u8]) -> Self {
        #[derive(Deserialize)]
        struct Report {
            resolve: Option<Resolve>,
        }
        #[derive(Deserialize)]
        struct Resolve {
            nodes: Vec<Node>,
        }
        #[derive(Deserialize)]
        struct Node {
            id: String,
            features: Vec<String>,
        }
        match serde_json::from_slice::<Report>(report) {
            Ok(Report {
                resolve: Some(resolve),
            }) => Self::Resolved(
                resolve
                    .nodes
                    .into_iter()
                    .map(|n| (n.id, n.features.into_iter().collect()))
                    .collect(),
            ),
            Ok(Report { resolve: None }) => {
                Self::Unreadable("cargo metadata resolved no dependencies".to_owned())
            }
            Err(error) => Self::Unreadable(format!(
                "cargo metadata printed a resolve the checks can't read: {error}"
            )),
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct Package {
    pub name: String,
    pub manifest_path: String,
    pub targets: Vec<Target>,
    pub dependencies: Vec<Dependency>,
}

#[derive(Debug, Deserialize)]
pub struct Target {
    pub kind: Vec<String>,
    pub name: String,
    pub src_path: String,
    pub test: bool,
    #[serde(rename = "required-features", default)]
    pub required_features: Vec<String>,
}

#[derive(Debug, Deserialize)]
pub struct Dependency {
    pub name: String,
    pub req: String,
    /// `dev`, `build`, or none for a normal dependency.
    pub kind: Option<String>,
    pub path: Option<String>,
}

impl Metadata {
    /// # Errors
    ///
    /// The report isn't JSON with every field the checks read.
    pub fn parse(report: &[u8]) -> Result<Self, String> {
        serde_json::from_slice(report).map_err(|error| {
            format!("cargo metadata printed a report the checks can't read: {error}")
        })
    }

    /// `path` relative to the workspace root, or as it is when it is outside.
    pub fn relative<'a>(&self, path: &'a str) -> &'a str {
        let root = self.workspace_root.trim_end_matches('/');
        path.strip_prefix(root)
            .and_then(|rest| rest.strip_prefix('/'))
            .unwrap_or(path)
    }
}

/// Whether `name` is a target name as Cargo finds one by default: word characters and `-`.
fn word(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// Whether `rest` is `<name>.rs` or `<name>/main.rs`, with `named` saying what a name may be.
fn file_or_main(rest: &str, named: fn(&str) -> bool) -> bool {
    match rest.strip_suffix("/main.rs") {
        Some(name) => named(name),
        None => rest.strip_suffix(".rs").is_some_and(named),
    }
}

/// Whether a target of `kind` built from `place`, relative to its crate, is where Cargo looks for
/// one by default; `None` for a kind the gates don't build.
fn at_default_place(kind: &str, place: &str) -> Option<bool> {
    let under = |folder: &str| {
        place
            .strip_prefix(folder)
            .is_some_and(|rest| file_or_main(rest, word))
    };
    match kind {
        "lib" => Some(place == "src/lib.rs"),
        "bin" => Some(place == "src/main.rs" || under("src/bin/")),
        "test" => Some(under("tests/")),
        "bench" => Some(under("benches/")),
        "example" => Some(under("examples/")),
        _ => None,
    }
}

/// Whether `path` is where Cargo would look for a target of a crate in crates/.
fn target_place(path: &str) -> bool {
    let any = |name: &str| !name.is_empty() && !name.contains('/');
    let Some((_, place)) = path
        .strip_prefix("crates/")
        .and_then(|rest| rest.split_once('/'))
        .filter(|(krate, _)| !krate.is_empty())
    else {
        return false;
    };
    place == "src/lib.rs"
        || place == "src/main.rs"
        || ["src/bin/", "tests/", "benches/", "examples/"]
            .iter()
            .any(|folder| {
                place
                    .strip_prefix(folder)
                    .is_some_and(|rest| file_or_main(rest, any))
            })
}

/// Whether `path`, relative to the root, is a crate of ours: `crates/<name>`.
fn ours(path: &str) -> bool {
    path.trim_end_matches('/')
        .strip_prefix("crates/")
        .is_some_and(|name| !name.is_empty() && !name.contains('/'))
}

/// Why `target`, built from `src`, isn't a target the gates build and test where the checks read
/// it.
fn target_failure(manifest: &str, src: &str, target: &Target) -> Option<Finding> {
    let dir = manifest.strip_suffix("Cargo.toml").unwrap_or(manifest);
    let name = &target.name;
    let place = src.strip_prefix(dir);
    let fits = match target.kind.as_slice() {
        [kind] => at_default_place(kind, place.unwrap_or(src)).map(|f| (kind.as_str(), f)),
        _ => None,
    };
    let Some((kind, fits)) = fits else {
        return Some(Finding::new(
            "metadata.target-kind",
            manifest,
            format!(
                "target {name} is a {}. A build script or proc macro of ours could change what \
                 is compiled, or emit code no check reads.",
                target.kind.join("/")
            ),
        ));
    };
    if place.is_none() || !fits {
        return Some(Finding::new(
            "metadata.target-place",
            manifest,
            format!(
                "target {name} is built from {src}. Keep each target where Cargo looks by \
                 default (src/lib.rs, src/main.rs, src/bin/, tests/), where the checks read it."
            ),
        ));
    }
    ((["lib", "bin", "test"].contains(&kind) && !target.test)
        || !target.required_features.is_empty())
    .then(|| {
        Finding::new(
            "metadata.untested",
            manifest,
            format!(
                "target {name} is left out of the tests or needs a feature. Every target builds \
                 and runs its tests."
            ),
        )
    })
}

/// Why `dependency` is neither pinned exactly nor a crate of ours, or is a path outside crates/.
fn dependency_failure(meta: &Metadata, manifest: &str, dependency: &Dependency) -> Option<Finding> {
    let name = &dependency.name;
    if dependency.kind.as_deref() == Some("build") {
        return Some(Finding::new(
            "metadata.build-dependency",
            manifest,
            format!("{name} is a build dependency, and a crate here has no build script."),
        ));
    }
    if let Some(path) = dependency.path.as_deref().map(|p| meta.relative(p))
        && !ours(path)
    {
        return Some(Finding::new(
            "metadata.path-outside",
            manifest,
            format!(
                "{name} points at {path}, outside crates/. A path dependency is a crate of ours \
                 in crates/, where every rule reads it, whatever its version says."
            ),
        ));
    }
    let ours = dependency.path.is_some();
    (!ours && !dependency.req.starts_with('=')).then(|| {
        Finding::new(
            "metadata.unpinned",
            manifest,
            format!(
                "{name} is `{}`. A dependency is pinned exactly in [workspace.dependencies], or \
                 is a crate of ours in crates/.",
                dependency.req
            ),
        )
    })
}

/// The features of rusqlite the store's gate holds only while they are off, each with its rule and
/// why. The gate checks a layer's SQL as each statement is prepared, so a statement cached before,
/// prepared without the gate, would run for a layer unchecked. It lets a layer call any function,
/// as only `SQLite`'s own exist on its connections, none of which writes; a function of Rust's,
/// or an extension's, could do anything.
const REFUSED_FEATURES: [(&str, &str, &str); 3] = [
    (
        "cache",
        "metadata.statement-cache",
        "rusqlite is built with its `cache` feature, so a statement prepared without the store's \
         gate could be cached and handed to a layer's SQL unchecked",
    ),
    (
        "functions",
        "metadata.sql-functions",
        "rusqlite is built with its `functions` feature, so a connection could take a function of \
         Rust's, which the store's gate lets a layer's SQL call whatever it does",
    ),
    (
        "load_extension",
        "metadata.sql-functions",
        "rusqlite is built with its `load_extension` feature, so a connection could load an \
         extension's functions, which the store's gate lets a layer's SQL call whatever they do",
    ),
];

/// rusqlite built with a feature in `REFUSED_FEATURES`, which any crate depending on it could
/// turn on for every crate's connections.
#[must_use]
pub fn rusqlite_feature_failures(meta: &Metadata) -> Vec<Finding> {
    let nodes = match &meta.features {
        Features::NotRead => return Vec::new(),
        Features::Unreadable(error) => {
            return vec![Finding::new(
                "metadata.unresolved",
                "Cargo.toml",
                format!(
                    "`cargo metadata` couldn't resolve the workspace's features for this \
                     platform, offline or online:\n{error}\nWith a network, `cargo fetch \
                     --locked` fetches what it needs once; then run the check again"
                ),
            )];
        }
        Features::Resolved(nodes) => nodes,
    };
    nodes
        .iter()
        .filter(|(id, _)| {
            id.rsplit_once('#')
                .is_some_and(|(_, name)| name.starts_with("rusqlite@"))
        })
        .flat_map(|(_, features)| {
            REFUSED_FEATURES
                .iter()
                .filter(|(feature, _, _)| features.contains(*feature))
        })
        .map(|(_, rule, why)| {
            Finding::new(
                rule,
                "Cargo.toml",
                format!("{why}: turn it off wherever a crate depending on rusqlite turns it on"),
            )
        })
        .collect()
}

/// The kinds `cargo metadata` gives a library target, one for each of its crate types.
const LIBRARY_KINDS: [&str; 6] = ["lib", "rlib", "dylib", "cdylib", "staticlib", "proc-macro"];

/// Each lib, bin or example named as another package's: Cargo leaves the package out of the
/// paths it builds these to, unlike a test's or a bench's.
fn collision_failures(meta: &Metadata) -> Vec<Finding> {
    let mut out = Vec::new();
    let mut first = BTreeMap::new();
    for package in &meta.packages {
        let manifest = meta.relative(&package.manifest_path);
        for target in &package.targets {
            let library = |kind: &String| LIBRARY_KINDS.contains(&kind.as_str());
            let kind = match target.kind.as_slice() {
                kinds if kinds.iter().any(library) => "lib",
                [kind] if kind == "bin" || kind == "example" => kind.as_str(),
                _ => continue,
            };
            let name = &target.name;
            if let Some(other) = first.insert((kind, name), manifest) {
                out.push(Finding::new(
                    "metadata.target-collision",
                    manifest,
                    format!(
                        "{kind} {name} is also a target of {other}. Cargo builds both to one \
                         path, so one can run in place of the other. Rename one."
                    ),
                ));
            }
        }
    }
    out
}

pub fn failures(meta: &Metadata, tree: &dyn Tree) -> Vec<Finding> {
    let mut out = Vec::new();
    let members: BTreeSet<&str> = meta
        .packages
        .iter()
        .map(|p| meta.relative(&p.manifest_path))
        .collect();
    for manifest in tree.paths().iter().filter(|p| {
        p.strip_prefix("crates/")
            .and_then(|rest| rest.strip_suffix("/Cargo.toml"))
            .is_some_and(|name| !name.is_empty() && !name.contains('/'))
    }) {
        if !members.contains(manifest.as_str()) {
            out.push(Finding::new(
                "metadata.not-member",
                manifest.as_str(),
                "isn't a member of the root workspace, so no gate builds it.",
            ));
        }
    }
    let mut sources = BTreeSet::new();
    for package in &meta.packages {
        let manifest = meta.relative(&package.manifest_path);
        for target in &package.targets {
            let src = meta.relative(&target.src_path);
            sources.insert(src);
            out.extend(target_failure(manifest, src, target));
        }
        out.extend(
            package
                .dependencies
                .iter()
                .filter_map(|dependency| dependency_failure(meta, manifest, dependency)),
        );
    }
    for file in tree
        .paths()
        .iter()
        .filter(|p| target_place(p) && !sources.contains(p.as_str()))
    {
        out.push(Finding::new(
            "metadata.no-target",
            file.as_str(),
            "is where Cargo looks for a target, but no target builds it.",
        ));
    }
    out.extend(collision_failures(meta));
    out
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::tree::MemTree;

    const ROOT: &str = "/w";

    fn target(kind: &str, name: &str, src: &str) -> Target {
        Target {
            kind: vec![kind.to_owned()],
            name: name.to_owned(),
            src_path: format!("{ROOT}/{src}"),
            test: true,
            required_features: Vec::new(),
        }
    }

    pub(crate) fn dep(name: &str, kind: Option<&str>) -> Dependency {
        Dependency {
            name: name.to_owned(),
            req: "=1.0.0".to_owned(),
            kind: kind.map(str::to_owned),
            path: None,
        }
    }

    pub(crate) fn pkg(name: &str, targets: Vec<Target>, dependencies: Vec<Dependency>) -> Package {
        Package {
            name: name.to_owned(),
            manifest_path: format!("{ROOT}/crates/{name}/Cargo.toml"),
            targets,
            dependencies,
        }
    }

    pub(crate) fn meta(packages: Vec<Package>) -> Metadata {
        Metadata {
            workspace_root: ROOT.to_owned(),
            packages,
            features: Features::NotRead,
        }
    }

    const FILES: [&str; 3] = [
        "crates/a/Cargo.toml",
        "crates/a/src/lib.rs",
        "crates/a/src/main.rs",
    ];

    /// Crate `a`: a lib and a bin where Cargo looks, a dev-dependency pinned and crate `b` by path.
    fn usual() -> Package {
        let mut ours = dep("b", None);
        ours.req = "*".to_owned();
        ours.path = Some(format!("{ROOT}/crates/b"));
        pkg(
            "a",
            vec![
                target("lib", "a", "crates/a/src/lib.rs"),
                target("bin", "a", "crates/a/src/main.rs"),
            ],
            vec![dep("proptest", Some("dev")), ours],
        )
    }

    /// Each finding of `package` in a tree holding `files`, as `<rule> <file>`.
    fn found(package: Package, files: &[&str]) -> Vec<String> {
        let tree: MemTree = files.iter().map(|&f| (f, "")).collect();
        failures(&meta(vec![package]), &tree)
            .iter()
            .map(|f| format!("{} {}", f.rule, f.file))
            .collect()
    }

    const NONE: [&str; 0] = [];

    #[test]
    fn refuses_a_lib_bin_or_example_name_two_packages_share() {
        let package = |name: &str, targets: &[(&str, &str, &str)]| {
            let targets = targets
                .iter()
                .map(|(kind, target_name, place)| {
                    target(kind, target_name, &format!("crates/{name}/{place}"))
                })
                .collect();
            pkg(name, targets, Vec::new())
        };
        let shared = [
            ("lib", "l", "src/lib.rs"),
            ("bin", "b", "src/bin/b.rs"),
            ("example", "e", "examples/e.rs"),
            ("test", "t", "tests/t.rs"),
            ("bench", "h", "benches/h.rs"),
        ];
        let apart = [
            ("bin", "e", "src/bin/e.rs"),
            ("example", "b", "examples/b.rs"),
        ];
        let shown = |packages| -> Vec<String> {
            collision_failures(&meta(packages))
                .iter()
                .map(|f| format!("{} {} {}", f.rule, f.file, f.message))
                .collect()
        };
        let why = "is also a target of crates/a/Cargo.toml. Cargo builds both to one path, so \
                   one can run in place of the other. Rename one.";
        assert_eq!(
            shown(vec![package("a", &shared), package("c", &shared)]),
            ["lib l", "bin b", "example e"]
                .map(|t| format!("metadata.target-collision crates/c/Cargo.toml {t} {why}"))
        );
        assert_eq!(
            shown(vec![package("a", &shared), package("c", &apart)]),
            Vec::<String>::new()
        );
        for kind in ["rlib", "dylib", "cdylib", "staticlib", "proc-macro"] {
            let mut other = package("c", &[(kind, "l", "src/lib.rs")]);
            assert_eq!(
                shown(vec![
                    package("a", &shared),
                    package("c", &[(kind, "l", "src/lib.rs")])
                ])
                .len(),
                1,
                "{kind}"
            );
            other.targets[0].kind.push("cdylib".to_owned());
            assert_eq!(
                shown(vec![package("a", &shared), other]).len(),
                1,
                "{kind} and cdylib"
            );
        }
    }

    #[test]
    fn reads_the_fields_the_checks_need_from_cargos_report_and_refuses_one_without() {
        let report = r#"{"workspace_root": "/w", "version": 1, "packages": [{"name": "a",
            "manifest_path": "/w/crates/a/Cargo.toml", "id": "x", "targets": [{"kind": ["lib"],
            "name": "a", "src_path": "/w/crates/a/src/lib.rs", "test": true, "doctest": true}],
            "dependencies": [{"name": "b", "req": "*", "kind": null, "path": "/w/crates/b"}]}]}"#;
        let read = Metadata::parse(report.as_bytes());
        assert_eq!(
            read.as_ref()
                .map(|m| (m.packages.len(), m.relative(&m.packages[0].manifest_path))),
            Ok((1, "crates/a/Cargo.toml"))
        );
        assert_eq!(
            read.as_ref().map(|m| m.relative("/elsewhere/x")),
            Ok("/elsewhere/x")
        );
        let no_test = report.replace("\"test\": true, ", "");
        assert!(Metadata::parse(no_test.as_bytes()).is_err_and(|e| e.contains("can't read")));
    }

    #[test]
    fn accepts_targets_where_cargo_looks_and_exact_or_local_dependencies() {
        assert_eq!(found(usual(), &FILES), NONE);
        let mut more = usual();
        more.targets.extend([
            target("bin", "x", "crates/a/src/bin/x.rs"),
            target("bin", "y-z", "crates/a/src/bin/y-z/main.rs"),
            target("test", "t", "crates/a/tests/t.rs"),
            target("bench", "b", "crates/a/benches/b/main.rs"),
            target("example", "e", "crates/a/examples/e.rs"),
        ]);
        assert_eq!(found(more, &FILES), NONE);
    }

    #[test]
    fn refuses_a_target_elsewhere_however_the_manifest_put_it_there() {
        let mut moved = usual();
        moved.targets = vec![
            target("lib", "a", "crates/a/src/lib.txt"),
            target("bin", "x", "x.rs"),
            target("bin", "y", "crates/a/src/bin/y/z/main.rs"),
            target("test", "t", "crates/a/tests/t.x.rs"),
        ];
        assert_eq!(
            found(moved, &FILES),
            [
                "metadata.target-place crates/a/Cargo.toml",
                "metadata.target-place crates/a/Cargo.toml",
                "metadata.target-place crates/a/Cargo.toml",
                "metadata.target-place crates/a/Cargo.toml",
                "metadata.no-target crates/a/src/lib.rs",
                "metadata.no-target crates/a/src/main.rs",
            ]
        );
    }

    #[test]
    fn refuses_a_build_script_a_proc_macro_a_build_dependency_and_a_loose_version() {
        let mut odd = usual();
        odd.targets.push(target(
            "custom-build",
            "build-script-build",
            "crates/a/build.rs",
        ));
        odd.targets
            .push(target("proc-macro", "m", "crates/a/src/lib.rs"));
        let mut two = target("lib", "n", "crates/a/src/lib.rs");
        two.kind.push("cdylib".to_owned());
        odd.targets.push(two);
        odd.dependencies.push(dep("cc", Some("build")));
        let mut loose = dep("serde", None);
        loose.req = "^1".to_owned();
        let mut elsewhere = dep("v", None);
        elsewhere.req = "=1.0.0".to_owned();
        elsewhere.path = Some(format!("{ROOT}/vendor/v"));
        odd.dependencies.extend([loose, elsewhere]);
        let tree: MemTree = FILES.iter().map(|&f| (f, "")).collect();
        let messages: Vec<String> = failures(&meta(vec![odd]), &tree)
            .iter()
            .map(|f| {
                format!(
                    "{} {}",
                    f.rule,
                    f.message.split(". ").next().unwrap_or_default()
                )
            })
            .collect();
        assert_eq!(
            messages,
            [
                "metadata.target-kind target build-script-build is a custom-build",
                "metadata.target-kind target m is a proc-macro",
                "metadata.target-kind target n is a lib/cdylib",
                "metadata.build-dependency cc is a build dependency, and a crate here has no build script.",
                "metadata.unpinned serde is `^1`",
                "metadata.path-outside v points at vendor/v, outside crates/",
            ]
        );
    }

    #[test]
    fn refuses_a_target_left_out_of_the_tests_or_needing_a_feature() {
        let mut left = usual();
        left.targets[0].test = false;
        left.targets[1].required_features = vec!["slow".to_owned()];
        assert_eq!(
            found(left, &FILES),
            [
                "metadata.untested crates/a/Cargo.toml",
                "metadata.untested crates/a/Cargo.toml"
            ]
        );
        // A bench or an example isn't run by the tests, so it may leave them.
        let mut bench = usual();
        let mut b = target("bench", "b", "crates/a/benches/b.rs");
        b.test = false;
        bench.targets.push(b);
        assert_eq!(found(bench, &FILES), NONE);
    }

    #[test]
    fn refuses_a_crate_the_workspace_doesnt_build_and_a_file_no_target_builds() {
        let files = [
            &FILES[..],
            &[
                "crates/x/Cargo.toml",
                "crates/a/tests/t.rs",
                "crates/a/src/bin/x/main.rs",
                "crates/a/fuzz/Cargo.toml",
                "crates/a/tests/common/mod.rs",
                "crates/a/src/other.rs",
            ],
        ]
        .concat();
        assert_eq!(
            found(usual(), &files),
            [
                "metadata.not-member crates/x/Cargo.toml",
                "metadata.no-target crates/a/src/bin/x/main.rs",
                "metadata.no-target crates/a/tests/t.rs",
            ]
        );
    }

    fn resolved(nodes: &str) -> Metadata {
        let mut read = meta(Vec::new());
        read.features =
            Features::parse(format!(r#"{{"resolve": {{"nodes": [{nodes}]}}}}"#).as_bytes());
        read
    }

    fn rules(meta: &Metadata) -> Vec<String> {
        rusqlite_feature_failures(meta)
            .iter()
            .map(|f| f.rule.to_owned())
            .collect()
    }

    #[test]
    fn refuses_rusqlite_built_with_its_statement_cache_by_any_crate() {
        const REG: &str = "registry+https://github.com/rust-lang/crates.io-index";
        let plain = format!(
            r#"{{"id": "{REG}#rusqlite@0.43.0", "features": ["bundled", "hooks"]}},
               {{"id": "path+file:///w/crates/a#0.1.0", "features": ["cache"]}}"#
        );
        assert_eq!(rules(&resolved(&plain)), Vec::<String>::new());
        let cached = format!(
            r#"{{"id": "{REG}#rusqlite@0.43.0", "features": ["bundled", "cache", "hooks"]}}"#
        );
        assert_eq!(rules(&resolved(&cached)), ["metadata.statement-cache"]);
        let renamed = format!(r#"{{"id": "{REG}#not-rusqlite@1.0.0", "features": ["cache"]}}"#);
        assert_eq!(rules(&resolved(&renamed)), Vec::<String>::new());
    }

    #[test]
    fn refuses_rusqlite_built_to_take_functions_of_rust_s_or_an_extension_s() {
        const REG: &str = "registry+https://github.com/rust-lang/crates.io-index";
        let functions = format!(
            r#"{{"id": "{REG}#rusqlite@0.43.0", "features": ["bundled", "functions", "hooks"]}}"#
        );
        let extensions =
            format!(r#"{{"id": "{REG}#rusqlite@0.43.0", "features": ["load_extension"]}}"#);
        assert_eq!(
            (rules(&resolved(&functions)), rules(&resolved(&extensions))),
            (
                vec!["metadata.sql-functions".to_owned()],
                vec!["metadata.sql-functions".to_owned()]
            )
        );
    }

    #[test]
    fn reports_a_resolve_it_cant_read_and_judges_none_it_wasnt_given() {
        let mut unread = meta(Vec::new());
        assert_eq!(rules(&unread), Vec::<String>::new());
        unread.features = Features::parse(br#"{"resolve": null}"#);
        assert_eq!(rules(&unread), ["metadata.unresolved"]);
        unread.features = Features::parse(br#"{"resolve": {"nodes": [{"id": 1}]}}"#);
        assert_eq!(rules(&unread), ["metadata.unresolved"]);
    }
}
