//! The fixtures the Rust crates write for other speakers of their protocols, into
//! `packages/protocol/fixtures/`: what the API's messages and checks read as, from
//! bazhen-protocol, its examples held to cover each message's schema (`coverage`); the holder
//! protocol's current version, from bazhen-holder-proto; what a preset file reads as, from
//! bazhen-work-config; what a view's applier makes of its ops, from bazhen-protocol; and what the
//! work layer's views read as, from bazhen-work, held with the API's to cover the schema. And
//! beside them, in `packages/protocol/widths/`, how many cells bazhen-holder-engine gives each
//! character. Each
//! crate's example prints its files, and this writes them, or with `--check`
//! holds the committed files to them. An older holder
//! version's fixtures are never written: they are what its peers really sent, so each is pinned by
//! its hash in `FROZEN_HOLDER_FIXTURES`, and both modes fail when one changes.

use std::collections::{BTreeMap, BTreeSet};

use crate::gate::{Env, Host, Places};

use super::{coverage, files};

/// What the API's messages and checks read as.
const API: &str = "packages/protocol/fixtures/api";

/// The holder protocol's fixtures, a folder a version.
const HOLDER: &str = "packages/protocol/fixtures/holder";

/// What a preset file reads as.
const PRESETS: &str = "packages/protocol/fixtures/presets";

/// What a view's applier makes of its ops.
const VIEWS: &str = "packages/protocol/fixtures/views";

/// What the work layer's views read as, which a client reads as the API's.
const WORK: &str = "packages/protocol/fixtures/work";

/// How many cells the holder's engine gives each character, which the web client measures with.
const WIDTHS: &str = "packages/protocol/widths";

/// The example that prints the API's fixtures, as cargo runs it.
pub(super) const EMIT_API: &[&str] = &[
    "cargo",
    "run",
    "--quiet",
    "--locked",
    "-p",
    "bazhen-protocol",
    "--example",
    "emit_api_fixtures",
];

/// The example that prints the holder protocol's current version's fixtures, as cargo runs it.
pub(super) const EMIT_HOLDER: &[&str] = &[
    "cargo",
    "run",
    "--quiet",
    "--locked",
    "-p",
    "bazhen-holder-proto",
    "--example",
    "emit_fixtures",
];

/// The example that prints the preset files' fixtures, as cargo runs it.
pub(super) const EMIT_PRESETS: &[&str] = &[
    "cargo",
    "run",
    "--quiet",
    "--locked",
    "-p",
    "bazhen-work-config",
    "--example",
    "emit_preset_fixtures",
];

/// The example that prints the view applier's fixtures, as cargo runs it.
pub(super) const EMIT_VIEWS: &[&str] = &[
    "cargo",
    "run",
    "--quiet",
    "--locked",
    "-p",
    "bazhen-protocol",
    "--example",
    "emit_view_fixtures",
];

/// The example that prints what the work layer's views read as, as cargo runs it.
pub(super) const EMIT_WORK: &[&str] = &[
    "cargo",
    "run",
    "--quiet",
    "--locked",
    "-p",
    "bazhen-work",
    "--example",
    "emit_work_fixtures",
];

/// The example that prints how many cells the holder's engine gives each character, as cargo runs
/// it.
pub(super) const EMIT_WIDTHS: &[&str] = &[
    "cargo",
    "run",
    "--quiet",
    "--locked",
    "-p",
    "bazhen-holder-engine",
    "--example",
    "emit_widths",
];

/// The fixtures git tracks, which are the ones that count as committed: one left unstaged would
/// pass here and fail in CI.
pub(super) const TRACKED: &[&str] = &[
    "git",
    "ls-files",
    "--",
    ":(glob)packages/protocol/fixtures/api/*.json",
    ":(glob)packages/protocol/fixtures/holder/**/*.json",
    ":(glob)packages/protocol/fixtures/presets/*.json",
    ":(glob)packages/protocol/fixtures/views/*.json",
    ":(glob)packages/protocol/fixtures/work/*.json",
    ":(glob)packages/protocol/widths/*.json",
];

