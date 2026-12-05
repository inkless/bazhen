//! What the workspace's manifests call each crate: the names Rust code may call a workspace crate
//! by, the crates outside the workspace each one depends on, and each crate a manifest takes under
//! another name. The decoder rule follows a path through them, so a name it can't read fails.

use std::collections::BTreeMap;

use toml::{Table, Value};

use crate::finding::Finding;
use crate::manifests::{at, dependency_tables};
use crate::resolver::CrateInfo;
use crate::tree::Tree;

/// How a manifest takes a dependency, every table it appears in at once.
#[derive(Debug, Clone, Copy, Default)]
struct Taken {
    /// By a path, so maybe a workspace crate under a name nothing else gives it.
    path: bool,
    /// From the workspace's table, which says how.
    workspace: bool,
    /// By an entry whose `package` can't be read.
    unreadable: bool,
}

impl Taken {
    fn merge(&mut self, other: Self) {
        self.path |= other.path;
        self.workspace |= other.workspace;
        self.unreadable |= other.unreadable;
    }

    /// Whether it is surely a crate from outside the workspace, `workspace` the root's entry.
    fn outside(self, workspace: Option<Self>) -> bool {
        !self.path
            && !self.unreadable
            && (!self.workspace || workspace.is_some_and(|w| w.outside(None)))
    }
}

/// What one manifest names.
#[derive(Debug, Default)]
struct Manifest {
    /// `package.name`, when it is a plain string.
    name: Option<String>,
    /// Each dependency taken under another name, as `(name, package)`.
    renames: Vec<(String, String)>,
    /// Each dependency, by its name with `-` as `_`.
    deps: BTreeMap<String, Taken>,
}

/// The workspace's manifests, every `Cargo.toml` in the tree, as the decoder rule reads them.
#[derive(Debug, Default)]
pub struct Manifests {
    by_path: BTreeMap<String, Manifest>,
    /// Each name a manifest gives that can't be read as a plain string.
    pub failures: Vec<Finding>,
    /// Whether every manifest was read whole: none that isn't TOML, and no name it can't read.
    pub readable: bool,
}

impl Manifests {
    pub fn read(tree: &dyn Tree) -> Self {
        let mut out = Self {
            readable: true,
            ..Self::default()
        };
        for path in tree
            .paths()
            .iter()
            .filter(|p| *p == "Cargo.toml" || p.ends_with("/Cargo.toml"))
        {
            let table = tree
                .read(path)
                .ok()
                .and_then(|bytes| String::from_utf8(bytes).ok())
                .and_then(|text| text.parse::<Table>().ok());
            // One that isn't TOML is manifests.rs's finding, or the misplaced manifest's.
            let Some(table) = table else {
                out.readable = false;
                continue;
            };
            let manifest = out.manifest(path, &table);
            out.by_path.insert(path.clone(), manifest);
        }
        out
    }

    fn manifest(&mut self, path: &str, table: &Table) -> Manifest {
        let mut out = Manifest::default();
        match at(table, &["package", "name"]) {
            Some(Value::String(name)) => out.name = Some(name.clone()),
            Some(_) => self.unreadable(path, "package.name"),
            None => {}
        }
        let mut tables = dependency_tables(table);
        if let Some(deps) = at(table, &["workspace", "dependencies"]).and_then(Value::as_table) {
            tables.push(("workspace.dependencies".to_owned(), deps));
        }
        for (header, deps) in tables {
            for (key, value) in deps {
                let mut taken = Taken::default();
                if let Some(entry) = value.as_table() {
                    match entry.get("package") {
                        Some(Value::String(package)) => {
                            out.renames.push((key.clone(), package.clone()));
                        }
                        Some(_) => {
                            taken.unreadable = true;
                            self.unreadable(path, &format!("{header}.{key}.package"));
                        }
                        None => {}
                    }
                    taken.path = entry.contains_key("path");
                    taken.workspace = entry.get("workspace") == Some(&Value::Boolean(true));
                }
                out.deps
                    .entry(key.replace('-', "_"))
                    .or_default()
                    .merge(taken);
            }
        }
        out
    }

    fn unreadable(&mut self, path: &str, key: &str) {
        self.readable = false;
        self.failures.push(Finding::new(
            "cargo-manifests.unread-name",
            path,
            format!(
                "can't read `{key}` for a package's name, so the decoder rule can't tell which \
                 crate it names: write it as a plain string (`package = \"name\"`)."
            ),
        ));
    }

