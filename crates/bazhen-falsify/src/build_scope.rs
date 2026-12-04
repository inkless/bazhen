//! Which of the workspace's crates a run of some of its tests builds.
//!
//! Building one crate's tests with `--package` would unify features over that crate alone, and a
//! workspace crate would build without a feature only another member turns on: bazhen-holder's
//! `sandbox-tripwire` comes only from the holder's dev-dependency on itself. So a run selects
//! every member its build compiles, each with `--all-features` as `--workspace` gives it.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

use crate::Unreadable;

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
    if reached.len() == members.len() {
        return Ok(Scope::Workspace);
    }
    let mut selected = reached
        .iter()
        .map(|id| {
            names
                .get(id)
                .map(|name| (*name).to_owned())
                .ok_or_else(|| not(format!("no package {id}")))
        })
        .collect::<Result<Vec<_>, _>>()?;
    selected.sort();
    Ok(Scope::Packages(selected))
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
    fn selects_the_workspace_or_each_package_by_name() {
        assert_eq!(Scope::Workspace.args(), ["--workspace"]);
        assert_eq!(
            packages(&["a", "b"]).args(),
            ["--package", "a", "--package", "b"]
        );
    }
}