/// The hash of each older holder version's fixtures, once the protocol has moved past it. Pin a
/// version in the commit that moves past it, from the hash a run prints, and add it to
/// `FROZEN_HOLDER_VERSIONS` in `crates/bazhen-standards/src/frozen.rs`, which holds the version's
/// folder to main; a pin is never changed after, as no peer can resend what that version sent.
pub(crate) const FROZEN_HOLDER_FIXTURES: &[(&str, &str)] = &[
    (
        "1.0",
        "95fc5e9e131f49682d48f9f38d0d95ef4f64027064cca1649465e4c9c9107657",
    ),
    (
        "1.1",
        "ee44ec4937861b11b86e3224ca37ed6067982e2e03d51b438a39a0208216ef1d",
    ),
    (
        "1.2",
        "600eb94fb9d51ad6a2016d16c5c305846ca4f718a11949b75107ebd1c6f21c53",
    ),
    (
        "1.3",
        "3c2f3c0d11f50daf718d2edc8e687dae91b127b41424c2922f9803ecec66d466",
    ),
    (
        "1.4",
        "0140b831c238ef77f61a66bcf103967ab9ba3c1ea14504a8c340547112b0d9a3",
    ),
    (
        "1.5",
        "0c5e429b259b306661d7654a2c61a8fe6a775e8a9163d9d3c5f8a5ee90065610",
    ),
    (
        "1.6",
        "06134a04dfc16b1e9119fbd0d5f515a68a4ada4a9bfb978992f50424cef67754",
    ),
    (
        "1.7",
        "16ff50bc7379a737993a6e7743e6a6a7c91cc1c95f25d24b01b9ed3895e34d40",
    ),
    (
        "1.8",
        "76282f10ff0305993ab4e6cb9c07ddaed3e5990f406a07e0063161787b6b0100",
    ),
];

/// One folder of fixtures one example writes.
struct Set {
    emit: &'static [&'static str],
    /// The folder its names are under.
    dir: &'static str,
    /// How many folders deep its names are: the holder's are under their version.
    depth: usize,
}

const SETS: [Set; 6] = [
    Set {
        emit: EMIT_API,
        dir: API,
        depth: 0,
    },
    Set {
        emit: EMIT_HOLDER,
        dir: HOLDER,
        depth: 1,
    },
    Set {
        emit: EMIT_PRESETS,
        dir: PRESETS,
        depth: 0,
    },
    Set {
        emit: EMIT_VIEWS,
        dir: VIEWS,
        depth: 0,
    },
    Set {
        emit: EMIT_WORK,
        dir: WORK,
        depth: 0,
    },
    Set {
        emit: EMIT_WIDTHS,
        dir: WIDTHS,
        depth: 0,
    },
];

/// The folders whose fixtures are messages of the API's schema, which together cover it.
const MESSAGES: [&str; 2] = [API, WORK];

/// Writes each example's fixtures, removing the tracked ones in its folders it no longer prints;
/// with `check`, holds the committed files to them in place of writing them. Either way, holds
/// each older holder version's fixtures to their pin in `pinned`, and the API's examples to cover
/// what the schema `published` publishes, when the schema was printed.
pub(super) fn write(
    check: bool,
    pinned: &[(&str, &str)],
    published: Option<&coverage::Published<'_>>,
    env: &Env,
    places: &Places,
    host: &mut impl Host,
) -> Vec<String> {
    let tracked: BTreeSet<String> = match host.output(TRACKED, env) {
        Ok(Some(listed)) => listed.lines().map(str::to_owned).collect(),
        Ok(None) => return vec![format!("`{}` failed", TRACKED.join(" "))],
        Err(error) => return vec![format!("git: {error}")],
    };
    let mut problems = Vec::new();
    let mut current = None;
    let mut messages: BTreeMap<String, String> = BTreeMap::new();
    for set in &SETS {
        let printed = match printed(set, env, host) {
            Ok(printed) => printed,
            Err(problem) => {
                problems.push(problem);
                continue;
            }
        };
        if set.dir == HOLDER {
            current = printed.keys().next().and_then(|path| folder_of(path));
        }
        if MESSAGES.contains(&set.dir) {
            for (path, text) in &printed {
                let name = path
                    .rsplit_once('/')
                    .map_or(path.as_str(), |(_, name)| name);
                if messages.insert(name.to_owned(), text.clone()).is_some() {
                    problems.push(format!(
                        "{path}: another folder's fixtures hold a message of this name"
                    ));
                }
            }
        }
        problems.extend(written(set, &printed, &tracked, check, places, host));
    }
    if let Some(published) = published {
        let fixtures: BTreeMap<&str, &str> = messages
            .iter()
            .map(|(name, text)| (name.as_str(), text.as_str()))
            .collect();
        problems.extend(coverage::missed(&fixtures, published));
    }
    if let Some(current) = current {
        problems.extend(frozen_failures(&tracked, &current, pinned, places, host));
    }
    problems
}

