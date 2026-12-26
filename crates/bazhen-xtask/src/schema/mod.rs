//! `cargo xtask schema`: the protocol's JSON Schema, as the Rust crates emit it, published one file
//! a message into `packages/protocol/schema/` (`files`), with the list of them the Rust crates hash
//! into the protocol id; the zod and the constants written from it into
//! `packages/protocol/src/gen/`, where the web reads them; and the schema itself, with the planted corpus (`corpus`) and the daemon edge's
//! verdict on each case, into `target/protocol-shadow/`; and the fixtures the Rust crates write
//! for other speakers of the holder protocol and readers of preset files, and the widths the web
//! client measures with (`fixtures`). The work
//! layer's views are published with the protocol's messages, from its own example. With
//! `--check` it writes nothing into the tree: it fails where a committed file isn't what it would
//! write, and where the edge's verdict isn't the protocol's, and it holds schemars to the crates'
//! own tests (`leaks`).

mod corpus;
mod coverage;
mod files;
mod fixtures;
mod leaks;
mod zod;

pub(crate) use corpus::KNOWN_MISMATCHES;
pub(crate) use fixtures::FROZEN_HOLDER_FIXTURES;

use std::collections::BTreeSet;
use std::io::Write;

use crate::cli::Exit;
use crate::gate::{self, Env, Host, Places};
use bazhen_rails::cargo_config;

/// The example that prints the schema, as cargo runs it.
const EMIT: &[&str] = &[
    "cargo",
    "run",
    "--quiet",
    "--locked",
    "-p",
    "bazhen-protocol",
    "--example",
    "emit_schema",
];

/// The example that prints the schema of the work layer's views, as cargo runs it.
const EMIT_WORK: &[&str] = &[
    "cargo",
    "run",
    "--quiet",
    "--locked",
    "-p",
    "bazhen-work",
    "--example",
    "emit_work_schema",
];

/// The cases' file, which the example reads for `verdicts`, under `SHADOW`.
const CASES: &str = "corpus/cases.json";

/// The protocol's published files, one a message, which only `cargo xtask schema` writes.
const PROTOCOL_SCHEMAS: &str = "packages/protocol/schema";

/// The published files git tracks, which are the ones that count as committed: one left unstaged
/// would pass here and fail in CI.
const TRACKED: &[&str] = &[
    "git",
    "ls-files",
    "--",
    ":(glob)packages/protocol/schema/*.json",
];

/// The files there git doesn't track, ignored ones too: the web hashes every file in the folder into
/// the protocol id, and the Rust crates only the published ones, so one left over would split them.
const UNTRACKED: &[&str] = &[
    "git",
    "ls-files",
    "--others",
    "--",
    ":(glob)packages/protocol/schema/*.json",
];

/// The list of the published files the Rust crates hash into the protocol id.
const RUST_FILES: &str = "crates/bazhen-protocol/src/id/files.rs";

/// The protocol's fixtures, one file a message.
const FIXTURES: &str = "packages/protocol/fixtures/api";

/// The work layer's views' fixtures, one file a message.
const WORK_FIXTURES: &str = "packages/protocol/fixtures/work";

/// Where the output goes, under the repository's root.
const SHADOW: &str = "target/protocol-shadow";

/// The checks the schema names, written by hand.
const CHECKS: &str = "packages/protocol/src/checks.ts";

/// The zod written from the schema, committed.
const GENERATED: &str = "packages/protocol/src/gen/protocol.ts";

/// The protocol's constants, as a TypeScript build reads them, committed.
const CONSTANTS: &str = "packages/protocol/src/gen/constants.ts";

/// `CHECKS` as `GENERATED` imports it.
const CHECKS_FROM_GENERATED: &str = "../checks.ts";

/// Publishes the schema into `PROTOCOL_SCHEMAS` with the list of its files, writes the zod into
/// `GENERATED`, the constants into `CONSTANTS`, and the schema and the corpus into `SHADOW`; with
/// `pinned`, the fixtures too, each older holder version's held to its pin there. With `check` it
/// holds the committed files to what it would write instead, the corpus to the edge's verdicts but
/// for `known`, and schemars to the crates' tests.
pub(crate) fn run(
    check: bool,
    known: corpus::Known<'_>,
    pinned: Option<&[(&str, &str)]>,
    env: Env,
    places: &Places,
    host: &mut impl Host,
    err: &mut impl Write,
) -> Exit {
    let env = gate::gate_env(env);
    let configs = cargo_config::outside_configs(&places.root, &places.cargo_home);
    let read: cargo_config::Read<'_> = &|path| host.read(path);
    let mut problems = cargo_config::config_failures(&configs, read);
    problems.extend(cargo_config::shadow_failure(&places.root, read));
    if !problems.is_empty() {
        let _ = writeln!(err, "{}", problems.join("\n"));
        return Exit::Failed;
    }
    let mut schemas = None;
    let mut messages = None;
    let mut work = Vec::new();
    let printed = match host.output(EMIT, &env) {
        Ok(Some(printed)) => with_layers(&printed, &env, host).map(|(merged, layered)| {
            work = layered;
            Some(merged)
        }),
        Ok(None) => Ok(None),
        Err(error) => Err(format!("cargo: {error}")),
    };
    match printed {
        Ok(Some(printed)) => {
            let document: Option<serde_json::Value> = serde_json::from_str(&printed).ok();
            schemas = document.as_ref().and_then(|d| files::published(d).ok());
            messages = document.as_ref().map(coverage::messages);
            problems.extend(write_schema(&printed, check, &env, places, host));
            if problems.is_empty() {
                problems.extend(write_corpus(
                    &printed,
                    check.then_some(known),
                    &env,
                    places,
                    host,
                ));
            }
        }
        Ok(None) => problems
            .push("the schema's example failed: `cargo run --example emit_schema`".to_owned()),
        Err(problem) => problems.push(problem),
    }
    if let Some(pinned) = pinned {
        let messages = match messages {
            Some(Ok(messages)) => Some(messages),
            Some(Err(problem)) => {
                problems.push(problem);
                None
            }
            None => None,
        };
        let published = schemas.as_ref().zip(messages.as_deref());
        let published = published.map(|(schemas, messages)| coverage::Published {
            schemas,
            messages,
            work: &work,
        });
        problems.extend(fixtures::write(
            check,
            pinned,
            published.as_ref(),
            &env,
            places,
            host,
        ));
    }
    if check {
        problems.extend(leaked(&env, host));
    }
    if problems.is_empty() {
        return Exit::Done;
    }
    let _ = writeln!(err, "cargo xtask schema:\n  {}", problems.join("\n  "));
    Exit::Failed
}

