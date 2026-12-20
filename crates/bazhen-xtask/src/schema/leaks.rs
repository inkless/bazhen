//! Whether a feature only tests turn on can reach a crate the workspace ships. The protocol
//! crates derive their schemas under a `schema` feature, and the daemon builds the parts a
//! layer's tests build it from under a `testing` feature, that only tests turn on, by a
//! dev-dependency; a normal or build dependency that turned one on would build it into every
//! binary, since a whole-workspace `cargo build` unifies features across its members.

use serde_json::Value;

/// A feature only tests may turn on: the crates that may declare it, and the crate it builds in,
/// where it builds one.
pub(crate) struct Guard {
    pub(crate) feature: &'static str,
    pub(crate) declarers: &'static [&'static str],
    pub(crate) builds: Option<&'static str>,
}

/// Schemars, which the protocol crates' schema derives need.
pub(crate) const SCHEMA: Guard = Guard {
    feature: "schema",
    declarers: &["bazhen-protocol", "bazhen-holder-proto"],
    builds: Some("schemars"),
};

/// The daemon's parts for tests, among them a runtime in memory and fake terminals.
pub(crate) const TESTING: Guard = Guard {
    feature: "testing",
    declarers: &["bazhen-daemon"],
    builds: None,
};

const GUARDS: [&Guard; 2] = [&SCHEMA, &TESTING];

/// Every package and feature the shipped build reaches, one per line, as `<name> v<version>` or
/// `<name> feature "<feature>"`: dev edges are left out, being where each guarded feature is
/// turned on.
pub(crate) const TREE: &[&str] = &[
    "cargo",
    "tree",
    "--workspace",
    "-e",
    "normal,build",
    "-e",
    "features",
    "--locked",
    "--prefix",
    "none",
    "--format",
    "{p}",
];

/// The members' manifests as cargo reads them.
pub(crate) const METADATA: &[&str] = &[
    "cargo",
    "metadata",
    "--no-deps",
    "--format-version",
    "1",
    "--locked",
];

/// Each line of what `TREE` printed that is a guarded feature, or the crate one builds in.
pub(crate) fn in_tree(printed: &str) -> Vec<String> {
    let mut found: Vec<String> = printed
        .lines()
        .map(|line| line.trim_end_matches(" (*)"))
        .filter(|line| {
            GUARDS.iter().any(|guard| {
                guard
                    .builds
                    .is_some_and(|built| line.starts_with(&format!("{built} v")))
                    || guard
                        .declarers
                        .iter()
                        .any(|name| *line == format!("{name} feature \"{}\"", guard.feature))
            })
        })
        .map(|line| format!("the shipped build reaches {line}"))
        .collect();
    found.dedup();
    found
}

/// Each way a member's manifest, as `METADATA` printed it, could turn a guarded feature on
/// outside tests: a feature of that name elsewhere, a feature of any member that forwards to one,
/// a declarer's other feature that turns it, or the crate it builds in, on, which a dependency
/// could then name, or a normal or build dependency that names it. A default-features tree misses
/// all but the last, so they are read from the manifests.
pub(crate) fn in_manifests(json: &str) -> Result<Vec<String>, String> {
    let metadata: Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    let packages = metadata
        .get("packages")
        .and_then(Value::as_array)
        .ok_or("no `packages` list")?;
    let mut found = Vec::new();
    for guard in GUARDS {
        for package in packages {
            found.extend(in_manifest(package, guard)?);
        }
    }
    Ok(found)
}