/// The files `set`'s example prints, by their path from the root. Each name is a JSON file as
/// deep as `set` says, of names with no `.`, `..` or separator in them, and the holder's are all
/// under one version.
fn printed(set: &Set, env: &Env, host: &mut impl Host) -> Result<BTreeMap<String, String>, String> {
    let example = set.emit.last().copied().unwrap_or_default();
    let text = match host.output(set.emit, env) {
        Ok(Some(text)) => text,
        Ok(None) => {
            return Err(format!(
                "the example failed: `cargo run --example {example}`"
            ));
        }
        Err(error) => return Err(format!("cargo: {error}")),
    };
    let files: BTreeMap<String, String> = serde_json::from_str(&text)
        .map_err(|error| format!("{example} printed no map of files: {error}"))?;
    let plain = |part: &str| {
        !part.is_empty()
            && part != "."
            && part != ".."
            && part
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
    };
    let folders: BTreeSet<&str> = files
        .keys()
        .filter_map(|name| name.split_once('/').map(|(folder, _)| folder))
        .collect();
    let bad: Vec<&String> = files
        .keys()
        .filter(|name| {
            let parts: Vec<&str> = name.split('/').collect();
            parts.len() != set.depth + 1
                || !parts.iter().all(|part| plain(part))
                || name
                    .rsplit_once('.')
                    .is_none_or(|(_, extension)| extension != "json")
        })
        .collect();
    if files.is_empty() || !bad.is_empty() || folders.len() > 1 {
        return Err(format!(
            "{example} printed files it may not write into {}: {bad:?}, under {folders:?}",
            set.dir
        ));
    }
    Ok(files
        .into_iter()
        .map(|(name, text)| (format!("{}/{name}", set.dir), text))
        .collect())
}

/// The folder `path` is in, under `HOLDER`.
fn folder_of(path: &str) -> Option<String> {
    let rest = path.strip_prefix(HOLDER)?.strip_prefix('/')?;
    rest.split_once('/').map(|(folder, _)| folder.to_owned())
}

/// The folder each of `printed`'s files is in, as a path from the root.
fn parent(path: &str) -> &str {
    path.rsplit_once('/').map_or(path, |(dir, _)| dir)
}

/// Writes `printed` where it differs from what is committed, and removes each tracked file in its
/// folders it doesn't hold; with `check`, a problem for each in place of writing or removing it.
fn written(
    set: &Set,
    printed: &BTreeMap<String, String>,
    tracked: &BTreeSet<String>,
    check: bool,
    places: &Places,
    host: &mut impl Host,
) -> Vec<String> {
    let dirs: BTreeSet<&str> = printed.keys().map(|path| parent(path)).collect();
    let stale: Vec<&String> = tracked
        .iter()
        .filter(|path| path.starts_with(set.dir) && dirs.contains(parent(path)))
        .filter(|path| !printed.contains_key(*path))
        .collect();
    let mut problems = Vec::new();
    for (path, text) in printed {
        let same = match host.read(&places.root.join(path)) {
            Ok(committed) => committed.as_ref() == Some(text),
            Err(error) => {
                problems.push(format!("{path}: {error}"));
                continue;
            }
        };
        if check && !(same && tracked.contains(path)) {
            problems.push(format!(
                "{path} isn't what the Rust crates write: run `cargo xtask schema`, and commit \
                 what it writes"
            ));
        } else if !check
            && !same
            && let Err(error) = host.write(&places.root.join(path), text)
        {
            problems.push(format!("{path}: {error}"));
        }
    }
    for path in stale {
        if check {
            problems.push(format!(
                "{path} is a file the Rust crates no longer write: run `cargo xtask schema`"
            ));
        } else if let Err(error) = host.remove(&places.root.join(path)) {
            problems.push(format!("{path}: {error}"));
        }
    }
    problems
}