/// `printed`, the protocol's schema, with the work layer's views' added, as its example prints
/// them: their definitions under `$defs`, and their names after the protocol's under
/// `x-bazhen-messages`; and the names it added there. A name both define is refused, as one would
/// hide the other, and so is one that differs from another only in case, as their files would be
/// one on a filesystem that ignores case, as macOS's does.
fn with_layers(
    printed: &str,
    env: &Env,
    host: &mut impl Host,
) -> Result<(String, Vec<String>), String> {
    let work = match host.output(EMIT_WORK, env) {
        Ok(Some(work)) => work,
        Ok(None) => {
            return Err(
                "the work layer's schema example failed: `cargo run -p bazhen-work --example \
                 emit_work_schema`"
                    .to_owned(),
            );
        }
        Err(error) => return Err(format!("cargo: {error}")),
    };
    let mut document: serde_json::Value = serde_json::from_str(printed)
        .map_err(|error| format!("the schema's example printed no JSON: {error}"))?;
    let work: serde_json::Value = serde_json::from_str(&work)
        .map_err(|error| format!("the work layer's schema example printed no JSON: {error}"))?;
    let (Some(defs), Some(added)) = (
        document
            .get_mut("$defs")
            .and_then(serde_json::Value::as_object_mut),
        work.get("$defs").and_then(serde_json::Value::as_object),
    ) else {
        return Err("a schema's example printed no `$defs`".to_owned());
    };
    for (name, definition) in added {
        let folded = name.to_lowercase();
        if let Some(other) = defs.keys().find(|other| other.to_lowercase() == folded) {
            return Err(if other == name {
                format!(
                    "{name} is defined by both the protocol and the work layer: rename the work \
                     layer's"
                )
            } else {
                format!(
                    "the work layer's {name} differs from {other} only in case, so their files \
                     would be one where case is ignored: rename the work layer's"
                )
            });
        }
        defs.insert(name.clone(), definition.clone());
    }
    let (Some(messages), Some(added)) = (
        document
            .get_mut("x-bazhen-messages")
            .and_then(serde_json::Value::as_array_mut),
        work.get("x-bazhen-messages")
            .and_then(serde_json::Value::as_array),
    ) else {
        return Err("a schema's example lists no `x-bazhen-messages`".to_owned());
    };
    messages.extend(added.iter().cloned());
    let layered = added
        .iter()
        .map(|name| name.as_str().map(str::to_owned))
        .collect::<Option<Vec<_>>>()
        .ok_or("the work layer's `x-bazhen-messages` holds a name that isn't a string")?;
    serde_json::to_string_pretty(&document)
        .map(|text| (text + "\n", layered))
        .map_err(|error| error.to_string())
}

/// Writes the schema `printed` holds, the files it publishes with their list, and the zod and the
/// constants written from it; with `check`, holds the committed files to them in place of writing
/// them.
fn write_schema(
    printed: &str,
    check: bool,
    env: &Env,
    places: &Places,
    host: &mut impl Host,
) -> Vec<String> {
    let document: serde_json::Value = match serde_json::from_str(printed) {
        Ok(document) => document,
        Err(error) => return vec![format!("the schema's example printed no JSON: {error}")],
    };
    let source = match zod::generate(&document, CHECKS_FROM_GENERATED) {
        Ok(source) => source,
        Err(problems) => return problems,
    };
    let published = match files::published(&document) {
        Ok(published) => published,
        Err(problems) => return problems,
    };
    let constants = match files::typescript_constants(&document) {
        Ok(constants) => constants,
        Err(problems) => return problems,
    };
    let mut list = |argv: &[&str]| match host.output(argv, env) {
        Ok(Some(listed)) => Ok(listed.lines().map(str::to_owned).collect()),
        Ok(None) => Err(vec![format!("`{}` failed", argv.join(" "))]),
        Err(error) => Err(vec![format!("git: {error}")]),
    };
    let (tracked, untracked): (BTreeSet<String>, BTreeSet<String>) =
        match list(TRACKED).and_then(|tracked| Ok((tracked, list(UNTRACKED)?))) {
            Ok(listed) => listed,
            Err(problems) => return problems,
        };
    let mut problems = match host.read(&places.root.join(CHECKS)) {
        Ok(text) => unmatched_checks(&source.checks, text.as_deref()),
        Err(error) => vec![format!("{CHECKS}: {error}")],
    };
    let mut outputs: Vec<(String, String)> = published
        .iter()
        .map(|(name, text)| (format!("{PROTOCOL_SCHEMAS}/{name}"), text.clone()))
        .collect();
    let unwritten = |path: &&String| !outputs.iter().any(|(written, _)| written == *path);
    let stale: Vec<&String> = tracked.iter().filter(unwritten).collect();
    problems.extend(untracked.iter().filter(unwritten).map(|path| {
        format!(
            "{path}: git doesn't track it and no message has it: delete it or move it, as every \
             file there counts toward the protocol id"
        )
    }));
    outputs.push((RUST_FILES.to_owned(), files::rust_files(published.keys())));
    outputs.push((GENERATED.to_owned(), source.text));
    outputs.push((CONSTANTS.to_owned(), constants));
    if check {
        for (path, text) in &outputs {
            let unstaged = path.starts_with(PROTOCOL_SCHEMAS) && !tracked.contains(path);
            match host.read(&places.root.join(path)) {
                Ok(Some(committed)) if committed == *text && !unstaged => {}
                Ok(_) => problems.push(format!(
                    "{path} isn't what the Rust protocol writes: run `cargo xtask schema`, and \
                     commit what it writes"
                )),
                Err(error) => problems.push(format!("{path}: {error}")),
            }
        }
        problems.extend(stale.iter().map(|path| {
            format!("{path} is a file the Rust protocol no longer writes: run `cargo xtask schema`")
        }));
        outputs.clear();
    }
    outputs.push((format!("{SHADOW}/schema.json"), printed.to_owned()));
    for (path, text) in &outputs {
        if let Err(error) = host.write(&places.root.join(path), text) {
            problems.push(format!("{path}: {error}"));
        }
    }
    if !check {
        for path in stale {
            let removed = if is_published_file(path) {
                host.remove(&places.root.join(path))
                    .map_err(|error| error.to_string())
            } else {
                Err("isn't a JSON file in the published folder, so stays".to_owned())
            };
            if let Err(why) = removed {
                problems.push(format!("{path}: {why}"));
            }
        }
    }
    problems
}

