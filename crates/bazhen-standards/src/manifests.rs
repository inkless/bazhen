//! What Cargo builds is what the gates check: one workspace over crates/, its tables and lint
//! levels pinned, each member taking the workspace's lints and every dependency from its pinned
//! table, and each fuzz crate a cargo-fuzz workspace of its own with exact pins. Manifests are read
//! as TOML, so no spelling of a key reads one way here and another way to Cargo. And libc and nix
//! are taken by their own names, which the signal scan reads their kills by.

use std::collections::BTreeMap;

use toml::{Table, Value};

use crate::finding::Finding;
use crate::tree::Tree;

const SEE_DEPENDENCIES: &str = "(docs/standards/rust.md § Dependencies)";

/// The lint levels every crate inherits, and the test allowances, as the root Cargo.toml holds
/// them. A lint level changes here with docs/standards/rust.md, in one commit that says why.
pub const WORKSPACE_LINTS: &str = r#"
[rust]
unsafe_code = "deny"
unsafe_op_in_unsafe_fn = "forbid"
missing_debug_implementations = "forbid"
unreachable_pub = "forbid"
rust_2018_idioms = { level = "deny", priority = -1 }

[clippy]
pedantic = { level = "deny", priority = -1 }
must_use_candidate = "allow"
unwrap_used = "forbid"
expect_used = "forbid"
panic = "forbid"
todo = "forbid"
unimplemented = "forbid"
dbg_macro = "forbid"
print_stdout = "forbid"
print_stderr = "forbid"
indexing_slicing = "forbid"
string_slice = "forbid"
unreachable = "forbid"
undocumented_unsafe_blocks = "forbid"
multiple_unsafe_ops_per_block = "forbid"
allow_attributes = "forbid"
allow_attributes_without_reason = "forbid"
"#;

/// The licence every crate carries, as LICENSE-MIT and LICENSE-APACHE grant it: members take it
/// from [workspace.package], and each fuzz crate, a workspace of its own, names it.
pub const LICENSE: &str = "MIT OR Apache-2.0";

/// The root manifest's other tables, exactly: one workspace over crates/, nothing excluded, the
/// licence every member takes (MIT OR Apache-2.0, as LICENSE-MIT and LICENSE-APACHE say), the
/// profile every build here uses, thin LTO over all cores; the holder's, which must unwind: the
/// holder catches a panic in its terminal engine and replaces the engine, and under `abort` the
/// panic would end the holder and hang its terminal up; and `dist`, full LTO over one codegen unit,
/// for a binary shipped to users. `dev`, which `test` inherits, keeps line tables, not full
/// debuginfo: backtraces keep each frame's function, file and line, and the test gates' build peaks
/// at about two thirds of its memory cap; a `test` profile of its own would make `cargo build` and
/// the tests build every crate twice. bazhen-client is optimized in `dev` too: every daemon start
/// hashes the whole holder build with bazhen-client's SHA-256, and a debug holder is tens of
/// megabytes, so unoptimized that hash is most of a test daemon's start. `standards` is this
/// checker's own, which only its rail builds: a minute quicker to run than in `dev`, whose crates
/// every other build shares and so stay unoptimized. Any other table (a patch, a test profile) is
/// refused.
pub const ROOT_TABLES: &str = r#"
[workspace]
members = ["crates/*"]
resolver = "3"

[workspace.package]
edition = "2024"
rust-version = "1.100"
publish = false
license = "MIT OR Apache-2.0"

[profile.release]
lto = "thin"
codegen-units = 16
panic = "abort"
strip = true

[profile.release-holder]
inherits = "release"
panic = "unwind"

[profile.dist]
inherits = "release"
lto = true
codegen-units = 1

[profile.dev]
debug = "line-tables-only"

[profile.dev.package.bazhen-client]
opt-level = 3

[profile.standards]
inherits = "dev"
opt-level = 1
"#;

/// The tables a target is declared in, each of which could give it a harness of its own.
const TARGET_TABLES: [&str; 5] = ["lib", "bin", "test", "bench", "example"];

/// The tables of a manifest that name dependencies, at its top or under a `target.<cfg>`.
const DEPENDENCY_TABLES: [&str; 3] = ["dependencies", "dev-dependencies", "build-dependencies"];

/// Cargo's older spellings of two dependency tables, read before edition 2024.
const UNDERSCORE_TABLES: [(&str, &str); 2] = [
    ("dev_dependencies", "dev-dependencies"),
    ("build_dependencies", "build-dependencies"),
];

