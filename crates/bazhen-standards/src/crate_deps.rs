//! The crates split from the daemon stay apart: each `CRATE_DEPS` lists takes from the workspace, and
//! of `HEAVY_CRATES`, exactly what its entry names, so the line its entry says it never crosses
//! holds until a reviewed change moves it (docs/standards/rust.md § Crates). A dev-dependency,
//! which only its tests build, doesn't count.

use std::collections::{BTreeMap, BTreeSet};

use crate::finding::Finding;
use crate::lists::CrateDeps;
use crate::metadata::Metadata;

const LIST: &str = "standards/crates.toml";

pub fn failures(
    meta: &Metadata,
    heavy: &[String],
    listed: &BTreeMap<String, CrateDeps>,
) -> Vec<Finding> {
    let members: BTreeSet<&str> = meta.packages.iter().map(|p| p.name.as_str()).collect();
    let mut out = Vec::new();
    for (name, entry) in listed {
        let Some(package) = meta.packages.iter().find(|p| p.name == *name) else {
            out.push(Finding::new(
                "crate-deps.missing",
                LIST,
                format!("CRATE_DEPS lists {name}, which is no workspace member. Drop it."),
            ));
            continue;
        };
        let takes: BTreeSet<&str> = package
            .dependencies
            .iter()
            .filter(|d| d.kind.as_deref() != Some("dev"))
            .map(|d| d.name.as_str())
            .filter(|d| members.contains(d) || heavy.iter().any(|h| h == d))
            .collect();
        let named: BTreeSet<&str> = entry.deps.iter().map(String::as_str).collect();
        for dep in takes.difference(&named) {
            out.push(Finding::new(
                "crate-deps.new",
                meta.relative(&package.manifest_path),
                format!(
                    "{name} takes {dep}, which its CRATE_DEPS entry doesn't name. It never takes \
                     {}. What needs {dep} goes in a crate above it; if the line itself moves, \
                     change the entry in {LIST} (docs/standards/rust.md § Crates).",
                    entry.never
                ),
            ));
        }
        for dep in named.difference(&takes) {
            out.push(Finding::new(
                "crate-deps.stale",
                LIST,
                format!("CRATE_DEPS names {dep} for {name}, which doesn't take it. Drop it."),
            ));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::metadata::tests::{dep, meta, pkg};

    fn found(listed: &[(&str, &[&str])]) -> Vec<String> {
        let workspace = meta(vec![
            pkg(
                "settings",
                vec![],
                vec![
                    dep("wire", None),
                    dep("tokio", None),
                    dep("serde", None),
                    dep("store", Some("dev")),
                ],
            ),
            pkg("wire", vec![], vec![]),
            pkg("store", vec![], vec![]),
        ]);
        let listed = listed
            .iter()
            .map(|&(name, deps)| {
                let entry = CrateDeps {
                    deps: deps.iter().map(|&d| d.to_owned()).collect(),
                    never: "a database".to_owned(),
                };
                (name.to_owned(), entry)
            })
            .collect();
        failures(&workspace, &["tokio".to_owned()], &listed)
            .into_iter()
            .map(|f| f.message.split(". ").next().unwrap_or_default().to_owned())
            .collect()
    }

    #[test]
    fn takes_a_crate_that_takes_exactly_what_its_entry_names() {
        assert_eq!(
            found(&[("settings", &["tokio", "wire"])]),
            Vec::<String>::new()
        );
    }

    #[test]
    fn refuses_what_an_entry_doesnt_name_and_what_its_crate_doesnt_take() {
        assert_eq!(
            found(&[("gone", &[]), ("settings", &["store"])]),
            [
                "CRATE_DEPS lists gone, which is no workspace member",
                "settings takes tokio, which its CRATE_DEPS entry doesn't name",
                "settings takes wire, which its CRATE_DEPS entry doesn't name",
                "CRATE_DEPS names store for settings, which doesn't take it",
            ]
        );
    }
}