    /// Each crate of `dirs` (`crates/<dir>`): the names code calls it by, its package's name with
    /// `-` as `_` and each name a manifest takes it under, and the crates outside the workspace it
    /// depends on, directly or through the workspace's table. A path dependency may be a crate of
    /// the workspace under a name nothing else gives it, so it is never taken for one outside.
    pub fn crates(&self, dirs: &[String]) -> Vec<CrateInfo> {
        let mut by_package: BTreeMap<String, &str> = BTreeMap::new();
        for dir in dirs {
            let name = self
                .by_path
                .get(&format!("{dir}/Cargo.toml"))
                .and_then(|m| m.name.clone())
                .unwrap_or_else(|| dir.strip_prefix("crates/").unwrap_or(dir).to_owned());
            by_package.insert(name, dir);
        }
        let mut idents: BTreeMap<&str, Vec<String>> = by_package
            .iter()
            .map(|(name, dir)| (*dir, vec![name.replace('-', "_")]))
            .collect();
        for manifest in self.by_path.values() {
            for (key, package) in &manifest.renames {
                if let Some(dir) = by_package.get(package)
                    && let Some(names) = idents.get_mut(dir)
                {
                    names.push(key.replace('-', "_"));
                }
            }
        }
        let workspace = self.by_path.get("Cargo.toml").map(|m| &m.deps);
        dirs.iter()
            .map(|dir| CrateInfo {
                dir: dir.clone(),
                idents: idents.get(dir.as_str()).cloned().unwrap_or_default(),
                deps: self
                    .by_path
                    .get(&format!("{dir}/Cargo.toml"))
                    .map_or_default(|m| {
                        m.deps
                            .iter()
                            .filter(|(name, taken)| {
                                taken.outside(workspace.and_then(|w| w.get(*name)).copied())
                            })
                            .map(|(name, _)| name.clone())
                            .collect()
                    }),
            })
            .collect()
    }

    /// The manifest that takes a crate under another name, by each of its two names with `-` as
    /// `_`: the name taken under and the package's.
    pub fn renamed(&self) -> BTreeMap<String, &str> {
        let mut out = BTreeMap::new();
        for (path, manifest) in &self.by_path {
            for (key, package) in &manifest.renames {
                for name in [key, package] {
                    out.insert(name.replace('-', "_"), path.as_str());
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::MemTree;

    fn read(files: &[(&str, &str)]) -> Manifests {
        let mut tree = MemTree::default();
        for (path, text) in files {
            tree.insert(path, *text);
        }
        Manifests::read(&tree)
    }

    fn shown(findings: &[Finding]) -> Vec<String> {
        findings.iter().map(ToString::to_string).collect()
    }

    #[test]
    fn names_each_crate_by_its_package_and_each_name_a_manifest_takes_it_under() {
        let manifests = read(&[
            (
                "Cargo.toml",
                "[workspace.dependencies]\nbazhen-proto = { path = \"crates/proto\" }\n\
                 serde = \"1\"\nlocal = { path = \"x\" }\n",
            ),
            (
                "crates/proto/Cargo.toml",
                "[package]\nname = \"bazhen-proto\"\n[dependencies]\nserde = { workspace = true }\n\
                 local = { workspace = true }\nthiserror = \"2\"\n",
            ),
            (
                "crates/user/Cargo.toml",
                "[dependencies]\nwire = { package = \"bazhen-proto\", path = \"../proto\" }\n\
                 [target.'cfg(unix)'.dev-dependencies.my-bytes]\npackage = \"bytes\"\n\
                 version = \"1\"\n",
            ),
        ]);
        assert!(manifests.readable);
        let crates = manifests.crates(&["crates/proto".to_owned(), "crates/user".to_owned()]);
        let got: Vec<(&str, &[String], &[String])> = crates
            .iter()
            .map(|c| (c.dir.as_str(), c.idents.as_slice(), c.deps.as_slice()))
            .collect();
        let s = |v: &[&str]| v.iter().map(|x| (*x).to_owned()).collect::<Vec<_>>();
        assert_eq!(
            got,
            [
                (
                    "crates/proto",
                    s(&["bazhen_proto", "wire"]).as_slice(),
                    s(&["serde", "thiserror"]).as_slice()
                ),
                (
                    "crates/user",
                    s(&["user"]).as_slice(),
                    s(&["my_bytes"]).as_slice()
                ),
            ]
        );
        let by_name = manifests.renamed();
        let renamed: Vec<(&str, &str)> = by_name.iter().map(|(k, v)| (k.as_str(), *v)).collect();
        assert_eq!(
            renamed,
            [
                ("bazhen_proto", "crates/user/Cargo.toml"),
                ("bytes", "crates/user/Cargo.toml"),
                ("my_bytes", "crates/user/Cargo.toml"),
                ("wire", "crates/user/Cargo.toml"),
            ]
        );
    }

    #[test]
    fn fails_a_name_it_cant_read_and_a_manifest_that_isnt_toml() {
        let manifests = read(&[
            (
                "crates/a/Cargo.toml",
                "[package]\nname = 1\n[dependencies]\nq = { package = [\"x\"] }\n",
            ),
            ("crates/b/Cargo.toml", "[package]\nname = \"b\"\n"),
        ]);
        assert!(!manifests.readable);
        assert_eq!(
            shown(&manifests.failures),
            [
                "crates/a/Cargo.toml: can't read `package.name` for a package's name, so the \
                 decoder rule can't tell which crate it names: write it as a plain string \
                 (`package = \"name\"`).",
                "crates/a/Cargo.toml: can't read `dependencies.q.package` for a package's name, \
                 so the decoder rule can't tell which crate it names: write it as a plain string \
                 (`package = \"name\"`).",
            ]
        );
        let crates = manifests.crates(&["crates/a".to_owned()]);
        assert_eq!(
            crates.first().map(|c| c.deps.len()),
            Some(0),
            "q is unreadable"
        );
        let broken = read(&[("crates/a/Cargo.toml", "[package\n")]);
        assert!(!broken.readable);
        assert!(broken.failures.is_empty(), "manifests.rs reports it");
        assert!(read(&[("crates/a/Cargo.toml", "")]).readable);
    }
}