/// Whether `path`, from the repository's root, is a JSON file directly in `PROTOCOL_SCHEMAS`: the
/// only files `cargo xtask schema` removes.
fn is_published_file(path: &str) -> bool {
    path.strip_prefix(PROTOCOL_SCHEMAS)
        .and_then(|rest| rest.strip_prefix('/'))
        .and_then(|name| name.strip_suffix(".json"))
        .is_some_and(|stem| !stem.is_empty() && !stem.contains(['/', '\\', '.']))
}

/// Plants the corpus from the schema `printed` holds, has the example judge each case as the
/// daemon's edge does, and writes both. With `known`, each disagreement outside it is a problem,
/// and each entry of it the edge now agrees with.
fn write_corpus(
    printed: &str,
    known: Option<corpus::Known<'_>>,
    env: &Env,
    places: &Places,
    host: &mut impl Host,
) -> Vec<String> {
    let Some(defs) = serde_json::from_str::<serde_json::Value>(printed)
        .ok()
        .and_then(|document| document.get("$defs").and_then(|d| d.as_object()).cloned())
    else {
        return vec!["the schema's example printed no `$defs`".to_owned()];
    };
    let text = |dir: &str, name: &str| {
        let path = places.root.join(dir).join(format!("{name}.json"));
        host.read(&path).ok().flatten()
    };
    let read =
        |name: &str| text(PROTOCOL_SCHEMAS, name).and_then(|text| serde_json::from_str(&text).ok());
    let fixture = |name: &str| text(FIXTURES, name).or_else(|| text(WORK_FIXTURES, name));
    let cases = match corpus::plant(&defs, &read, &fixture) {
        Ok(cases) => cases,
        Err(problems) => return problems,
    };
    let listed: Vec<serde_json::Value> = cases.iter().map(corpus::Case::to_json).collect();
    let shadow = places.root.join(SHADOW);
    let cases_at = shadow.join(CASES);
    if let Err(error) = host.write(
        &cases_at,
        &serde_json::Value::from(listed.clone()).to_string(),
    ) {
        return vec![format!("{}: {error}", cases_at.display())];
    }
    let Some(cases_path) = cases_at.to_str() else {
        return vec![format!("{} isn't UTF-8", cases_at.display())];
    };
    let judge: Vec<&str> = EMIT
        .iter()
        .copied()
        .chain(["--", "verdicts", cases_path])
        .collect();
    let verdicts = match host.output(&judge, env) {
        Ok(Some(printed)) => match serde_json::from_str::<Vec<serde_json::Value>>(&printed) {
            Ok(verdicts) => verdicts,
            Err(error) => return vec![format!("the example's verdicts aren't JSON: {error}")],
        },
        Ok(None) => return vec!["the example failed to judge the corpus".to_owned()],
        Err(error) => return vec![format!("cargo: {error}")],
    };
    if verdicts.len() != cases.len() {
        return vec![format!(
            "the example judged {} of {} cases",
            verdicts.len(),
            cases.len()
        )];
    }
    let judged: Vec<serde_json::Value> = listed
        .into_iter()
        .zip(&verdicts)
        .map(|(mut case, verdict)| {
            if let Some(case) = case.as_object_mut() {
                case.insert("edge".to_owned(), verdict.clone());
            }
            case
        })
        .collect();
    let mut problems = known.map_or_else(Vec::new, |known| {
        corpus::mismatched(&cases, &verdicts, known)
    });
    let written = shadow.join("corpus.json");
    let text = serde_json::to_string_pretty(&judged).unwrap_or_default() + "\n";
    if let Err(error) = host.write(&written, &text) {
        problems.push(format!("{}: {error}", written.display()));
    }
    problems
}

/// Each check the schema names that `checks.ts` doesn't export, and each it exports that no
/// schema names. With no `checks.ts`, every check named.
fn unmatched_checks(named: &BTreeSet<String>, checks: Option<&str>) -> Vec<String> {
    let exported = checks.map_or_default(exports);
    let missing = named
        .difference(&exported)
        .map(|c| format!("the schema names the check `{c}`, which {CHECKS} doesn't export"));
    let unused = exported
        .difference(named)
        .map(|c| format!("{CHECKS} exports `{c}`, which no schema names"));
    missing.chain(unused).collect()
}

