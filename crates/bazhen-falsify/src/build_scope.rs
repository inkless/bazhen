//! Which of the workspace's crates a run of some of its tests builds.
//!
//! Building one crate's tests with `--package` would unify features over that crate alone, and a
//! workspace crate would build without a feature only another member turns on: bazhen-holder's
//! `sandbox-tripwire` comes only from the holder's dev-dependency on itself. So a run selects
//! every member its build compiles, each with `--all-features` as `--workspace` gives it.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

use crate::Unreadable;
use crate::binaries::SHADOW_NAME;

/// The crates a test run selects.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Scope {
    Workspace,
    /// Workspace members by name, sorted.
    Packages(Vec<String>),
}

impl Scope {
    /// cargo's arguments that select the scope's crates.
    #[must_use]
    pub fn args(&self) -> Vec<&str> {
        match self {
            Self::Workspace => vec!["--workspace"],
            Self::Packages(names) => names
                .iter()
                .flat_map(|name| ["--package", name.as_str()])
                .collect(),
        }
    }
}

/// The scope a run of tests in `owners` builds, from a `cargo metadata` report: the members
/// reachable from them by any dependency, normal, build or dev, since a selected crate's tests
/// build its dev-dependencies too. The workspace when that is every member.
///
/// # Errors
///
/// A report without the members, packages or resolve graph it has, or an owner it doesn't name.
pub fn scope_of(metadata: &Value, owners: &BTreeSet<String>) -> Result<Scope, Unreadable> {
    let (selected, members) = reached_from(metadata, owners, &|_| true)?;
    Ok(if selected.len() == members {
        Scope::Workspace
    } else {
        Scope::Packages(selected.into_iter().collect())
    })
}

/// The workspace members `package`'s own build compiles, itself among them, from a `cargo
/// metadata` report: those reached by normal and build dependencies. A crate only its tests build
/// isn't one. A dependency whose kinds the report doesn't give counts, so a crate is only ever
/// taken as compiled wrongly, never left out.
///
/// # Errors
///
/// As [`scope_of`].
pub fn built_with(metadata: &Value, package: &str) -> Result<BTreeSet<String>, Unreadable> {
    let owners = BTreeSet::from([package.to_owned()]);
    let compiled = |dep: &Value| {
        dep.get("dep_kinds")
            .and_then(Value::as_array)
            .is_none_or(|kinds| {
                kinds
                    .iter()
                    .any(|k| k.get("kind").and_then(Value::as_str) != Some("dev"))
            })
    };
    Ok(reached_from(metadata, &owners, &compiled)?.0)
}

/// The workspace members reachable from `owners` by the dependencies `follows` holds of, each a
/// `deps` entry of the report's resolve graph, by name; and how many members there are.
fn reached_from(
    metadata: &Value,
    owners: &BTreeSet<String>,
    follows: &dyn Fn(&Value) -> bool,
) -> Result<(BTreeSet<String>, usize), Unreadable> {
    let not = |why: String| Unreadable::NotMetadata(why);
    let ids = |value: Option<&Value>, what: &str| -> Result<Vec<String>, Unreadable> {
        value
            .and_then(Value::as_array)
            .ok_or_else(|| not(format!("no {what}")))?
            .iter()
            .map(|id| id.as_str().map(str::to_owned))
            .collect::<Option<Vec<_>>>()
            .ok_or_else(|| not(format!("a {what} entry that isn't a package id")))
    };
    let members: BTreeSet<String> = ids(metadata.get("workspace_members"), "workspace_members")?
        .into_iter()
        .collect();
    let mut names: BTreeMap<&str, &str> = BTreeMap::new();
    for package in metadata
        .get("packages")
        .and_then(Value::as_array)
        .ok_or_else(|| not("no packages".to_owned()))?
    {
        let field = |key: &str| package.get(key).and_then(Value::as_str);
        let (Some(id), Some(name)) = (field("id"), field("name")) else {
            return Err(not("a package without an id or name".to_owned()));
        };
        if members.contains(id) {
            names.insert(id, name);
        }
    }
    let mut deps: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for node in metadata
        .get("resolve")
        .and_then(|r| r.get("nodes"))
        .and_then(Value::as_array)
        .ok_or_else(|| not("no resolve graph".to_owned()))?
    {
        let id = node
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| not("a resolve node without an id".to_owned()))?;
        let pkgs = node
            .get("deps")
            .and_then(Value::as_array)
            .ok_or_else(|| not(format!("{id} has no deps")))?
            .iter()
            .filter(|dep| follows(dep))
            .map(|dep| dep.get("pkg").and_then(Value::as_str).map(str::to_owned))
            .collect::<Option<Vec<_>>>()
            .ok_or_else(|| not(format!("a dependency of {id} without a package id")))?;
        deps.insert(id.to_owned(), pkgs);
    }
    let mut todo: Vec<&str> = Vec::new();
    for owner in owners {
        let id = names
            .iter()
            .find(|(_, name)| **name == owner.as_str())
            .map(|(id, _)| *id)
            .ok_or_else(|| not(format!("no workspace member {owner}")))?;
        todo.push(id);
    }
    let mut reached: BTreeSet<&str> = todo.iter().copied().collect();
    while let Some(id) = todo.pop() {
        for dep in deps.get(id).into_iter().flatten() {
            if members.contains(dep) && reached.insert(dep) {
                todo.push(dep);
            }
        }
    }
    let selected = reached
        .iter()
        .map(|id| {
            names
                .get(id)
                .map(|name| (*name).to_owned())
                .ok_or_else(|| not(format!("no package {id}")))
        })
        .collect::<Result<BTreeSet<_>, _>>()?;
    Ok((selected, members.len()))
}