/// A dependencies table under a spelling the rules don't read, top-level or a target's.
fn underscore_failures(path: &str, manifest: &Table) -> Vec<Finding> {
    let targets = manifest
        .get("target")
        .and_then(Value::as_table)
        .into_iter()
        .flatten()
        .filter_map(|(cfg, target)| {
            let bare = cfg
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
            let key = if bare {
                cfg.clone()
            } else {
                format!("'{cfg}'")
            };
            Some((format!("target.{key}."), target.as_table()?))
        });
    [(String::new(), manifest)]
        .into_iter()
        .chain(targets)
        .flat_map(|(prefix, table)| {
            UNDERSCORE_TABLES
                .iter()
                .filter(|(old, _)| table.contains_key(*old))
                .map(move |(old, new)| {
                    Finding::new(
                        "manifests.underscore-table",
                        path,
                        format!(
                            "[{prefix}{old}] is Cargo's old spelling, which the checks don't \
                             read; write [{prefix}{new}] {SEE_DEPENDENCIES}."
                        ),
                    )
                })
        })
        .collect()
}

/// Where a manifest is: the root's, a member's, a member's fuzz crate's, or somewhere no gate
/// builds.
enum Place {
    Root,
    Member,
    Fuzz,
    Elsewhere,
}

fn place(path: &str) -> Option<Place> {
    let folder = path.strip_suffix("Cargo.toml")?;
    if !(folder.is_empty() || folder.ends_with('/')) {
        return None;
    }
    let parts: Vec<&str> = folder.split('/').filter(|p| !p.is_empty()).collect();
    Some(match parts.as_slice() {
        [] => Place::Root,
        ["crates", _] => Place::Member,
        ["crates", _, "fuzz"] => Place::Fuzz,
        _ => Place::Elsewhere,
    })
}

/// `table`'s value at the dotted `path`, if each step is a table.
pub(crate) fn at<'t>(table: &'t Table, path: &[&str]) -> Option<&'t Value> {
    let (last, steps) = path.split_last()?;
    let mut here = table;
    for step in steps {
        here = here.get(*step)?.as_table()?;
    }
    here.get(*last)
}

/// The crates the signal scan (signals.rs) reads raw kills from by their own names.
const SIGNAL_CRATES: [&str; 2] = ["libc", "nix"];

/// Each crate of `SIGNAL_CRATES` a manifest takes under another name, in any dependencies table
/// or the workspace's, which the signal scan, reading that crate's kills by its name, wouldn't
/// read.
fn signal_renames(path: &str, manifest: &Table) -> Vec<Finding> {
    let mut tables = dependency_tables(manifest);
    if let Some(deps) = at(manifest, &["workspace", "dependencies"]).and_then(Value::as_table) {
        tables.push(("workspace.dependencies".to_owned(), deps));
    }
    tables
        .iter()
        .flat_map(|(_, deps)| deps.iter())
        .filter_map(|(key, value)| {
            let name = value.get("package")?.as_str()?;
            (SIGNAL_CRATES.contains(&name) && key != name).then(|| {
                Finding::new(
                    "manifests.signal-rename",
                    path,
                    format!(
                        "renames {name} to `{key}`, a name the signal scan doesn't read {name}'s \
                         kills by; take {name} by its own name (docs/standards/rust.md § Signals)."
                    ),
                )
            })
        })
        .collect()
}

/// Every dependencies table of a manifest, by its header: its own and each target's.
pub(crate) fn dependency_tables(manifest: &Table) -> Vec<(String, &Table)> {
    let mut out: Vec<(String, &Table)> = DEPENDENCY_TABLES
        .iter()
        .filter_map(|name| Some(((*name).to_owned(), manifest.get(*name)?.as_table()?)))
        .collect();
    for (cfg, target) in manifest
        .get("target")
        .and_then(Value::as_table)
        .into_iter()
        .flatten()
    {
        for name in DEPENDENCY_TABLES {
            if let Some(deps) = target.get(name).and_then(Value::as_table) {
                out.push((format!("target.{cfg}.{name}"), deps));
            }
        }
    }
    out
}

/// Whether a member's dependency comes from the workspace's table: `{ workspace = true }`, with
/// `features` and `optional = true` at most.
fn inherited(value: &Value) -> bool {
    value.as_table().is_some_and(|entry| {
        entry.get("workspace") == Some(&Value::Boolean(true))
            && entry.iter().all(|(key, value)| match key.as_str() {
                "workspace" => true,
                "features" => value.is_array(),
                "optional" => *value == Value::Boolean(true),
                _ => false,
            })
    })
}

