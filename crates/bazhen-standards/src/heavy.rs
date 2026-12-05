//! The CLI, the hook and the crates they share start on every call, so they build no async
//! runtime, HTTP stack or SQLite. A member's own edges come from `cargo metadata`, so
//! dev-dependencies, which only its tests build, don't count, and anything else does; past the
//! first crate that isn't ours, from Cargo.lock.

use std::collections::{BTreeMap, VecDeque};

use serde::Deserialize;

use crate::finding::Finding;
use crate::lists::Reasons;
use crate::metadata::Metadata;
use crate::tree::Tree;

const LOCK: &str = "Cargo.lock";
const CRATES_LIST: &str = "standards/crates.toml";

#[derive(Debug, Deserialize)]
struct Lock {
    #[serde(default)]
    package: Vec<Locked>,
}

#[derive(Debug, Deserialize)]
struct Locked {
    name: String,
    #[serde(default)]
    dependencies: Vec<String>,
}

/// Each package's dependencies, by name, as Cargo.lock records them. An entry is `name`, or
/// `name version` and a source where two versions are locked.
///
/// # Errors
///
/// The lock isn't TOML with the `[[package]]` entries Cargo writes.
pub fn lock_graph(lock: &str) -> Result<BTreeMap<String, Vec<String>>, toml::de::Error> {
    let lock: Lock = toml::from_str(lock)?;
    let mut graph: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for package in lock.package {
        let deps = package
            .dependencies
            .iter()
            .filter_map(|entry| entry.split_whitespace().next())
            .map(str::to_owned);
        graph.entry(package.name).or_default().extend(deps);
    }
    Ok(graph)
}

/// The chains from `start` to each crate of `heavy` it reaches, in `heavy`'s order, each the
/// shortest by breadth-first search over `edges`.
fn chains(start: &str, graph: &BTreeMap<String, Vec<String>>, heavy: &[String]) -> Vec<String> {
    let mut via: BTreeMap<&str, &str> = BTreeMap::new();
    let mut queue = VecDeque::from([start]);
    while let Some(name) = queue.pop_front() {
        for next in graph.get(name).into_iter().flatten() {
            if next == start || via.contains_key(next.as_str()) {
                continue;
            }
            via.insert(next, name);
            queue.push_back(next);
        }
    }
    heavy
        .iter()
        .filter(|h| via.contains_key(h.as_str()))
        .map(|end| {
            let mut path = vec![end.as_str()];
            let mut at = via.get(end.as_str());
            while let Some(&name) = at {
                path.push(name);
                at = via.get(name);
            }
            path.reverse();
            path.join(" → ")
        })
        .collect()
}