/// What `in_manifests` finds in one member's manifest, of one guard.
fn in_manifest(package: &Value, guard: &Guard) -> Result<Vec<String>, String> {
    let feature = guard.feature;
    let name = package
        .get("name")
        .and_then(Value::as_str)
        .ok_or("a package with no name")?;
    let declarer = guard.declarers.contains(&name);
    let features = package
        .get("features")
        .and_then(Value::as_object)
        .ok_or_else(|| format!("{name}: no `features` object"))?;
    let mut found = Vec::new();
    if features.contains_key(feature) && !declarer {
        found.push(format!(
            "{name} declares a `{feature}` feature, which only {} may",
            guard.declarers.join(" and ")
        ));
    }
    for (own, enables) in features {
        let enables = enables
            .as_array()
            .ok_or_else(|| format!("{name}: feature `{own}` lists nothing"))?;
        let itself = declarer && own == feature;
        for enabled in enables.iter().filter_map(Value::as_str) {
            let aliases = enabled == feature && declarer;
            let builds = guard.builds.is_some_and(|built| names(enabled, built));
            if forwards(enabled, feature) || (!itself && (aliases || builds)) {
                found.push(format!("{name}'s feature `{own}` turns on `{enabled}`"));
            }
        }
    }
    let dependencies = package
        .get("dependencies")
        .and_then(Value::as_array)
        .ok_or_else(|| format!("{name}: no `dependencies` list"))?;
    for dependency in dependencies {
        let kind = dependency.get("kind").and_then(Value::as_str);
        let named = dependency
            .get("features")
            .and_then(Value::as_array)
            .is_some_and(|f| f.contains(&Value::from(feature)));
        if named && kind != Some("dev") {
            let on = dependency
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or_default();
            found.push(format!(
                "{name} turns on {on}'s `{feature}` in a {} dependency",
                kind.unwrap_or("normal")
            ));
        }
    }
    Ok(found)
}

/// Whether a feature's entry turns `built` on: as the optional dependency, by its implicit
/// feature, or by one of its own features.
fn names(enabled: &str, built: &str) -> bool {
    let crate_name = enabled.split_once('/').map_or(enabled, |(name, _)| name);
    let crate_name = crate_name.strip_prefix("dep:").unwrap_or(crate_name);
    crate_name.trim_end_matches('?') == built
}