fn member_failures(path: &str, text: &str, manifest: &Table) -> Vec<Finding> {
    let mut out = Vec::new();
    if at(manifest, &["package", "license", "workspace"]) != Some(&Value::Boolean(true)) {
        out.push(Finding::new(
            "manifests.license",
            path,
            "needs `license.workspace = true` in [package], so it carries the workspace's licence.",
        ));
    }
    if at(manifest, &["lints", "workspace"]) != Some(&Value::Boolean(true)) {
        out.push(Finding::new(
            "manifests.lints",
            path,
            "needs `[lints]` with `workspace = true`, so the workspace lints apply.",
        ));
    }
    for (header, deps) in dependency_tables(manifest) {
        for (name, _) in deps.iter().filter(|(_, value)| !inherited(value)) {
            out.push(Finding::new(
                "member-dependencies.not-inherited",
                path,
                format!(
                    "[{header}] {name} must be `{{ workspace = true }}`, its version \
                     pinned in the root Cargo.toml's [workspace.dependencies] {SEE_DEPENDENCIES}."
                ),
            ));
        }
    }
    // The scans that still read manifests as text would read an escaped key as something else.
    if text.contains('\\') {
        out.push(Finding::new(
            "harness.escape",
            path,
            "holds a \\ escape, which can spell a key the checks don't read as itself. Write \
             every key and value out plainly.",
        ));
    }
    let harnessed = TARGET_TABLES
        .iter()
        .filter_map(|name| manifest.get(*name))
        .flat_map(|targets| match targets {
            Value::Array(list) => list.iter().filter_map(Value::as_table).collect(),
            Value::Table(table) => vec![table],
            _ => Vec::new(),
        })
        .any(|target| target.contains_key("harness"));
    if harnessed {
        out.push(Finding::new(
            "harness.sets-harness",
            path,
            "sets a test harness. Tests run under libtest, which nextest drives.",
        ));
    }
    out
}

/// Whether a fuzz crate's dependency `path` names a crate under `crates/` beside the one it fuzzes:
/// `../../<crate>`, one plain name.
fn is_sibling_crate(path: &str) -> bool {
    path.strip_prefix("../../").is_some_and(|name| {
        !name.is_empty() && name != "." && name != ".." && !name.contains(['/', '\\'])
    })
}

fn fuzz_failures(path: &str, manifest: &Table) -> Vec<Finding> {
    let mut out = Vec::new();
    if at(manifest, &["package", "license"]).and_then(Value::as_str) != Some(LICENSE) {
        out.push(Finding::new(
            "fuzz-manifest.license",
            path,
            format!("a fuzz crate names the workspace's licence: `license = \"{LICENSE}\"` in [package]."),
        ));
    }
    if at(manifest, &["package", "metadata", "cargo-fuzz"]) != Some(&Value::Boolean(true)) {
        out.push(Finding::new(
            "fuzz-manifest.not-cargo-fuzz",
            path,
            "a fuzz crate sets `cargo-fuzz = true` in [package.metadata].",
        ));
    }
    if !manifest.get("workspace").is_some_and(Value::is_table) {
        out.push(Finding::new(
            "fuzz-manifest.not-own-workspace",
            path,
            "a fuzz crate is a workspace of its own (`[workspace]`): it builds on nightly.",
        ));
    }
    for (header, deps) in dependency_tables(manifest) {
        if header != "dependencies" {
            out.push(Finding::new(
                "fuzz-manifest.dependency-table",
                path,
                format!("[{header}]: a fuzz crate takes its dependencies in [dependencies] only."),
            ));
            continue;
        }
        for (name, value) in deps {
            let pinned = value.as_str().is_some_and(|v| v.starts_with('='));
            // The crate it fuzzes, or a crate of ours beside it: the commit pins either.
            let ours = value.as_table().is_some_and(|entry| {
                entry.len() == 1
                    && entry
                        .get("path")
                        .and_then(Value::as_str)
                        .is_some_and(|path| path == ".." || is_sibling_crate(path))
            });
            if !pinned && !ours {
                out.push(Finding::new(
                    "fuzz-manifest.unpinned",
                    path,
                    format!(
                        "[dependencies] {name} must pin an exact version (`\"=x.y.z\"`), be the \
                         crate it fuzzes (`path = \"..\"`) or be another crate of ours \
                         (`path = \"../../<crate>\"`)."
                    ),
                ));
            }
        }
    }
    out
}

/// A table's own values, less its subtables, by its dotted header; the top's under "". A table
/// with no values of its own, which changes nothing, isn't listed.
fn flatten(table: &Table, header: &str, out: &mut BTreeMap<String, Table>) {
    let own: Table = table
        .iter()
        .filter(|(_, value)| !value.is_table())
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    if !own.is_empty() {
        out.insert(header.to_owned(), own);
    }
    for (key, value) in table {
        if let Value::Table(inner) = value {
            let header = if header.is_empty() {
                key.clone()
            } else {
                format!("{header}.{key}")
            };
            flatten(inner, &header, out);
        }
    }
}

