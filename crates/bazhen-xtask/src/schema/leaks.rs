//! Whether a feature only tests turn on can reach a crate the workspace ships. The protocol
//! crates, and the work layer for its views, derive their schemas under a `schema` feature, and the daemon builds the parts a
//! layer's tests build it from under a `testing` feature, that only tests turn on, by a
//! dev-dependency; a normal or build dependency that turned one on would build it into every
//! binary, since a whole-workspace `cargo build` unifies features across its members.

use serde_json::Value;

/// A feature only tests may turn on: the crates that may declare it, the crate it builds in,
/// where it builds one, and a crate's feature it turns on that only tests may either, where it
/// turns one on.
pub(crate) struct Guard {
    pub(crate) feature: &'static str,
    pub(crate) declarers: &'static [&'static str],
    pub(crate) builds: Option<&'static str>,
    pub(crate) turns_on: Option<(&'static str, &'static str)>,
}

/// Schemars, which the schema derives of the protocol crates and of the work layer's views need.
pub(crate) const SCHEMA: Guard = Guard {
    feature: "schema",
    declarers: &["bazhen-protocol", "bazhen-holder-proto", "bazhen-work"],
    builds: Some("schemars"),
    turns_on: None,
};

/// The daemon's parts for tests, among them a runtime in memory and fake terminals, and tokio's
/// `test-util`, which pauses its clock, that they lean on; and the parts of its settings, its store,
/// its terminals and who may reach it that the tests of the crates above build them from, and a source
/// of releases on this computer in GitHub's place. Any feature named `testing` the manifests turn on
/// outside a dev-dependency is refused, a third-party crate's too, as is any forwarding to one: that
/// fails safe, and no crate of the workspace has one.
pub(crate) const TESTING: Guard = Guard {
    feature: "testing",
    declarers: &[
        "bazhen-access",
        "bazhen-agents",
        "bazhen-away",
        "bazhen-channel",
        "bazhen-config",
        "bazhen-daemon",
        "bazhen-install",
        "bazhen-plugins",
        "bazhen-store",
        "bazhen-terminals",
    ],
    builds: None,
    turns_on: Some(("tokio", "test-util")),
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
                    || guard
                        .turns_on
                        .is_some_and(|(on, feature)| *line == format!("{on} feature \"{feature}\""))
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
    let dependencies = package
        .get("dependencies")
        .and_then(Value::as_array)
        .ok_or_else(|| format!("{name}: no `dependencies` list"))?;
    let renamed: Vec<(&str, &str)> = dependencies
        .iter()
        .filter_map(|d| Some((d.get("rename")?.as_str()?, d.get("name")?.as_str()?)))
        .collect();
    let mut found = Vec::new();
    if features.contains_key(feature) && !declarer {
        let declarers = match guard.declarers {
            [rest @ .., last] if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
            all => all.join(""),
        };
        found.push(format!(
            "{name} declares a `{feature}` feature, which only {declarers} may"
        ));
    }
    for (own, enables) in features {
        let enables = enables
            .as_array()
            .ok_or_else(|| format!("{name}: feature `{own}` lists nothing"))?;
        let itself = declarer && own == feature;
        for enabled in enables.iter().filter_map(Value::as_str) {
            let aliases = enabled == feature && declarer;
            let builds = guard
                .builds
                .is_some_and(|built| names(enabled, built, &renamed));
            let turns_on = guard.turns_on.is_some_and(|(on, feature)| {
                names(enabled, on, &renamed) && forwards(enabled, feature)
            });
            if forwards(enabled, feature) || (!itself && (aliases || builds || turns_on)) {
                found.push(format!("{name}'s feature `{own}` turns on `{enabled}`"));
            }
        }
    }
    for dependency in dependencies {
        let kind = dependency.get("kind").and_then(Value::as_str);
        if kind == Some("dev") {
            continue;
        }
        let on = dependency
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let names_feature = |wanted: &str| {
            dependency
                .get("features")
                .and_then(Value::as_array)
                .is_some_and(|f| f.contains(&Value::from(wanted)))
        };
        let tests_only = [Some(feature)].into_iter().chain([guard
            .turns_on
            .and_then(|(crate_name, wanted)| (crate_name == on).then_some(wanted))]);
        for named in tests_only.flatten().filter(|wanted| names_feature(wanted)) {
            found.push(format!(
                "{name} turns on {on}'s `{named}` in a {} dependency",
                kind.unwrap_or("normal")
            ));
        }
    }
    Ok(found)
}