/// Whether a feature's entry turns on another crate's `feature`: `<crate>/<feature>` or
/// `<crate>?/<feature>`.
fn forwards(enabled: &str, feature: &str) -> bool {
    enabled
        .split_once('/')
        .is_some_and(|(_, forwarded)| forwarded == feature)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn member(name: &str, features: &Value, dependencies: &Value) -> Value {
        json!({ "name": name, "features": features, "dependencies": dependencies })
    }

    fn clean() -> Vec<Value> {
        vec![
            member(
                "bazhen-protocol",
                &json!({ "schema": ["dep:schemars"] }),
                &json!([
                    { "name": "schemars", "kind": null, "features": [] },
                    { "name": "bazhen-protocol", "kind": "dev", "features": ["schema"] },
                ]),
            ),
            member(
                "bazhen",
                &json!({}),
                &json!([{ "name": "bazhen-protocol", "kind": null, "features": [] }]),
            ),
            member(
                "bazhen-daemon",
                &json!({ "default": [], "testing": ["tokio/test-util"] }),
                &json!([
                    { "name": "tokio", "kind": null, "features": [] },
                    { "name": "bazhen-daemon", "kind": "dev", "features": ["testing"] },
                ]),
            ),
            member(
                "bazhen-work",
                &json!({}),
                &json!([
                    { "name": "bazhen-daemon", "kind": null, "features": [] },
                    { "name": "bazhen-daemon", "kind": "dev", "features": ["testing"] },
                ]),
            ),
        ]
    }

    fn found(packages: &[Value]) -> Vec<String> {
        in_manifests(&json!({ "packages": packages }).to_string()).unwrap()
    }

    #[test]
    fn finds_schemars_in_the_shipped_tree_only_by_its_own_name() {
        let tree = "bazhen v0.1.0 (/r/crates/bazhen)\nserde v1.0.229\nschemars_derive v1.2.3\n";
        assert_eq!(in_tree(tree), Vec::<String>::new());
        assert_eq!(
            in_tree(&format!("{tree}schemars v1.2.3\n")),
            vec!["the shipped build reaches schemars v1.2.3".to_owned()]
        );
    }

    #[test]
    fn finds_the_daemons_testing_feature_in_the_shipped_tree() {
        let tree = "bazhen-daemon v0.1.0 (/r/crates/bazhen-daemon)\n\
                    bazhen-daemon feature \"default\"\n\
                    bazhen-daemon-bin v0.1.0 (/r/crates/bazhen-daemon-bin)\n";
        assert_eq!(in_tree(tree), Vec::<String>::new());
        for line in [
            "bazhen-daemon feature \"testing\"",
            "bazhen-daemon feature \"testing\" (*)",
        ] {
            assert_eq!(
                in_tree(&format!("{tree}{line}\n")),
                vec!["the shipped build reaches bazhen-daemon feature \"testing\"".to_owned()]
            );
        }
    }

    #[test]
    fn finds_a_normal_or_build_dependency_that_turns_the_daemons_testing_on() {
        for kind in [Value::Null, json!("build")] {
            let mut packages = clean();
            packages.push(member(
                "bazhen-daemon-bin",
                &json!({}),
                &json!([{ "name": "bazhen-daemon", "kind": kind, "features": ["testing"] }]),
            ));
            let kind = kind.as_str().unwrap_or("normal").to_owned();
            assert_eq!(
                found(&packages),
                vec![format!(
                    "bazhen-daemon-bin turns on bazhen-daemon's `testing` in a {kind} dependency"
                )]
            );
        }
    }

    #[test]
    fn finds_a_feature_that_forwards_to_the_daemons_testing() {
        let mut packages = clean();
        packages.push(member(
            "bazhen-work",
            &json!({ "x": ["bazhen-daemon/testing"] }),
            &json!([]),
        ));
        assert_eq!(
            found(&packages),
            vec!["bazhen-work's feature `x` turns on `bazhen-daemon/testing`".to_owned()]
        );
    }

    #[test]
    fn passes_the_protocol_crates_turning_schema_on_for_their_own_tests() {
        assert_eq!(found(&clean()), Vec::<String>::new());
    }

    #[test]
    fn finds_a_feature_of_any_member_that_forwards_to_schema() {
        for forward in ["bazhen-protocol/schema", "bazhen-protocol?/schema"] {
            let mut packages = clean();
            packages.push(member("bazhen-cli", &json!({ "x": [forward] }), &json!([])));
            assert_eq!(
                found(&packages),
                vec![format!("bazhen-cli's feature `x` turns on `{forward}`")]
            );
        }
    }

    #[test]
    fn finds_a_normal_or_build_dependency_that_turns_schema_on() {
        for kind in [Value::Null, json!("build")] {
            let mut packages = clean();
            packages.push(member(
                "bazhen-daemon",
                &json!({}),
                &json!([{ "name": "bazhen-protocol", "kind": kind, "features": ["schema"] }]),
            ));
            let kind = kind.as_str().unwrap_or("normal").to_owned();
            assert_eq!(
                found(&packages),
                vec![format!(
                    "bazhen-daemon turns on bazhen-protocol's `schema` in a {kind} dependency"
                )]
            );
        }
    }

    #[test]
    fn finds_a_schema_feature_declared_outside_the_protocol_crates() {
        let mut packages = clean();
        packages.push(member("bazhen-core", &json!({ "schema": [] }), &json!([])));
        assert_eq!(
            found(&packages),
            vec![
                "bazhen-core declares a `schema` feature, which only bazhen-protocol and \
                 bazhen-holder-proto may"
                    .to_owned()
            ]
        );
    }

    #[test]
    fn finds_a_feature_besides_schema_that_turns_it_or_schemars_on() {
        for (declarer, enabled) in [
            (true, "schema"),
            (true, "dep:schemars"),
            (true, "schemars"),
            (true, "schemars/derive"),
            (false, "dep:schemars"),
            (false, "schemars?/preserve_order"),
        ] {
            let mut packages = clean();
            let name = if declarer {
                "bazhen-holder-proto"
            } else {
                "bazhen-cli"
            };
            packages.push(member(name, &json!({ "x": [enabled] }), &json!([])));
            assert_eq!(
                found(&packages),
                vec![format!("{name}'s feature `x` turns on `{enabled}`")],
                "{name}: {enabled}"
            );
        }
        let mut packages = clean();
        packages.push(member(
            "bazhen-cli",
            &json!({ "schema-ish": ["serde"] }),
            &json!([]),
        ));
        assert_eq!(found(&packages), Vec::<String>::new());
    }

    #[test]
    fn refuses_metadata_it_cannot_read() {
        assert!(in_manifests("{").is_err());
        assert!(in_manifests("{}").is_err());
        assert!(in_manifests(&json!({ "packages": [{ "name": "a" }] }).to_string()).is_err());
    }
}