/// Why the older holder versions' tracked fixtures don't match their pins in `pinned`: one
/// unpinned, edited since it was pinned, or gone. `current` is the version still written.
fn frozen_failures(
    tracked: &BTreeSet<String>,
    current: &str,
    pinned: &[(&str, &str)],
    places: &Places,
    host: &impl Host,
) -> Vec<String> {
    let mut versions: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    let mut problems = Vec::new();
    for path in tracked {
        let Some((version, name)) = path
            .strip_prefix(HOLDER)
            .and_then(|rest| rest.strip_prefix('/'))
            .and_then(|rest| rest.split_once('/'))
        else {
            continue;
        };
        let files = versions.entry(version.to_owned()).or_default();
        match host.read(&places.root.join(path)) {
            Ok(Some(text)) => {
                files.insert(name.to_owned(), text);
            }
            Ok(None) => {}
            Err(error) => problems.push(format!("{path}: {error}")),
        }
    }
    let pin = |version: &str| {
        pinned
            .iter()
            .find(|(pinned, _)| *pinned == version)
            .map(|&(_, hash)| hash)
    };
    for (version, files) in versions.iter().filter(|(v, _)| *v != current) {
        let hash = files::files_hash(files);
        match pin(version) {
            None => problems.push(format!(
                "{HOLDER}/{version}/ is frozen: pin (\"{version}\", \"{hash}\") in \
                 FROZEN_HOLDER_FIXTURES, in crates/bazhen-xtask/src/schema/fixtures.rs, and add \
                 {version} to FROZEN_HOLDER_VERSIONS in crates/bazhen-standards/src/frozen.rs."
            )),
            Some(pin) if pin != hash => {
                problems.push(format!("{HOLDER}/{version}/ was changed after it froze."));
            }
            Some(_) => {}
        }
    }
    problems.extend(
        pinned
            .iter()
            .filter(|(version, _)| !versions.contains_key(*version))
            .map(|(version, _)| format!("{HOLDER}/{version}/ is pinned but gone.")),
    );
    problems
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use serde_json::json;

    use super::*;
    use crate::gate::{Status, exited};

    /// A host whose commands print what it was given, which reads `files`, and which keeps what
    /// is written and removed.
    #[derive(Default)]
    struct Fake {
        printed: BTreeMap<String, Option<String>>,
        files: BTreeMap<PathBuf, String>,
        written: BTreeMap<PathBuf, String>,
        removed: Vec<PathBuf>,
    }

    impl Host for Fake {
        fn sandboxed(&self) -> bool {
            false
        }
        fn read(&self, path: &Path) -> Result<Option<String>, String> {
            Ok(self.files.get(path).cloned())
        }
        fn run(&mut self, _: &[&str], _: &Env, _: bool) -> std::io::Result<Status> {
            Ok(exited(1))
        }
        fn output(&mut self, argv: &[&str], _: &Env) -> std::io::Result<Option<String>> {
            Ok(self.printed.get(&argv.join(" ")).cloned().flatten())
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

    fn at(path: &str) -> PathBuf {
        Path::new("/a/repo").join(path)
    }

    /// The older version's files, and the pin they hash to.
    fn older() -> (BTreeMap<String, String>, Vec<(&'static str, String)>) {
        let files = BTreeMap::from([("frames.json".to_owned(), "[1]\n".to_owned())]);
        let hash = files::files_hash(&files);
        (files, vec![("1.0", hash)])
    }

    /// A host whose examples print the API's files, a version 1.1 of the holder's, the presets' and the
    /// views' files, whose tree holds them and a frozen 1.0, and whose git tracks them all.
    fn fake() -> Fake {
        let mut host = Fake::default();
        let api = json!({ "Thing.json": "[4]\n", "checks.json": "{}\n" });
        let holder = json!({ "1.1/frames.json": "[2]\n", "1.1/constants.json": "{}\n" });
        let presets = json!({ "cases.json": "[]\n", "builtins.json": "[3]\n" });
        let views = json!({ "apply.json": "[5]\n" });
        let work = json!({ "Work.json": "[6]\n" });
        let widths = json!({ "cells.json": "[7]\n" });
        host.printed
            .insert(EMIT_API.join(" "), Some(api.to_string()));
        host.printed
            .insert(EMIT_HOLDER.join(" "), Some(holder.to_string()));
        host.printed
            .insert(EMIT_PRESETS.join(" "), Some(presets.to_string()));
        host.printed
            .insert(EMIT_VIEWS.join(" "), Some(views.to_string()));
        host.printed
            .insert(EMIT_WORK.join(" "), Some(work.to_string()));
        host.printed
            .insert(EMIT_WIDTHS.join(" "), Some(widths.to_string()));
        let mut tree: Vec<(String, String)> = [
            (API, &api),
            (HOLDER, &holder),
            (PRESETS, &presets),
            (VIEWS, &views),
            (WORK, &work),
            (WIDTHS, &widths),
        ]
        .into_iter()
        .flat_map(|(dir, files)| {
            files.as_object().unwrap().iter().map(move |(name, text)| {
                (format!("{dir}/{name}"), text.as_str().unwrap().to_owned())
            })
        })
        .collect();
        let (frozen, _) = older();
        tree.extend(
            frozen
                .into_iter()
                .map(|(name, text)| (format!("{HOLDER}/1.0/{name}"), text)),
        );
        let listed: Vec<&str> = tree.iter().map(|(path, _)| path.as_str()).collect();
        host.printed
            .insert(TRACKED.join(" "), Some(listed.join("\n") + "\n"));
        for (path, text) in tree {
            host.files.insert(at(&path), text);
        }
        host
    }

    fn ran(host: &mut Fake, check: bool) -> Vec<String> {
        let (_, pins) = older();
        let pins: Vec<(&str, &str)> = pins.iter().map(|(v, h)| (*v, h.as_str())).collect();
        let places = Places {
            root: "/a/repo".into(),
            cargo_home: "/home/u/.cargo".into(),
        };
        write(check, &pins, None, &Env::new(), &places, host)
    }

    #[test]
    fn writes_only_the_fixtures_that_differ_and_removes_the_tracked_ones_no_example_prints() {
        let mut host = fake();
        assert_eq!(ran(&mut host, false), Vec::<String>::new());
        assert_eq!(host.written, BTreeMap::new());
        let frames = format!("{HOLDER}/1.1/frames.json");
        let gone = format!("{HOLDER}/1.1/gone.json");
        let mut host = fake();
        host.files.remove(&at(&frames));
        let listed = host.printed[&TRACKED.join(" ")].clone().unwrap();
        host.printed
            .insert(TRACKED.join(" "), Some(format!("{listed}{gone}\n")));
        assert_eq!(ran(&mut host, false), Vec::<String>::new());
        assert_eq!(
            host.written,
            BTreeMap::from([(at(&frames), "[2]\n".to_owned())])
        );
        assert_eq!(host.removed, [at(&gone)]);
    }

    #[test]
    fn with_check_fails_on_each_fixture_stale_missing_untracked_or_no_longer_written() {
        let mut host = fake();
        assert_eq!(ran(&mut host, true), Vec::<String>::new());
        let cases = format!("{PRESETS}/cases.json");
        let constants = format!("{HOLDER}/1.1/constants.json");
        let cells = format!("{WIDTHS}/cells.json");
        for path in [&cases, &constants, &cells] {
            for committed in [Some("stale\n"), None] {
                let mut host = fake();
                match committed {
                    Some(text) => host.files.insert(at(path), text.to_owned()),
                    None => host.files.remove(&at(path)),
                };
                assert_eq!(
                    ran(&mut host, true),
                    [format!(
                        "{path} isn't what the Rust crates write: run `cargo xtask schema`, and \
                         commit what it writes"
                    )]
                );
                assert!(host.written.is_empty() && host.removed.is_empty());
            }
        }
        let mut host = fake();
        let listed = host.printed[&TRACKED.join(" ")].clone().unwrap();
        let untracked = listed.replace(&format!("{cases}\n"), "");
        host.printed.insert(TRACKED.join(" "), Some(untracked));
        assert_eq!(
            ran(&mut host, true),
            [format!(
                "{cases} isn't what the Rust crates write: run `cargo xtask schema`, and commit \
                 what it writes"
            )]
        );
        let mut host = fake();
        let gone = format!("{PRESETS}/gone.json");
        host.printed
            .insert(TRACKED.join(" "), Some(format!("{listed}{gone}\n")));
        assert_eq!(
            ran(&mut host, true),
            [format!(
                "{gone} is a file the Rust crates no longer write: run `cargo xtask schema`"
            )]
        );
        assert_eq!(host.removed, Vec::<PathBuf>::new());
    }

    #[test]
    fn fails_on_an_older_holder_version_unpinned_changed_or_gone_in_either_mode() {
        let frozen = format!("{HOLDER}/1.0/frames.json");
        for check in [false, true] {
            let mut host = fake();
            host.files.insert(at(&frozen), "[1, 2]\n".to_owned());
            assert_eq!(
                ran(&mut host, check),
                [format!("{HOLDER}/1.0/ was changed after it froze.")]
            );
            assert_eq!(host.written, BTreeMap::new(), "the frozen file was written");
            let mut host = fake();
            let listed = host.printed[&TRACKED.join(" ")].clone().unwrap();
            let untracked = listed.replace(&format!("{frozen}\n"), "");
            host.printed.insert(TRACKED.join(" "), Some(untracked));
            assert_eq!(
                ran(&mut host, check),
                [format!("{HOLDER}/1.0/ is pinned but gone.")]
            );
            let mut host = fake();
            let unpinned = format!("{HOLDER}/0.9/frames.json");
            host.files.insert(at(&unpinned), "[0]\n".to_owned());
            host.printed
                .insert(TRACKED.join(" "), Some(format!("{listed}{unpinned}\n")));
            let hash = files::files_hash(&BTreeMap::from([(
                "frames.json".to_owned(),
                "[0]\n".to_owned(),
            )]));
            assert_eq!(
                ran(&mut host, check),
                [format!(
                    "{HOLDER}/0.9/ is frozen: pin (\"0.9\", \"{hash}\") in \
                     FROZEN_HOLDER_FIXTURES, in crates/bazhen-xtask/src/schema/fixtures.rs, and \
                     add 0.9 to FROZEN_HOLDER_VERSIONS in crates/bazhen-standards/src/frozen.rs."
                )]
            );
        }
    }

    #[test]
    fn holds_the_current_version_to_its_example_and_not_to_a_pin() {
        let mut host = fake();
        let current = format!("{HOLDER}/1.1/frames.json");
        host.files.insert(at(&current), "edited\n".to_owned());
        assert_eq!(ran(&mut host, false), Vec::<String>::new());
        assert_eq!(
            host.written.get(&at(&current)).map(String::as_str),
            Some("[2]\n")
        );
    }

    #[test]
    fn refuses_what_an_example_prints_outside_its_folder() {
        let names = [
            "../x.json",
            "1.1/../../x.json",
            "frames.json",
            "1.1/frames.ts",
            "1.1/a/frames.json",
            "./frames.json",
            "1.1\\frames.json",
        ];
        for name in names {
            let mut host = fake();
            let printed = json!({ name: "[]" }).to_string();
            host.printed.insert(EMIT_HOLDER.join(" "), Some(printed));
            let problems = ran(&mut host, false);
            assert!(
                problems
                    .iter()
                    .any(|p| p.contains("emit_fixtures printed files it may not write")),
                "{name}: {problems:?}"
            );
            assert!(host.written.is_empty() && host.removed.is_empty(), "{name}");
        }
        let mut host = fake();
        let two = json!({ "1.1/a.json": "[]", "1.2/a.json": "[]" }).to_string();
        host.printed.insert(EMIT_HOLDER.join(" "), Some(two));
        assert_ne!(ran(&mut host, false), Vec::<String>::new());
        assert_eq!(host.written, BTreeMap::new());
        let mut host = fake();
        let nested = json!({ "a/cases.json": "[]" }).to_string();
        host.printed.insert(EMIT_PRESETS.join(" "), Some(nested));
        assert_ne!(ran(&mut host, false), Vec::<String>::new());
    }

    #[test]
    fn fails_when_an_example_fails_or_prints_no_map_of_files() {
        for emit in [EMIT_HOLDER, EMIT_PRESETS, EMIT_VIEWS, EMIT_WIDTHS] {
            for printed in [None, Some("[]".to_owned()), Some("{}".to_owned())] {
                let mut host = fake();
                host.printed.insert(emit.join(" "), printed.clone());
                assert_ne!(
                    ran(&mut host, true),
                    Vec::<String>::new(),
                    "{emit:?} {printed:?}"
                );
            }
        }
    }
}