/// The folder under `root` of `package`'s manifest, as `crates/x/`, from a `cargo metadata`
/// report.
#[must_use]
pub fn package_dir(metadata: &Value, root: &str, package: &str) -> Option<String> {
    let prefix = format!("{root}/");
    metadata
        .get("packages")?
        .as_array()?
        .iter()
        .find(|p| p.get("name").and_then(Value::as_str) == Some(package))?
        .get("manifest_path")?
        .as_str()?
        .strip_prefix(&prefix)?
        .strip_suffix("Cargo.toml")
        .map(str::to_owned)
}

/// Whether a file of `sources`, each a path under `root` and its text, in a crate `scope` selects
/// names the protocol's shadow by its folder's name, [`SHADOW_NAME`], however the file joins it to
/// the rest of the path. A selected crate `metadata` doesn't place under `root` counts as naming
/// it, so a crate is only ever taken to name it wrongly, never left out.
#[must_use]
pub fn scope_names_shadow(
    scope: &Scope,
    (metadata, root): (Option<&Value>, &str),
    sources: &BTreeMap<String, String>,
) -> bool {
    let named_under = |dir: &str| {
        sources
            .iter()
            .any(|(path, source)| path.starts_with(dir) && source.contains(SHADOW_NAME))
    };
    match scope {
        Scope::Workspace => named_under(""),
        Scope::Packages(names) => names.iter().any(|name| {
            metadata
                .and_then(|m| package_dir(m, root, name))
                .is_none_or(|dir| named_under(&dir))
        }),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// A member's name and its dependencies, each with its kind: `None` for a normal one.
    type Member<'a> = (&'a str, &'a [(&'a str, Option<&'a str>)]);

    /// A `cargo metadata` report of `members`, plus a third-party `serde` any of them may name.
    fn metadata(members: &[Member<'_>]) -> Value {
        let id = |name: &str| format!("path+file:///w/crates/{name}#0.1.0");
        let mut packages: Vec<Value> = members
            .iter()
            .map(|(name, _)| json!({ "id": id(name), "name": name }))
            .collect();
        packages.push(json!({ "id": "registry+serde#1.0.0", "name": "serde" }));
        let nodes: Vec<Value> = members
            .iter()
            .map(|(name, deps)| {
                let deps: Vec<Value> = deps
                    .iter()
                    .map(|(dep, kind)| {
                        let pkg = if *dep == "serde" {
                            "registry+serde#1.0.0".to_owned()
                        } else {
                            id(dep)
                        };
                        json!({ "name": dep, "pkg": pkg, "dep_kinds": [{ "kind": kind, "target": null }] })
                    })
                    .collect();
                json!({ "id": id(name), "deps": deps })
            })
            .collect();
        json!({
            "packages": packages,
            "workspace_members": members.iter().map(|(name, _)| id(name)).collect::<Vec<_>>(),
            "resolve": { "nodes": nodes, "root": null },
        })
    }

    fn owners(names: &[&str]) -> BTreeSet<String> {
        names.iter().map(|n| (*n).to_owned()).collect()
    }

    fn packages(names: &[&str]) -> Scope {
        Scope::Packages(names.iter().map(|n| (*n).to_owned()).collect())
    }

    #[test]
    fn selects_every_member_reached_by_a_normal_build_or_dev_dependency_and_no_other()
    -> Result<(), Unreadable> {
        let report = metadata(&[
            ("daemon", &[("holder", None), ("serde", None)]),
            ("holder", &[("pid", Some("build")), ("signal", Some("dev"))]),
            ("pid", &[]),
            ("signal", &[("pid", None)]),
            ("cli", &[("daemon", None)]),
        ]);
        assert_eq!(
            scope_of(&report, &owners(&["daemon"]))?,
            packages(&["daemon", "holder", "pid", "signal"])
        );
        Ok(())
    }

    #[test]
    fn a_crate_s_own_build_compiles_its_normal_and_build_dependencies_but_none_only_its_tests_need()
    -> Result<(), Unreadable> {
        let report = metadata(&[
            ("work", &[("daemon", None), ("fixture", Some("dev"))]),
            ("daemon", &[("gen", Some("build")), ("signal", Some("dev"))]),
            ("gen", &[]),
            ("signal", &[]),
            ("fixture", &[]),
            ("cli", &[("work", None)]),
        ]);
        assert_eq!(
            built_with(&report, "work")?,
            owners(&["daemon", "gen", "work"])
        );
        Ok(())
    }

    #[test]
    fn selects_a_crate_whose_feature_only_its_own_dev_dependency_turns_on() -> Result<(), Unreadable>
    {
        // As bazhen-holder's sandbox-tripwire: the holder is selected, so its tests, and with them
        // its dev-dependency on itself, are built.
        let report = metadata(&[
            ("daemon", &[("holder", None)]),
            ("holder", &[("holder", Some("dev"))]),
            ("cli", &[]),
        ]);
        assert_eq!(
            scope_of(&report, &owners(&["daemon"]))?,
            packages(&["daemon", "holder"])
        );
        Ok(())
    }

    #[test]
    fn builds_the_workspace_when_the_tests_need_every_member() -> Result<(), Unreadable> {
        let report = metadata(&[("cli", &[("daemon", None)]), ("daemon", &[])]);
        assert_eq!(scope_of(&report, &owners(&["cli"]))?, Scope::Workspace);
        Ok(())
    }

    #[test]
    fn refuses_a_report_it_can_t_read_rather_than_guess_a_narrower_build() {
        let mut no_resolve = metadata(&[("a", &[]), ("b", &[])]);
        no_resolve["resolve"] = Value::Null;
        let mut no_members = metadata(&[("a", &[]), ("b", &[])]);
        no_members["workspace_members"] = Value::Null;
        let reports = [
            no_resolve,
            no_members,
            json!({ "packages": [] }),
            Value::Null,
        ];
        for report in &reports {
            assert!(
                scope_of(report, &owners(&["a"]))
                    .is_err_and(|e| e.to_string().starts_with("not a cargo metadata report")),
                "{report}"
            );
        }
        assert!(
            scope_of(&metadata(&[("a", &[]), ("b", &[])]), &owners(&["c"]))
                .is_err_and(|e| e.to_string().contains("no workspace member c"))
        );
    }

    #[test]
    fn finds_a_package_s_folder_by_its_manifest_under_the_root() {
        let metadata = json!({"packages": [
            {"name": "x", "manifest_path": "/w/crates/x-dir/Cargo.toml"},
            {"name": "out", "manifest_path": "/elsewhere/Cargo.toml"},
        ]});
        assert_eq!(
            ["x", "out", "none"].map(|p| package_dir(&metadata, "/w", p)),
            [Some("crates/x-dir/".to_owned()), None, None]
        );
    }

    /// A report of the packages `daemon`, in `crates/daemon-dir`, and `work`, in `crates/work`.
    fn placed() -> Value {
        json!({"packages": [
            {"name": "daemon", "manifest_path": "/w/crates/daemon-dir/Cargo.toml"},
            {"name": "work", "manifest_path": "/w/crates/work/Cargo.toml"},
        ]})
    }

    /// The sources of a tree where only the daemon's test support names the shadow.
    fn sources() -> BTreeMap<String, String> {
        BTreeMap::from([
            (
                "crates/daemon-dir/src/testing.rs".to_owned(),
                "let corpus = root.join(\"target/protocol-shadow/corpus.json\");".to_owned(),
            ),
            (
                "crates/work/src/lib.rs".to_owned(),
                "pub fn work() {}".to_owned(),
            ),
        ])
    }

    #[test]
    fn a_scope_names_the_shadow_by_any_crate_it_selects_placed_by_its_manifest() {
        let names = |scope: &Scope| scope_names_shadow(scope, (Some(&placed()), "/w"), &sources());
        assert_eq!(
            [
                names(&packages(&["daemon", "work"])),
                names(&packages(&["work"])),
                names(&Scope::Workspace),
            ],
            [true, false, true]
        );
    }

    #[test]
    fn a_scope_names_the_shadow_however_its_source_joins_the_folder() {
        let named_as = |text: &str| {
            let sources = BTreeMap::from([("crates/work/src/lib.rs".to_owned(), text.to_owned())]);
            scope_names_shadow(&packages(&["work"]), (Some(&placed()), "/w"), &sources)
        };
        assert_eq!(
            [
                named_as("const SHADOW: &str = \"target/protocol-shadow\";"),
                named_as("root.join(\"target\").join(\"protocol-shadow\")"),
                named_as("root.join(\"target/protocol-shadow/corpus.json\")"),
                named_as("root.join(\"target/protocol\")"),
            ],
            [true, true, true, false]
        );
    }

    #[test]
    fn a_scope_names_the_shadow_by_a_selected_crate_it_cant_place() {
        let unplaced = json!({"packages": [
            {"name": "work", "manifest_path": "/elsewhere/crates/work/Cargo.toml"},
        ]});
        let work = packages(&["work"]);
        assert_eq!(
            [
                scope_names_shadow(&work, (Some(&unplaced), "/w"), &sources()),
                scope_names_shadow(&work, (None, "/w"), &sources()),
                scope_names_shadow(&Scope::Workspace, (None, "/w"), &BTreeMap::new()),
            ],
            [true, true, false]
        );
    }

    #[test]
    fn selects_the_workspace_or_each_package_by_name() {
        assert_eq!(Scope::Workspace.args(), ["--workspace"]);
        assert_eq!(
            packages(&["a", "b"]).args(),
            ["--package", "a", "--package", "b"]
        );
    }
}