pub fn failures(
    meta: &Metadata,
    tree: &dyn Tree,
    heavy: &[String],
    allowed: &Reasons,
) -> Vec<Finding> {
    let Ok(Ok(lock)) = tree.read(LOCK).map(String::from_utf8) else {
        return vec![Finding::new(
            "heavy.no-lock",
            LOCK,
            "is missing or isn't UTF-8 text; the gates build with --locked.",
        )];
    };
    let mut graph = match lock_graph(&lock) {
        Ok(graph) => graph,
        Err(error) => {
            return vec![Finding::new(
                "heavy.no-lock",
                LOCK,
                format!("isn't the TOML Cargo writes: {}", error.message()),
            )];
        }
    };
    for package in &meta.packages {
        let built = package
            .dependencies
            .iter()
            .filter(|d| d.kind.as_deref() != Some("dev"))
            .map(|d| d.name.clone())
            .collect();
        graph.insert(package.name.clone(), built);
    }
    let members: BTreeMap<&str, &str> = meta
        .packages
        .iter()
        .map(|p| (p.name.as_str(), meta.relative(&p.manifest_path)))
        .collect();
    let mut out = Vec::new();
    for (name, manifest) in &members {
        let reached = chains(name, &graph, heavy);
        if allowed.contains_key(*name) {
            if reached.is_empty() {
                out.push(Finding::new(
                    "heavy.allowed-unneeded",
                    CRATES_LIST,
                    format!(
                        "HEAVY_ALLOWED lists {name}, which reaches none of HEAVY_CRATES; remove it."
                    ),
                ));
            }
            continue;
        }
        for chain in reached {
            out.push(Finding::new(
                "heavy.builds",
                *manifest,
                format!(
                    "builds {chain}. The CLI, the hook and the crates they share start on \
                     every call, so they take no async runtime, HTTP stack or SQLite; a crate \
                     that needs one goes in HEAVY_ALLOWED in standards/crates.toml, with why \
                     (docs/standards/rust.md § Crates)."
                ),
            ));
        }
    }
    for name in allowed.keys().filter(|n| !members.contains_key(n.as_str())) {
        out.push(Finding::new(
            "heavy.allowed-missing",
            CRATES_LIST,
            format!("HEAVY_ALLOWED lists missing {name}."),
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::metadata::tests::{dep, meta, pkg};
    use crate::tree::MemTree;

    const LOCK: &str = r#"version = 4

[[package]]
name = "axum"
version = "1.0.0"
dependencies = [
 "hyper",
 "tokio 1.0.0 (registry+https://github.com/rust-lang/crates.io-index)",
]

[[package]]
name = "tokio"
version = "1.0.0"

[[package]]
name = "hyper"
version = "1.0.0"
dependencies = ["tokio"]

[[package]]
name = "cli"
version = "0.1.0"
dependencies = ["tokio"]
"#;

    fn workspace() -> Metadata {
        meta(vec![
            pkg(
                "cli",
                vec![],
                vec![dep("client", None), dep("tokio", Some("dev"))],
            ),
            pkg("client", vec![], vec![dep("serde", None)]),
            pkg(
                "daemon",
                vec![],
                vec![dep("client", None), dep("axum", None)],
            ),
            pkg("tool", vec![], vec![dep("daemon", None)]),
        ])
    }

    fn heavy(names: &[&str]) -> Vec<String> {
        names.iter().map(|&n| n.to_owned()).collect()
    }

    fn allowed(names: &[&str]) -> Reasons {
        names
            .iter()
            .map(|&n| (n.to_owned(), "why".to_owned()))
            .collect()
    }

    /// Each finding as `<file>: <message up to its first full stop>`.
    fn found(
        meta: &Metadata,
        lock: Option<&str>,
        heavy: &[String],
        allowed: &Reasons,
    ) -> Vec<String> {
        let tree: MemTree = lock.map(|l| (super::LOCK, l)).into_iter().collect();
        failures(meta, &tree, heavy, allowed)
            .iter()
            .map(|f| {
                let message = f.message.split(". ").next().unwrap_or_default();
                format!("{}: {message}", f.file)
            })
            .collect()
    }

    #[test]
    fn reads_each_packages_dependencies_from_the_lock_a_versioned_entry_by_its_name() {
        let graph = lock_graph(LOCK).unwrap_or_default();
        assert_eq!(
            graph.get("axum").map(Vec::as_slice),
            Some(["hyper".to_owned(), "tokio".to_owned()].as_slice())
        );
        assert_eq!(graph.get("tokio").map(Vec::len), Some(0));
        assert!(
            lock_graph("[[package]]\nversion = 1").is_err(),
            "a package with no name"
        );
    }

    #[test]
    fn names_each_heavy_crate_a_member_builds_with_the_shortest_chain_through_ours_and_theirs() {
        assert_eq!(
            found(
                &workspace(),
                Some(LOCK),
                &heavy(&["tokio", "axum"]),
                &Reasons::new()
            ),
            [
                "crates/daemon/Cargo.toml: builds daemon → axum → tokio",
                "crates/daemon/Cargo.toml: builds daemon → axum",
                "crates/tool/Cargo.toml: builds tool → daemon → axum → tokio",
                "crates/tool/Cargo.toml: builds tool → daemon → axum",
            ]
        );
    }

    #[test]
    fn passes_a_listed_member_but_not_one_that_depends_on_it_nor_a_dev_dependencys_reach() {
        assert_eq!(
            found(
                &workspace(),
                Some(LOCK),
                &heavy(&["tokio"]),
                &allowed(&["daemon"])
            ),
            ["crates/tool/Cargo.toml: builds tool → daemon → axum → tokio"]
        );
    }

    #[test]
    fn counts_a_build_dependency_and_a_normal_one() {
        let built = meta(vec![pkg(
            "x",
            vec![],
            vec![dep("tokio", Some("build")), dep("axum", Some("normal"))],
        )]);
        assert_eq!(
            found(
                &built,
                Some(LOCK),
                &heavy(&["tokio", "axum"]),
                &Reasons::new()
            ),
            [
                "crates/x/Cargo.toml: builds x → tokio",
                "crates/x/Cargo.toml: builds x → axum",
            ]
        );
    }

    #[test]
    fn names_a_listed_member_that_reaches_nothing_heavy_or_isnt_a_member() {
        assert_eq!(
            found(
                &workspace(),
                Some(LOCK),
                &heavy(&["tokio"]),
                &allowed(&["daemon", "tool", "client", "gone"])
            ),
            [
                "standards/crates.toml: HEAVY_ALLOWED lists client, which reaches none of \
                 HEAVY_CRATES; remove it.",
                "standards/crates.toml: HEAVY_ALLOWED lists missing gone.",
            ]
        );
    }

    #[test]
    fn refuses_a_workspace_with_no_lock_to_read() {
        let none = Reasons::new();
        let tokio = heavy(&["tokio"]);
        for lock in [None, Some("[[package]"), Some("package = 1")] {
            let rules: Vec<_> = {
                let tree: MemTree = lock.map(|l| (super::LOCK, l)).into_iter().collect();
                failures(&workspace(), &tree, &tokio, &none)
                    .iter()
                    .map(|f| f.rule)
                    .collect()
            };
            assert_eq!(rules, ["heavy.no-lock"], "{lock:?}");
        }
    }
}