/// Whether a feature's entry turns `built` on: as the optional dependency, by its implicit
/// feature, or by one of its own features, under its own name or one a dependency in `renamed`
/// gives it, each as the name it is used by and the package's.
fn names(enabled: &str, built: &str, renamed: &[(&str, &str)]) -> bool {
    let used = enabled.split_once('/').map_or(enabled, |(name, _)| name);
    let used = used
        .strip_prefix("dep:")
        .unwrap_or(used)
        .trim_end_matches('?');
    let package = renamed
        .iter()
        .find(|(rename, _)| *rename == used)
        .map_or(used, |(_, package)| package);
    package == built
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
                    { "name": "tokio", "kind": "dev", "features": ["test-util"] },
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
    fn finds_the_settings_testing_feature_wherever_a_shipped_build_would_get_it() {
        let mut packages = clean();
        packages.push(member(
            "bazhen-config",
            &json!({ "testing": [] }),
            &json!([{ "name": "bazhen-config", "kind": "dev", "features": ["testing"] }]),
        ));
        assert_eq!(found(&packages), Vec::<String>::new());
        packages.push(member(
            "bazhen-daemon",
            &json!({ "testing": ["bazhen-config/testing"] }),
            &json!([{ "name": "bazhen-config", "kind": null, "features": ["testing"] }]),
        ));
        let tree = "bazhen-config v0.1.0 (/r/crates/bazhen-config)\n\
                    bazhen-config feature \"testing\"\n";
        assert_eq!(
            [found(&packages), in_tree(tree)].concat(),
            [
                "bazhen-daemon's feature `testing` turns on `bazhen-config/testing`",
                "bazhen-daemon turns on bazhen-config's `testing` in a normal dependency",
                "the shipped build reaches bazhen-config feature \"testing\"",
            ]
        );
    }

    #[test]
    fn finds_the_testing_feature_of_each_crate_below_the_daemon_wherever_a_shipped_build_would_get_it()
     {
        for name in [
            "bazhen-access",
            "bazhen-agents",
            "bazhen-away",
            "bazhen-channel",
            "bazhen-install",
            "bazhen-plugins",
            "bazhen-store",
            "bazhen-terminals",
        ] {
            let mut packages = clean();
            packages.push(member(
                name,
                &json!({ "testing": [] }),
                &json!([{ "name": name, "kind": "dev", "features": ["testing"] }]),
            ));
            assert_eq!(found(&packages), Vec::<String>::new(), "{name}");
            packages.push(member(
                "bazhen-daemon",
                &json!({ "testing": [format!("{name}/testing")] }),
                &json!([{ "name": name, "kind": null, "features": ["testing"] }]),
            ));
            let tree = format!("{name} v0.1.0 (/r/crates/{name})\n{name} feature \"testing\"\n");
            assert_eq!(
                [found(&packages), in_tree(&tree)].concat(),
                [
                    format!("bazhen-daemon's feature `testing` turns on `{name}/testing`"),
                    format!("bazhen-daemon turns on {name}'s `testing` in a normal dependency"),
                    format!("the shipped build reaches {name} feature \"testing\""),
                ]
            );
        }
    }

    #[test]
    fn finds_tokios_test_util_in_the_shipped_tree() {
        let tree = "tokio v1.0.0\ntokio feature \"default\"\n";
        assert_eq!(in_tree(tree), Vec::<String>::new());
        assert_eq!(
            in_tree(&format!("{tree}tokio feature \"test-util\"\n")),
            vec!["the shipped build reaches tokio feature \"test-util\"".to_owned()]
        );
    }

    #[test]
    fn finds_tokios_test_util_turned_on_outside_the_daemons_testing() {
        for kind in [Value::Null, json!("build")] {
            let mut packages = clean();
            packages.push(member(
                "bazhen-daemon-bin",
                &json!({}),
                &json!([{ "name": "tokio", "kind": kind, "features": ["rt", "test-util"] }]),
            ));
            let kind = kind.as_str().unwrap_or("normal").to_owned();
            assert_eq!(
                found(&packages),
                vec![format!(
                    "bazhen-daemon-bin turns on tokio's `test-util` in a {kind} dependency"
                )]
            );
        }
        for (name, enabled) in [
            ("bazhen-work", "tokio/test-util"),
            ("bazhen-daemon", "tokio?/test-util"),
        ] {
            let mut packages = clean();
            packages.push(member(name, &json!({ "x": [enabled] }), &json!([])));
            assert_eq!(
                found(&packages),
                vec![format!("{name}'s feature `x` turns on `{enabled}`")]
            );
        }
    }

    #[test]
    fn finds_tokios_test_util_turned_on_under_a_name_a_dependency_gives_it() {
        let mut packages = clean();
        packages.push(member(
            "bazhen-work",
            &json!({ "x": ["tk/test-util"], "y": ["tk/rt"] }),
            &json!([{ "name": "tokio", "rename": "tk", "kind": null, "features": [] }]),
        ));
        assert_eq!(
            found(&packages),
            vec!["bazhen-work's feature `x` turns on `tk/test-util`".to_owned()]
        );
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
    fn finds_a_schema_feature_declared_outside_the_crates_that_publish_a_schema() {
        let mut packages = clean();
        packages.push(member("bazhen-core", &json!({ "schema": [] }), &json!([])));
        assert_eq!(
            found(&packages),
            vec![
                "bazhen-core declares a `schema` feature, which only bazhen-protocol, \
                 bazhen-holder-proto and bazhen-work may"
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