/// The names a TypeScript module exports as `export function` or `export const`.
fn exports(text: &str) -> BTreeSet<String> {
    text.lines()
        .filter_map(|line| {
            let rest = line
                .strip_prefix("export function ")
                .or_else(|| line.strip_prefix("export const "))?;
            let name: String = rest
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                .collect();
            (!name.is_empty()).then_some(name)
        })
        .collect()
}

/// Each way schemars could reach a shipped crate: in the build's tree, or turned on in a manifest.
fn leaked(env: &Env, host: &mut impl Host) -> Vec<String> {
    let mut found = match host.output(leaks::TREE, env) {
        Ok(Some(printed)) => leaks::in_tree(&printed),
        Ok(None) => {
            vec!["`cargo tree` failed, so the shipped build's crates are unknown".to_owned()]
        }
        Err(error) => vec![format!("cargo: {error}")],
    };
    match host.output(leaks::METADATA, env) {
        Ok(Some(json)) => match leaks::in_manifests(&json) {
            Ok(leaks) => found.extend(leaks),
            Err(why) => found.push(format!("cargo metadata: {why}")),
        },
        Ok(None) => found.push("`cargo metadata` failed, so the manifests are unread".to_owned()),
        Err(error) => found.push(format!("cargo: {error}")),
    }
    found
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::path::{Path, PathBuf};

    use serde_json::json;

    use super::*;
    use crate::gate::{Status, exited};

    /// A host whose commands print what it was given, which reads `files`, and which keeps
    /// what is written. With `judge`, the example's verdicts are `judge`'s on each case written.
    #[derive(Default)]
    struct Fake {
        printed: BTreeMap<String, Option<String>>,
        checks: Option<String>,
        files: BTreeMap<PathBuf, String>,
        judge: Option<fn(&serde_json::Value) -> serde_json::Value>,
        written: BTreeMap<PathBuf, String>,
        removed: Vec<PathBuf>,
        ran: Vec<String>,
    }

    impl Host for Fake {
        fn sandboxed(&self) -> bool {
            false
        }
        fn read(&self, path: &Path) -> Result<Option<String>, String> {
            if path == Path::new("/a/repo").join(CHECKS) {
                return Ok(self.checks.clone());
            }
            Ok(self.files.get(path).cloned())
        }
        fn run(&mut self, _: &[&str], _: &Env, _: bool) -> std::io::Result<Status> {
            Ok(exited(1))
        }
        fn output(&mut self, argv: &[&str], _: &Env) -> std::io::Result<Option<String>> {
            let line = argv.join(" ");
            self.ran.push(line.clone());
            if let (Some(judge), true) = (self.judge, line == judged()) {
                let cases = &self.written[&Path::new("/a/repo").join(SHADOW).join(CASES)];
                let cases: Vec<serde_json::Value> = serde_json::from_str(cases).unwrap();
                return Ok(Some(
                    json!(cases.iter().map(judge).collect::<Vec<_>>()).to_string(),
                ));
            }
            Ok(self.printed.get(&line).cloned().flatten())
        }
        fn write(&mut self, path: &Path, text: &str) -> std::io::Result<()> {
            self.written.insert(path.to_owned(), text.to_owned());
            Ok(())
        }
        fn remove(&mut self, path: &Path) -> std::io::Result<()> {
            self.removed.push(path.to_owned());
            Ok(())
        }
    }

    /// A schema of `defs`, each of them a message.
    fn document(defs: &serde_json::Value) -> serde_json::Value {
        let messages: Vec<&String> = defs
            .as_object()
            .into_iter()
            .flatten()
            .map(|(k, _)| k)
            .collect();
        json!({
            "$defs": defs,
            "x-bazhen-events": {},
            "x-bazhen-messages": messages,
            "x-bazhen-semantics": { "revision": 1 },
        })
    }

    fn schema(defs: &serde_json::Value) -> String {
        document(defs).to_string()
    }

    /// Each file the schema of `defs` writes into the tree, by its path from the root, as
    /// `cargo xtask schema` writes it.
    fn tree(defs: &serde_json::Value) -> BTreeMap<String, String> {
        let published = files::published(&document(defs)).unwrap();
        let list = files::rust_files(published.keys());
        let mut tree: BTreeMap<String, String> = published
            .into_iter()
            .map(|(name, text)| (format!("{PROTOCOL_SCHEMAS}/{name}"), text))
            .collect();
        tree.insert(RUST_FILES.to_owned(), list);
        let constants = files::typescript_constants(&document(defs)).unwrap();
        tree.insert(CONSTANTS.to_owned(), constants);
        if let Ok(source) = zod::generate(&document(defs), CHECKS_FROM_GENERATED) {
            tree.insert(GENERATED.to_owned(), source.text);
        }
        tree
    }

    /// `git ls-files`' answer when it tracks `paths`.
    fn listed<'a>(paths: impl IntoIterator<Item = &'a String>) -> Option<String> {
        let lines: Vec<&str> = paths.into_iter().map(String::as_str).collect();
        (!lines.is_empty()).then(|| lines.join("\n") + "\n")
    }

    fn metadata(packages: &serde_json::Value) -> String {
        json!({ "packages": packages }).to_string()
    }

    /// A host whose example prints `defs`, and whose tree holds, and git tracks, what is written
    /// from them.
    fn fake(defs: &serde_json::Value) -> Fake {
        let mut host = Fake::default();
        host.printed.insert(EMIT.join(" "), Some(schema(defs)));
        host.printed.insert(
            EMIT_WORK.join(" "),
            Some(json!({ "$defs": {}, "x-bazhen-messages": [] }).to_string()),
        );
        let tree = tree(defs);
        let published = tree.keys().filter(|p| p.starts_with(PROTOCOL_SCHEMAS));
        host.printed.insert(TRACKED.join(" "), listed(published));
        host.printed
            .insert(UNTRACKED.join(" "), Some(String::new()));
        for (path, text) in tree {
            host.files.insert(Path::new("/a/repo").join(path), text);
        }
        host.printed.insert(
            leaks::TREE.join(" "),
            Some("bazhen v0.1.0\nserde v1.0.229\n".to_owned()),
        );
        host.printed
            .insert(leaks::METADATA.join(" "), Some(metadata(&json!([]))));
        host.printed.insert(judged(), Some("[]".to_owned()));
        host
    }

    /// A fixture of the message `Count`, an integer, as the work layer's example prints it.
    const COUNT: &str = r#"[{ "name": "one", "wire": 1, "parsed": 1 }]"#;

    /// The work layer's fixtures: `Count`'s, which the API's leave to it.
    fn counted() -> String {
        json!({ "Count.json": COUNT }).to_string()
    }

    #[test]
    fn publishes_the_work_layers_views_after_the_protocols_messages_and_refuses_a_name_both_define()
    {
        let protocol = json!({
            "$defs": { "Role": { "type": "string" } },
            "x-bazhen-messages": ["Role"],
        });
        let merged = |work: serde_json::Value| {
            let mut host = Fake::default();
            host.printed
                .insert(EMIT_WORK.join(" "), Some(work.to_string()));
            with_layers(&protocol.to_string(), &Env::new(), &mut host).map(|(text, layered)| {
                (
                    serde_json::from_str::<serde_json::Value>(&text).unwrap(),
                    layered,
                )
            })
        };
        assert_eq!(
            (
                merged(json!({
                    "$defs": { "Count": { "type": "integer" } },
                    "x-bazhen-messages": ["Count"],
                })),
                merged(json!({
                    "$defs": { "Role": { "type": "integer" } },
                    "x-bazhen-messages": ["Role"],
                })),
                merged(json!({ "x-bazhen-messages": [] })),
            ),
            (
                Ok((
                    json!({
                        "$defs": { "Count": { "type": "integer" }, "Role": { "type": "string" } },
                        "x-bazhen-messages": ["Role", "Count"],
                    }),
                    vec!["Count".to_owned()]
                )),
                Err(
                    "Role is defined by both the protocol and the work layer: rename the work \
                     layer's"
                        .to_owned()
                ),
                Err("a schema's example printed no `$defs`".to_owned()),
            )
        );
    }

    #[test]
    fn refuses_a_work_layer_name_that_differs_from_another_only_in_case() {
        let protocol = json!({
            "$defs": { "Role": { "type": "string" } },
            "x-bazhen-messages": ["Role"],
        });
        let merged = |defs: serde_json::Value| {
            let mut host = Fake::default();
            let work = json!({ "$defs": defs, "x-bazhen-messages": [] });
            host.printed
                .insert(EMIT_WORK.join(" "), Some(work.to_string()));
            with_layers(&protocol.to_string(), &Env::new(), &mut host).map(|_| ())
        };
        assert_eq!(
            (
                merged(json!({ "role": { "type": "string" } })),
                merged(json!({ "Count": { "type": "integer" }, "count": { "type": "integer" } })),
            ),
            (
                Err(
                    "the work layer's role differs from Role only in case, so their files would \
                     be one where case is ignored: rename the work layer's"
                        .to_owned()
                ),
                Err(
                    "the work layer's count differs from Count only in case, so their files \
                     would be one where case is ignored: rename the work layer's"
                        .to_owned()
                ),
            )
        );
    }

    fn judged() -> String {
        format!("{} -- verdicts /a/repo/{SHADOW}/{CASES}", EMIT.join(" "))
    }

    fn ran(host: &mut Fake, check: bool) -> (Exit, String) {
        ran_pinned(host, check, None)
    }

    fn ran_pinned(host: &mut Fake, check: bool, pinned: Option<&[(&str, &str)]>) -> (Exit, String) {
        let places = Places {
            root: "/a/repo".into(),
            cargo_home: "/home/u/.cargo".into(),
        };
        let mut err = Vec::new();
        let exit = run(check, &[], pinned, Env::new(), &places, host, &mut err);
        (exit, String::from_utf8(err).unwrap())
    }

    #[test]
    fn writes_the_fixtures_only_when_given_their_pins() {
        let defs = json!({ "Count": { "type": "integer" }, "Role": { "type": "string" } });
        let fixtures = [
            fixtures::TRACKED.join(" "),
            fixtures::EMIT_API.join(" "),
            fixtures::EMIT_HOLDER.join(" "),
            fixtures::EMIT_PRESETS.join(" "),
            fixtures::EMIT_VIEWS.join(" "),
            fixtures::EMIT_WORK.join(" "),
            fixtures::EMIT_WIDTHS.join(" "),
        ];
        let mut host = fake(&defs);
        assert_eq!(ran(&mut host, false), (Exit::Done, String::new()));
        assert!(!host.ran.iter().any(|line| fixtures.contains(line)));
        let mut host = fake(&defs);
        host.printed
            .insert(fixtures::TRACKED.join(" "), Some(String::new()));
        let holder = json!({ "1.8/frames.json": "[]\n" }).to_string();
        host.printed
            .insert(fixtures::EMIT_HOLDER.join(" "), Some(holder));
        let presets = json!({ "cases.json": "[]\n" }).to_string();
        host.printed
            .insert(fixtures::EMIT_PRESETS.join(" "), Some(presets));
        let views = json!({ "apply.json": "[]\n" }).to_string();
        host.printed
            .insert(fixtures::EMIT_VIEWS.join(" "), Some(views));
        let widths = json!({ "cells.json": "[]\n" }).to_string();
        host.printed
            .insert(fixtures::EMIT_WIDTHS.join(" "), Some(widths));
        let role = r#"[{ "name": "one", "wire": "worker", "parsed": "worker" }]"#;
        let api = json!({ "Role.json": role, "checks.json": "{}" }).to_string();
        host.printed.insert(fixtures::EMIT_API.join(" "), Some(api));
        host.printed
            .insert(fixtures::EMIT_WORK.join(" "), Some(counted()));
        let (exit, err) = ran_pinned(&mut host, false, Some(&[]));
        assert_eq!((exit, err.as_str()), (Exit::Done, ""));
        assert!(fixtures.iter().all(|line| host.ran.contains(line)));
        for (path, text) in [
            ("packages/protocol/fixtures/api/Role.json", role),
            ("packages/protocol/fixtures/holder/1.8/frames.json", "[]\n"),
            ("packages/protocol/fixtures/presets/cases.json", "[]\n"),
            ("packages/protocol/fixtures/views/apply.json", "[]\n"),
            ("packages/protocol/fixtures/work/Count.json", COUNT),
            ("packages/protocol/widths/cells.json", "[]\n"),
        ] {
            assert_eq!(
                host.written
                    .get(&Path::new("/a/repo").join(path))
                    .map(String::as_str),
                Some(text),
                "{path}"
            );
        }
    }

    #[test]
    fn holds_the_api_examples_to_each_value_of_the_schema_it_publishes() {
        let defs = json!({
            "Count": { "type": "integer" },
            "Role": { "type": "string", "enum": ["worker", "lead"] },
        });
        let mut problems = Vec::new();
        for wires in [["worker", "lead"], ["worker", "worker"]] {
            let mut host = fake(&defs);
            host.printed
                .insert(fixtures::TRACKED.join(" "), Some(String::new()));
            let holder = json!({ "1.8/frames.json": "[]\n" }).to_string();
            host.printed
                .insert(fixtures::EMIT_HOLDER.join(" "), Some(holder));
            let presets = json!({ "cases.json": "[]\n" }).to_string();
            host.printed
                .insert(fixtures::EMIT_PRESETS.join(" "), Some(presets));
            let views = json!({ "apply.json": "[]\n" }).to_string();
            host.printed
                .insert(fixtures::EMIT_VIEWS.join(" "), Some(views));
            let widths = json!({ "cells.json": "[]\n" }).to_string();
            host.printed
                .insert(fixtures::EMIT_WIDTHS.join(" "), Some(widths));
            let examples: Vec<serde_json::Value> = wires
                .iter()
                .map(|wire| json!({ "name": wire, "wire": wire, "parsed": wire }))
                .collect();
            let api = json!({ "Role.json": json!(examples).to_string(), "checks.json": "{}" });
            host.printed
                .insert(fixtures::EMIT_API.join(" "), Some(api.to_string()));
            host.printed
                .insert(fixtures::EMIT_WORK.join(" "), Some(counted()));
            problems.push(ran_pinned(&mut host, false, Some(&[])));
        }
        assert_eq!(
            problems,
            [
                (Exit::Done, String::new()),
                (
                    Exit::Failed,
                    "cargo xtask schema:\n  Role.json: no example holds the message = \"lead\": \
                     add one to crates/bazhen-protocol/examples/api_inputs/Role.json\n"
                        .to_owned()
                ),
            ]
        );
    }

    #[test]
    fn writes_the_zod_into_the_tree_and_the_schema_into_the_shadow_folder() {
        let defs = json!({ "Role": { "type": "string", "description": "A role." } });
        let shadow = Path::new("/a/repo").join(SHADOW);
        let generated = Path::new("/a/repo").join(GENERATED);
        let mut host = fake(&defs);
        host.files.remove(&generated);
        assert_eq!(ran(&mut host, false), (Exit::Done, String::new()));
        let zod = host.written.get(&generated).unwrap();
        assert!(zod.contains("export const Role = z.string();"), "{zod}");
        assert_eq!(
            host.written
                .get(&shadow.join("schema.json"))
                .and_then(|text| serde_json::from_str::<serde_json::Value>(text).ok()),
            Some(document(&defs))
        );
        let role = &host.written[&Path::new("/a/repo")
            .join(PROTOCOL_SCHEMAS)
            .join("Role.json")];
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(role).unwrap(),
            json!({ "$id": "Role", "$schema": "https://json-schema.org/draft/2020-12/schema", "type": "string" })
        );
        let tree = tree(&defs);
        assert!(
            host.written.keys().all(|p| p.starts_with(&shadow)
                || tree.keys().any(|t| *p == Path::new("/a/repo").join(t)))
        );
        for path in tree.keys() {
            assert!(
                host.written.contains_key(&Path::new("/a/repo").join(path)),
                "{path}"
            );
        }
        assert_eq!(host.removed, Vec::<PathBuf>::new());
        assert_eq!(
            host.ran,
            vec![
                EMIT.join(" "),
                EMIT_WORK.join(" "),
                TRACKED.join(" "),
                UNTRACKED.join(" "),
                judged()
            ]
        );
        assert_eq!(
            host.written
                .get(&shadow.join("corpus.json"))
                .map(String::as_str),
            Some("[]\n")
        );
    }

    #[test]
    fn writes_a_new_list_for_a_new_message_and_the_same_one_for_a_changed_message() {
        let list_of = |defs: &serde_json::Value| {
            let mut host = fake(defs);
            assert_eq!(ran(&mut host, false).0, Exit::Done);
            host.written[&Path::new("/a/repo").join(RUST_FILES)].clone()
        };
        let role = list_of(&json!({ "Role": { "type": "string" } }));
        assert_eq!(role, list_of(&json!({ "Role": { "type": "integer" } })));
        let two = list_of(&json!({ "Role": { "type": "string" }, "Tone": { "type": "string" } }));
        assert_ne!(role, two);
    }

    #[test]
    fn with_check_holds_each_committed_file_to_what_it_writes_and_writes_none() {
        let defs = json!({ "Role": { "type": "string" } });
        let mut host = fake(&defs);
        assert_eq!(ran(&mut host, true), (Exit::Done, String::new()));
        let shadow = Path::new("/a/repo").join(SHADOW);
        assert!(host.written.keys().all(|p| p.starts_with(&shadow)));
        let role = format!("{PROTOCOL_SCHEMAS}/Role.json");
        for path in [GENERATED, RUST_FILES, role.as_str()] {
            let at = Path::new("/a/repo").join(path);
            for committed in [Some("stale\n".to_owned()), None] {
                let mut host = fake(&defs);
                match &committed {
                    Some(text) => host.files.insert(at.clone(), text.clone()),
                    None => host.files.remove(&at),
                };
                let (exit, err) = ran(&mut host, true);
                assert_eq!(exit, Exit::Failed);
                assert!(
                    err.contains(&format!("{path} isn't what the Rust protocol writes")),
                    "{err}"
                );
                assert_eq!(host.files.get(&at), committed.as_ref());
                assert!(host.written.keys().all(|p| p.starts_with(&shadow)));
            }
        }
        let mut host = fake(&defs);
        let others = [format!("{PROTOCOL_SCHEMAS}/events.json")];
        host.printed.insert(TRACKED.join(" "), listed(&others));
        let (exit, err) = ran(&mut host, true);
        assert_eq!(exit, Exit::Failed);
        assert!(
            err.contains(&format!("{role} isn't what the Rust protocol writes")),
            "an untracked file passed: {err}"
        );
    }

    #[test]
    fn reports_an_untracked_file_no_message_has_and_leaves_it_though_it_reads_as_generated() {
        let gone = format!("{PROTOCOL_SCHEMAS}/Gone.json");
        let written = tree(&json!({ "Gone": { "type": "string" } }))[&gone].clone();
        for check in [true, false] {
            let mut host = fake(&json!({ "Role": { "type": "string" } }));
            host.printed.insert(UNTRACKED.join(" "), listed([&gone]));
            host.files
                .insert(Path::new("/a/repo").join(&gone), written.clone());
            let (exit, err) = ran(&mut host, check);
            assert_eq!((exit, host.removed.len()), (Exit::Failed, 0), "{err}");
            assert!(
                err.contains(&format!("{gone}: git doesn't track it")),
                "{err}"
            );
        }
    }

    #[test]
    fn removes_only_the_tracked_published_files_it_no_longer_writes() {
        let defs = json!({ "Role": { "type": "string" } });
        let gone = format!("{PROTOCOL_SCHEMAS}/Gone.json");
        let mut tracked: Vec<String> = tree(&defs)
            .into_keys()
            .filter(|p| p.starts_with(PROTOCOL_SCHEMAS))
            .collect();
        tracked.push(gone.clone());
        let mut host = fake(&defs);
        host.printed.insert(TRACKED.join(" "), listed(&tracked));
        let (exit, err) = ran(&mut host, true);
        assert_eq!(exit, Exit::Failed);
        assert!(
            err.contains(&format!(
                "{gone} is a file the Rust protocol no longer writes"
            )),
            "{err}"
        );
        assert_eq!(host.removed, Vec::<PathBuf>::new());
        assert_eq!(ran(&mut host, false), (Exit::Done, String::new()));
        assert_eq!(host.removed, [Path::new("/a/repo").join(&gone)]);
        let outside = [
            "packages/protocol/src/gen/protocol.ts",
            "packages/protocol/schema/nested/Gone.json",
            "packages/protocol/schema/../../../Cargo.toml",
            "packages/protocol/schemas/Gone.json",
            "packages/protocol/schema/Gone.ts",
            "packages/protocol/schema/.json",
        ];
        for path in outside {
            let mut host = fake(&defs);
            let mut listed_paths = tracked.clone();
            listed_paths.push(path.to_owned());
            host.printed
                .insert(TRACKED.join(" "), listed(&listed_paths));
            let (exit, err) = ran(&mut host, false);
            assert_eq!(exit, Exit::Failed, "{path}");
            assert!(
                err.contains(&format!(
                    "{path}: isn't a JSON file in the published folder"
                )),
                "{err}"
            );
            assert_eq!(host.removed, [Path::new("/a/repo").join(&gone)], "{path}");
        }
    }

    #[test]
    fn fails_on_each_case_the_edge_judges_otherwise_and_writes_its_verdict_beside_it() {
        let message = json!({
            "type": "object",
            "properties": { "n": { "type": "integer", "minimum": 0, "maximum": 9 } },
            "required": ["n"],
        });
        let judged_by = |judge| {
            let mut host = fake(&json!({ "M": message }));
            let fixture = Path::new("/a/repo").join(FIXTURES).join("M.json");
            let example = json!([{ "name": "one", "wire": { "n": 1 } }]);
            host.files.insert(fixture, example.to_string());
            host.judge = Some(judge);
            let (exit, err) = ran(&mut host, true);
            let corpus = &host.written[&Path::new("/a/repo").join(SHADOW).join("corpus.json")];
            let corpus: Vec<serde_json::Value> = serde_json::from_str(corpus).unwrap();
            (exit, err, corpus)
        };
        let (exit, err, corpus) = judged_by(|_| json!({ "taken": {} }));
        assert_eq!(exit, Exit::Failed);
        assert!(
            err.contains(
                r#"M/n (pastMaximum): the protocol refuses {"n":10}, and the edge takes it"#
            ),
            "{err}"
        );
        assert!(!err.contains("(atMaximum)"), "{err}");
        let past = corpus.iter().find(|c| c["kind"] == "pastMaximum").unwrap();
        assert_eq!(past["edge"], json!({ "taken": {} }));
        let (exit, err, _) = judged_by(|case| match case["expect"].as_str() {
            Some("accept") => json!({ "taken": {} }),
            _ => json!({ "refused": "no" }),
        });
        assert_eq!((exit, err.as_str()), (Exit::Done, ""));
    }

    #[test]
    fn fails_without_writing_the_corpus_when_the_example_judges_too_few_cases() {
        let message = json!({
            "type": "object",
            "properties": { "n": { "type": "integer", "minimum": 0, "maximum": 9 } },
            "required": ["n"],
        });
        for check in [false, true] {
            let mut host = fake(&json!({ "M": message }));
            let fixture = Path::new("/a/repo").join(FIXTURES).join("M.json");
            let example = json!([{ "name": "one", "wire": { "n": 1 } }]);
            host.files.insert(fixture, example.to_string());
            let (exit, err) = ran(&mut host, check);
            assert_eq!(exit, Exit::Failed, "{err}");
            assert!(err.contains("the example judged 0 of "), "{err}");
            let corpus = Path::new("/a/repo").join(SHADOW).join("corpus.json");
            assert!(!host.written.contains_key(&corpus), "check {check}");
        }
    }

    #[test]
    fn fails_with_each_keyword_it_refuses() {
        let mut host = fake(&json!({ "Role": { "type": "string", "not": {} } }));
        let (exit, err) = ran(&mut host, false);
        assert_eq!(exit, Exit::Failed);
        assert!(
            err.contains("$defs/Role/not: is a keyword the generator doesn't read"),
            "{err}"
        );
        assert!(host.written.is_empty());
    }

    #[test]
    fn fails_when_the_example_fails_or_prints_no_json() {
        for printed in [None, Some("not json".to_owned())] {
            let mut host = fake(&json!({}));
            host.printed.insert(EMIT.join(" "), printed);
            assert_eq!(ran(&mut host, false).0, Exit::Failed);
        }
    }

    #[test]
    fn holds_the_named_checks_to_what_checks_ts_exports() {
        let defs = json!({ "A": { "type": "string", "x-bazhen-check": "is_short" } });
        let mut host = fake(&defs);
        let (exit, err) = ran(&mut host, false);
        assert_eq!(exit, Exit::Failed);
        assert!(
            err.contains(
                "names the check `is_short`, which packages/protocol/src/checks.ts doesn't export"
            ),
            "{err}"
        );
        let mut host = fake(&defs);
        host.checks =
            Some("export function is_short(s: string) {}\nexport const unused = 1;\n".to_owned());
        let (exit, err) = ran(&mut host, false);
        assert_eq!(exit, Exit::Failed);
        assert!(
            err.contains("exports `unused`, which no schema names"),
            "{err}"
        );
        let mut host = fake(&defs);
        host.checks = Some("export function is_short(s: string): boolean {\n".to_owned());
        assert_eq!(ran(&mut host, false).0, Exit::Done);
    }

    #[test]
    fn with_check_fails_on_schemars_in_the_shipped_tree_or_turned_on_in_a_manifest() {
        let defs = json!({});
        let mut host = fake(&defs);
        assert_eq!(ran(&mut host, true), (Exit::Done, String::new()));
        assert_eq!(
            host.ran,
            vec![
                EMIT.join(" "),
                EMIT_WORK.join(" "),
                TRACKED.join(" "),
                UNTRACKED.join(" "),
                judged(),
                leaks::TREE.join(" "),
                leaks::METADATA.join(" ")
            ]
        );
        let mut host = fake(&defs);
        host.printed
            .insert(leaks::TREE.join(" "), Some("schemars v1.2.3\n".to_owned()));
        let (exit, err) = ran(&mut host, true);
        assert_eq!(exit, Exit::Failed);
        assert!(
            err.contains("the shipped build reaches schemars v1.2.3"),
            "{err}"
        );
        let mut host = fake(&defs);
        let forwarding = json!([{ "name": "bazhen", "features": { "x": ["bazhen-protocol/schema"] }, "dependencies": [] }]);
        host.printed
            .insert(leaks::METADATA.join(" "), Some(metadata(&forwarding)));
        let (exit, err) = ran(&mut host, true);
        assert_eq!(exit, Exit::Failed);
        assert!(
            err.contains("bazhen's feature `x` turns on `bazhen-protocol/schema`"),
            "{err}"
        );
    }

    #[test]
    fn with_check_fails_when_cargo_tree_or_metadata_fails() {
        for failing in [leaks::TREE, leaks::METADATA] {
            let mut host = fake(&json!({}));
            host.printed.insert(failing.join(" "), None);
            assert_eq!(ran(&mut host, true).0, Exit::Failed);
        }
    }

    #[test]
    fn reads_the_names_a_module_exports() {
        let text = "export function a(s: string) {}\nexport const b_2 = 1;\nconst c = 2;\n  export function d() {}\nexport type E = 1;\n";
        assert_eq!(
            exports(text),
            BTreeSet::from(["a".to_owned(), "b_2".to_owned()])
        );
    }
}