/// Why a root `[workspace.dependencies]` entry isn't pinned exactly or a path to a crate of ours.
fn workspace_dependency_failures(deps: &Table) -> Vec<Finding> {
    let mut out = Vec::new();
    for (name, value) in deps {
        let version = match value {
            Value::String(version) => Some(version.as_str()),
            Value::Table(entry) => entry.get("version").and_then(Value::as_str),
            _ => None,
        };
        let ours = value.as_table().is_some_and(|entry| {
            !entry.contains_key("version")
                && entry.get("path").and_then(Value::as_str) == Some(&format!("crates/{name}"))
        });
        if !ours && !version.is_some_and(|v| v.starts_with('=')) {
            out.push(Finding::new(
                "root-manifest.unpinned",
                "Cargo.toml",
                format!(
                    "[workspace.dependencies] {name} must pin an exact version (`\"=x.y.z\"`) or be a path to a \
                     crate of ours (`path = \"crates/<name>\"`) {SEE_DEPENDENCIES}."
                ),
            ));
        }
    }
    out
}

fn root_failures(mut manifest: Table) -> Vec<Finding> {
    let mut out = Vec::new();
    let pin = |text: &str| text.parse::<Table>().unwrap_or_default();
    let workspace = manifest.get_mut("workspace").and_then(Value::as_table_mut);
    let (deps, lints) = workspace.map_or((None, None), |workspace| {
        (workspace.remove("dependencies"), workspace.remove("lints"))
    });
    if let Some(Value::Table(deps)) = deps {
        out.extend(workspace_dependency_failures(&deps));
    }
    if lints != Some(Value::Table(pin(WORKSPACE_LINTS))) {
        out.push(Finding::new(
            "root-manifest.lints",
            "Cargo.toml",
            "[workspace.lints] differs from WORKSPACE_LINTS in \
             crates/bazhen-standards/src/manifests.rs. A lint level changes in both, with \
             docs/standards/rust.md, in one commit that says why.",
        ));
    }
    let (mut got, mut want) = (BTreeMap::new(), BTreeMap::new());
    flatten(&manifest, "", &mut got);
    flatten(&pin(ROOT_TABLES), "", &mut want);
    // The number a release changes, and nothing any gate builds by.
    if let Some(package) = got.get_mut("workspace.package") {
        package.remove("version");
    }
    for (header, values) in &got {
        let shown = if header.is_empty() {
            "the top"
        } else {
            header.as_str()
        };
        match want.get(header) {
            Some(pinned) if pinned == values => {}
            Some(_) => out.push(Finding::new(
                "root-manifest.differs",
                "Cargo.toml",
                format!("[{shown}] differs from ROOT_TABLES in crates/bazhen-standards/src/manifests.rs."),
            )),
            None => out.push(Finding::new(
                "root-manifest.extra",
                "Cargo.toml",
                format!(
                    "[{shown}] isn't one of the root manifest's tables. Patches, excluded crates \
                     and other profiles change what the gates build; they aren't used here."
                ),
            )),
        }
    }
    for header in want.keys().filter(|header| !got.contains_key(*header)) {
        out.push(Finding::new(
            "root-manifest.missing",
            "Cargo.toml",
            format!(
                "[{header}] is missing (ROOT_TABLES in crates/bazhen-standards/src/manifests.rs)."
            ),
        ));
    }
    out
}

/// Why a manifest is somewhere no gate builds, can't be read, or breaks its place's rules; and
/// why Rust source sits outside crates/, where no check reads it.
pub fn failures(tree: &dyn Tree) -> Vec<Finding> {
    let mut out = Vec::new();
    for path in tree.paths() {
        let rust = std::path::Path::new(path)
            .extension()
            .is_some_and(|ext| ext == "rs");
        if rust && !path.starts_with("crates/") {
            out.push(Finding::new(
                "manifests.rust-outside",
                path,
                "Rust source lives in a crate under crates/, where the checks read it.",
            ));
        }
        let Some(place) = place(path) else {
            continue;
        };
        if matches!(place, Place::Elsewhere) {
            out.push(Finding::new(
                "manifests.misplaced",
                path,
                "a crate lives in crates/<name>/, as a member of the root workspace.",
            ));
            continue;
        }
        let Ok(Ok(text)) = tree.read(path).map(String::from_utf8) else {
            out.push(Finding::new(
                "manifests.unreadable",
                path,
                "can't be read as UTF-8 text.",
            ));
            continue;
        };
        let manifest = match text.parse::<Table>() {
            Ok(manifest) => manifest,
            Err(error) => {
                out.push(Finding::new(
                    "manifests.unreadable",
                    path,
                    format!("isn't TOML: {}", error.message()),
                ));
                continue;
            }
        };
        out.extend(underscore_failures(path, &manifest));
        out.extend(signal_renames(path, &manifest));
        out.extend(match place {
            Place::Root => root_failures(manifest),
            Place::Member => member_failures(path, &text, &manifest),
            Place::Fuzz => fuzz_failures(path, &manifest),
            Place::Elsewhere => Vec::new(),
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::MemTree;

    const MEMBER: &str = "[package]\nname = \"a\"\nlicense.workspace = true\n\n[dependencies]\nserde = { workspace = true }\n\n[lints]\nworkspace = true\n";

    const FUZZ: &str = "[package]\nname = \"a-fuzz\"\nlicense = \"MIT OR Apache-2.0\"\n\n[package.metadata]\ncargo-fuzz = true\n\n[dependencies]\na = { path = \"..\" }\nlibfuzzer-sys = \"=0.4.13\"\n\n[[bin]]\nname = \"decode\"\npath = \"fuzz_targets/decode.rs\"\ntest = false\n\n[workspace]\n";

    fn root() -> String {
        let lints = WORKSPACE_LINTS
            .replace("[rust]", "[workspace.lints.rust]")
            .replace("[clippy]", "[workspace.lints.clippy]");
        format!(
            "{ROOT_TABLES}\n[workspace.dependencies]\nserde = {{ version = \"=1.0.200\", default-features = false }}\na = {{ path = \"crates/a\" }}\n{lints}"
        )
    }

    fn standard() -> MemTree {
        [
            ("Cargo.toml", root()),
            ("crates/a/Cargo.toml", MEMBER.to_owned()),
            ("crates/a/src/lib.rs", String::new()),
            ("crates/a/fuzz/Cargo.toml", FUZZ.to_owned()),
            ("crates/a/fuzz/fuzz_targets/decode.rs", String::new()),
        ]
        .into_iter()
        .collect()
    }

    /// The rules broken, as `<rule> <file>`, with `file` holding `text` in the standard tree.
    fn with(file: &str, text: &str) -> Vec<String> {
        let mut tree = standard();
        tree.insert(file, text);
        failures(&tree)
            .iter()
            .map(|f| format!("{} {}", f.rule, f.file))
            .collect()
    }

    fn rules(file: &str, text: &str) -> Vec<&'static str> {
        let mut tree = standard();
        tree.insert(file, text);
        failures(&tree).iter().map(|f| f.rule).collect()
    }

    const NONE: [&str; 0] = [];

    #[test]
    fn refuses_libc_or_nix_taken_under_another_name_in_any_dependencies_table() {
        let renamed = |file: &str, text: &str| -> Vec<String> {
            let mut tree = standard();
            tree.insert(file, text);
            failures(&tree)
                .iter()
                .filter(|f| f.rule == "manifests.signal-rename")
                .map(|f| {
                    format!(
                        "{} {}",
                        f.file,
                        f.message.split(',').next().unwrap_or_default()
                    )
                })
                .collect()
        };
        let member = MEMBER.replace(
            "serde = { workspace = true }\n",
            "serde = { workspace = true }\nl = { package = \"libc\", workspace = true }\n\"q\" = { package = 'nix' }\nlibc = { workspace = true }\nnix = { package = \"nix\" }\ns = { package = \"serde\" }\nn = { package = \"nixx\" }\n[dependencies.n2]\npackage = \"nix\"\n[dev-dependencies]\nn3.package = \"libc\"\n[target.'cfg(unix)'.dependencies]\nn4 = { package = \"nix\" }\n[target.'cfg(unix)'.dependencies.n5]\npackage = \"nix\"\n[target.'cfg(unix)'.build-dependencies]\nn6.package = \"libc\"\n",
        );
        assert_eq!(
            renamed("crates/a/Cargo.toml", &member),
            [
                "crates/a/Cargo.toml renames libc to `l`",
                "crates/a/Cargo.toml renames nix to `n2`",
                "crates/a/Cargo.toml renames nix to `q`",
                "crates/a/Cargo.toml renames libc to `n3`",
                "crates/a/Cargo.toml renames nix to `n4`",
                "crates/a/Cargo.toml renames nix to `n5`",
                "crates/a/Cargo.toml renames libc to `n6`",
            ]
        );
        let root = root().replace(
            "[workspace.dependencies]\n",
            "[workspace.dependencies]\nlc = { version = \"=0.2.191\", package = \"libc\" }\nlibc = { version = \"=0.2.191\" }\n",
        );
        assert_eq!(
            renamed("Cargo.toml", &root),
            ["Cargo.toml renames libc to `lc`"]
        );
    }

    #[test]
    fn passes_the_standard_tree_and_its_pins_are_toml() {
        assert_eq!(failures(&standard()), Vec::new());
        for pin in [ROOT_TABLES, WORKSPACE_LINTS] {
            assert!(pin.parse::<Table>().is_ok_and(|t| !t.is_empty()));
        }
    }

    #[test]
    fn holds_the_root_lints_to_the_standards() {
        let relaxed = root().replace("unwrap_used = \"forbid\"", "unwrap_used = \"deny\"");
        let added = root().replace(
            "[workspace.lints.clippy]\n",
            "[workspace.lints.clippy]\ncast_lossless = \"allow\"\n",
        );
        let dropped = root().replace("[workspace.lints.rust]", "[workspace.lints.other]");
        for text in [relaxed, added] {
            assert_eq!(rules("Cargo.toml", &text), ["root-manifest.lints"]);
        }
        assert_eq!(
            rules("Cargo.toml", &dropped),
            ["root-manifest.lints"],
            "a table renamed is a table missing"
        );
        // Laid out another way, the same lints are the same.
        let inline = root().replace(
            "rust_2018_idioms = { level = \"deny\", priority = -1 }",
            "rust_2018_idioms.level = \"deny\"\nrust_2018_idioms.priority = -1",
        );
        assert_eq!(rules("Cargo.toml", &inline), NONE);
    }

    #[test]
    fn refuses_a_workspace_other_than_the_standards() {
        let root = root();
        let release = root.find("[profile.release]\n").unwrap_or_default();
        let holder = root.find("[profile.release-holder]").unwrap_or_default();
        let no_release = format!(
            "{}{}",
            root.get(..release).unwrap_or_default(),
            root.get(holder..).unwrap_or_default()
        );
        for (text, found) in [
            (
                root.replace(
                    "resolver = \"3\"",
                    "resolver = \"3\"\nexclude = [\"crates/x\"]",
                ),
                "root-manifest.differs Cargo.toml",
            ),
            (
                format!("{root}\n[patch.crates-io]\nserde = {{ path = \"crates/p\" }}\n"),
                "root-manifest.extra Cargo.toml",
            ),
            (
                format!("{root}\n[profile.test]\noverflow-checks = false\n"),
                "root-manifest.extra Cargo.toml",
            ),
            (
                format!("cargo-features = [\"x\"]\n{root}"),
                "root-manifest.extra Cargo.toml",
            ),
            (
                root.replace("lto = \"thin\"\n", ""),
                "root-manifest.differs Cargo.toml",
            ),
            (
                root.replace("codegen-units = 1\n", "codegen-units = 16\n"),
                "root-manifest.differs Cargo.toml",
            ),
            (
                root.replace("line-tables-only", "full"),
                "root-manifest.differs Cargo.toml",
            ),
            (no_release, "root-manifest.missing Cargo.toml"),
            (
                root.replace("panic = \"unwind\"", "panic = \"abort\""),
                "root-manifest.differs Cargo.toml",
            ),
            (
                root.replace("opt-level = 3", "opt-level = 1"),
                "root-manifest.differs Cargo.toml",
            ),
        ] {
            assert_eq!(with("Cargo.toml", &text), [found], "{text}");
        }
    }

    #[test]
    fn refuses_a_workspace_dependency_not_pinned_exactly_but_takes_a_crate_of_ours() {
        let deps = |entry: &str| {
            let text = root().replace(
                "[workspace.dependencies]\n",
                &format!("[workspace.dependencies]\n{entry}\n"),
            );
            rules("Cargo.toml", &text)
        };
        for entry in [
            "x = \"1.0.200\"",
            "x = { version = \"^1\", features = [\"derive\"] }",
            "x = { path = \"vendor/x\" }",
            "x = { path = \"crates/y\" }",
            "x = { path = \"crates/x\", version = \"1\" }",
            "x = { git = \"https://example.com/x\" }",
            "x = 1",
        ] {
            assert_eq!(deps(entry), ["root-manifest.unpinned"], "{entry}");
        }
        for entry in [
            "x = \"=1.0.200\"",
            "x = { version = \"=1\", features = [\n  \"std\",\n] }",
            "x = { path = \"crates/x\" }",
            "x.path = \"crates/x\"",
        ] {
            assert_eq!(deps(entry), NONE, "{entry}");
        }
    }

    #[test]
    fn requires_every_crate_to_carry_the_workspace_licence() {
        assert!(ROOT_TABLES.contains(&format!("license = \"{LICENSE}\"")));
        for license in ["", "license.workspace = false\n", "license = \"MIT\"\n"] {
            let text = MEMBER.replace("license.workspace = true\n", license);
            assert_eq!(
                rules("crates/a/Cargo.toml", &text),
                ["manifests.license"],
                "{license}"
            );
            let fuzz = FUZZ.replace("license = \"MIT OR Apache-2.0\"\n", license);
            assert_eq!(
                rules("crates/a/fuzz/Cargo.toml", &fuzz),
                ["fuzz-manifest.license"],
                "{license}"
            );
        }
    }

    #[test]
    fn requires_a_member_to_take_the_workspace_lints() {
        for lints in [
            "",
            "[lints]\nworkspace = false\n",
            "[lints.clippy]\npedantic = \"warn\"\n",
            "[lints]\n\n[package.metadata]\nworkspace = true\n",
        ] {
            let text = MEMBER.replace("[lints]\nworkspace = true\n", lints);
            assert_eq!(
                rules("crates/a/Cargo.toml", &text),
                ["manifests.lints"],
                "{lints}"
            );
        }
        // Written dotted, before any table, it is the same key.
        let dotted = format!(
            "lints.workspace = true # shared\n{}",
            MEMBER.replace("[lints]\nworkspace = true\n", "")
        );
        assert_eq!(rules("crates/a/Cargo.toml", &dotted), NONE);
    }

    /// The rules a member breaks with `deps` as its dependencies tables.
    fn member_deps(deps: &str) -> Vec<&'static str> {
        rules(
            "crates/a/Cargo.toml",
            &format!("[package]\nlicense.workspace = true\n\n{deps}\n[lints]\nworkspace = true\n"),
        )
    }

    #[test]
    fn takes_a_members_dependencies_from_the_workspace_however_written() {
        for deps in [
            "[dependencies]\na = { workspace = true }",
            "[dependencies]\na = { workspace = true, features = [\"x\"], optional = true }",
            "[dependencies]\na.workspace = true",
            "[dependencies.a]\nworkspace = true\nfeatures = [\"x\"]",
            "[dev-dependencies]\na = { workspace = true }",
            "[target.'cfg(unix)'.dependencies]\na = { workspace = true }",
        ] {
            assert_eq!(member_deps(deps), NONE, "{deps}");
        }
    }

    #[test]
    fn refuses_a_member_dependency_that_doesnt_come_from_the_workspace() {
        for deps in [
            "[dependencies]\nd = \"1.0\"",
            "[dev-dependencies]\ne = { version = \"=1.0\" }",
            "[target.'cfg(unix)'.dependencies]\nf = { path = \"../f\" }",
            "[target.'cfg(unix)'.dev-dependencies]\nf = { path = \"../f\" }",
            "[build-dependencies.g]\nversion = \"1\"",
            "[dependencies]\nh = { workspace = false }",
            "[dependencies]\nh = { workspace = true, default-features = false }",
            "[dependencies]\nh = { workspace = true, optional = false }",
            "[dependencies]\nh = { workspace = true, features = \"x\" }",
            "[dependencies]\nh = { workspace = true, path = \"../h\" }",
        ] {
            assert_eq!(
                member_deps(deps),
                ["member-dependencies.not-inherited"],
                "{deps}"
            );
        }
    }

    #[test]
    fn refuses_cargos_underscore_spellings_of_a_dependencies_table() {
        let member = format!("{MEMBER}[build_dependencies]\nx = \"1\"\n");
        let fuzz = format!("{FUZZ}[target.'cfg(unix)'.dev_dependencies]\nx = \"=1\"\n");
        assert_eq!(
            with("crates/a/Cargo.toml", &member),
            ["manifests.underscore-table crates/a/Cargo.toml"]
        );
        assert_eq!(
            with("crates/a/fuzz/Cargo.toml", &fuzz),
            ["manifests.underscore-table crates/a/fuzz/Cargo.toml"]
        );
        let mut tree = standard();
        tree.insert("crates/a/fuzz/Cargo.toml", fuzz);
        assert!(failures(&tree).iter().any(|f| {
            f.message
                .contains("[target.'cfg(unix)'.dev_dependencies] is Cargo's old spelling")
        }));
    }

    #[test]
    fn refuses_a_harness_of_a_targets_own_or_an_escape() {
        for targets in [
            "[[test]]\nname = \"t\"\nharness = false",
            "[[test]]\nname = \"t\"\n\"harness\" = false",
            "[[bench]]\nname = \"b\"\n'harness' = true",
            "[lib]\nharness = false",
            "[[bin]]\nname = \"a\"\nharness = false",
            "[[example]]\nname = \"e\"\nharness = false",
        ] {
            assert_eq!(
                rules("crates/a/Cargo.toml", &format!("{MEMBER}{targets}")),
                ["harness.sets-harness"],
                "{targets}"
            );
        }
        // An escape is refused, whatever it spells; one spelling `harness` sets one too.
        let escaped = format!("{MEMBER}[[test]]\nname = \"t\"\n\"\\u0068arness\" = false");
        assert_eq!(
            rules("crates/a/Cargo.toml", &escaped),
            ["harness.escape", "harness.sets-harness"]
        );
        let quoted = MEMBER.replace(
            "name = \"a\"",
            "name = \"a\"\ndescription = \"a \\\"b\\\" c\"",
        );
        assert_eq!(rules("crates/a/Cargo.toml", &quoted), ["harness.escape"]);
        // A dependency named for a harness, or a test without one of its own, sets none.
        let named = MEMBER.replace(
            "serde = { workspace = true }",
            "bazhen-harness = { workspace = true }",
        );
        let plain = format!("{MEMBER}[[test]]\nname = \"t\"\n[lib]\ndoctest = false");
        assert_eq!(rules("crates/a/Cargo.toml", &named), NONE);
        assert_eq!(rules("crates/a/Cargo.toml", &plain), NONE);
    }

    #[test]
    fn holds_a_fuzz_crate_to_a_cargo_fuzz_workspace_of_its_own_with_exact_pins() {
        let fuzz = |text: String| rules("crates/a/fuzz/Cargo.toml", &text);
        assert_eq!(
            fuzz(FUZZ.replace("cargo-fuzz = true", "cargo-fuzz = \"true\"")),
            ["fuzz-manifest.not-cargo-fuzz"]
        );
        assert_eq!(
            fuzz(FUZZ.replace("[package.metadata]\ncargo-fuzz = true\n", "")),
            ["fuzz-manifest.not-cargo-fuzz"]
        );
        assert_eq!(
            fuzz(FUZZ.replace("\n[workspace]\n", "\n")),
            ["fuzz-manifest.not-own-workspace"]
        );
        assert_eq!(
            fuzz(format!("{FUZZ}[dev-dependencies]\nx = \"=1\"\n")),
            ["fuzz-manifest.dependency-table"]
        );
        assert_eq!(
            fuzz(format!(
                "{FUZZ}[target.'cfg(unix)'.dependencies]\nx = \"=1\"\n"
            )),
            ["fuzz-manifest.dependency-table"]
        );
        let sibling = FUZZ.replace(
            "libfuzzer-sys = \"=0.4.13\"",
            "bazhen-json = { path = \"../../bazhen-json\" }\nlibfuzzer-sys = \"=0.4.13\"",
        );
        assert_eq!(fuzz(sibling), NONE);
        for dep in [
            "libfuzzer-sys = \"0.4.13\"",
            "libfuzzer-sys = { version = \"=0.4.13\" }",
            "libfuzzer-sys = { path = \"../..\" }",
            "libfuzzer-sys = { path = \"../../\" }",
            "libfuzzer-sys = { path = \"../../..\" }",
            "libfuzzer-sys = { path = \"../../b/c\" }",
            "libfuzzer-sys = { path = \"/crates/b\" }",
            "libfuzzer-sys = { path = \"..\", features = [] }",
            "libfuzzer-sys = { path = \"../../b\", features = [] }",
        ] {
            let text = FUZZ.replace("libfuzzer-sys = \"=0.4.13\"", dep);
            assert_eq!(fuzz(text), ["fuzz-manifest.unpinned"], "{dep}");
        }
    }

    #[test]
    fn keeps_crates_and_rust_where_the_gates_build_them() {
        for (file, found) in [
            (
                "tools/x/Cargo.toml",
                "manifests.misplaced tools/x/Cargo.toml",
            ),
            (
                "crates/a/b/Cargo.toml",
                "manifests.misplaced crates/a/b/Cargo.toml",
            ),
            ("crates/Cargo.toml", "manifests.misplaced crates/Cargo.toml"),
            ("scripts/x.rs", "manifests.rust-outside scripts/x.rs"),
        ] {
            assert_eq!(with(file, MEMBER), [found], "{file}");
        }
        for file in [
            "crates/a/NotCargo.toml",
            "crates/a/tests/x.rs",
            "scripts/x.rsx",
        ] {
            assert_eq!(with(file, MEMBER), Vec::<String>::new(), "{file}");
        }
        assert_eq!(
            rules("crates/a/Cargo.toml", "[package"),
            ["manifests.unreadable"]
        );
        let mut tree = standard();
        tree.insert("crates/a/Cargo.toml", b"\xff".as_slice());
        assert_eq!(
            failures(&tree).iter().map(|f| f.rule).collect::<Vec<_>>(),
            ["manifests.unreadable"]
        );
    }
}
